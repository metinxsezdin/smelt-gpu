//! The phone half of vendorgrab (2026-12-18): an ioctl interposer limited to the vendor's own libraries inside
//! gpu-host, and the PMR reader over the vendor's fd. Both as pvr/vadump2.c does them, in-process.
//!
//! - Interposer: the GOT slots (`R_AARCH64_JUMP_SLOT`/`GLOB_DAT`) for `ioctl` in every loaded object under `/vendor/`
//!   (or whose path holds a `SMELT_GRAB_LIBS` comma item) point at [`hook`], which calls libc's `ioctl` with the same
//!   arguments and returns its result with its errno; around it, the bridge calls (0xc0206440) go to an
//!   [`IoctlLog`] per fd. Installed only through `offload::before_device` (hook on, i.e. `SMELT_HYBRID` set), before
//!   the device's allocations. Android aarch64 only; elsewhere nothing is patched.
//! - While [`arm`]ed, the scratch draw's own 3D kick (130.10) is read before it is issued (vadump2's `.ta3d`). The driver waits meanwhile, and
//!   iOS with it: only what the draw reaches is read.
//! - [`FdPmrMem`]: `mmap(fd, pmr << 12, PROT_READ)` only for flags with 0x10 (CPU read), unmapped after.
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use smelt_cmd::snap::Snapshot;

use crate::vcown::VendorFound;
use crate::vendorgrab::{BRIDGE_REQ, Find, IoctlLog, KICK_3D, PmrMem};

pub type IoctlFn = unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int;

unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn getpagesize() -> c_int;
    #[cfg(target_os = "android")]
    fn __errno() -> *mut c_int;
    #[cfg(target_os = "macos")]
    fn __error() -> *mut c_int;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    fn __errno_location() -> *mut c_int;
}

fn errno_ptr() -> *mut c_int {
    #[cfg(target_os = "android")]
    return unsafe { __errno() };
    #[cfg(target_os = "macos")]
    return unsafe { __error() };
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return unsafe { __errno_location() };
}

const PROT_READ: c_int = 1;
const MAP_SHARED: c_int = 1;

#[derive(Default)]
struct State {
    logs: HashMap<c_int, IoctlLog>,
    /// `Some` while a scratch draw runs.
    armed: Option<Armed>,
}

/// What a scratch draw's kick gave.
pub struct Grabbed {
    pub snap: Snapshot,
    pub found: Result<VendorFound, String>,
    /// With a refusal: why memory it asked for was not read.
    pub why: String,
    /// How long the kick was held for the reading.
    pub took: std::time::Duration,
    pub bytes: u64,
}

/// A scratch draw's window: the first 3D kick of a 16x16 target in it is read, the rest only counted. The driver kicks on a thread of its
/// own (shadow9), so iOS's kicks are in the window too.
pub struct Armed {
    find: Find,
    /// Keep the whole of the driver's memory, not only what `find` asks for (`SMELT_GRAB_DUMP`).
    whole: bool,
    taken: bool,
    pub ours: Option<Grabbed>,
    /// More kicks of a 16x16 target.
    pub more: u32,
    /// Kicks of other sizes: iOS's.
    pub others: u32,
    /// The log's records at the kick ([`IoctlLog::counts`]).
    pub records: (usize, usize, u64),
}

