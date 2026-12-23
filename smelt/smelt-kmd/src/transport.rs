//! How bridge calls reach the kernel: [`Ioctl`] (the render node) or [`Recorder`] (no driver, for tests and --dry).

use crate::abi::{self, Call, DrmVersion, Pod};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// An OS error number (errno).
pub type Errno = i32;

/// Everything the crate needs from the kernel. Results are raw: the bridge eError is checked by the caller.
pub trait Transport {
    /// DRM_IOCTL_VERSION; `v.name`/`v.name_len` point at a buffer of the caller's.
    fn drm_version(&self, v: &mut DrmVersion) -> Result<(), Errno>;
    /// One bridge ioctl. `call.err_off` says where the output holds eError (used by the recorder only).
    fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), Errno>;
    /// Maps a PMR for the CPU (offset = PMR handle << 12, measured). Returns the address.
    fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, Errno>;
    /// Undoes [`Transport::map`].
    /// # Safety
    /// `ptr` and `size` must come from one earlier [`Transport::map`] call, and the memory must not be used afterwards.
    unsafe fn unmap(&self, ptr: *mut u8, size: usize);
    /// Opens a /dev/pvr_sync timeline and names it.
    fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, Errno>;
    /// Waits for a sync_file fd: Ok(true) when signalled within `timeout_ms`.
    fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, Errno>;
    /// When the kernel marked a signalled fence done (CLOCK_MONOTONIC, ns); None if it cannot say.
    fn signalled_at(&self, _fd: i32) -> Option<u64> {
        None
    }
    /// What the kernel says of a fence: 1 done, 0 not yet, below 0 its error. None if it cannot say. [`Transport::poll`] takes a fence that
    /// ended with an error for a signalled one.
    fn status(&self, _fd: i32) -> Option<i32> {
        None
    }
    /// A new sync file that is done when `a` and `b` are; both stay the caller's.
    fn merge(&self, _a: i32, _b: i32) -> Result<i32, Errno> {
        Err(38)
    }
    /// Another descriptor of the same file, the caller's to close.
    fn dup(&self, _fd: i32) -> Result<i32, Errno> {
        Err(38)
    }
    fn close(&self, fd: i32);
}

/// CLOCK_MONOTONIC now, ns: the clock of [`Transport::signalled_at`].
#[cfg(unix)]
pub fn monotonic_ns() -> u64 {
    let mut t = [0i64; 2];
    // SAFETY: a timespec of two 64-bit values, as on every 64-bit target here. Clock 1 is CLOCK_MONOTONIC on Linux.
    unsafe { sys::clock_gettime(1, t.as_mut_ptr()) };
    t[0] as u64 * 1_000_000_000 + t[1] as u64
}

/// One recorded bridge call.
#[derive(Clone, Debug)]
pub struct Packet {
    pub group: u32,
    pub func: u32,
    pub out_size: usize,
    pub input: Vec<u8>,
}

impl Packet {
    /// The same line `rawtri --dry` prints.
    pub fn line(&self) -> String {
        let hex: String = self.input.iter().map(|b| format!("{b:02x}")).collect();
        format!("PKT {}.{} out={} IN={}", self.group, self.func, self.out_size, hex)
    }
}

/// No driver: records every packet and answers like `rawtri --dry` (fake handles from 0x101 on), with the
/// expected version, BVNC and heap bases so the checks of the real path run unchanged. CPU maps are zeroed
/// memory; fences are signalled at once.
pub struct Recorder {
    pub packets: Rc<RefCell<Vec<Packet>>>,
    echo: bool,
    signal: bool,
    status: Option<i32>,
    next_handle: Cell<u64>,
    maps: RefCell<HashMap<usize, std::alloc::Layout>>,
}

impl Recorder {
    /// `echo`: print each packet as a PKT line when it is sent.
    pub fn new(echo: bool) -> Self {
        Recorder { packets: Rc::default(), echo, signal: true, status: None, next_handle: Cell::new(0x100), maps: RefCell::default() }
    }
    /// Fences never signal (to test that nothing is freed afterwards).
    pub fn unsignalled(mut self) -> Self {
        self.signal = false;
        self
    }
    /// Fences signal, and the kernel says `status` of each.
    pub fn ended_with(mut self, status: i32) -> Self {
        self.status = Some(status);
        self
    }
    fn handle(&self) -> u64 {
        self.next_handle.set(self.next_handle.get() + 1);
        self.next_handle.get()
    }
}

