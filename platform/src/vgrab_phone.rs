//! The phone half of vendorgrab (2026-12-18): an ioctl interposer limited to the vendor's own libraries inside
//! gpu-host, and the PMR reader over the vendor's fd. Both as pvr/vadump2.c does them, in-process.
//!
//! - Interposer: the GOT slots (`R_AARCH64_JUMP_SLOT`/`GLOB_DAT`) for `ioctl` in every loaded object under `/vendor/`
//!   (or whose path holds a `SMELT_GRAB_LIBS` comma item) point at [`hook`], which calls libc's `ioctl` with the same
//!   arguments and returns its result with its errno; around it, the bridge calls (0xc0206440) go to an
//!   [`IoctlLog`] per fd. Installed only through `offload::before_device` (hook on, i.e. `SMELT_HYBRID` set), before
//!   the device's allocations. Android aarch64 only; elsewhere nothing is patched.
//! - While [`arm`]ed, each 3D kick (130.10) is snapshot before it is issued (vadump2's `.ta3d`).
//! - [`FdPmrMem`]: `mmap(fd, pmr << 12, PROT_READ)` only for flags with 0x10 (CPU read), unmapped after.
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use smelt_cmd::snap::Snapshot;

use crate::vendorgrab::{BRIDGE_REQ, IoctlLog, KICK_3D, PmrMem};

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
    /// `Some` while a scratch draw runs: the arming thread (the scratch draw's) and the snapshots of its 3D kicks.
    armed: Option<(std::thread::ThreadId, Vec<Snapshot>)>,
    /// 3D kicks from other threads (iOS's own work) while armed: not snapshot, only counted.
    others: u32,
}
/// Bytes of vendor memory one kick's snapshot reads at most (newest mappings first): the log keeps every mapping
/// the process ever made, and the read runs inside the vendor's submit (shadow6).
pub const SNAPSHOT_BUDGET: u64 = 64 << 20;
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
        on_kick(fd, &FdPmrMem::new(fd));
    }
}

/// Snapshots kept per scratch draw: iOS's kicks in the window are among them, `PhoneDraw` picks the usable one.
const MAX_SNAPS: usize = 4;

/// A 3D kick on `fd` from the calling thread: snapshot only where it is the armed (scratch draw's) thread, read
/// off the lock (other threads' bridge calls never wait for the read).
fn on_kick(fd: c_int, mem: &dyn PmrMem) {
    let me = std::thread::current().id();
    let mut log = {
        let Ok(mut s) = STATE.lock() else { return };
        let Some(st) = s.as_mut() else { return };
        match &st.armed {
            Some((t, a)) => {
                static KICK_DIAG: AtomicU64 = AtomicU64::new(0);
                if KICK_DIAG.fetch_add(1, Ordering::Relaxed) < 4 {
                    eprintln!("smelt-hybrid: vendorgrab-diag: kick on thread {me:?} (armed={t:?}) fd={fd} snaps={}", a.len());
                }
                if a.len() >= MAX_SNAPS {
                    st.others += 1;
                    return;
                }
            }
            None => return,
        }
        let Some(l) = st.logs.get(&fd) else { return };
        l.clone()
    };
    let cmds = kick_commands();
    let mut snap = log.snapshot_within(mem, SNAPSHOT_BUDGET);
    if let Some((ta, d3)) = cmds {
        snap.parts.insert("TA", ta);
        snap.parts.insert("3D", d3);
        for va in crate::vcown::pushed_pointers(&snap).unwrap_or_default() {
            if snap.find(va, 1).is_some() {
                continue;
            }
            match log.read_at(mem, va, crate::vcown::PUSHED_BYTES) {
                Ok(b) => {
                    eprintln!("smelt-hybrid: vendorgrab: pushed {va:#x}: {:#x} bytes, {} words not zero", 4 * b.words.len(), b.words.iter().filter(|&&x| x != 0).count());
                    snap.bufs.push(b);
                }
                Err(e) => eprintln!("smelt-hybrid: vendorgrab: pushed {e}"),
            }
        }
    }
    {
        static SNAP_DIAG: AtomicU64 = AtomicU64::new(0);
        if SNAP_DIAG.fetch_add(1, Ordering::Relaxed) < 4 {
            let (nm, na, nr, np) = log.counts();
            eprintln!(
                "smelt-hybrid: vendorgrab-snap: bufs={} m={} a={} r={} p={} skipped={} first={:?}",
                snap.bufs.len(),
                nm,
                na,
                nr,
                np,
                log.skipped.len(),
                &log.skipped[..log.skipped.len().min(4)]
            );
        }
    }
    if let Ok(mut s) = STATE.lock()
        && let Some((_, a)) = s.as_mut().and_then(|st| st.armed.as_mut())
        && a.len() < MAX_SNAPS
    {
        a.push(snap);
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

/// Snapshots at each 3D kick from now until [`disarm`].
/// Only the calling thread's kicks count (the scratch draw commits on its own thread, under rt's work lock).
pub fn arm() {
    if let Ok(mut s) = STATE.lock() {
        let st = s.get_or_insert_with(State::default);
        st.armed = Some((std::thread::current().id(), Vec::new()));
        st.others = 0;
    }
}

/// The armed thread's kick snapshots, and the other threads' kicks counted meanwhile.
pub fn disarm() -> (Vec<Snapshot>, u32) {
    let Ok(mut s) = STATE.lock() else { return (Vec::new(), 0) };
    let Some(st) = s.as_mut() else { return (Vec::new(), 0) };
    (st.armed.take().map(|(_, v)| v).unwrap_or_default(), std::mem::take(&mut st.others))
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
        let w = p as *const u32;
        let words = (off / 4..(off + len) / 4).map(|k| unsafe { std::ptr::read_volatile(w.add(k as usize)) }).collect();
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

    struct Ones;
    impl PmrMem for Ones {
        fn read(&self, _: u64, _: u64, _: u64, _: u64, len: u64) -> Option<Vec<u32>> { Some(vec![1; (len / 4) as usize]) }
    }

    #[test]
    fn kicks_of_any_thread_are_snapshot_while_armed() {
        let le = |xs: &[u64]| xs.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        after(41, 6, 16, &le(&[0x1000, 0x10, 0x1000, 0, 1]), &[]);
        arm();
        // The vendor kicks from its submit thread, not the armed one (shadow9): every kick in the window is kept, up to
        // MAX_SNAPS, and the rest counted.
        std::thread::spawn(|| on_kick(41, &Ones)).join().unwrap();
        for _ in 0..MAX_SNAPS {
            on_kick(41, &Ones);
        }
        let (snaps, others) = disarm();
        assert_eq!((snaps.len(), others), (MAX_SNAPS, 1));
        assert_eq!(snaps[0].bufs[0].words.len(), 0x400);
        // Disarmed: nothing.
        on_kick(41, &Ones);
        let (s, o) = disarm();
        assert!(s.is_empty() && o == 0);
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