impl Armed {
    fn new(find: Find, whole: bool) -> Armed {
        Armed { find, whole, taken: false, ours: None, more: 0, others: 0, records: (0, 0, 0) }
    }
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// libc's `ioctl`, as the slots held it before the patch.
static ORIG: AtomicUsize = AtomicUsize::new(0);
static PATCHED: AtomicUsize = AtomicUsize::new(0);

thread_local!(static IN_HOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
// The input block (address, size) of the bridge call `before` is looking at.
thread_local!(static CALL_IN: std::cell::Cell<(u64, u32)> = const { std::cell::Cell::new((0, 0)) });

/// The TA and 3D commands of the 130.10 call being made: input +120 / +104 (pointers), +248 / +192 (sizes)
/// (GFX-NOTES "130.10 RGXKickTA3D2").
fn kick_commands() -> Option<(Vec<u32>, Vec<u32>)> {
    let (p, n) = CALL_IN.with(|c| c.get());
    let b = bytes(p, n);
    let u64a = |o: usize| b.get(o..o + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap()));
    let u32a = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let cmd = |p: u64, n: u32| bytes(p, n).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect::<Vec<u32>>();
    Some((cmd(u64a(120)?, u32a(248)?), cmd(u64a(104)?, u32a(192)?)))
}

/// Header of the bridge call (vadump2's struct c).
fn header(arg: *const c_void) -> (u32, u32, u64, u64, u32, u32) {
    let b = unsafe { std::ptr::read_unaligned(arg as *const [u8; 32]) };
    let u32a = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let u64a = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    (u32a(0), u32a(4), u64a(8), u64a(16), u32a(24), u32a(28))
}

fn bytes(p: u64, n: u32) -> Vec<u8> {
    if p == 0 || n == 0 || n > 1 << 16 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(p as *const u8, n as usize) }.to_vec()
}

/// Calls `orig(fd, req, arg)` untouched and returns its result with its errno; `before`/`after` see the bridge
/// calls (never re-entered, never unwinding into C, errno as `orig` left it).
pub fn pass_through(
    fd: c_int,
    req: c_int,
    arg: *mut c_void,
    orig: IoctlFn,
    before: &dyn Fn(c_int, u32, u32),
    after: &dyn Fn(c_int, u32, u32, &[u8], &[u8]),
) -> c_int {
    let bridge = req as u32 == BRIDGE_REQ && !arg.is_null() && !IN_HOOK.with(|h| h.get());
    let h = bridge.then(|| header(arg));
    if let Some((g, f, i, _, is, _)) = h {
        IN_HOOK.with(|x| x.set(true));
        CALL_IN.with(|c| c.set((i, is)));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| before(fd, g, f)));
        IN_HOOK.with(|x| x.set(false));
    }
    let r = unsafe { orig(fd, req, arg) };
    if let Some((g, f, i, o, is, os)) = h
        && r == 0
    {
        let e = unsafe { *errno_ptr() };
        IN_HOOK.with(|x| x.set(true));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| after(fd, g, f, &bytes(i, is), &bytes(o, os))));
        IN_HOOK.with(|x| x.set(false));
        unsafe { *errno_ptr() = e };
    }
    r
}

fn before(fd: c_int, g: u32, f: u32) {
    if (g, f) == KICK_3D {
        on_kick(fd, &FdPmrMem::new(fd), &kick_commands);
    }
}

/// TA command +0x84 of a pass on the scratch draw's target: (W-1) | (H-1) << 16.
const SCRATCH: u32 = 0x000f_000f;

/// A 3D kick on `fd`. Of iOS's own kicks only the pass's size is looked at. The reading is done off the lock: other threads' bridge calls
/// never wait for it.
fn on_kick(fd: c_int, mem: &dyn PmrMem, commands: &dyn Fn() -> Option<(Vec<u32>, Vec<u32>)>) {
    let armed = || STATE.lock().is_ok_and(|s| s.as_ref().is_some_and(|s| s.armed.is_some()));
    if !armed() {
        return;
    }
    let start = std::time::Instant::now();
    let cmds = commands();
    let (log, find, whole, ta, d3) = {
        let Ok(mut s) = STATE.lock() else { return };
        let Some(State { logs, armed: Some(a) }) = s.as_mut() else { return };
        let Some((ta, d3)) = cmds.filter(|c| c.0.get(0x84 / 4) == Some(&SCRATCH)) else {
            a.others += 1;
            return;
        };
        if a.taken {
            a.more += 1;
            return;
        }
        let Some(l) = logs.get(&fd) else { return };
        a.taken = true;
        a.records = l.counts();
        (l.records(), a.find, a.whole, ta, d3)
    };
    let (mut snap, found, why) = log.read_for(mem, HashMap::from([("TA", ta), ("3D", d3)]), find);
    let bytes = snap.bufs.iter().map(|b| 4 * b.words.len() as u64).sum();
    if whole {
        snap.bufs = { log }.snapshot(mem).bufs;
    }
    if let Ok(mut s) = STATE.lock()
        && let Some(a) = s.as_mut().and_then(|st| st.armed.as_mut())
    {
        a.ours = Some(Grabbed { snap, found, why, took: start.elapsed(), bytes });
    }
}

