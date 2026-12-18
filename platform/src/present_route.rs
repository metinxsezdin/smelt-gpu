//! Present routing for hybrid replace mode (2026-12-18). When our executor drew a pass straight into a guest
//! drawable / swapchain image (its memory imported through [`GuestMem`], no memfd->Vulkan copy), the present of
//! that drawable goes to the display directly, carrying our completion fence. Anything else, or any refusal,
//! late fence, failed fence or display error, answers [`Route::Vulkan`]: the caller does today's Vulkan present
//! (AHardwareBuffer + fence over idroid-display) unchanged.
//!
//! Off unless `SMELT_HYBRID=replace` (feature `hybrid`). hybrid.rs is not touched here: its executor calls
//! [`PresentRoute::drew`] after a replaced pass whose colour target is a drawable (one-line wiring, see
//! INTEGRATION-NOTES.md 2026-12-18), and the present hook calls [`PresentRoute::present`].
//!
//! Fence policy: our fence is waited at most [`PRESENT_DEADLINE`] (gpu-host's own 50 ms). Late -> this frame
//! goes to Vulkan and the drawable is marked busy (never handed to the display until the fence signals; the
//! Vulkan present still reads the guest copy). Failed -> poisoned: every later present goes to Vulkan.

use crate::guestmem::{GuestAlloc, GuestMem, Kind, Layout, Wrapper};
use crate::present_host::PRESENT_DEADLINE;
use crate::sync::{FenceWait, GpuFence};
use std::collections::HashMap;

/// The display side (idroid-display on the phone, fakes in tests): show a linear RGBA8 image at `gpu`.
pub trait Display {
    fn show(&mut self, surface: u64, gpu: u64, w: u32, h: u32, pitch: u64) -> Result<(), String>;
}

/// A guest drawable (linear RGBA8 range of `idroid-surfaces`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawable {
    pub id: u64,
    pub offset: u64,
    pub w: u32,
    pub h: u32,
    pub pitch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Shown by us, no copy.
    Direct,
    /// Caller does the Vulkan present; the reason is for the refusal summary.
    Vulkan(String),
}

pub struct PresentRoute<F: GpuFence> {
    enabled: bool,
    poisoned: bool,
    /// Last pass we drew per drawable surface, with its fence.
    drawn: HashMap<u64, (Drawable, F)>,
    /// Drawables whose fence was late: not shown directly until it signals.
    busy: HashMap<u64, F>,
    pub direct: u64,
    pub fallbacks: u64,
}

impl<F: GpuFence> PresentRoute<F> {
    /// Enabled only for `SMELT_HYBRID=replace`.
    pub fn from_env() -> Self {
        Self::new(std::env::var("SMELT_HYBRID").as_deref() == Ok("replace"))
    }

    pub fn new(enabled: bool) -> Self {
        PresentRoute { enabled, poisoned: false, drawn: HashMap::new(), busy: HashMap::new(), direct: 0, fallbacks: 0 }
    }

    /// Our executor drew `surface` (a drawable) and `fence` signals its completion.
    pub fn drew(&mut self, surface: u64, d: Drawable, fence: F) {
        if self.enabled && !self.poisoned {
            self.drawn.insert(surface, (d, fence));
        }
    }

    /// Vulkan drew into `surface` after us: our image is stale for the next present.
    pub fn vulkan_drew(&mut self, surface: u64) {
        self.drawn.remove(&surface);
    }

    fn fall(&mut self, why: String) -> Route {
        self.fallbacks += 1;
        Route::Vulkan(why)
    }

