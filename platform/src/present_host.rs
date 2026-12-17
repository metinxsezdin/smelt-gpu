//! Present on the new path: the guest's `kPresent` names an IOSurface; today gpu-host draws it into a per-surface
//! AHardwareBuffer and hands a fence over `idroid-display` (METAL-DESIGN.md section 1, INTEGRATION-NOTES.md,
//! `display_out.hpp`, wait at most 50 ms gpu-host.cpp:3398-3407). Here our proven present job (pvrpresent.rs,
//! smelt-cmd present job, PHONE-RUNS 1024/1024) does the draw.
//!
//! - Source: the IOSurface, a linear range of `idroid-surfaces`, imported through [`GuestMem`] (cached).
//! - Target, which buffer we render into ([`Target`]):
//!   - `Memfd`: a linear RGBA8 range of a memfd. Proven (the present job's phone runs write a memfd target).
//!     gpu-host then hands those pages on to the display as it does a CPU frame (one copy, no dma-buf).
//!   - `DmaBuf`: the AHardwareBuffer itself, imported with 11.0 PHYSMEMIMPORTDMABUF (smelt-kmd
//!     `MemContext::import_dmabuf`). NOT run on the phone; the AHB's layout (stride, DRM modifier, possible
//!     compression) is not known, so only a linear modifier is accepted and anything else is refused.
//! - Fence ([`Handoff`]): `CpuWaited` (we wait our own fence, then tell gpu-host the frame is ready; works with
//!   what is measured) or `SyncFile` (our pvr_sync fence exported as a sync_file fd for gpu-host to wait on; the
//!   export is not decoded, so [`PresentHost`] never chooses it until a [`Job`] says it can).
//! - Deadline: gpu-host gives a frame 50 ms; a fence later than that drops the frame and the target stays busy
//!   (its memory must not be reused until the fence signals).

use crate::guestmem::{GuestAlloc, GuestMem, Kind, Layout, Refusal, Wrapper};
use std::collections::HashMap;
use std::time::Duration;

/// gpu-host's wait for a presented frame (gpu-host.cpp:3398-3407).
pub const PRESENT_DEADLINE: Duration = Duration::from_millis(50);

