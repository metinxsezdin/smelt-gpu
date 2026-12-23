//! `AImageReader` and `AImage` calls gpu-host makes on its window (iDroid `gpu/host/display_out.hpp`), as this library's own
//! symbols. gpu-host names this library first in its DT_NEEDED, so its references bind here; each calls the platform's.
//! With `SMELT_SCREEN=1` the reader's buffers are linear, and Smelt draws its frame into each one before gpu-host sends it
//! to the app (`smelt_platform::screen`). With `SMELT_LINEAR=1` alone the buffers are linear in the same way and nothing is
//! drawn: the measurement of what the linear layout costs Vulkan and the display. Without either both are the platform's
//! calls, unchanged. With `SMELT_RING=1` too, Smelt draws into a buffer of its own instead, Vulkan's image goes straight back, and gpu-host gets ours as
//! an image (`smelt_platform::ring`); so the calls that take an image are answered here as well. In every mode the log gets one line with the reader's usage and one with its first buffer.

use std::ffi::{CStr, c_char, c_int, c_short, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use smelt_platform::ring::{self, Drawn, Made, Media, Ring, Shape};
use smelt_platform::screen;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    fn poll(fds: *mut PollFd, n: u64, ms: c_int) -> c_int;
    fn close(fd: c_int) -> c_int;
}
const RTLD_NOW: c_int = 2;
const POLLIN: c_short = 1;
const AMEDIA_ERROR_UNKNOWN: c_int = -10000;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Desc {
    width: u32,
    height: u32,
    layers: u32,
    format: u32,
    usage: u64,
    stride: u32,
    rfu0: u32,
    rfu1: u64,
}
/// `native_handle_t`: `num_fds` descriptors, then `num_ints` ints.
#[repr(C)]
struct NativeHandle {
    version: c_int,
    num_fds: c_int,
    num_ints: c_int,
}

type New = unsafe extern "C" fn(i32, i32, i32, u64, i32, *mut *mut c_void) -> c_int;
type Acquire = unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *mut c_int) -> c_int;
type GetBuffer = unsafe extern "C" fn(*const c_void, *mut *mut c_void) -> c_int;
type Describe = unsafe extern "C" fn(*const c_void, *mut Desc);
type GetHandle = unsafe extern "C" fn(*const c_void) -> *const NativeHandle;
type GetId = unsafe extern "C" fn(*const c_void, *mut u64) -> c_int;
type DeleteAsync = unsafe extern "C" fn(*mut c_void, c_int);
type DeleteReader = unsafe extern "C" fn(*mut c_void);
type Allocate = unsafe extern "C" fn(*const Desc, *mut *mut c_void) -> c_int;
type Release = unsafe extern "C" fn(*mut c_void);

struct Api {
    new: Option<New>,
    acquire: Option<Acquire>,
    buffer: Option<GetBuffer>,
    describe: Option<Describe>,
    handle: Option<GetHandle>,
    id: Option<GetId>,
    delete_image: Option<DeleteAsync>,
    delete_reader: Option<DeleteReader>,
    allocate: Option<Allocate>,
    release: Option<Release>,
}

fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| {
        let sym = |lib: &CStr, name: &CStr| -> *mut c_void {
            // SAFETY: both are NUL-terminated; the platform's libraries stay loaded.
            unsafe {
                let l = dlopen(lib.as_ptr(), RTLD_NOW);
                if l.is_null() { l } else { dlsym(l, name.as_ptr()) }
            }
        };
        let (media, window) = (c"libmediandk.so", c"libnativewindow.so");
        // SAFETY: each symbol has the NDK's (or, for the native handle, the LL-NDK's) signature named by its type; a
        // missing one is null, which is `None`.
        unsafe {
            Api {
                new: std::mem::transmute::<*mut c_void, Option<New>>(sym(media, c"AImageReader_newWithUsage")),
                acquire: std::mem::transmute::<*mut c_void, Option<Acquire>>(sym(media, c"AImageReader_acquireNextImageAsync")),
                buffer: std::mem::transmute::<*mut c_void, Option<GetBuffer>>(sym(media, c"AImage_getHardwareBuffer")),
                describe: std::mem::transmute::<*mut c_void, Option<Describe>>(sym(window, c"AHardwareBuffer_describe")),
                handle: std::mem::transmute::<*mut c_void, Option<GetHandle>>(sym(window, c"AHardwareBuffer_getNativeHandle")),
                id: std::mem::transmute::<*mut c_void, Option<GetId>>(sym(window, c"AHardwareBuffer_getId")),
                delete_image: std::mem::transmute::<*mut c_void, Option<DeleteAsync>>(sym(media, c"AImage_deleteAsync")),
                delete_reader: std::mem::transmute::<*mut c_void, Option<DeleteReader>>(sym(media, c"AImageReader_delete")),
                allocate: std::mem::transmute::<*mut c_void, Option<Allocate>>(sym(window, c"AHardwareBuffer_allocate")),
                release: std::mem::transmute::<*mut c_void, Option<Release>>(sym(window, c"AHardwareBuffer_release")),
            }
        }
    })
}

/// `SMELT_LINEAR=1`: linear buffers, whether or not Smelt draws into them.
fn linear() -> bool {
    static W: OnceLock<bool> = OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_LINEAR").ok().as_deref() == Some("1"))
}

/// # Safety
/// The NDK's contract for `AImageReader_newWithUsage`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AImageReader_newWithUsage(w: i32, h: i32, format: i32, usage: u64, images: i32, out: *mut *mut c_void) -> c_int {
    let Some(new) = api().new else { return AMEDIA_ERROR_UNKNOWN };
    if screen::wanted() || linear() {
        // SAFETY: the caller's contract.
        let r = unsafe { new(w, h, format, usage | screen::USAGE, images, out) };
        eprintln!("smelt-hybrid: screen: reader {w}x{h} usage {usage:#x} | {:#x}: {r}", screen::USAGE);
        READER_USAGE.store(usage | screen::USAGE, Ordering::Relaxed);
        if r == 0 {
            return r;
        }
    }
    // SAFETY: the caller's contract.
    let r = unsafe { new(w, h, format, usage, images, out) };
    eprintln!("smelt-hybrid: screen: reader {w}x{h} usage {usage:#x} as asked: {r}");
    r
}

/// # Safety
/// The NDK's contract for `AImageReader_acquireNextImageAsync`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AImageReader_acquireNextImageAsync(reader: *mut c_void, image: *mut *mut c_void, fence: *mut c_int) -> c_int {
    let Some(acquire) = api().acquire else { return AMEDIA_ERROR_UNKNOWN };
    // SAFETY: the caller's contract.
    let r = unsafe { acquire(reader, image, fence) };
    if r == 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        // SAFETY: the call answered an image into the caller's place.
        SAID.call_once(|| unsafe { say_buffer(*image) });
    }
    if r == 0 && screen::wanted() {
        // A panic must not reach the C++ caller; the frame is then Vulkan's as it came.
        // SAFETY: the call answered an image and a fence into the caller's places.
        let _ = std::panic::catch_unwind(|| unsafe { draw(reader, image, fence) });
    }
    r
}

/// Logs what `image`'s buffer is.
unsafe fn say_buffer(image: *mut c_void) {
    let a = api();
    let (Some(buffer), Some(describe)) = (a.buffer, a.describe) else { return };
    let mut b = std::ptr::null_mut();
    let mut d = Desc::default();
    // SAFETY: `image` is live and the caller's; its buffer lives as long.
    unsafe {
        if image.is_null() || buffer(image, &mut b) != 0 || b.is_null() {
            return;
        }
        describe(b, &mut d);
    }
    eprintln!("smelt-hybrid: screen: first buffer {}x{} stride {} format {} usage {:#x}", d.width, d.height, d.stride, d.format, d.usage);
}

/// The usage the reader's buffers were asked with; the ring's get the same.
static READER_USAGE: AtomicU64 = AtomicU64::new(0);

