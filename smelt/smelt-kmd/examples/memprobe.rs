// memprobe: the phone runs of pvr/MEMSHARE-NOTES.md section 5. Can the GPU use memory that this process (or
// another one) maps, without a copy? One subcommand per run, each in its own process.
//
//   memprobe [--dry] [--va VA_BIN] [--flags HEX] [--value HEX] SUBCOMMAND
//
//   wrap-anon     22.0 wrap of one anonymous 4 KiB page (then 6.16 map), clean up. No GPU job.
//   dmabuf        6.8 alloc 16 KiB, 11.1 export, 11.0 import on a second connection, compare sizes, mmap the
//                 dma-buf fd and check a pattern both ways (PMR map -> fd map, fd map -> PMR map). No GPU job.
//   wrap-fill     22.0 wrap of 64 KiB of a MAP_SHARED memfd at rawfill's destination address, clean (13.1 op 1),
//                 rawfill's TDM fill (4 KiB), invalidate (13.1 op 2), CPU check of the memfd.
//   wrap-fill-noinv   the same without the invalidate (exit 3 = stale lines seen: the GPU is not IO coherent).
//   wrap-big MIB  22.0 wrap of MIB MiB of a MAP_SHARED memfd at 0x8040000000 (the guest window); first a misaligned
//                 host address (page + 0x40) must be refused before any ioctl; the fill goes to the LAST 4 KiB page
//                 of the wrap (stream +0x34 low 32 bits; +0x38 low byte 0x80 = bits 32-39, rawfill.c); the CPU checks
//                 every word of the whole wrap (fill value in the last page, sentinel everywhere else).
//   wrap-multi    wraps of 1, 4 and 11 MiB at once (three memfds, consecutive guest-window addresses), the fill into
//                 the last page of the third; every word of all three checked.
//   wrap-loop N   N times: wrap 11 MiB, 6.16 map, unmap, unref (no GPU job); prints the PMR handles and MemAvailable
//                 before and after (leak check: MemAvailable back within 4 MiB; the handles are information).
//   dmabuf-ipc    rawfill's fill into a 6.8 buffer, 11.1 export, the fd passed (SCM_RIGHTS) to a child forked
//                 before the render node was opened; the child mmaps it and checks the pattern.
//
// The fill is pvr/rawfill.c --submit, word for word: same buffers at the same GPU addresses, same 27 stream
// words and 14 FW command words, destination 0x800036f000, 4096 bytes. Nothing is adapted: only the backing
// of the destination changes (wrapped memfd or exported PMR). It needs va.bin records 6 and 8 (rawfill's
// default mask 0x140: USC code 0xe000210000, PDS 0xda00010000), vendor data read at run time from --va
// (default ./va.bin, the fill capture), never in the repository.
//
// Rules: refuses any driver but 26.1.6967606 (Device::connect). After any failure (bridge call, fence, check
// before the job) no other ioctl is issued: every open Device is poisoned, so drops only close fds and unmap.
// Fences are waited for up to 1 s, but one slower than 5 ms counts as a probable hang: stop, free nothing.
// --dry: recording transport, prints the packets, checks nothing on the GPU.
// Exit: 0 PASS, 1 FAIL, 2 usage, 3 STALE (wrap-fill-noinv only). Run on the phone only with iOS shut down.

use smelt_kmd::{abi, Buffer, BufferSet, CacheOp, Device, Error, MemContext, Place, Result, Timeline, TransferContext, Transport};

const VA_AUX: u64 = 0x80_0002_2000;
const VA_STREAM: u64 = 0x80_0047_0000;
const VA_DST: u64 = 0x80_0036_f000;
const DST_SIZE: u64 = 0x10000;
const FILL_WORDS: usize = 1024; // 4096 bytes: the measured fill (stream rows 0x1f)
const DST_WORDS: usize = (DST_SIZE / 4) as usize;
const SENTINEL: u32 = 0xa5a5_a5a5;
const WAIT_MS: i32 = 1000;
/// A fence slower than this = probable GPU hang and recovery (earlier hangs took about 60 ms): stop, free nothing.
const SLOW_MS: u128 = 5;
/// ... or this long counting the submit call.
const TOTAL_MS: u128 = 20;
/// GPU r/w, CPU r/w, CPU_CACHE_INCOHERENT (3 << 11): the safe default of MEMSHARE-NOTES section 3. No ZERO_ON_ALLOC.
const WRAP_FLAGS: u64 = 0x1833;
/// va.bin records the fill needs: index, GPU address, size (flags 0x333).
const VENDOR: [(usize, u64, u64); 2] = [(6, 0xe0_0021_0000, 0x2a000), (8, 0xda_0001_0000, 0x9000)];

/// pvr/rawfill.c stream_tmpl: +0x34 destination low 32 bits, +0x58 value; everything else CAPTURE.
const STREAM: [u32; 27] = [
    0x2000000f, 0x002da100, 0, 0x1f, 0x1f, 0, 0x1f, 0x002da100, 0, 0x1f, 0x00640000, 0, 0x1f,
    0, 0x00168080, 2, 0, 0x00168000, 6, 0x5c000000, 0x1f, 0x1f, 0, 0, 0, 0, 8,
];
/// pvr/rawfill.c FW command (56 bytes): aux at +0x08, stream at +0x18, the rest CAPTURE.
const FW: [u32; 14] = [
    0, 0, VA_AUX as u32, (VA_AUX >> 32) as u32, 0x20, 0x20, VA_STREAM as u32, (VA_STREAM >> 32) as u32,
    0x100c0001, 0x000100a0, 0x00010080, 0, 0, 0,
];

