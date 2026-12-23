//! smelt-kmd: the pvrsrvkm kernel interface of Smelt, for DDK 26.1.6967606 (Pixel 10 Pro, DXT-48-1536) only.
//!
//! Ported from `pvr/rawtri.c`, `pvr/rawcompute.c` and `pvr/rawfill.c`. Objects clean up on drop, children
//! before parents (the borrow checker enforces it). After any failed bridge call or a fence that did not signal,
//! the [`Device`] is poisoned: nothing is freed any more (drops only close fds and CPU maps); closing the render
//! node lets the kernel release the rest in its own order, as the C programs do.

pub mod abi;
mod error;
mod gpu;
pub mod import;
mod mem;
mod texheap;
pub mod transport;

pub use error::{Error, Result};
pub use gpu::{After, ComputeContext, Fence, FreeList, HwrtSet, RenderContext, RenderContextDesc, RenderKick, SpillBuffer, SyncBlock, Timeline,
    TransferContext, Update};
pub use import::{Imports, Slice, VaAllocator};
pub use mem::{Buffer, BufferSet, CacheOp, HeapInfo, MemContext, Place};
pub use texheap::TextureStateHeap;
pub use transport::{Packet, Recorder, Transport};

use abi::{Call, Pod};
use std::cell::{Cell, RefCell};

/// One connection to the render node.
pub struct Device {
    t: Box<dyn Transport>,
    poisoned: Cell<bool>,
    first_error: RefCell<Option<Error>>,
    open: Cell<bool>,
}

impl Device {
    /// DRM version check, CONNECT (BVNC check) and the firmware alignment check. Refuses any other driver build.
    pub fn connect(t: Box<dyn Transport>) -> Result<Device> {
        let mut name = [0u8; 16];
        let mut v = abi::DrmVersion { name_len: 15, name: name.as_mut_ptr() as u64, ..Default::default() };
        t.drm_version(&mut v).map_err(|errno| Error::Os { what: "DRM_IOCTL_VERSION", errno })?;
        let (major, minor, patch, name_len) = (v.major, v.minor, v.patch, v.name_len);
        if major != abi::DDK_MAJOR || minor != abi::DDK_MINOR || patch != abi::DDK_BUILD as i32 || name_len != 3 {
            return Err(Error::WrongDriver { major, minor, patch });
        }
        let dev = Device { t, poisoned: Cell::new(false), first_error: RefCell::new(None), open: Cell::new(false) };
        // CAPTURE: build options 0x80020010 and flags 0x20 (meaning not looked up).
        let ic = abi::InConnect { build_opts: 0x8002_0010, ddk_build: abi::DDK_BUILD, ddk_version: abi::DDK_VERSION, flags: 0x20 };
        let mut oc = abi::OutConnect::default();
        dev.call(&abi::CONNECT, &ic, &mut oc)?;
        dev.open.set(true);
        let bvnc = oc.bvnc;
        if bvnc != abi::BVNC {
            return Err(Error::WrongBvnc(bvnc));
        }
        let ia = abi::InAlign { ptr: abi::ALIGN_CHECKS.as_ptr() as u64, size: abi::ALIGN_CHECKS.len() as u32 };
        dev.call(&abi::ALIGNMENTCHECK, &ia, &mut abi::OutErr::default())?;
        Ok(dev)
    }

    /// One bridge call; checks the ioctl result and eError. Destroy calls (8 bytes in, 4 out) are retried while
    /// the firmware answers RETRY (up to 2 s), as in rawtri. Any failure poisons the device.
    pub fn call<I: Pod, O: Pod>(&self, c: &Call, input: &I, out: &mut O) -> Result<()> {
        if self.poisoned.get() {
            return Err(Error::Poisoned);
        }
        let destroy = core::mem::size_of::<I>() == 8 && core::mem::size_of::<O>() == 4;
        let mut tries = 0;
        let r = loop {
            if let Err(errno) = self.t.bridge(c, input.bytes(), out.bytes_mut()) {
                break Err(Error::Ioctl { call: c.name, group: c.group, func: c.func, errno });
            }
            let ob = out.bytes();
            let code = u32::from_le_bytes([ob[c.err_off], ob[c.err_off + 1], ob[c.err_off + 2], ob[c.err_off + 3]]);
            if code == abi::ERROR_RETRY && destroy && tries < 200 {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            break if code != 0 { Err(Error::Pvr { call: c.name, group: c.group, func: c.func, code }) } else { Ok(()) };
        };
        if let Err(e) = &r {
            self.poison_with(e.clone());
        }
        r
    }

    /// Destroy call from a drop: skipped when poisoned; a failure poisons and is kept for [`Device::close`].
    pub(crate) fn release(&self, c: &Call, h: u64) {
        if h != 0 && !self.poisoned.get() {
            let _ = self.call(c, &abi::InHandle { h }, &mut abi::OutErr::default());
        }
    }

    fn poison_with(&self, e: Error) {
        self.poisoned.set(true);
        self.first_error.borrow_mut().get_or_insert(e);
    }
    /// Stops all further frees (used after an unsignalled fence).
    pub fn poison(&self, e: Error) {
        self.poison_with(e)
    }
    pub fn is_poisoned(&self) -> bool {
        self.poisoned.get()
    }
    pub fn transport(&self) -> &dyn Transport {
        &*self.t
    }

    /// DISCONNECT, and the first error any drop met (drops cannot return errors).
    pub fn close(self) -> Result<()> {
        self.disconnect();
        match self.first_error.borrow_mut().take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
    fn disconnect(&self) {
        if self.open.replace(false) && !self.poisoned.get() {
            let _ = self.call(&abi::DISCONNECT, &abi::Empty {}, &mut abi::OutErr::default());
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.disconnect();
    }
}