fn put_u64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}
fn get_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap_or([0; 8]))
}

impl Transport for Recorder {
    fn drm_version(&self, v: &mut DrmVersion) -> Result<(), Errno> {
        v.major = abi::DDK_MAJOR;
        v.minor = abi::DDK_MINOR;
        v.patch = abi::DDK_BUILD as i32;
        v.name_len = 3;
        Ok(())
    }
    fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), Errno> {
        let p = Packet { group: call.group, func: call.func, out_size: output.len(), input: input.to_vec() };
        if self.echo {
            println!("{}", p.line());
        }
        self.packets.borrow_mut().push(p);
        output.fill(0);
        // Handles as rawtri --dry hands them out.
        if (call.group, call.func) == (6, 8) {
            let h = self.handle();
            put_u64(output, 8, h);
        } else {
            let mut i = 0;
            while i + 8 <= call.err_off {
                let h = self.handle();
                put_u64(output, i, h);
                i += 8;
            }
        }
        match (call.group, call.func) {
            (1, 0) => put_u64(output, 0, abi::BVNC),
            (6, 25) => {
                let idx = u32::from_le_bytes(input[12..16].try_into().unwrap_or([0; 4])) as usize;
                let base = abi::HEAP_BASES.get(idx).copied().unwrap_or(0);
                let end = abi::HEAP_BASES.get(idx + 1).copied().unwrap_or(base + 0x4000_0000);
                put_u64(output, 0, base);
                put_u64(output, 8, end - base);
                put_u64(output, 16, 0);
            }
            (130, 11) => {
                // The kernel writes the two HWRT handles through the out_handles pointer of the input.
                let ptr = get_u64(input, 32) as *mut u64;
                if !ptr.is_null() {
                    let (a, b) = (self.handle(), self.handle());
                    // SAFETY: the pointer was made by HwrtSet::new from a live [u64; 2].
                    unsafe {
                        ptr.write_unaligned(a);
                        ptr.add(1).write_unaligned(b);
                    }
                }
            }
            // Outside memory: a dma-buf of 1 MiB, page aligned; exported dma-bufs get fake fds (19 + handle count).
            (11, 0) => {
                put_u64(output, 0, 0x1000);
                put_u64(output, 8, 0x10_0000);
            }
            (11, 1) => {
                let fd = (self.handle() - 0x100 + 19) as i32;
                output[4..8].copy_from_slice(&fd.to_le_bytes());
            }
            _ => {}
        }
        Ok(())
    }
    fn map(&self, _pmr: u64, size: usize) -> Result<*mut u8, Errno> {
        let layout = std::alloc::Layout::from_size_align(size.max(1), 4096).map_err(|_| 22)?;
        // SAFETY: layout has nonzero size.
        let p = unsafe { std::alloc::alloc_zeroed(layout) };
        if p.is_null() {
            return Err(12);
        }
        self.maps.borrow_mut().insert(p as usize, layout);
        Ok(p)
    }
    unsafe fn unmap(&self, ptr: *mut u8, _size: usize) {
        if let Some(l) = self.maps.borrow_mut().remove(&(ptr as usize)) {
            // SAFETY: allocated in map() with this layout.
            unsafe { std::alloc::dealloc(ptr, l) }
        }
    }
    fn open_timeline(&self, _name: &[u8; 32]) -> Result<i32, Errno> {
        Ok(10)
    }
    fn poll(&self, _fd: i32, _timeout_ms: i32) -> Result<bool, Errno> {
        Ok(self.signal)
    }
    fn status(&self, _fd: i32) -> Option<i32> {
        self.status
    }
    fn close(&self, _fd: i32) {}
}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_int, c_ulong, c_void};
    #[repr(C)]
    pub struct PollFd {
        pub fd: c_int,
        pub events: i16,
        pub revents: i16,
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub type NfdsT = c_ulong;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub type NfdsT = std::ffi::c_uint;
    extern "C" {
        // bionic declares the request as int; on aarch64 the value is passed in a 64-bit register either way.
        pub fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
        pub fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        pub fn munmap(addr: *mut c_void, len: usize) -> c_int;
        pub fn poll(fds: *mut PollFd, n: NfdsT, timeout: c_int) -> c_int;
        pub fn close(fd: c_int) -> c_int;
        pub fn clock_gettime(clock: c_int, t: *mut i64) -> c_int;
    }
    /// SYNC_IOC_FILE_INFO, `_IOWR('>', 4, struct sync_file_info)` (linux/sync_file.h).
    pub const SYNC_IOC_FILE_INFO: c_ulong = 0xc038_3e04;
    #[repr(C)]
    pub struct SyncFileInfo {
        pub name: [u8; 32],
        pub status: i32,
        pub flags: u32,
        pub num_fences: u32,
        pub pad: u32,
        pub fences: u64,
    }
    // The sizes in the uapi header; the first is also in the request number.
    const _: () = assert!(size_of::<SyncFileInfo>() == 0x38 && size_of::<SyncFenceInfo>() == 80);
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SyncFenceInfo {
        pub obj_name: [u8; 32],
        pub driver_name: [u8; 32],
        pub status: i32,
        pub flags: u32,
        pub timestamp_ns: u64,
    }
    /// SYNC_IOC_MERGE, `_IOWR('>', 3, struct sync_merge_data)` (linux/sync_file.h); in the captures after each 130.10.
    pub const SYNC_IOC_MERGE: c_ulong = 0xc030_3e03;
    #[repr(C)]
    pub struct SyncMergeData {
        pub name: [u8; 32],
        pub fd2: i32,
        pub fence: i32,
        pub flags: u32,
        pub pad: u32,
    }
    const _: () = assert!(size_of::<SyncMergeData>() == 0x30);
    pub const PROT_RW: c_int = 3;
    pub const MAP_SHARED: c_int = 1;
    pub const POLLIN: i16 = 1;
}

