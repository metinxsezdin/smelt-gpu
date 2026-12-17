//! Guest memory in GPU memory without the per-commit copy (new path, HANDOVER.md 2026-12-18).
//!
//! gpu-host keeps every IOSurface, buffer and texture backing of the guest in one `MAP_SHARED` memfd
//! (`idroid-surfaces`, gpu-host.cpp:364). 22.0 PHYSMEMWRAPEXTMEM over that mapping works on the phone
//! (pvr/MEMSHARE-NOTES.md 6, HISTORY.md ~315). [`GuestMem`] wraps each guest allocation once, keeps its GPU
//! address, hands the same address back for every later commit, and unwraps on release.
//!
//! Refused, with a reason ([`Refusal`]): empty or overflowing ranges, ranges outside the memfd mapping, a host
//! range that overlaps an earlier import without being inside it, tiled/twiddled or compressed layouts (not
//! decoded, GFX-NOTES.md:100,137), a linear row pitch smaller than a row. A range that does not start on a page is
//! not refused: its pages are wrapped and the GPU address carries the in-page offset (as smelt-kmd `Imports`).
//! What the GPU then sees of the neighbouring bytes in those pages is the guest's own memory, never ours.
//!
//! The wrap itself goes through [`Wrapper`]: [`KmdWrapper`] on the phone (smelt-kmd `MemContext::wrap_host`),
//! fakes in tests. Caches (13.1 clean before the kick, invalidate after the fence) stay with the executor.

use smelt_kmd::{Buffer, MemContext, Place, VaAllocator};
use std::collections::HashMap;

pub const PAGE: u64 = 0x1000;

/// What the guest allocation is, as reims-vgpu core sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Buffer,
    /// A texture or IOSurface placed over guest memory.
    Image { layout: Layout, row_pitch: u64, row_bytes: u64, rows: u64 },
}

/// The memory layout of an image. Only `Linear` is understood (the Vulkan host also places images over guest
/// memory as LINEAR, surface.rs:114-143).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Linear,
    Twiddled,
    Tiled,
    Compressed,
}

/// One guest allocation: `len` bytes at `offset` in the memfd. `id` is the guest's own name for it (a
/// resource/IOSurface id); releases go by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestAlloc {
    pub id: u64,
    pub offset: u64,
    pub len: u64,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    OutsideMemfd { offset: u64, len: u64, memfd_len: u64 },
    Layout(Layout),
    RowPitch { row_pitch: u64, row_bytes: u64 },
    TooSmallForRows { len: u64, needed: u64 },
    Overlap { id: u64, other: u64 },
    IdReused { id: u64 },
    NoAddressSpace { size: u64 },
    Wrap(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Empty => write!(f, "empty allocation"),
            Refusal::OutsideMemfd { offset, len, memfd_len } => write!(f, "{offset:#x}+{len:#x} outside the memfd ({memfd_len:#x})"),
            Refusal::Layout(l) => write!(f, "{l:?} layout is not decoded; only linear images can be imported"),
            Refusal::RowPitch { row_pitch, row_bytes } => write!(f, "row pitch {row_pitch} smaller than a row ({row_bytes})"),
            Refusal::TooSmallForRows { len, needed } => write!(f, "{len:#x} bytes, the rows need {needed:#x}"),
            Refusal::Overlap { id, other } => write!(f, "allocation {id} overlaps {other} without being inside its wrap"),
            Refusal::IdReused { id } => write!(f, "id {id} already imported with another range"),
            Refusal::NoAddressSpace { size } => write!(f, "no GPU address space for {size:#x} bytes"),
            Refusal::Wrap(e) => write!(f, "wrap failed: {e}"),
        }
    }
}

/// Wraps whole pages of host memory at a GPU address; the returned handle unwraps on drop.
pub trait Wrapper {
    type Handle;
    /// # Safety
    /// `host` (page aligned) .. `+size` must stay mapped until the handle is dropped and the GPU is done with it.
    unsafe fn wrap(&mut self, gpu: u64, host: u64, size: u64) -> Result<Self::Handle, String>;
}

/// The phone's wrapper: 22.0 with smelt-kmd's measured flags.
pub struct KmdWrapper<'m> {
    pub mem: &'m MemContext<'m>,
}

impl<'m> Wrapper for KmdWrapper<'m> {
    type Handle = Buffer<'m>;
    unsafe fn wrap(&mut self, gpu: u64, host: u64, size: u64) -> Result<Buffer<'m>, String> {
        // SAFETY: the caller's contract.
        unsafe { self.mem.wrap_host(Place::At(gpu), host as *mut u8, size, smelt_kmd::import::WRAP_FLAGS) }.map_err(|e| e.to_string())
    }
}

struct Wrap<H> {
    /// Page span in the memfd.
    start: u64,
    end: u64,
    gpu: u64,
    users: u32,
    _handle: H,
}