fn after(fd: c_int, g: u32, f: u32, i: &[u8], o: &[u8]) {
    if g != 6 {
        return;
    }
    if let Ok(mut s) = STATE.lock() {
        s.get_or_insert_with(State::default).logs.entry(fd).or_default().on_call(g, f, i, o);
    }
}

/// What the patched slots point at.
pub unsafe extern "C" fn hook(fd: c_int, req: c_int, arg: *mut c_void) -> c_int {
    let orig: IoctlFn = unsafe { std::mem::transmute(ORIG.load(Ordering::Acquire)) };
    pass_through(fd, req, arg, orig, &before, &after)
}

/// Reads the scratch draw's kick from now until [`disarm`].
pub fn arm(find: Find, whole: bool) {
    if let Ok(mut s) = STATE.lock() {
        s.get_or_insert_with(State::default).armed = Some(Armed::new(find, whole));
    }
}

/// What came of it.
pub fn disarm() -> Armed {
    STATE.lock().ok().and_then(|mut s| s.as_mut()?.armed.take()).unwrap_or(Armed::new(crate::vcown::find, false))
}

/// Per vendor fd, [`IoctlLog::at_least`] (smelt-surface measurement); empty without the interposer.
pub fn mappings_at_least(min: u64, n: usize) -> Vec<(c_int, Vec<(u64, u64, u64, u64)>, Vec<(u64, u64, u64)>)> {
    let Ok(s) = STATE.lock() else { return Vec::new() };
    let Some(st) = s.as_ref() else { return Vec::new() };
    st.logs.iter().map(|(fd, l)| {
        let (m, a) = l.at_least(min, n);
        (*fd, m, a)
    }).collect()
}

/// `n` words of the vendor driver's memory at `va`, as they are now; None where it is not mapped or the CPU cannot read it.
pub fn read_words(va: u64, n: usize) -> Option<Vec<u32>> {
    let len = 4 * n as u64;
    let (fd, (pmr, fl, size, off)) = {
        let s = STATE.lock().ok()?;
        s.as_ref()?.logs.iter().find_map(|(fd, l)| l.place(va, len).map(|p| (*fd, p)))?
    };
    FdPmrMem::new(fd).read(pmr, fl, size, off, len)
}

/// Slots patched so far.
pub fn patched() -> usize {
    PATCHED.load(Ordering::Relaxed)
}

/// CPU-readable vendor PMRs through the vendor's fd. `maps` counts mmaps made (tests).
pub struct FdPmrMem {
    fd: c_int,
    pub maps: AtomicU64,
}

impl FdPmrMem {
    pub fn new(fd: c_int) -> FdPmrMem {
        FdPmrMem { fd, maps: AtomicU64::new(0) }
    }
}

