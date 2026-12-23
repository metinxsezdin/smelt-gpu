use std::fmt;

/// Every failure of the crate. Nothing panics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A system call failed (open, mmap, poll, ...).
    Os { what: &'static str, errno: i32 },
    /// The bridge ioctl itself failed.
    Ioctl { call: &'static str, group: u32, func: u32, errno: i32 },
    /// The bridge call returned a PVRSRV error (names: include/pvrsrv_errors.h).
    Pvr { call: &'static str, group: u32, func: u32, code: u32 },
    /// Not DDK 26.1.6967606.
    WrongDriver { major: i32, minor: i32, patch: i32 },
    WrongBvnc(u64),
    /// A heap reported by the kernel differs from what the caller expects.
    HeapLayout { index: u32, base: u64 },
    /// The heap was not opened with [`crate::MemContext::open_heap`].
    NoHeap(u64),
    /// Range outside its heap, unaligned, or overlapping another buffer.
    BadRange { va: u64, size: u64 },
    /// No free GPU address range of this size in the heap.
    NoSpace { heap: u32, size: u64 },
    /// The kernel returned a zero handle.
    NoHandle(&'static str),
    /// A fence did not signal in time. The device is poisoned: nothing is freed any more.
    FenceTimeout(&'static str),
    /// A fence that signalled with an error: the job ended, and what it was to write is not known.
    Fence { what: &'static str, errno: i32 },
    /// An earlier failure poisoned the device.
    Poisoned,
    /// Bad caller data (files, arguments).
    Input(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Os { what, errno } => write!(f, "{what}: errno {errno}"),
            Error::Ioctl { call, group, func, errno } => write!(f, "{call} ({group}.{func}): ioctl errno {errno}"),
            Error::Pvr { call, group, func, code } => write!(f, "{call} ({group}.{func}): PVRSRV error {code}"),
            Error::WrongDriver { major, minor, patch } => write!(f, "driver {major}.{minor}.{patch} is not 26.1.6967606"),
            Error::WrongBvnc(b) => write!(f, "unexpected BVNC {b:#x}"),
            Error::HeapLayout { index, base } => write!(f, "heap {index} at {base:#x} differs from the capture"),
            Error::NoHeap(va) => write!(f, "no open heap holds {va:#x}"),
            Error::BadRange { va, size } => write!(f, "bad GPU range {va:#x} size {size:#x}"),
            Error::NoSpace { heap, size } => write!(f, "heap {heap}: no free range of {size:#x}"),
            Error::NoHandle(w) => write!(f, "{w}: zero handle"),
            Error::Fence { what, errno } => write!(f, "{what} fence ended with error {errno}; nothing will be freed"),
            Error::FenceTimeout(w) => write!(f, "{w} fence not signalled; nothing will be freed"),
            Error::Poisoned => write!(f, "device poisoned by an earlier failure"),
            Error::Input(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}