    /// # Safety
    /// As [`GuestMem::import`]: the drawable's range stays mapped while imported.
    pub unsafe fn present<W: Wrapper, D: Display>(&mut self, surface: u64, mem: &mut GuestMem<W>, disp: &mut D) -> Route {
        if !self.enabled {
            return Route::Vulkan("off".into()); // not counted: not a refusal
        }
        if self.poisoned {
            return self.fall("poisoned".into());
        }
        if let Some(f) = self.busy.get(&surface) {
            match f.wait(std::time::Duration::ZERO) {
                FenceWait::Signalled => {
                    self.busy.remove(&surface);
                }
                FenceWait::TimedOut => {
                    self.drawn.remove(&surface);
                    return self.fall("busy: earlier fence late".into());
                }
                FenceWait::Failed => {
                    self.poisoned = true;
                    return self.fall("fence failed".into());
                }
            }
        }
        let Some((d, fence)) = self.drawn.remove(&surface) else {
            return self.fall("not drawn by us".into());
        };
        let a = GuestAlloc { id: d.id, offset: d.offset, len: (d.h as u64).saturating_sub(1) * d.pitch + d.w as u64 * 4,
            kind: Kind::Image { layout: Layout::Linear, row_pitch: d.pitch, row_bytes: d.w as u64 * 4, rows: d.h as u64 } };
        // SAFETY: the caller's contract.
        let gpu = match unsafe { mem.import(a) } {
            Ok(g) => g,
            Err(r) => return self.fall(format!("import: {r}")),
        };
        match fence.wait(PRESENT_DEADLINE) {
            FenceWait::Signalled => {}
            FenceWait::TimedOut => {
                self.busy.insert(surface, fence);
                return self.fall("fence late".into());
            }
            FenceWait::Failed => {
                self.poisoned = true;
                return self.fall("fence failed".into());
            }
        }
        match disp.show(surface, gpu, d.w, d.h, d.pitch) {
            Ok(()) => {
                self.direct += 1;
                Route::Direct
            }
            Err(e) => self.fall(format!("display: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    struct FakeWrap;
    impl Wrapper for FakeWrap {
        type Handle = ();
        unsafe fn wrap(&mut self, _gpu: u64, _host: u64, _size: u64) -> Result<(), String> {
            Ok(())
        }
    }

    /// Signals after `n` polls; `None` never; `fail` fails.
    struct FakeFence { left: Cell<Option<u32>>, fail: bool }
    impl GpuFence for FakeFence {
        fn wait(&self, _t: Duration) -> FenceWait {
            if self.fail { return FenceWait::Failed; }
            match self.left.get() {
                Some(0) => FenceWait::Signalled,
                Some(n) => { self.left.set(Some(n - 1)); FenceWait::TimedOut }
                None => FenceWait::TimedOut,
            }
        }
    }
    fn fence(n: Option<u32>) -> FakeFence { FakeFence { left: Cell::new(n), fail: false } }

    #[derive(Default)]
    struct FakeDisplay { shown: Vec<(u64, u64)>, refuse: bool }
    impl Display for FakeDisplay {
        fn show(&mut self, s: u64, gpu: u64, _w: u32, _h: u32, _p: u64) -> Result<(), String> {
            if self.refuse { return Err("refused".into()); }
            self.shown.push((s, gpu));
            Ok(())
        }
    }

    fn mem() -> GuestMem<FakeWrap> {
        GuestMem::new(FakeWrap, 0x10_0000_0000, 0x100_0000, (0x8000_0000, 0x9000_0000)).unwrap()
    }
    const D: Drawable = Drawable { id: 7, offset: 0x1000, w: 64, h: 32, pitch: 256 };

    #[test]
    fn off_unless_replace() {
        let mut r = PresentRoute::<FakeFence>::new(false);
        r.drew(1, D, fence(Some(0)));
        let (mut m, mut d) = (mem(), FakeDisplay::default());
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("off".into()));
        assert!(d.shown.is_empty());
    }

    #[test]
    fn direct_when_drawn_and_signalled() {
        let mut r = PresentRoute::new(true);
        let (mut m, mut d) = (mem(), FakeDisplay::default());
        assert!(matches!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan(_)));
        r.drew(1, D, fence(Some(0)));
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Direct);
        assert_eq!(d.shown.len(), 1);
        // consumed: the next present without a new pass is Vulkan's
        assert!(matches!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan(_)));
        r.drew(1, D, fence(Some(0)));
        r.vulkan_drew(1);
        assert!(matches!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan(_)));
    }

    #[test]
    fn late_fence_falls_back_and_blocks_until_signalled() {
        let mut r = PresentRoute::new(true);
        let (mut m, mut d) = (mem(), FakeDisplay::default());
        r.drew(1, D, fence(Some(2))); // late now, signals on the 3rd poll
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("fence late".into()));
        r.drew(1, D, fence(Some(0)));
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("busy: earlier fence late".into()));
        r.drew(1, D, fence(Some(0)));
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Direct);
        assert_eq!((r.direct, r.fallbacks), (1, 2));
    }

    #[test]
    fn never_signalling_fence_never_shown() {
        let mut r = PresentRoute::new(true);
        let (mut m, mut d) = (mem(), FakeDisplay::default());
        r.drew(1, D, fence(None));
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("fence late".into()));
        for _ in 0..5 {
            r.drew(1, D, fence(Some(0)));
            assert!(matches!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan(_)));
        }
        assert!(d.shown.is_empty());
    }

    #[test]
    fn failed_fence_poisons() {
        let mut r = PresentRoute::new(true);
        let (mut m, mut d) = (mem(), FakeDisplay::default());
        r.drew(1, D, FakeFence { left: Cell::new(Some(0)), fail: true });
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("fence failed".into()));
        r.drew(2, D, fence(Some(0)));
        assert_eq!(unsafe { r.present(2, &mut m, &mut d) }, Route::Vulkan("poisoned".into()));
    }

    #[test]
    fn display_or_import_refusal_falls_back() {
        let mut r = PresentRoute::new(true);
        let mut m = mem();
        let mut d = FakeDisplay { refuse: true, ..Default::default() };
        r.drew(1, D, fence(Some(0)));
        assert_eq!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan("display: refused".into()));
        let mut d = FakeDisplay::default();
        r.drew(1, Drawable { offset: 0x200_0000, ..D }, fence(Some(0))); // outside the memfd
        assert!(matches!(unsafe { r.present(1, &mut m, &mut d) }, Route::Vulkan(s) if s.starts_with("import")));
    }
}