struct Opts {
    dry: bool,
    va: String,
    flags: u64,
    value: u32,
}

fn input(e: impl std::fmt::Display) -> Error {
    Error::Input(e.to_string())
}

/// Stops every listed device (no frees, no DISCONNECT) and returns the error.
fn stop(devs: &[&Device], e: Error) -> Error {
    for d in devs {
        d.poison(e.clone());
    }
    e
}

/// The error as the notes want it: ioctl return, errno and eError.
fn describe(e: &Error) -> String {
    match e {
        Error::Ioctl { call, group, func, errno } => format!("{call} ({group}.{func}): ioctl ret -1 errno {errno}"),
        Error::Pvr { call, group, func, code } => format!("{call} ({group}.{func}): ioctl ret 0 eError {code}"),
        e => e.to_string(),
    }
}

// ---- system calls (no libc crate) ----

#[cfg(unix)]
mod sys {
    use std::ffi::{c_int, c_void};
    extern "C" {
        pub fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        pub fn munmap(addr: *mut c_void, len: usize) -> c_int;
        pub fn close(fd: c_int) -> c_int;
    }
    pub const PROT_RW: c_int = 3;
    pub const MAP_SHARED: c_int = 1;
    pub fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod lx {
    use std::ffi::{c_char, c_int, c_uint, c_void};
    #[repr(C)]
    pub struct IoVec {
        pub base: *mut c_void,
        pub len: usize,
    }
    #[repr(C)]
    pub struct MsgHdr {
        pub name: *mut c_void,
        pub namelen: u32,
        pub iov: *mut IoVec,
        pub iovlen: usize,
        pub control: *mut c_void,
        pub controllen: usize,
        pub flags: c_int,
    }
    #[repr(C)]
    pub struct PollFd {
        pub fd: c_int,
        pub events: i16,
        pub revents: i16,
    }
    extern "C" {
        pub fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
        pub fn ftruncate(fd: c_int, len: i64) -> c_int;
        pub fn fork() -> c_int;
        pub fn socketpair(domain: c_int, ty: c_int, proto: c_int, sv: *mut c_int) -> c_int;
        pub fn sendmsg(fd: c_int, msg: *const MsgHdr, flags: c_int) -> isize;
        pub fn recvmsg(fd: c_int, msg: *mut MsgHdr, flags: c_int) -> isize;
        pub fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
        pub fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
        pub fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, timeout: c_int) -> c_int;
        pub fn waitpid(pid: c_int, status: *mut c_int, opts: c_int) -> c_int;
        pub fn kill(pid: c_int, sig: c_int) -> c_int;
        pub fn _exit(code: c_int) -> !;
    }
    // NDK 29 sysroot: linux/memfd.h, sys/socket.h, asm-generic/socket.h, linux/wait.h, asm-generic/signal.h.
    pub const MFD_CLOEXEC: c_uint = 1;
    pub const AF_UNIX: c_int = 1;
    pub const SOCK_STREAM: c_int = 1;
    pub const SOCK_CLOEXEC: c_int = 0o2000000;
    pub const SOL_SOCKET: c_int = 1;
    pub const SCM_RIGHTS: c_int = 1;
    pub const WNOHANG: c_int = 1;
    pub const SIGKILL: c_int = 9;
    pub const POLLIN: i16 = 1;
}

/// Memory of this process the GPU may use: an anonymous or memfd mapping (an aligned heap block on hosts without
/// them, for --dry). Unmapped on drop, so it must be declared before the Device that wraps it.
struct HostMem {
    ptr: *mut u8,
    len: usize,
    fd: i32,
    heap: bool,
}