struct Platform;
impl Media for Platform {
    fn make(&self, width: u32, height: u32) -> Result<Made, String> {
        let a = api();
        let (Some(allocate), Some(describe), Some(handle), Some(id)) = (a.allocate, a.describe, a.handle, a.id) else { return Err("a platform call is missing".into()) };
        let asked = Desc { width, height, layers: 1, format: 1, usage: READER_USAGE.load(Ordering::Relaxed), ..Desc::default() };
        let mut b = std::ptr::null_mut();
        // SAFETY: the NDK's contract: a filled description, a place for the buffer, which is ours from then on.
        let e = unsafe { allocate(&asked, &mut b) };
        if e != 0 || b.is_null() {
            return Err(format!("AHardwareBuffer_allocate {width}x{height} usage {:#x}: {e}", asked.usage));
        }
        let (mut d, mut n) = (Desc::default(), 0);
        // SAFETY: `b` is live; its handle and descriptors live as long.
        let fd = unsafe {
            describe(b, &mut d);
            if id(b, &mut n) != 0 { None } else { first_fd(handle(b)) }
        };
        let made = Made { object: b as usize, id: n, fd: fd.unwrap_or(-1), shape: Shape { width: d.width, height: d.height, stride: d.stride, format: d.format } };
        if fd.is_none() || n == 0 || d.usage & 0xf == 0 {
            self.unmake(made);
            return Err(format!("a buffer without an id, a descriptor or the CPU's usage ({:#x})", d.usage));
        }
        eprintln!("smelt-hybrid: ring: buffer {n:#x} {:?} usage {:#x}", made.shape, d.usage);
        Ok(made)
    }
    fn unmake(&self, made: Made) {
        if let Some(release) = api().release {
            // SAFETY: from `make`, given up once; the app and the compositor hold references of their own.
            unsafe { release(made.object as *mut c_void) };
        }
    }
    fn signalled(&self, fence: i32) -> bool {
        let mut p = PollFd { fd: fence, events: POLLIN, revents: 0 };
        // SAFETY: a descriptor the ring owns.
        unsafe { poll(&mut p, 1, 0) == 1 && p.revents & POLLIN != 0 }
    }
    fn close(&self, fence: i32) {
        // SAFETY: a descriptor the ring owns, closed once.
        unsafe { close(fence) };
    }
    fn now_ms(&self) -> u64 {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
    }
}

/// Made at the first frame with `SMELT_RING=1`. Without it no image is ours.
static RING: OnceLock<Ring<Platform>> = OnceLock::new();

/// # Safety
/// The NDK's contract for `AImage_getHardwareBuffer`; `image` may be the ring's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AImage_getHardwareBuffer(image: *const c_void, out: *mut *mut c_void) -> c_int {
    if let Some(r) = RING.get().filter(|r| r.ours(image as usize)) {
        let Some(b) = r.buffer(image as usize) else { return AMEDIA_ERROR_UNKNOWN };
        // SAFETY: the caller's place.
        unsafe { *out = b as *mut c_void };
        return 0;
    }
    let Some(f) = api().buffer else { return AMEDIA_ERROR_UNKNOWN };
    // SAFETY: the caller's contract.
    unsafe { f(image, out) }
}

/// # Safety
/// The NDK's contract for `AImage_deleteAsync`; `image` may be the ring's.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AImage_deleteAsync(image: *mut c_void, fence: c_int) {
    if RING.get().is_some_and(|r| r.release(image as usize, fence)) {
        return;
    }
    if let Some(f) = api().delete_image {
        // SAFETY: the caller's contract.
        unsafe { f(image, fence) }
    }
}

/// # Safety
/// The NDK's contract for `AImageReader_delete`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AImageReader_delete(reader: *mut c_void) {
    if let Some(r) = RING.get() {
        r.reader_gone(reader as usize);
    }
    if let Some(f) = api().delete_reader {
        // SAFETY: the caller's contract.
        unsafe { f(reader) }
    }
}