/// Imports of one memfd mapping. Not thread safe; one per device.
pub struct GuestMem<W: Wrapper> {
    wrapper: W,
    base: u64,
    memfd_len: u64,
    alloc: VaAllocator,
    wraps: Vec<Option<Wrap<W::Handle>>>,
    /// id -> (allocation, wrap index)
    by_id: HashMap<u64, (GuestAlloc, usize)>,
}

impl<W: Wrapper> GuestMem<W> {
    /// `base`: where the memfd is mapped in this process (page aligned); `window`: the GPU addresses to use
    /// (smelt-kmd `GUEST_WINDOW` on the phone).
    pub fn new(wrapper: W, base: u64, memfd_len: u64, window: (u64, u64)) -> Result<Self, Refusal> {
        if base % PAGE != 0 {
            return Err(Refusal::Wrap(format!("memfd mapping {base:#x} not page aligned")));
        }
        Ok(GuestMem { wrapper, base, memfd_len, alloc: VaAllocator::new(window.0, window.1), wraps: Vec::new(), by_id: HashMap::new() })
    }

    fn check(&self, a: &GuestAlloc) -> Result<(), Refusal> {
        if a.len == 0 {
            return Err(Refusal::Empty);
        }
        match a.offset.checked_add(a.len) {
            Some(e) if e <= self.memfd_len => {}
            _ => return Err(Refusal::OutsideMemfd { offset: a.offset, len: a.len, memfd_len: self.memfd_len }),
        }
        if let Kind::Image { layout, row_pitch, row_bytes, rows } = a.kind {
            if layout != Layout::Linear {
                return Err(Refusal::Layout(layout));
            }
            if row_pitch < row_bytes {
                return Err(Refusal::RowPitch { row_pitch, row_bytes });
            }
            let needed = rows.saturating_sub(1).saturating_mul(row_pitch).saturating_add(row_bytes);
            if needed > a.len {
                return Err(Refusal::TooSmallForRows { len: a.len, needed });
            }
        }
        Ok(())
    }

    /// GPU address of the allocation's first byte: imported on first use, cached after.
    ///
    /// # Safety
    /// The memfd mapping stays mapped while any import lives and until the GPU is done with it.
    pub unsafe fn import(&mut self, a: GuestAlloc) -> Result<u64, Refusal> {
        if let Some(&(old, w)) = self.by_id.get(&a.id) {
            if old.offset == a.offset && old.len == a.len {
                return Ok(self.gpu_of(w, a.offset));
            }
            return Err(Refusal::IdReused { id: a.id });
        }
        self.check(&a)?;
        let start = a.offset / PAGE * PAGE;
        let end = (a.offset + a.len).next_multiple_of(PAGE);
        let mut found = None;
        for (i, w) in self.wraps.iter().enumerate() {
            let Some(w) = w else { continue };
            if start >= w.start && end <= w.end {
                found = Some(i);
                break;
            }
            if start < w.end && w.start < end {
                let other = self.by_id.iter().find(|(_, (_, wi))| *wi == i).map(|(id, _)| *id).unwrap_or(u64::MAX);
                return Err(Refusal::Overlap { id: a.id, other });
            }
        }
        let i = match found {
            Some(i) => i,
            None => {
                let size = end - start;
                let gpu = self.alloc.alloc(size, PAGE).ok_or(Refusal::NoAddressSpace { size })?;
                // SAFETY: the caller's contract; the span is inside the memfd mapping (checked).
                match unsafe { self.wrapper.wrap(gpu, self.base + start, size) } {
                    Ok(h) => {
                        let w = Wrap { start, end, gpu, users: 0, _handle: h };
                        match self.wraps.iter().position(Option::is_none) {
                            Some(free) => {
                                self.wraps[free] = Some(w);
                                free
                            }
                            None => {
                                self.wraps.push(Some(w));
                                self.wraps.len() - 1
                            }
                        }
                    }
                    Err(e) => {
                        self.alloc.free(gpu);
                        return Err(Refusal::Wrap(e));
                    }
                }
            }
        };
        self.wraps[i].as_mut().unwrap().users += 1;
        self.by_id.insert(a.id, (a, i));
        Ok(self.gpu_of(i, a.offset))
    }

    fn gpu_of(&self, w: usize, offset: u64) -> u64 {
        let w = self.wraps[w].as_ref().unwrap();
        w.gpu + (offset - w.start)
    }

    /// Cached GPU address, without importing.
    pub fn lookup(&self, id: u64) -> Option<u64> {
        self.by_id.get(&id).map(|&(a, w)| self.gpu_of(w, a.offset))
    }