impl HostMem {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn new(len: usize, memfd: bool) -> Result<HostMem> {
        let (fd, flags) = if memfd {
            // SAFETY: NUL-terminated name.
            let fd = unsafe { lx::memfd_create(c"memprobe".as_ptr(), lx::MFD_CLOEXEC) };
            if fd < 0 {
                return Err(Error::Os { what: "memfd_create", errno: sys::errno() });
            }
            // SAFETY: our fd.
            if unsafe { lx::ftruncate(fd, len as i64) } != 0 {
                let errno = sys::errno();
                unsafe { sys::close(fd) };
                return Err(Error::Os { what: "ftruncate", errno });
            }
            (fd, sys::MAP_SHARED)
        } else {
            (-1, 0x22) // MAP_PRIVATE | MAP_ANONYMOUS (asm-generic/mman-common.h)
        };
        // SAFETY: a fresh mapping; nothing else is touched.
        let p = unsafe { sys::mmap(std::ptr::null_mut(), len, sys::PROT_RW, flags, fd, 0) };
        if p as isize == -1 {
            let errno = sys::errno();
            if fd >= 0 {
                unsafe { sys::close(fd) };
            }
            return Err(Error::Os { what: "mmap host memory", errno });
        }
        Ok(HostMem { ptr: p as *mut u8, len, fd, heap: false })
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn new(len: usize, _memfd: bool) -> Result<HostMem> {
        let l = std::alloc::Layout::from_size_align(len, 4096).map_err(input)?;
        // SAFETY: nonzero size.
        let p = unsafe { std::alloc::alloc_zeroed(l) };
        if p.is_null() {
            return Err(Error::Os { what: "alloc", errno: 12 });
        }
        Ok(HostMem { ptr: p, len, fd: -1, heap: true })
    }
    fn read(&self, i: usize) -> u32 {
        assert!(i < self.len / 4);
        // SAFETY: in bounds of our live mapping; volatile because the GPU writes it.
        unsafe { (self.ptr as *const u32).add(i).read_volatile() }
    }
    fn write(&self, i: usize, v: u32) {
        assert!(i < self.len / 4);
        // SAFETY: as in read.
        unsafe { (self.ptr as *mut u32).add(i).write_volatile(v) }
    }
}

impl Drop for HostMem {
    fn drop(&mut self) {
        if self.heap {
            // SAFETY: allocated in new() with this layout.
            unsafe { std::alloc::dealloc(self.ptr, std::alloc::Layout::from_size_align_unchecked(self.len, 4096)) };
            return;
        }
        #[cfg(unix)]
        // SAFETY: our mapping and fd; every Buffer and Device that used it is gone (declared after it).
        unsafe {
            sys::munmap(self.ptr as *mut _, self.len);
            if self.fd >= 0 {
                sys::close(self.fd);
            }
        }
    }
}

// ---- rawfill's job ----

/// va.bin records 6 and 8, checked before the first bridge call. --dry without the file: zeros.
fn load_vendor(o: &Opts) -> Result<Vec<Vec<u8>>> {
    let d = match std::fs::read(&o.va) {
        Ok(d) => d,
        Err(_) if o.dry => {
            println!("dry: {} not read, vendor records are zeros", o.va);
            return Ok(VENDOR.iter().map(|v| vec![0; v.2 as usize]).collect());
        }
        Err(e) => return Err(input(format!("{}: {e}", o.va))),
    };
    let mut recs = Vec::new();
    let mut at = 0usize;
    while at + 24 <= d.len() {
        let w = |k: usize| u64::from_le_bytes(d[at + 8 * k..at + 8 * k + 8].try_into().unwrap_or([0; 8]));
        let (va, size, flags) = (w(0), w(1), w(2));
        let end = usize::try_from(size).ok().and_then(|s| (at + 24).checked_add(s)).filter(|&e| e <= d.len())
            .ok_or_else(|| input(format!("{}: record {} is cut short", o.va, recs.len())))?;
        recs.push((va, flags, d[at + 24..end].to_vec()));
        at = end;
    }
    VENDOR.iter().map(|&(i, va, size)| match recs.get(i) {
        Some((v, f, data)) if *v == va && data.len() as u64 == size && *f == 0x333 => Ok(data.clone()),
        Some((v, f, data)) => Err(input(format!("va.bin record {i} is {v:#x} size {:#x} flags {f:#x}, not the fill capture", data.len()))),
        None => Err(input(format!("va.bin has no record {i}"))),
    }).collect()
}

/// Opens heaps and checks them against the captures.
fn open_heaps(dev: &Device, mem: &MemContext, which: impl Iterator<Item = u32>) -> Result<()> {
    for i in which {
        let h = mem.open_heap(i)?;
        if h.base != abi::HEAP_BASES[i as usize] {
            return Err(stop(&[dev], Error::HeapLayout { index: i, base: h.base }));
        }
    }
    Ok(())
}

/// rawfill's aux and stream buffers (heap 1 must be open). Returns the stream.
fn base_bufs<'s, 'm>(dev: &Device, mem: &'m MemContext<'m>, set: &'s BufferSet<'m>) -> Result<&'s Buffer<'m>> {
    set.add(mem.alloc(Place::At(VA_AUX), 0x1000, 0x8000_0033, "rawfill aux")?);
    let s = set.add(mem.alloc(Place::At(VA_STREAM), 0x20000, 0x331, "rawfill stream")?);
    s.write(0, 0x1234_5678);
    if s.read(0) != Some(0x1234_5678) {
        return Err(stop(&[dev], input("stream CPU write/readback")));
    }
    s.write(0, 0);
    Ok(s)
}

/// va.bin records 6 and 8 at their addresses (heaps 0xe0.. and 0xda.. must be open), flags 0x333 as rawfill.
fn vendor_bufs<'m>(dev: &Device, mem: &'m MemContext<'m>, set: &BufferSet<'m>, vendor: &[Vec<u8>]) -> Result<()> {
    for (&(i, va, size), data) in VENDOR.iter().zip(vendor) {
        let b = set.add(mem.alloc(Place::At(va), size, 0x333, "rawfill extra")?);
        let last = data.len() / 4 - 1;
        let want = u32::from_le_bytes(data[4 * last..4 * last + 4].try_into().unwrap_or([0; 4]));
        if !b.write_bytes(0, data) || b.read(last) != Some(want) {
            return Err(stop(&[dev], input(format!("readback of va.bin record {i}"))));
        }
    }
    Ok(())
}

/// rawfill's do_submit: transfer context, stream words, one 137.4, a timed wait (up to 1 s, so a hung job is over before we leave), context destroyed.
fn fill(dev: &Device, mem: &MemContext, stream: &Buffer, value: u32) -> Result<()> {
    fill_at(dev, mem, stream, value, VA_DST)
}