/// DRM_FORMAT_MOD_LINEAR.
pub const MOD_LINEAR: u64 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// `id` names the range for [`GuestMem`]; `offset` in the memfd; RGBA8.
    Memfd { id: u64, offset: u64, w: u32, h: u32, pitch: u64 },
    /// The AHardwareBuffer's dma-buf. `fd` stays owned by the caller.
    DmaBuf { fd: i32, size: u64, w: u32, h: u32, pitch: u64, modifier: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handoff {
    CpuWaited,
    SyncFile(i32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresentError {
    Source(Refusal),
    Target(String),
    Busy { surface: u64 },
    Submit(String),
    /// The fence did not signal within the deadline; the frame is dropped, the target stays busy.
    Late { surface: u64 },
}

/// What the device side must do: the dma-buf import, the present job, and its fence.
pub trait Job {
    type Fence;
    /// GPU address of an imported dma-buf (11.0).
    fn import_dmabuf(&mut self, fd: i32, size: u64) -> Result<u64, String>;
    /// Present job: sample `src` (linear RGBA8 sw x sh, pitch), write `dst` (linear RGBA8 dw x dh, pitch).
    fn submit(&mut self, src: (u64, u32, u32, u64), dst: (u64, u32, u32, u64)) -> Result<Self::Fence, String>;
    /// True once signalled within `timeout`.
    fn wait(&mut self, fence: &Self::Fence, timeout: Duration) -> bool;
    /// A sync_file fd for gpu-host, if this device can export one (not decoded yet: `None`).
    fn export_sync_file(&mut self, _fence: &Self::Fence) -> Option<i32> {
        None
    }
}

struct Surface<F> {
    target: Target,
    gpu: u64,
    /// A late fence: the target is not reused until it signals.
    pending: Option<F>,
}

/// The guest's IOSurface (source of a present).
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub id: u64,
    pub offset: u64,
    pub w: u32,
    pub h: u32,
    pub pitch: u64,
}

pub struct PresentHost<J: Job> {
    pub job: J,
    surfaces: HashMap<u64, Surface<J::Fence>>,
    pub frames: u64,
}

impl<J: Job> PresentHost<J> {
    pub fn new(job: J) -> Self {
        PresentHost { job, surfaces: HashMap::new(), frames: 0 }
    }

    fn check_target(t: &Target) -> Result<(), String> {
        let (w, h, pitch, len) = match *t {
            Target::Memfd { w, h, pitch, .. } => (w, h, pitch, u64::MAX),
            Target::DmaBuf { modifier, w, h, pitch, size, .. } => {
                if modifier != MOD_LINEAR {
                    return Err(format!("AHardwareBuffer modifier {modifier:#x}: only linear is understood"));
                }
                (w, h, pitch, size)
            }
        };
        if w == 0 || h == 0 || pitch < w as u64 * 4 {
            return Err(format!("target {w}x{h} pitch {pitch} not a linear RGBA8 surface"));
        }
        if (h as u64 - 1) * pitch + w as u64 * 4 > len {
            return Err(format!("target rows need more than its {len:#x} bytes"));
        }
        Ok(())
    }

    /// Binds (or rebinds) the buffer a surface is presented into; imported once.
    ///
    /// # Safety
    /// As [`GuestMem::import`] for `Memfd` targets.
    pub unsafe fn bind<W: Wrapper>(&mut self, surface: u64, target: Target, mem: &mut GuestMem<W>) -> Result<u64, PresentError> {
        if let Some(s) = self.surfaces.get(&surface) {
            if s.target == target {
                return Ok(s.gpu);
            }
            if s.pending.is_some() {
                return Err(PresentError::Busy { surface });
            }
        }
        Self::check_target(&target).map_err(PresentError::Target)?;
        let gpu = match target {
            Target::Memfd { id, offset, w, h, pitch } => {
                let a = GuestAlloc { id, offset, len: (h as u64 - 1) * pitch + w as u64 * 4, kind: Kind::Image { layout: Layout::Linear, row_pitch: pitch, row_bytes: w as u64 * 4, rows: h as u64 } };
                // SAFETY: the caller's contract.
                unsafe { mem.import(a) }.map_err(|r| PresentError::Target(r.to_string()))?
            }
            Target::DmaBuf { fd, size, .. } => self.job.import_dmabuf(fd, size).map_err(PresentError::Target)?,
        };
        if let Some(old) = self.surfaces.insert(surface, Surface { target, gpu, pending: None }) {
            if let Target::Memfd { id, .. } = old.target {
                mem.release(id);
            }
        }
        Ok(gpu)
    }

    /// One present: source IOSurface -> the surface's bound target, then the fence handoff.
    ///
    /// # Safety
    /// As [`GuestMem::import`].
    pub unsafe fn present<W: Wrapper>(&mut self, surface: u64, src: Source, mem: &mut GuestMem<W>) -> Result<Handoff, PresentError> {
        let s = self.surfaces.get_mut(&surface).ok_or(PresentError::Target(format!("surface {surface} has no bound target")))?;
        if let Some(f) = &s.pending {
            if !self.job.wait(f, Duration::ZERO) {
                return Err(PresentError::Busy { surface });
            }
            s.pending = None;
        }
        let (dw, dh, dp) = match s.target {
            Target::Memfd { w, h, pitch, .. } | Target::DmaBuf { w, h, pitch, .. } => (w, h, pitch),
        };
        let dst = (s.gpu, dw, dh, dp);
        let a = GuestAlloc { id: src.id, offset: src.offset, len: (src.h as u64).saturating_sub(1) * src.pitch + src.w as u64 * 4,
            kind: Kind::Image { layout: Layout::Linear, row_pitch: src.pitch, row_bytes: src.w as u64 * 4, rows: src.h as u64 } };
        // SAFETY: the caller's contract.
        let sg = unsafe { mem.import(a) }.map_err(PresentError::Source)?;
        let fence = self.job.submit((sg, src.w, src.h, src.pitch), dst).map_err(PresentError::Submit)?;
        if let Some(fd) = self.job.export_sync_file(&fence) {
            self.frames += 1;
            self.surfaces.get_mut(&surface).unwrap().pending = Some(fence);
            return Ok(Handoff::SyncFile(fd));
        }
        if self.job.wait(&fence, PRESENT_DEADLINE) {
            self.frames += 1;
            Ok(Handoff::CpuWaited)
        } else {
            self.surfaces.get_mut(&surface).unwrap().pending = Some(fence);
            Err(PresentError::Late { surface })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guestmem::GuestMem;

    struct NoWrap;
    impl Wrapper for NoWrap {
        type Handle = ();
        unsafe fn wrap(&mut self, _: u64, _: u64, _: u64) -> Result<(), String> {
            Ok(())
        }
    }
    #[derive(Default)]
    struct FakeJob {
        submits: Vec<((u64, u32, u32, u64), (u64, u32, u32, u64))>,
        signal: bool,
        sync_file: Option<i32>,
    }
    impl Job for FakeJob {
        type Fence = u32;
        fn import_dmabuf(&mut self, fd: i32, _: u64) -> Result<u64, String> {
            Ok(0x90_0000_0000 + fd as u64 * 0x1000)
        }
        fn submit(&mut self, s: (u64, u32, u32, u64), d: (u64, u32, u32, u64)) -> Result<u32, String> {
            self.submits.push((s, d));
            Ok(self.submits.len() as u32)
        }
        fn wait(&mut self, _: &u32, _: Duration) -> bool {
            self.signal
        }
        fn export_sync_file(&mut self, _: &u32) -> Option<i32> {
            self.sync_file
        }
    }
    const WIN: (u64, u64) = (0x80_4000_0000, 0x80_8000_0000);
    fn mem() -> GuestMem<NoWrap> {
        GuestMem::new(NoWrap, 0x7000_0000, 0x1000_0000, WIN).unwrap()
    }
    const SRC: Source = Source { id: 100, offset: 0x10_0000, w: 64, h: 64, pitch: 256 };

    #[test]
    fn memfd_target_cpu_waited() {
        let mut m = mem();
        let mut p = PresentHost::new(FakeJob { signal: true, ..Default::default() });
        let t = Target::Memfd { id: 7, offset: 0x20_0000, w: 32, h: 32, pitch: 128 };
        let g = unsafe { p.bind(1, t, &mut m) }.unwrap();
        assert_eq!(unsafe { p.bind(1, t, &mut m) }.unwrap(), g);
        assert_eq!(unsafe { p.present(1, SRC, &mut m) }, Ok(Handoff::CpuWaited));
        assert_eq!(unsafe { p.present(1, SRC, &mut m) }, Ok(Handoff::CpuWaited));
        assert_eq!(p.frames, 2);
        // The source was imported once and is reused.
        assert_eq!(p.job.submits[0], p.job.submits[1]);
        assert_eq!(p.job.submits[0].1, (g, 32, 32, 128));
        assert_eq!(m.live_wraps(), 2);
    }

    #[test]
    fn late_fence_keeps_target_busy() {
        let mut m = mem();
        let mut p = PresentHost::new(FakeJob::default());
        unsafe { p.bind(1, Target::Memfd { id: 7, offset: 0x20_0000, w: 32, h: 32, pitch: 128 }, &mut m) }.unwrap();
        assert_eq!(unsafe { p.present(1, SRC, &mut m) }, Err(PresentError::Late { surface: 1 }));
        assert_eq!(unsafe { p.present(1, SRC, &mut m) }, Err(PresentError::Busy { surface: 1 }));
        let other = Target::Memfd { id: 8, offset: 0x30_0000, w: 32, h: 32, pitch: 128 };
        assert_eq!(unsafe { p.bind(1, other, &mut m) }, Err(PresentError::Busy { surface: 1 }));
        p.job.signal = true;
        assert_eq!(unsafe { p.present(1, SRC, &mut m) }, Ok(Handoff::CpuWaited));
        unsafe { p.bind(1, other, &mut m) }.unwrap();
        assert_eq!(m.lookup(7), None);
    }

    #[test]
    fn dmabuf_linear_only_and_sync_file() {
        let mut m = mem();
        let mut p = PresentHost::new(FakeJob { sync_file: Some(42), ..Default::default() });
        let t = |modifier| Target::DmaBuf { fd: 5, size: 0x10_0000, w: 64, h: 64, pitch: 256, modifier };
        assert!(matches!(unsafe { p.bind(2, t(0x0100_0000_0000_0001), &mut m) }, Err(PresentError::Target(_))));
        assert_eq!(unsafe { p.bind(2, t(MOD_LINEAR), &mut m) }.unwrap(), 0x90_0000_5000);
        assert_eq!(unsafe { p.present(2, SRC, &mut m) }, Ok(Handoff::SyncFile(42)));
        let bad = Source { pitch: 16, ..SRC };
        assert!(matches!(unsafe { p.present(3, bad, &mut m) }, Err(PresentError::Target(_))));
    }
}