    /// The guest released `id`. The wrap is dropped when its last user goes. The caller must only release after
    /// every fence of a job that used it has signalled (after a poisoned fence: never).
    pub fn release(&mut self, id: u64) -> bool {
        let Some((_, i)) = self.by_id.remove(&id) else { return false };
        let w = self.wraps[i].as_mut().unwrap();
        w.users -= 1;
        if w.users == 0 {
            let gpu = w.gpu;
            self.wraps[i] = None;
            self.alloc.free(gpu);
        }
        true
    }

    pub fn live_wraps(&self) -> usize {
        self.wraps.iter().flatten().count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Log {
        wraps: Vec<(u64, u64, u64)>,
        drops: u32,
    }
    struct H(Rc<RefCell<Log>>);
    impl Drop for H {
        fn drop(&mut self) {
            self.0.borrow_mut().drops += 1;
        }
    }
    struct Fake(Rc<RefCell<Log>>, bool);
    impl Wrapper for Fake {
        type Handle = H;
        unsafe fn wrap(&mut self, gpu: u64, host: u64, size: u64) -> Result<H, String> {
            if self.1 {
                return Err("fake failure".into());
            }
            self.0.borrow_mut().wraps.push((gpu, host, size));
            Ok(H(self.0.clone()))
        }
    }
    const BASE: u64 = 0x7000_0000;
    const WIN: (u64, u64) = (0x80_4000_0000, 0x80_8000_0000);
    fn gm(fail: bool) -> (GuestMem<Fake>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        (GuestMem::new(Fake(log.clone(), fail), BASE, 0x100_0000, WIN).unwrap(), log)
    }
    fn buf(id: u64, offset: u64, len: u64) -> GuestAlloc {
        GuestAlloc { id, offset, len, kind: Kind::Buffer }
    }

    #[test]
    fn imports_once_caches_and_keeps_offset() {
        let (mut g, log) = gm(false);
        let a = unsafe { g.import(buf(1, 0x2010, 0x100)) }.unwrap();
        assert_eq!(a, WIN.0 + 0x10);
        assert_eq!(unsafe { g.import(buf(1, 0x2010, 0x100)) }.unwrap(), a);
        assert_eq!(log.borrow().wraps, vec![(WIN.0, BASE + 0x2000, 0x1000)]);
        // A second allocation inside the same pages shares the wrap.
        assert_eq!(unsafe { g.import(buf(2, 0x2800, 0x10)) }.unwrap(), WIN.0 + 0x800);
        assert_eq!(log.borrow().wraps.len(), 1);
        assert!(g.release(1));
        assert_eq!(log.borrow().drops, 0);
        assert!(g.release(2));
        assert_eq!(log.borrow().drops, 1);
        assert_eq!(g.live_wraps(), 0);
        assert!(!g.release(2));
        // Address space came back.
        assert_eq!(unsafe { g.import(buf(3, 0x5000, 0x2000)) }.unwrap(), WIN.0);
    }

    #[test]
    fn refuses_with_reasons() {
        let (mut g, _) = gm(false);
        assert_eq!(unsafe { g.import(buf(1, 0, 0)) }, Err(Refusal::Empty));
        assert!(matches!(unsafe { g.import(buf(1, 0xff_f000, 0x2000)) }, Err(Refusal::OutsideMemfd { .. })));
        let img = |layout, row_pitch, len| GuestAlloc { id: 9, offset: 0x10000, len, kind: Kind::Image { layout, row_pitch, row_bytes: 256, rows: 4 } };
        assert_eq!(unsafe { g.import(img(Layout::Twiddled, 256, 1024)) }, Err(Refusal::Layout(Layout::Twiddled)));
        assert_eq!(unsafe { g.import(img(Layout::Compressed, 256, 1024)) }, Err(Refusal::Layout(Layout::Compressed)));
        assert!(matches!(unsafe { g.import(img(Layout::Linear, 128, 1024)) }, Err(Refusal::RowPitch { .. })));
        assert!(matches!(unsafe { g.import(img(Layout::Linear, 512, 1024)) }, Err(Refusal::TooSmallForRows { .. })));
        assert!(unsafe { g.import(img(Layout::Linear, 256, 1024)) }.is_ok());
        unsafe { g.import(buf(1, 0x2000, 0x1000)) }.unwrap();
        assert!(matches!(unsafe { g.import(buf(2, 0x2800, 0x1000)) }, Err(Refusal::Overlap { id: 2, other: 1 })));
        assert_eq!(unsafe { g.import(buf(1, 0x3000, 0x10)) }, Err(Refusal::IdReused { id: 1 }));
    }

    #[test]
    fn wrap_failure_returns_the_address() {
        let (mut g, _) = gm(true);
        assert!(matches!(unsafe { g.import(buf(1, 0, 0x1000)) }, Err(Refusal::Wrap(_))));
        g.wrapper.1 = false;
        assert_eq!(unsafe { g.import(buf(1, 0, 0x1000)) }.unwrap(), WIN.0);
    }
}