fn fill_at(dev: &Device, mem: &MemContext, stream: &Buffer, value: u32, dst: u64) -> Result<()> {
    if dst >> 32 != 0x80 || dst % 0x1000 != 0 {
        return Err(stop(&[dev], input(format!("fill destination {dst:#x}: only 0x80xxxxxxxx pages"))));
    }
    let tl = Timeline::new(dev, "TV-memprobe")?;
    let tctx = TransferContext::new(mem, 1, 4, 0xffff_ffff, 0x10)?;
    let mut s = STREAM;
    s[0x34 / 4] = dst as u32;
    s[0x58 / 4] = value;
    let sb: Vec<u8> = s.iter().flat_map(|w| w.to_le_bytes()).collect();
    if !stream.write_bytes(0, &sb) {
        return Err(stop(&[dev], input("stream write")));
    }
    let fw: Vec<u8> = FW.iter().flat_map(|w| w.to_le_bytes()).collect();
    let t0 = std::time::Instant::now();
    let f = tctx.submit(&fw, &tl, 1, 0x4000_0000, "TDM")?;
    let t1 = std::time::Instant::now();
    let r = f.wait(WAIT_MS);
    let t2 = std::time::Instant::now();
    println!("fence: submit {} us, wait {} us (limit {WAIT_MS} ms){}", (t1 - t0).as_micros(), (t2 - t1).as_micros(),
        if r.is_err() { ": NOT SIGNALLED, probable hang; nothing is freed" } else { "" });
    r?;
    // PHONE-RUNS "Changed rules": over 5 ms after the submit call returned, or over 20 ms in all.
    if (t2 - t1).as_millis() >= SLOW_MS || (t2 - t0).as_millis() >= TOTAL_MS {
        return Err(stop(&[dev], input(format!("fence after {} ms: probable hang and recovery", (t2 - t0).as_millis()))));
    }
    drop(f);
    drop(tctx);
    drop(tl);
    Ok(())
}

// ---- the runs ----

enum Verdict {
    Pass,
    Fail,
    Stale,
}

fn connect(t: Box<dyn Transport>) -> Result<Device> {
    let d = Device::connect(t)?;
    println!("ok connect: driver 26.1.6967606, BVNC {:#x}", abi::BVNC);
    Ok(d)
}

fn wrap_anon(o: &Opts, t: Box<dyn Transport>) -> Result<Verdict> {
    let host = HostMem::new(0x1000, false)?;
    host.write(0, 0x1234_5678);
    let dev = connect(t)?;
    let mem = MemContext::new(&dev)?;
    open_heaps(&dev, &mem, [1].into_iter())?;
    println!("22.0 PHYSMEMWRAPEXTMEM cpu_va {:#x} size 0x1000 flags {:#x}", host.ptr as u64, o.flags);
    // SAFETY: `host` is our own mapping, declared before `dev`, so it outlives the buffer and the device; no GPU job.
    let r = unsafe { mem.wrap_host(Place::Heap { index: 1, align: 0x1000 }, host.ptr, 0x1000, o.flags) };
    match &r {
        Ok(b) => println!("RESULT 22.0 ioctl ret 0 eError 0, PMR {:#x}; 6.16 map at {:#x} ok", b.pmr(), b.va()),
        Err(e) => {
            let at22 = matches!(e, Error::Ioctl { group: 22, .. } | Error::Pvr { group: 22, .. });
            println!("RESULT {} ({})", describe(e), if at22 { "the wrap itself was refused" } else { "failed after the wrap" });
        }
    }
    // On an error the device is poisoned: no unref, no DISCONNECT; the drops only close the render node.
    drop(r?);
    drop(mem);
    dev.close()?;
    Ok(Verdict::Pass)
}