impl PmrMem for FdPmrMem {
    fn read(&self, pmr: u64, fl: u64, alloc_len: u64, off: u64, len: u64) -> Option<Vec<u32>> {
        // GPU-only PMRs are never mapped (vadump2: touching one could SIGBUS).
        if fl & 0x10 == 0 || off.checked_add(len)? > alloc_len || len % 4 != 0 {
            return None;
        }
        let pg = unsafe { getpagesize() } as u64;
        let maplen = alloc_len.div_ceil(pg) * pg;
        self.maps.fetch_add(1, Ordering::Relaxed);
        let p = unsafe { mmap(std::ptr::null_mut(), maplen as usize, PROT_READ, MAP_SHARED, self.fd, (pmr << 12) as i64) };
        if p as isize == -1 {
            return None;
        }
        // The driver's memory is not cached for the CPU, so each access goes to the memory: 16 bytes at a time where they lie even.
        let mut words = Vec::with_capacity(len as usize / 4);
        let (mut at, end) = (off as usize, (off + len) as usize);
        while at < end {
            if at % 16 == 0 && at + 16 <= end {
                words.extend(unsafe { std::ptr::read_volatile(p.byte_add(at) as *const [u32; 4]) });
                at += 16;
            } else {
                words.push(unsafe { std::ptr::read_volatile(p.byte_add(at) as *const u32) });
                at += 4;
            }
        }
        unsafe { munmap(p, maplen as usize) };
        Some(words)
    }
}