/// The first descriptor of a native handle, which owns it.
unsafe fn first_fd(h: *const NativeHandle) -> Option<c_int> {
    // SAFETY: a native handle's descriptors follow its three counts.
    unsafe { if h.is_null() || (*h).num_fds < 1 { None } else { Some(*(h as *const c_int).add(3)) } }
}

/// Draws our picture into the buffer of `*image`, after `*fence` (Vulkan's), which is then closed and -1; with the ring into a buffer of its own, which
/// `*image` then is.
unsafe fn draw(reader: *mut c_void, image: *mut *mut c_void, fence: *mut c_int) {
    let a = api();
    let (Some(buffer), Some(describe), Some(handle), Some(id)) = (a.buffer, a.describe, a.handle, a.id) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| eprintln!("smelt-hybrid: screen: a platform call is missing (native handle: {})", a.handle.is_some()));
        return;
    };
    let mut b = std::ptr::null_mut();
    // SAFETY: `*image` is live and the caller's; its buffer lives as long.
    let (d, h, key) = unsafe {
        if (*image).is_null() || buffer(*image, &mut b) != 0 || b.is_null() {
            return;
        }
        let mut d = Desc::default();
        describe(b, &mut d);
        let mut key = 0;
        if id(b, &mut key) != 0 {
            return;
        }
        (d, handle(b), key)
    };
    // SAFETY: the live buffer's handle.
    let Some(fd) = (unsafe { first_fd(h) }) else { return };
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        // SAFETY: as above.
        let (fds, ints) = unsafe { ((*h).num_fds, (*h).num_ints) };
        eprintln!("smelt-hybrid: screen: buffer {}x{} stride {} format {} usage {:#x}, {fds} fds {ints} ints", d.width, d.height, d.stride, d.format, d.usage);
    });
    let ring = ring::wanted().then(|| RING.get_or_init(|| Ring::new(Platform)));
    if let Some(r) = ring {
        r.seen(key);
    }
    // Only a buffer the CPU may read is known to be linear, and only RGBA8 is what the job writes.
    if d.usage & 0xf == 0 || d.format != 1 {
        return;
    }
    // SAFETY: the caller's places.
    let (image, fence) = unsafe { (&mut *image, &mut *fence) };
    let into = |fd: c_int, stride: u32, fence: &mut c_int| screen::draw(&screen::Buffer { id: key, fd, width: d.width, height: d.height, stride }, || vulkan_done(fence));
    if let Some(ring) = ring.filter(|_| screen::active() && a.delete_image.is_some()) {
        if ring.off().is_none() {
            let mut at = *image as usize;
            let like = Shape { width: d.width, height: d.height, stride: d.stride, format: d.format };
            let tried = std::cell::Cell::new(false);
            ring.swap(reader as usize, &mut at, fence, like, |m, fence| {
                tried.set(true);
                // After a hang or a fault the GPU may still draw into it. (The time running out is neither.)
                if into(m.fd, m.shape.stride, fence) { Drawn::Yes } else if screen::failed() { Drawn::Fault } else { Drawn::No }
            }, |image, fence| {
                if let Some(f) = a.delete_image {
                    // SAFETY: the reader's own image, acquired above and given to no one, with what is left of its fence.
                    unsafe { f(image as *mut c_void, fence) }
                }
            });
            *image = at as *mut c_void;
            if tried.get() {
                return;
            }
            // No buffer was free. The frame is still the next in `screen`'s order, so it is drawn as without the ring.
        }
    }
    into(fd, d.stride, fence);
}

/// Waits for Vulkan's picture and closes its fence. False: it did not come, and the fence is as it was.
fn vulkan_done(fence: &mut c_int) -> bool {
    if *fence < 0 {
        return true;
    }
    let mut p = PollFd { fd: *fence, events: POLLIN, revents: 0 };
    // SAFETY: the caller's fence, ours to wait for; closed once it signalled.
    unsafe {
        if poll(&mut p, 1, 100) != 1 || p.revents & POLLIN == 0 {
            return false;
        }
        close(*fence);
    }
    *fence = -1;
    true
}