fn dmabuf(o: &Opts, t1: Box<dyn Transport>, t2: Box<dyn Transport>) -> Result<Verdict> {
    const SIZE: u64 = 0x4000;
    let place = Place::Heap { index: 1, align: 0x1000 };
    let dev1 = connect(t1)?;
    let mem1 = MemContext::new(&dev1)?;
    open_heaps(&dev1, &mem1, [1].into_iter())?;
    let a = mem1.alloc(place, SIZE, 0x8000_0033, "memprobe export")?;
    let fd = a.export_dmabuf()?;
    println!("ok 11.1 export: PMR {:#x} -> fd {fd}", a.pmr());
    let fdg = Fd(if o.dry { -1 } else { fd });
    let dev2 = Device::connect(t2).map_err(|e| stop(&[&dev1], e))?;
    let both = [&dev1, &dev2];
    let mem2 = MemContext::new(&dev2).map_err(|e| stop(&both, e))?;
    open_heaps(&dev2, &mem2, [1].into_iter()).map_err(|e| stop(&both, e))?;
    let b = mem2.import_dmabuf(place, fd, SIZE, 0x33, "memprobe import").map_err(|e| stop(&both, e))?;
    let size_ok = b.kernel_size() == SIZE;
    println!("ok 11.0 import on connection 2: PMR {:#x}, kernel size {:#x}, exported {SIZE:#x}: {}", b.pmr(),
        b.kernel_size(), if size_ok { "same" } else { "DIFFERENT" });
    let mut good = size_ok;
    if o.dry {
        println!("dry: the fake fd is not mapped");
    } else {
        let m = map_fd(fdg.0, SIZE as usize).map_err(|e| stop(&both, e))?;
        // Way 1: PMR CPU map -> dma-buf map.
        for i in 0..(SIZE / 4) as usize {
            a.write(i, 0x5100_0000 | i as u32);
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let bad1 = (0..(SIZE / 4) as usize).filter(|&i| m.read(i) != 0x5100_0000 | i as u32).count();
        // Way 2: dma-buf map -> PMR CPU map.
        for i in 0..(SIZE / 4) as usize {
            m.write(i, 0x5200_0000 | i as u32);
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let bad2 = (0..(SIZE / 4) as usize).filter(|&i| a.read(i) != Some(0x5200_0000 | i as u32)).count();
        println!("pattern: PMR map -> fd map {} of {} words wrong; fd map -> PMR map {bad2} wrong", bad1, SIZE / 4);
        good &= bad1 == 0 && bad2 == 0;
    }
    drop(b);
    drop(mem2);
    dev2.close().map_err(|e| stop(&[&dev1], e))?;
    drop(fdg);
    drop(a);
    drop(mem1);
    dev1.close()?;
    Ok(if good { Verdict::Pass } else { Verdict::Fail })
}

/// An fd closed on drop (-1: none).
struct Fd(i32);
impl Drop for Fd {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.0 >= 0 {
            // SAFETY: our fd.
            unsafe { sys::close(self.0) };
        }
    }
}

/// A shared mapping of a dma-buf fd, unmapped on drop.
#[allow(dead_code)]
struct FdMap {
    p: *mut u32,
    len: usize,
}
impl FdMap {
    fn read(&self, i: usize) -> u32 {
        assert!(i < self.len / 4);
        // SAFETY: in bounds of the live mapping.
        unsafe { self.p.add(i).read_volatile() }
    }
    fn write(&self, i: usize, v: u32) {
        assert!(i < self.len / 4);
        // SAFETY: as in read.
        unsafe { self.p.add(i).write_volatile(v) }
    }
}
#[cfg(unix)]
fn map_fd(fd: i32, len: usize) -> Result<FdMap> {
    // SAFETY: a fresh shared mapping of the fd.
    let p = unsafe { sys::mmap(std::ptr::null_mut(), len, sys::PROT_RW, sys::MAP_SHARED, fd, 0) };
    if p as isize == -1 {
        return Err(Error::Os { what: "mmap dma-buf", errno: sys::errno() });
    }
    Ok(FdMap { p: p as *mut u32, len })
}
#[cfg(not(unix))]
fn map_fd(_fd: i32, _len: usize) -> Result<FdMap> {
    Err(input("mmap needs unix"))
}
#[cfg(unix)]
impl Drop for FdMap {
    fn drop(&mut self) {
        // SAFETY: from map_fd.
        unsafe { sys::munmap(self.p as *mut _, self.len) };
    }
}

/// Counts of the destination after a fill: (fill words right, fill words still SENTINEL/background, words
/// outside the fill that changed).
fn count(read: impl Fn(usize) -> u32, value: u32, background: u32) -> (usize, usize, usize) {
    let good = (0..FILL_WORDS).filter(|&i| read(i) == value).count();
    let stale = (0..FILL_WORDS).filter(|&i| read(i) == background).count();
    let outside = (FILL_WORDS..DST_WORDS).filter(|&i| read(i) != background).count();
    (good, stale, outside)
}

fn wrap_fill(o: &Opts, t: Box<dyn Transport>, invalidate: bool) -> Result<Verdict> {
    let vendor = load_vendor(o)?;
    let host = HostMem::new(DST_SIZE as usize, true)?; // before the device: unmapped after it
    for i in 0..DST_WORDS {
        host.write(i, SENTINEL);
    }
    let dev = connect(t)?;
    let mem = MemContext::new(&dev)?;
    open_heaps(&dev, &mem, [1].into_iter())?;
    let set = BufferSet::new();
    let stream = base_bufs(&dev, &mem, &set)?;
    println!("22.0 wrap memfd cpu_va {:#x} size {DST_SIZE:#x} flags {:#x} at GPU {VA_DST:#x}", host.ptr as u64, o.flags);
    // SAFETY: `host` is our own memfd mapping, declared before `dev` (outlives the buffer and, after a poison, the
    // device); it is only read through volatile raw pointers.
    let dst = set.add(unsafe { mem.wrap_host(Place::At(VA_DST), host.ptr, DST_SIZE, o.flags) }.inspect_err(|e| println!("RESULT {}", describe(e)))?);
    open_heaps(&dev, &mem, (0..16).filter(|&i| i != 1))?;
    vendor_bufs(&dev, &mem, &set, &vendor)?;
    dst.cache_op(CacheOp::Clean, host.ptr, 0, DST_SIZE)?;
    println!("ok 13.1 clean (op 1)");
    // Read everything once: checks the sentinel and pulls the lines into the CPU cache (so run 4 can see stale ones).
    if let Some(i) = (0..DST_WORDS).find(|&i| host.read(i) != SENTINEL) {
        return Err(stop(&[&dev], input(format!("memfd word {i} lost its sentinel before the job"))));
    }
    fill(&dev, &mem, stream, o.value)?;
    if invalidate {
        dst.cache_op(CacheOp::Invalidate, host.ptr, 0, DST_SIZE)?;
        println!("ok 13.1 invalidate (op 2)");
    }
    let (good, stale, outside) = count(|i| host.read(i), o.value, SENTINEL);
    println!("RESULT words={good} expected={FILL_WORDS} stale={stale} written_outside={outside}");
    drop(set);
    drop(mem);
    dev.close()?;
    Ok(match (good == FILL_WORDS && outside == 0, invalidate) {
        (true, _) => Verdict::Pass,
        (false, false) if stale > 0 && good + stale == FILL_WORDS && outside == 0 => Verdict::Stale,
        _ => Verdict::Fail,
    })
}

/// Guest window base (smelt_kmd::import::GUEST_WINDOW) where the big wraps go.
const VA_BIG: u64 = 0x80_4000_0000;

/// Checks every word of `host`: the last page holds `value` (if `filled`), everything else SENTINEL.
fn check_all(host: &HostMem, value: u32, filled: bool) -> (usize, usize) {
    let n = host.len / 4;
    let fill_from = if filled { n - FILL_WORDS } else { n };
    let good = (fill_from..n).filter(|&i| host.read(i) == value).count();
    let bad_outside = (0..fill_from).filter(|&i| host.read(i) != SENTINEL).count();
    (good, bad_outside)
}

/// Big wraps (sizes in MiB) at consecutive guest-window addresses; the fill into the last page of the last one.
fn wrap_sizes(o: &Opts, t: Box<dyn Transport>, mib: &[u64]) -> Result<Verdict> {
    let vendor = load_vendor(o)?;
    let hosts: Vec<HostMem> = mib.iter().map(|&m| HostMem::new((m << 20) as usize, true)).collect::<Result<_>>()?;
    for h in &hosts {
        for i in 0..h.len / 4 {
            h.write(i, SENTINEL);
        }
    }
    let dev = connect(t)?;
    let mem = MemContext::new(&dev)?;
    open_heaps(&dev, &mem, [1].into_iter())?;
    let set = BufferSet::new();
    let stream = base_bufs(&dev, &mem, &set)?;
    // A host address inside a page must be refused before any ioctl.
    // SAFETY: refused by the alignment check before the kernel sees it (asserted below).
    match unsafe { mem.wrap_host(Place::At(VA_BIG), hosts[0].ptr.wrapping_add(0x40), 0x1000, o.flags) } {
        Err(Error::Input(m)) => println!("ok misaligned host address refused before the ioctl: {m}"),
        Err(e) => return Err(e),
        Ok(_) => return Err(stop(&[&dev], input("a misaligned host address was wrapped"))),
    }
    let mut at = VA_BIG;
    let mut bufs = Vec::new();
    for h in &hosts {
        println!("22.0 wrap memfd cpu_va {:#x} size {:#x} flags {:#x} at GPU {at:#x}", h.ptr as u64, h.len, o.flags);
        // SAFETY: our own memfd mapping, declared before `dev`; only read through volatile raw pointers.
        let b = set.add(unsafe { mem.wrap_host(Place::At(at), h.ptr, h.len as u64, o.flags) }.inspect_err(|e| println!("RESULT {}", describe(e)))?);
        println!("ok PMR {:#x} at {:#x}", b.pmr(), b.va());
        bufs.push(b);
        at += h.len as u64;
    }
    open_heaps(&dev, &mem, (0..16).filter(|&i| i != 1))?;
    vendor_bufs(&dev, &mem, &set, &vendor)?;
    for (b, h) in bufs.iter().zip(&hosts) {
        b.cache_op(CacheOp::Clean, h.ptr, 0, h.len as u64)?;
    }
    println!("ok 13.1 clean (op 1) on every wrap");
    let last = hosts.len() - 1;
    let dst = at - 0x1000;
    println!("fill into {dst:#x} (last page of wrap {last})");
    fill_at(&dev, &mem, stream, o.value, dst)?;
    for (b, h) in bufs.iter().zip(&hosts) {
        b.cache_op(CacheOp::Invalidate, h.ptr, 0, h.len as u64)?;
    }
    println!("ok 13.1 invalidate (op 2) on every wrap");
    let mut pass = true;
    for (k, h) in hosts.iter().enumerate() {
        let (good, bad) = check_all(h, o.value, k == last);
        let want = if k == last { FILL_WORDS } else { 0 };
        println!("RESULT wrap {k} ({} MiB): fill words={good} expected={want} other words changed={bad} of {}", h.len >> 20, h.len / 4 - want);
        pass &= good == want && bad == 0;
    }
    drop(bufs);
    drop(set);
    drop(mem);
    dev.close()?;
    Ok(if pass { Verdict::Pass } else { Verdict::Fail })
}

fn mem_available_kib() -> u64 {
    std::fs::read_to_string("/proc/meminfo").ok().and_then(|s| {
        s.lines().find(|l| l.starts_with("MemAvailable:"))?.split_whitespace().nth(1)?.parse().ok()
    }).unwrap_or(0)
}

/// N x (wrap 11 MiB, map, unmap, unref): no GPU job. Leak check by PMR handles and MemAvailable.
fn wrap_loop(o: &Opts, t: Box<dyn Transport>, n: usize) -> Result<Verdict> {
    let host = HostMem::new(11 << 20, true)?;
    let dev = connect(t)?;
    let mem = MemContext::new(&dev)?;
    open_heaps(&dev, &mem, [1].into_iter())?;
    // Touch every page first: the memfd's own 11 MiB must not count as a leak (run m5 of 06:21 did).
    for i in (0..host.len / 4).step_by(1024) {
        host.write(i, SENTINEL);
    }
    let mut before = mem_available_kib();
    let mut handles = std::collections::BTreeSet::new();
    for k in 0..n {
        if k == 1 {
            before = mem_available_kib(); // after one full wrap/unwrap
        }
        // SAFETY: our own memfd mapping, declared before `dev`; no GPU job uses it.
        let b = unsafe { mem.wrap_host(Place::At(VA_BIG), host.ptr, host.len as u64, o.flags) }
            .inspect_err(|e| println!("RESULT iteration {k}: {}", describe(e)))?;
        handles.insert(b.pmr());
        drop(b);
    }
    let after = mem_available_kib();
    println!("RESULT {n} wraps of 11 MiB: {} distinct PMR handles; MemAvailable after wrap 1 {before} -> after wrap {n} {after} KiB", handles.len());
    drop(mem);
    dev.close()?;
    let leak = before > after && before - after > 4096;
    Ok(if leak { Verdict::Fail } else { Verdict::Pass })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
/// The child's report: words right, words outside the fill not zero, errno of mmap (0 = mapped).
type Report = [u32; 3];

fn dmabuf_ipc(o: &Opts, t: Box<dyn Transport>) -> Result<Verdict> {
    let vendor = load_vendor(o)?;
    // Fork before the render node is opened: the child never holds the GPU connection or a Device.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let child = if o.dry { None } else { Some(ipc::Child::spawn(o.value)?) };
    let dev = connect(t)?;
    let mem = MemContext::new(&dev)?;
    open_heaps(&dev, &mem, [1].into_iter())?;
    let set = BufferSet::new();
    let stream = base_bufs(&dev, &mem, &set)?;
    let dst = set.add(mem.alloc(Place::At(VA_DST), DST_SIZE, 0x8000_0033, "rawfill dst")?);
    if (0..DST_WORDS).any(|i| dst.read(i) != Some(0)) {
        return Err(stop(&[&dev], input("destination not zero")));
    }
    open_heaps(&dev, &mem, (0..16).filter(|&i| i != 1))?;
    vendor_bufs(&dev, &mem, &set, &vendor)?;
    fill(&dev, &mem, stream, o.value)?;
    let (good, _, outside) = count(|i| dst.read(i).unwrap_or(0), o.value, 0);
    println!("parent (PMR map): words={good} expected={FILL_WORDS} written_outside={outside}");
    let fd = Fd(dst.export_dmabuf()?);
    println!("ok 11.1 export: fd {}", fd.0);
    let mut verdict = if good == FILL_WORDS && outside == 0 { Verdict::Pass } else { Verdict::Fail };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if let Some(c) = child {
        match c.check(fd.0) {
            Ok([g, out, 0]) => {
                println!("RESULT child (dma-buf map): words={g} expected={FILL_WORDS} written_outside={out}");
                if g as usize != FILL_WORDS || out != 0 {
                    verdict = Verdict::Fail;
                }
            }
            Ok([_, _, errno]) => {
                println!("RESULT child: mmap of the dma-buf failed, errno {errno}");
                verdict = Verdict::Fail;
            }
            Err(e) => {
                println!("RESULT child: {e}");
                verdict = Verdict::Fail;
            }
        }
    }
    if o.dry {
        println!("dry: no child");
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    if !o.dry {
        verdict = Verdict::Fail;
    }
    drop(fd);
    drop(set);
    drop(mem);
    dev.close()?;
    Ok(verdict)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod ipc {
    use super::{lx, sys, Report, DST_SIZE, DST_WORDS, FILL_WORDS};
    use smelt_kmd::{Error, Result};
    use std::ffi::c_void;

    /// A forked child waiting for a dma-buf fd on a socket. Drop closes the socket and reaps it (kills it after 2 s).
    pub struct Child {
        pid: i32,
        sock: i32,
    }

    impl Child {
        pub fn spawn(value: u32) -> Result<Child> {
            let mut sv = [-1i32; 2];
            // SAFETY: two ints.
            if unsafe { lx::socketpair(lx::AF_UNIX, lx::SOCK_STREAM | lx::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) } != 0 {
                return Err(Error::Os { what: "socketpair", errno: sys::errno() });
            }
            // SAFETY: single-threaded here; the child only makes raw system calls and leaves with _exit.
            let pid = unsafe { lx::fork() };
            if pid < 0 {
                let errno = sys::errno();
                unsafe { sys::close(sv[0]); sys::close(sv[1]) };
                return Err(Error::Os { what: "fork", errno });
            }
            if pid == 0 {
                unsafe { sys::close(sv[0]) };
                let r = child_main(sv[1], value);
                // SAFETY: leave without running any destructor or flushing anything of the parent's.
                unsafe { lx::_exit(r) }
            }
            unsafe { sys::close(sv[1]) };
            println!("ok forked child {pid} (before the render node was opened)");
            Ok(Child { pid, sock: sv[0] })
        }

        /// Sends the fd (SCM_RIGHTS) and waits up to 2 s for the report.
        pub fn check(&self, fd: i32) -> Result<Report> {
            let mut one = 1u8;
            let mut iov = lx::IoVec { base: &mut one as *mut u8 as *mut c_void, len: 1 };
            let mut ctl = [0u64; 3]; // CMSG_SPACE(4) = 24: cmsg_len, level, type, then the fd
            ctl[0] = 20; // CMSG_LEN(4)
            ctl[1] = (lx::SOL_SOCKET as u32 as u64) | ((lx::SCM_RIGHTS as u32 as u64) << 32);
            ctl[2] = fd as u32 as u64;
            let msg = lx::MsgHdr { name: std::ptr::null_mut(), namelen: 0, iov: &mut iov, iovlen: 1,
                control: ctl.as_mut_ptr() as *mut c_void, controllen: 24, flags: 0 };
            // SAFETY: all pointers live for the call.
            if unsafe { lx::sendmsg(self.sock, &msg, 0) } != 1 {
                return Err(Error::Os { what: "sendmsg", errno: sys::errno() });
            }
            let mut p = lx::PollFd { fd: self.sock, events: lx::POLLIN, revents: 0 };
            // SAFETY: one pollfd.
            if unsafe { lx::poll(&mut p, 1, 2000) } != 1 {
                return Err(Error::Input("child did not answer within 2 s".into()));
            }
            let mut rep: Report = [0; 3];
            // SAFETY: 12-byte buffer.
            if unsafe { lx::read(self.sock, rep.as_mut_ptr() as *mut c_void, 12) } != 12 {
                return Err(Error::Input("short report from the child".into()));
            }
            Ok(rep)
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            unsafe { sys::close(self.sock) };
            let mut st = 0;
            for _ in 0..200 {
                // SAFETY: our child.
                if unsafe { lx::waitpid(self.pid, &mut st, lx::WNOHANG) } == self.pid {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            unsafe {
                lx::kill(self.pid, lx::SIGKILL);
                lx::waitpid(self.pid, &mut st, 0);
            }
        }
    }

    /// In the child: receive the fd, map it, count, report. Returns the exit code.
    fn child_main(sock: i32, value: u32) -> i32 {
        let mut one = 0u8;
        let mut iov = lx::IoVec { base: &mut one as *mut u8 as *mut c_void, len: 1 };
        let mut ctl = [0u64; 3];
        let mut msg = lx::MsgHdr { name: std::ptr::null_mut(), namelen: 0, iov: &mut iov, iovlen: 1,
            control: ctl.as_mut_ptr() as *mut c_void, controllen: 24, flags: 0 };
        // SAFETY: all pointers live for the call.
        if unsafe { lx::recvmsg(sock, &mut msg, 0) } != 1 || ctl[1] != (lx::SOL_SOCKET as u32 as u64) | ((lx::SCM_RIGHTS as u32 as u64) << 32) {
            return 1; // the parent stopped before sending
        }
        let fd = ctl[2] as u32 as i32;
        let mut rep: Report = [0; 3];
        // SAFETY: a fresh shared mapping of the received dma-buf.
        let p = unsafe { sys::mmap(std::ptr::null_mut(), DST_SIZE as usize, sys::PROT_RW, sys::MAP_SHARED, fd, 0) };
        if p as isize == -1 {
            rep[2] = sys::errno().max(1) as u32;
        } else {
            let w = p as *const u32;
            // SAFETY: in bounds of the mapping.
            let rd = |i: usize| unsafe { w.add(i).read_volatile() };
            rep[0] = (0..FILL_WORDS).filter(|&i| rd(i) == value).count() as u32;
            rep[1] = (FILL_WORDS..DST_WORDS).filter(|&i| rd(i) != 0).count() as u32;
            unsafe { sys::munmap(p, DST_SIZE as usize) };
        }
        unsafe { sys::close(fd) };
        // SAFETY: 12 bytes.
        let n = unsafe { lx::write(sock, rep.as_ptr() as *const c_void, 12) };
        if n == 12 { 0 } else { 1 }
    }
}

// ---- main ----

fn transport(dry: bool) -> std::result::Result<Box<dyn Transport>, String> {
    if dry {
        return Ok(Box::new(smelt_kmd::Recorder::new(true)));
    }
    #[cfg(unix)]
    {
        smelt_kmd::transport::Ioctl::open().map(|t| Box::new(t) as Box<dyn Transport>).map_err(|e| format!("open renderD128 errno {e}"))
    }
    #[cfg(not(unix))]
    Err("only --dry works here".into())
}

const USAGE: &str = "usage: memprobe [--dry] [--va VA_BIN] [--flags HEX] [--value HEX] \
                     wrap-anon|dmabuf|wrap-fill|wrap-fill-noinv|dmabuf-ipc|wrap-big MIB|wrap-multi|wrap-loop N";

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str, with_value: bool| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        args.remove(i);
        if with_value { (i < args.len()).then(|| args.remove(i)) } else { Some(String::new()) }
    };
    let hex = |s: Option<String>, d: u64| s.map(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()).unwrap_or(Some(d));
    let dry = flag("--dry", false).is_some();
    let va = flag("--va", true).unwrap_or_else(|| "va.bin".into());
    let flags = hex(flag("--flags", true), WRAP_FLAGS);
    let value = hex(flag("--value", true), 0x1122_3344).filter(|&v| v <= u32::MAX as u64);
    let num = args.get(1).and_then(|s| s.parse::<u64>().ok());
    let (Some(flags), Some(value), Some(sub)) = (flags, value, args.first().cloned()) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if flags & 0x8000_0000 != 0 || flags & 0x33 != 0x33 {
        eprintln!("--flags must have GPU and CPU r/w (0x33) and no ZERO_ON_ALLOC (bit 31)");
        std::process::exit(2);
    }
    let o = Opts { dry, va, flags, value: value as u32 };
    let t = || transport(dry).unwrap_or_else(|e| {
        eprintln!("STOP: {e}");
        println!("FAIL");
        std::process::exit(1)
    });
    println!("memprobe {sub}{}", if dry { " (dry: recording transport, nothing reaches a GPU)" } else { "" });
    let r = match sub.as_str() {
        "wrap-anon" => wrap_anon(&o, t()),
        "dmabuf" => dmabuf(&o, t(), t()),
        "wrap-fill" => wrap_fill(&o, t(), true),
        "wrap-fill-noinv" => wrap_fill(&o, t(), false),
        "dmabuf-ipc" => dmabuf_ipc(&o, t()),
        "wrap-big" if matches!(num, Some(1..=16)) => wrap_sizes(&o, t(), &[num.unwrap_or(1)]),
        "wrap-multi" => wrap_sizes(&o, t(), &[1, 4, 11]),
        "wrap-loop" if matches!(num, Some(1..=1000)) => wrap_loop(&o, t(), num.unwrap_or(1) as usize),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let code = match r {
        Ok(_) if dry => {
            println!("DRY DONE (packets only; no result checked)");
            0
        }
        Ok(Verdict::Pass) => {
            println!("PASS");
            0
        }
        Ok(Verdict::Stale) => {
            println!("STALE: the CPU still sees its old lines without the invalidate (GPU not IO coherent here)");
            3
        }
        Ok(Verdict::Fail) => {
            println!("FAIL");
            1
        }
        Err(e) => {
            eprintln!("STOP: {}", describe(&e));
            println!("FAIL");
            1
        }
    };
    std::process::exit(code);
}