/// Patches the vendor libraries' `ioctl` slots (idempotent; new slots only). Runs from `offload::before_device`.
pub fn install_interposer() {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    {
        let n = got::patch_all(hook as IoctlFn as usize);
        PATCHED.fetch_add(n, Ordering::Relaxed);
        eprintln!("smelt-hybrid: vendorgrab ioctl interposer, {n} slot(s) patched ({} in all)", patched());
    }
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
mod got {
    use super::*;
    use std::ffi::{CStr, c_char};

    #[repr(C)]
    struct PhdrInfo { addr: usize, name: *const c_char, phdr: *const Phdr, phnum: u16 }
    #[repr(C)]
    struct Phdr { p_type: u32, p_flags: u32, p_offset: u64, p_vaddr: u64, p_paddr: u64, p_filesz: u64, p_memsz: u64, p_align: u64 }
    unsafe extern "C" {
        fn dl_iterate_phdr(cb: unsafe extern "C" fn(*mut PhdrInfo, usize, *mut c_void) -> c_int, d: *mut c_void) -> c_int;
        fn dlsym(h: *mut c_void, s: *const c_char) -> *mut c_void;
        fn mprotect(a: *mut c_void, l: usize, p: c_int) -> c_int;
    }
    const PT_DYNAMIC: u32 = 2;
    const PT_GNU_RELRO: u32 = 0x6474_e552;
    const DT_PLTRELSZ: i64 = 2;
    const DT_STRTAB: i64 = 5;
    const DT_SYMTAB: i64 = 6;
    const DT_RELA: i64 = 7;
    const DT_RELASZ: i64 = 8;
    const DT_JMPREL: i64 = 23;
    const R_AARCH64_GLOB_DAT: u64 = 1025;
    const R_AARCH64_JUMP_SLOT: u64 = 1026;

    struct Ctx { hook: usize, orig: usize, n: usize, filter: Vec<String> }

    fn wanted(name: &str, filter: &[String]) -> bool {
        if filter.is_empty() { name.starts_with("/vendor/") } else { filter.iter().any(|f| name.contains(f.as_str())) }
    }

    unsafe extern "C" fn each(info: *mut PhdrInfo, _: usize, d: *mut c_void) -> c_int {
        let (info, cx) = unsafe { (&*info, &mut *(d as *mut Ctx)) };
        if info.name.is_null() { return 0 }
        let name = unsafe { CStr::from_ptr(info.name) }.to_string_lossy().into_owned();
        if !wanted(&name, &cx.filter) { return 0 }
        let ph = unsafe { std::slice::from_raw_parts(info.phdr, info.phnum as usize) };
        let bias = info.addr as u64;
        let relro: Vec<(u64, u64)> = ph.iter().filter(|p| p.p_type == PT_GNU_RELRO).map(|p| (bias + p.p_vaddr, bias + p.p_vaddr + p.p_memsz)).collect();
        let Some(dynp) = ph.iter().find(|p| p.p_type == PT_DYNAMIC) else { return 0 };
        let (mut strtab, mut symtab, mut rela, mut relasz, mut jmprel, mut pltsz) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut d = (bias + dynp.p_vaddr) as *const [i64; 2];
        loop {
            let [tag, val] = unsafe { *d };
            if tag == 0 { break }
            let v = val as u64;
            match tag { DT_STRTAB => strtab = v, DT_SYMTAB => symtab = v, DT_RELA => rela = v, DT_RELASZ => relasz = v, DT_JMPREL => jmprel = v, DT_PLTRELSZ => pltsz = v, _ => {} }
            d = unsafe { d.add(1) };
        }
        if strtab == 0 || symtab == 0 { return 0 }
        // bionic leaves d_ptr unrelocated: addresses are load-bias relative.
        let (strtab, symtab) = (bias + strtab, bias + symtab);
        let pg = unsafe { getpagesize() } as u64;
        let mut here = 0;
        for (tab, sz) in [(jmprel, pltsz), (rela, relasz)] {
            if tab == 0 { continue }
            for k in 0..sz / 24 {
                let r = (bias + tab + k * 24) as *const [u64; 3];
                let [off, info, _] = unsafe { *r };
                let (ty, sym) = (info & 0xffff_ffff, info >> 32);
                if ty != R_AARCH64_JUMP_SLOT && ty != R_AARCH64_GLOB_DAT { continue }
                let st_name = unsafe { *((symtab + sym * 24) as *const u32) } as u64;
                if unsafe { CStr::from_ptr((strtab + st_name) as *const c_char) }.to_bytes() != b"ioctl" { continue }
                let slot = (bias + off) as *mut usize;
                let cur = unsafe { std::ptr::read_volatile(slot) };
                if cur == cx.hook || cur != cx.orig { continue }
                let page = (slot as u64) & !(pg - 1);
                let ro = relro.iter().any(|&(a, b)| (a..b).contains(&(slot as u64)));
                if unsafe { mprotect(page as *mut c_void, pg as usize, 3) } != 0 { continue }
                unsafe { std::ptr::write_volatile(slot, cx.hook) };
                if ro { unsafe { mprotect(page as *mut c_void, pg as usize, 1) }; }
                here += 1;
            }
        }
        if here > 0 { eprintln!("smelt-hybrid: vendorgrab: {here} ioctl slot(s) in {name}") }
        cx.n += here;
        0
    }

    pub fn patch_all(hook: usize) -> usize {
        let orig = unsafe { dlsym(std::ptr::null_mut(), c"ioctl".as_ptr()) } as usize;
        if orig == 0 { return 0 }
        ORIG.store(orig, Ordering::Release);
        let filter = std::env::var("SMELT_GRAB_LIBS").map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
        let mut cx = Ctx { hook, orig, n: 0, filter };
        unsafe { dl_iterate_phdr(each, &mut cx as *mut Ctx as *mut c_void) };
        cx.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    static SEEN: Mutex<Vec<(c_int, c_int, usize)>> = Mutex::new(Vec::new());
    unsafe extern "C" fn fake(fd: c_int, req: c_int, arg: *mut c_void) -> c_int {
        SEEN.lock().unwrap().push((fd, req, arg as usize));
        if fd == 7 { unsafe { *errno_ptr() = 25 }; -1 } else { unsafe { *errno_ptr() = 0 }; 0 }
    }

    #[test]
    fn pass_through_is_untouched() {
        let inb = [1u8, 2, 3, 4];
        let mut hdr = [0u8; 32];
        hdr[0..4].copy_from_slice(&6u32.to_le_bytes());
        hdr[4..8].copy_from_slice(&16u32.to_le_bytes());
        hdr[8..16].copy_from_slice(&(inb.as_ptr() as u64).to_le_bytes());
        hdr[24..28].copy_from_slice(&4u32.to_le_bytes());
        let copy = hdr;
        let calls = RefCell::new(Vec::new());
        let b = |fd, g, f| calls.borrow_mut().push(("b", fd, g, f, Vec::new()));
        let a = |fd, g, f, i: &[u8], _: &[u8]| {
            unsafe { *errno_ptr() = 99 };
            calls.borrow_mut().push(("a", fd, g, f, i.to_vec()))
        };
        let p = hdr.as_mut_ptr() as *mut c_void;
        // A failing call: same result, its errno, no `after`.
        assert_eq!(pass_through(7, BRIDGE_REQ as c_int, p, fake, &b, &a), -1);
        assert_eq!(unsafe { *errno_ptr() }, 25);
        // A succeeding bridge call: `after` sees the in bytes; its errno write is undone.
        unsafe { *errno_ptr() = 5 };
        assert_eq!(pass_through(3, BRIDGE_REQ as c_int, p, fake, &b, &a), 0);
        assert_eq!(unsafe { *errno_ptr() }, 0);
        // Not a bridge call: no callbacks.
        assert_eq!(pass_through(3, 0x5401, std::ptr::null_mut(), fake, &b, &a), 0);
        assert_eq!(hdr, copy);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen, vec![(7, BRIDGE_REQ as c_int, p as usize), (3, BRIDGE_REQ as c_int, p as usize), (3, 0x5401, 0)]);
        let c = calls.into_inner();
        assert_eq!(c, vec![("b", 7, 6, 16, vec![]), ("b", 3, 6, 16, vec![]), ("a", 3, 6, 16, inb.to_vec())]);
    }

    struct Ones(std::cell::Cell<u32>);
    impl PmrMem for Ones {
        fn read(&self, _: u64, _: u64, _: u64, _: u64, len: u64) -> Option<Vec<u32>> {
            self.0.set(self.0.get() + 1);
            Some(vec![1; (len / 4) as usize])
        }
    }

    /// Of all kicks in the window only the first of a 16x16 target is read, whichever thread makes it (the driver kicks from its own, shadow9).
    #[test]
    fn only_the_scratch_draws_kick_is_read() {
        let le = |xs: &[u64]| xs.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        after(41, 6, 16, &le(&[0x1000, 0x10, 0x1000, 0, 1]), &[]);
        let kick = |size: u32| move || {
            let mut ta = vec![0; 0x90 / 4];
            (ta[6], ta[0x84 / 4]) = (0x1000, size);
            Some((ta, vec![]))
        };
        let find: Find = |s| Err(format!("{} buffers", s.bufs.len()));
        let mem = || Ones(Default::default());
        arm(find, false);
        let ios = mem();
        for _ in 0..9 {
            on_kick(41, &ios, &kick(1079 | 2423 << 16));
        }
        assert_eq!(ios.0.get(), 0, "iOS's kicks wait for no reading");
        std::thread::spawn(move || on_kick(41, &Ones(Default::default()), &kick(SCRATCH))).join().unwrap();
        let second = mem();
        on_kick(41, &second, &kick(SCRATCH));
        assert_eq!(second.0.get(), 0);
        let a = disarm();
        let g = a.ours.unwrap();
        assert_eq!((g.snap.bufs[0].words.len(), g.bytes, g.found.err().as_deref(), a.others, a.more, a.records), (0x400, 0x1000, Some("1 buffers"), 9, 1, (1, 1, 0x1000)));
        // Disarmed: nothing.
        let late = mem();
        on_kick(41, &late, &kick(SCRATCH));
        assert!(late.0.get() == 0 && disarm().ours.is_none());
    }

    #[test]
    fn pmr_mem_refuses_unreadable_flags() {
        let m = FdPmrMem::new(-1);
        assert_eq!(m.read(5, 0x1, 0x1000, 0, 0x1000), None);
        assert_eq!(m.read(5, 0x1833 & !0x10, 0x1000, 0, 0x1000), None);
        assert_eq!(m.maps.load(Ordering::Relaxed), 0, "no mmap for a GPU-only PMR");
        // Readable flag: it maps (fd -1 fails, nothing read).
        assert_eq!(m.read(5, 0x10, 0x1000, 0, 0x1000), None);
        assert_eq!(m.maps.load(Ordering::Relaxed), 1);
    }
}