/// The real thing: /dev/dri/renderD128 and /dev/pvr_sync through raw ioctls.
#[cfg(unix)]
pub struct Ioctl {
    node: std::fs::File,
}

const EINTR: Errno = 4;
const EIO: Errno = 5;

/// What poll's answer for one descriptor says: signalled, not in time, or an error. An event that is not "readable" is no signal.
#[cfg_attr(not(unix), allow(dead_code))]
fn polled(r: i32, revents: i16, errno: Errno) -> Result<bool, Errno> {
    match r {
        r if r < 0 => Err(errno),
        0 => Ok(false),
        _ if revents & 1 != 0 && revents & !1 == 0 => Ok(true),
        _ => Err(EIO),
    }
}

#[cfg(unix)]
fn errno() -> Errno {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
}

#[cfg(unix)]
impl Ioctl {
    pub fn open() -> Result<Self, Errno> {
        Self::open_path("/dev/dri/renderD128")
    }
    pub fn open_path(path: &str) -> Result<Self, Errno> {
        let node = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| e.raw_os_error().unwrap_or(-1))?;
        Ok(Ioctl { node })
    }
    fn fd(&self) -> i32 {
        use std::os::fd::AsRawFd;
        self.node.as_raw_fd()
    }
}

#[cfg(unix)]
impl Transport for Ioctl {
    fn drm_version(&self, v: &mut DrmVersion) -> Result<(), Errno> {
        // SAFETY: v is a 64-byte drm_version whose pointers the caller set to live buffers.
        let r = unsafe { sys::ioctl(self.fd(), abi::DRM_VERSION_IOCTL as _, v as *mut DrmVersion) };
        if r != 0 { Err(errno()) } else { Ok(()) }
    }
    fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), Errno> {
        let mut c = abi::PvrCmd {
            group: call.group,
            func: call.func,
            input: input.as_ptr() as u64,
            output: output.as_mut_ptr() as u64,
            in_size: input.len() as u32,
            out_size: output.len() as u32,
        };
        // SAFETY: the kernel reads in_size bytes of input and writes out_size bytes of output, both live.
        let r = unsafe { sys::ioctl(self.fd(), abi::PVR_IOCTL as _, c.bytes_mut().as_mut_ptr()) };
        if r != 0 { Err(errno()) } else { Ok(()) }
    }
    fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, Errno> {
        // SAFETY: a fresh shared mapping of the render node; nothing else is touched.
        let p = unsafe { sys::mmap(std::ptr::null_mut(), size, sys::PROT_RW, sys::MAP_SHARED, self.fd(), (pmr << 12) as i64) };
        if p as isize == -1 || p.is_null() { Err(errno()) } else { Ok(p as *mut u8) }
    }
    unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
        // SAFETY: ptr/size come from map().
        unsafe { sys::munmap(ptr as *mut _, size) };
    }
    fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, Errno> {
        use std::os::fd::IntoRawFd;
        let f = std::fs::OpenOptions::new().read(true).write(true).open("/dev/pvr_sync").map_err(|e| e.raw_os_error().unwrap_or(-1))?;
        let fd = f.into_raw_fd();
        let mut n = *name;
        // SAFETY: 32-byte name buffer, as PVR_SYNC_IOC_RENAME expects.
        if unsafe { sys::ioctl(fd, abi::SYNC_RENAME_IOCTL as _, n.as_mut_ptr()) } != 0 {
            let e = errno();
            self.close(fd);
            return Err(e);
        }
        Ok(fd)
    }
    fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, Errno> {
        let began = std::time::Instant::now();
        loop {
            let mut p = sys::PollFd { fd, events: sys::POLLIN, revents: 0 };
            let left = if timeout_ms < 0 { timeout_ms } else { timeout_ms.saturating_sub(began.elapsed().as_millis().min(i32::MAX as u128) as i32).max(0) };
            // SAFETY: one pollfd.
            let r = unsafe { sys::poll(&mut p, 1, left) };
            match polled(r, p.revents, if r < 0 { errno() } else { 0 }) {
                // A signal's handler ran: that says nothing of the job.
                Err(EINTR) => continue,
                x => return x,
            }
        }
    }
    fn status(&self, fd: i32) -> Option<i32> {
        let mut i = sys::SyncFileInfo { name: [0; 32], status: 0, flags: 0, num_fences: 0, pad: 0, fences: 0 };
        // SAFETY: the uapi struct; with room for no fence the kernel tells the file's status alone.
        (unsafe { sys::ioctl(fd, sys::SYNC_IOC_FILE_INFO, &mut i) } == 0).then_some(i.status)
    }
    fn signalled_at(&self, fd: i32) -> Option<u64> {
        let mut f = [sys::SyncFenceInfo { obj_name: [0; 32], driver_name: [0; 32], status: 0, flags: 0, timestamp_ns: 0 }; 4];
        let mut i = sys::SyncFileInfo { name: [0; 32], status: 0, flags: 0, num_fences: f.len() as u32, pad: 0, fences: f.as_mut_ptr() as u64 };
        // SAFETY: the uapi struct and room for the four fences it names.
        let r = unsafe { sys::ioctl(fd, sys::SYNC_IOC_FILE_INFO, &mut i) };
        let n = (i.num_fences as usize).min(f.len());
        (r == 0 && i.status == 1 && n > 0).then(|| f[..n].iter().map(|x| x.timestamp_ns).max()).flatten().filter(|&t| t != 0)
    }
    fn dup(&self, fd: i32) -> Result<i32, Errno> {
        use std::os::fd::{BorrowedFd, IntoRawFd};
        if fd < 0 { return Err(9) }
        // SAFETY: the caller holds the fence, so the descriptor is open during the call.
        unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned().map(|f| f.into_raw_fd()).map_err(|e| e.raw_os_error().unwrap_or(-1))
    }
    fn merge(&self, a: i32, b: i32) -> Result<i32, Errno> {
        let mut m = sys::SyncMergeData { name: [0; 32], fd2: b, fence: -1, flags: 0, pad: 0 };
        m.name[..5].copy_from_slice(b"smelt");
        // SAFETY: the uapi struct, alive during the call.
        if unsafe { sys::ioctl(a, sys::SYNC_IOC_MERGE, &mut m) } != 0 { Err(errno()) } else { Ok(m.fence) }
    }
    fn close(&self, fd: i32) {
        if fd >= 0 {
            // SAFETY: fd is one of ours.
            unsafe { sys::close(fd) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only "readable" and nothing else is a signal.
    #[test]
    fn an_event_that_is_no_signal_is_an_error() {
        assert_eq!([polled(1, 1, 0), polled(0, 0, 0), polled(-1, 0, EINTR)], [Ok(true), Ok(false), Err(EINTR)]);
        // POLLERR, POLLHUP, POLLNVAL, and an error beside a signal.
        assert_eq!([8, 0x10, 0x20, 9, 0].map(|e| polled(1, e, 0)), [Err(EIO); 5]);
    }
}
