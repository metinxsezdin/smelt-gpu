//! The iOS path's GPU side (gap c of INTEGRATION-NOTES 2026-12-18): a job's layout (places, inputs, ISPA words)
//! and its assembly into a submittable snapshot, then the kick.
//!
//! The only iOS-layout job that ran on the phone is pm4 (PHONE-RUNS 2026-12-18 00:38, 1024/1024): a rawtex input
//! (`tri.cmd` + `tri_va.bin`, scratchpad `ios3pm/pm4`, vendor data read at run time, never in git) with the
//! `passes::ios_pass` words in it. So a job here is that **base** with our blocks written over it:
//! - places: `IosPlaces::rawtex_pm4()` (the base's allocator choices);
//! - inputs (clear, second-background, DOUT U programs, 37 words): read from the base at those places;
//! - ISPA: the base's one draw-state slot (pm2: 0x8000397128), its word read from the base without bit 25;
//! - programs: the caller's opaque (va, words) from `VendorCompiler`, written where they say, checked to lie inside
//!   a buffer of the base and to overlap no pass block.
//!
//! Refused with the reason (nothing guessed): a target size or draw count other than the base's (one 32x32 draw),
//! a block or program outside the base's buffers, and, at the kick, **the job's own data**: the vertex/index/
//! fragment buffers and the textures stay the base's (where the vendor program's PDS DMAs read them is not
//! measured), so a kick is refused unless the caller states that the job is the base's own draw
//! ([`IosBase::base_data_is_the_jobs`], e.g. replaying pm4).
//! A vendor draw (`VendorPrograms::placed`, vcown v2) is placed over the base in `layout` by `vcown::place`; its kick
//! is allowed only when the job's data is the vendor job's own (`data_is_the_jobs`), else refused the same way.
//!
//! The kick goes through a [`Kicker`]: [`ReplayKicker`] is `PvrExecutor::run_replay` (smelt-kmd: imports, the
//! target wrapped from host memory, fences, hang = poison and keep), synchronous, so its fence is already decided
//! when `Sync` waits; tests use fakes.

use smelt_cmd::passes::{IosBlock, IosInputs, IosLoad, IosPlaces, RELOAD_PROG_WORDS};
use smelt_cmd::snap::Snapshot;

use crate::pvrexec::IosJob;

/// pm2's draw-state ISPA slot in the rawtex base (PHONE-RUNS 2026-12-18 00:07).
pub const PM4_ISPA_VA: u64 = 0x80_0039_7128;
/// pm4's target (pm4.sh `--guest 0x8000370000`, dry.txt "prepared buffer at 0x8000370000"), BGRA8 32x32 linear.
pub const PM4_TARGET_VA: u64 = 0x80_0037_0000;
/// Non-overlapping target VA when `base.size != (32, 32)` (above pm4's `0x8000370000..0x80003b7000` buffers and
/// within `smelt_cmd::size::usc_addr_words`'s proven bit 12..24 range, bit 25 = 0; PBE linear target address is patched at `U_EOR`).
pub const RELOCATED_TARGET_VA: u64 = 0x80_0080_0000;

/// The byte the kick's target is filled with before the submit.
#[cfg(feature = "hybrid")]
pub(crate) const UNWRITTEN: u8 = 0x5a;
/// A pixel of it.
pub const UNWRITTEN_PIXEL: u32 = 0x5a5a_5a5a;

/// What the GPU side needs from a job: places, inputs, one ISPA slot per draw, linear target, optional reload info.
#[derive(Clone, Debug)]
pub struct Layout {
    pub places: IosPlaces,
    pub inputs: IosInputs,
    pub ispa: Vec<(u64, u32)>,
    pub linear: bool,
    pub load: Option<IosLoad>,
}

/// A base job: the snapshot our blocks are written over, its size and draw slots.
#[derive(Clone, Debug)]
pub struct IosBase {
    pub snap: Snapshot,
    pub size: (u32, u32),
    pub linear: bool,
    pub target_va: u64,
    pub places: IosPlaces,
    /// Draw-state ISPA slots (va); the words are read from `snap`.
    pub ispa_slots: Vec<u64>,
    /// Set only when the job's data is the base's own (a replay of the base's draw); otherwise kicks are refused.
    pub base_data_is_the_jobs: bool,
    /// Dry-run only (`NoKick`): allow arbitrary target `(w, h)` through `layout` (`vcown::place` + `ios_pass`).
    pub allow_any_size: bool,
    /// Optional vendor reload USC program (for c0 LoadOp::Load passes when `places.target_state` is also set).
    pub reload_prog: Option<[u32; RELOAD_PROG_WORDS]>,
}

fn word(s: &Snapshot, va: u64, n: usize) -> Result<Vec<u32>, String> {
    let (i, at) = s.find(va, n).ok_or_else(|| format!("base: {n} words at {va:#x} not in a buffer"))?;
    Ok(s.bufs[i].words[at..at + n].to_vec())
}

impl IosBase {
    /// The pm4 rawtex input in `dir` (tri.cmd + tri_va.bin), plus optional `reload.bin` (40 bytes = 10 u32s).
    pub fn load_pm4(dir: &std::path::Path) -> Result<IosBase, String> {
        let snap = Snapshot::load_tri(dir)?;
        let mut places = IosPlaces::rawtex_pm4();
        let mut reload_prog = None;
        if let Ok(bytes) = std::fs::read(dir.join("reload.bin")) {
            if bytes.len() == 4 * RELOAD_PROG_WORDS {
                let mut w = [0u32; RELOAD_PROG_WORDS];
                for (i, ch) in bytes.chunks_exact(4).enumerate() {
                    w[i] = u32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]);
                }
                if snap.find(0xf0_4001_1000, 8).is_some() {
                    places.target_state = Some(0xf0_4001_1000);
                    reload_prog = Some(w);
                }
            }
        }
        let b = IosBase { snap, size: (32, 32), linear: true, target_va: PM4_TARGET_VA, places,
            ispa_slots: vec![PM4_ISPA_VA], base_data_is_the_jobs: false, allow_any_size: false, reload_prog };
        b.inputs()?;
        b.ispa()?;
        Ok(b)
    }

    /// The 37 input words, read from the base at its places.
    pub fn inputs(&self) -> Result<IosInputs, String> {
        let p = &self.places;
        let arr = |va, n| word(&self.snap, va, n);
        Ok(IosInputs {
            clear_prog: arr(p.clear_prog, 12)?.try_into().unwrap(),
            bg2_prog: arr(p.bg2_prog, 18)?.try_into().unwrap(),
            dout_u_prog: arr(p.dout_u_prog, 7)?.try_into().unwrap(),
        })
    }

    /// Each slot with its word without the blend bit (ios_pass ORs bit 25 back).
    pub fn ispa(&self) -> Result<Vec<(u64, u32)>, String> {
        self.ispa_slots.iter().map(|&va| Ok((va, word(&self.snap, va, 1)?[0] & !(1 << 25)))).collect()
    }

    /// The layout of `job` in this base, or why not.
    pub fn layout(&self, job: &IosJob) -> Result<Layout, String> {
        let (w, h) = (job.target.width as u32, job.target.height as u32);
        if !self.allow_any_size && (w, h) != self.size {
            return Err(format!("target {w}x{h}: the only iOS-layout base measured (pm4) is {}x{}", self.size.0, self.size.1));
        }
        if job.draws.is_empty() {
            return Err("0 draws in job".into());
        }
        let load = match (self.reload_prog, self.places.target_state) {
            (Some(reload), Some(target_state_va)) => {
                let state: [u32; 8] = word(&self.snap, target_state_va, 8)?.try_into().unwrap();
                Some(IosLoad { reload, target_state_va, state })
            }
            _ => None,
        };
        Ok(Layout { places: self.places, inputs: self.inputs()?, ispa: self.ispa()?, linear: self.linear, load })
    }

    /// The base with `blocks` written in: every block must lie inside a buffer of the base and Compiler blocks may
    /// not overlap any other block. Returns (snapshot, words written, words changed).
    pub fn assemble(&self, blocks: &[IosBlock]) -> Result<(Snapshot, usize, usize), String> {
        assemble_on(&self.snap, blocks)
    }

}

/// `blocks` written into a copy of `snap` (see [`IosBase::assemble`]).
pub fn assemble_on(snap: &Snapshot, blocks: &[IosBlock]) -> Result<(Snapshot, usize, usize), String> {
    let mut s = snap.clone();
    assemble_in(&mut s, blocks).map(|(n, changed)| (s, n, changed))
}

/// [`assemble_on`] in place. After an error some of the blocks may be written.
pub fn assemble_in(s: &mut Snapshot, blocks: &[IosBlock]) -> Result<(usize, usize), String> {
    {
        let span = |b: &IosBlock| (b.va, b.va + 4 * b.words.len() as u64);
        for (i, a) in blocks.iter().enumerate() {
            for b in &blocks[i + 1..] {
                let ((a0, a1), (b0, b1)) = (span(a), span(b));
                if a0 < b1 && b0 < a1 {
                    return Err(format!("{} at {a0:#x} overlaps {} at {b0:#x}", a.name, b.name));
                }
            }
        }
        let (mut n, mut changed) = (0, 0);
        for b in blocks {
            let (i, at) = s.find(b.va, b.words.len())
                .ok_or_else(|| format!("{} ({} words at {:#x}) is outside the base's buffers", b.name, b.words.len(), b.va))?;
            for (k, w) in b.words.iter().enumerate() {
                let x = &mut s.bufs[i].words[at + k];
                changed += (*x != *w) as usize;
                *x = *w;
            }
            n += b.words.len();
            crate::uipool::wrote(b.va, b.words.len());
        }
        Ok((n, changed))
    }
}

impl IosBase {
    /// Why a kick of `job` is refused, if it is.
    pub fn data_refusal(&self, job: &IosJob) -> Option<String> {
        if self.base_data_is_the_jobs {
            return None;
        }
        let d = job.draws.iter().map(|d| d.vertex_buffers.len() + d.fragment_buffers.len() + d.fragment_textures.len()).sum::<usize>();
        Some(format!("the job's data ({} index list(s), {d} buffer/texture bindings) is not placed: where the vendor programs' \
            PDS DMAs read vertex/fragment buffers and textures is not measured; the base's would be drawn", job.draws.len()))
    }
}

/// Set once per-submit lines are too many (replace mode).
pub static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `eprintln!` until [`QUIET`].
macro_rules! klog {
    ($($t:tt)*) => { if !$crate::iosgpu::QUIET.load(std::sync::atomic::Ordering::Relaxed) { eprintln!($($t)*) } };
}
pub(crate) use klog;

#[cfg(feature = "hybrid")]
pub use gpu::*;

#[cfg(feature = "hybrid")]
mod gpu {
    use super::*;
    use crate::hybrid::{IosGpu, IosLayout, Kicked, Step, VendorPrograms};
    use crate::pvrexec::{ExecError, PvrExecutor, Replay};
    use crate::sync::{FenceWait, GpuFence};
    use reims_vgpu_vulkan::offload::Pixels;
    use smelt_cmd::Desc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Guest texture import VA (well above `RELOCATED_TARGET_VA` 0x80_0200_0000 + 5.4 MB).
    pub const GUEST_TEX_VA: u64 = 0x80_0400_0000;

    /// pm4's own target state, which `ReplayKicker::patch` looks for in every buffer and writes the target's over.
    const TARGET_STATE_PAT: [u32; 4] = [0xf806_221c, 0x0000_7c00, 0x0036_f000, 0x4007_c080];

    /// `snap` with `changes` written in; None where it has them already.
    fn with_changes(snap: &Snapshot, changes: &[(u64, Vec<u32>)]) -> Result<Option<Snapshot>, String> {
        let at = |va: u64, n| snap.find(va, n).ok_or_else(|| format!("screen: {n} words at {va:#x} not in the job"));
        let mut out: Option<Snapshot> = None;
        for (va, w) in changes {
            let (i, k) = at(*va, w.len())?;
            if snap.bufs[i].words[k..k + w.len()] != **w {
                out.get_or_insert_with(|| snap.clone()).bufs[i].words[k..k + w.len()].copy_from_slice(w);
            }
        }
        Ok(out)
    }

    /// Submits an assembled snapshot. `picture` gives c0 (BGRA8 rows) after the fence.
    pub trait Kicker: Send {
        fn kick(&mut self, snap: &Snapshot, textures: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<Kicked, Step>;
        /// The c0 format (raw `MTLPixelFormat`) of the pass the next kick draws. Fakes ignore it.
        fn set_format(&mut self, _mtl: u64) -> Result<(), Step> {
            Ok(())
        }
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step>;
        fn poison_keep(&self);
        fn hung(&self) -> bool;
    }

    /// A fence whose outcome is already known (a synchronous kick).
    pub struct Decided(pub FenceWait);
    impl GpuFence for Decided {
        /// `run_replay` timed the GPU itself, under the same 5 ms / 20 ms limits.
        fn decided(&self) -> bool {
            true
        }
        fn wait(&self, _: Duration) -> FenceWait {
            self.0
        }
    }

    /// `PvrExecutor::run_replay`: the base's Desc (must put the target at the base's target address) and replay
    /// parts (TA, GPU-only buffers, texture state) are the caller's, prepared from the same base.
    pub struct ReplayKicker {
        pub exec: Arc<PvrExecutor>,
        pub desc: Desc,
        pub replay: Replay,
        pub raw_pm4: Option<Snapshot>,
        /// The picture's size: the viewport and scissor. The target may be wider (a screen buffer's stride).
        view: (u32, u32),
        /// The next kick's target is this dma-buf, not the executor's region.
        screen: Option<i32>,
        /// The job the executor's session holds, after a screen frame that went well.
        loaded: Option<Loaded>,
        /// Screen frames made from the one before.
        pub reused: u64,
    }

    /// The last screen frame's job as submitted.
    struct Loaded {
        /// What it was made from (`screen::Job::snap`, by identity) and the kicker's Desc then (format, row length, address).
        base: Arc<Snapshot>,
        asked: Desc,
        /// Where its changes lay: another frame's must cover the same words.
        at: Vec<(u64, usize)>,
        /// The patched job's Desc, and its parts without the buffers.
        desc: Desc,
        parts: Snapshot,
    }

    /// Whether `patch` gives the same words before and after `changes`: it reads and writes the 0x80, 0xe0 and 0xeb addresses,
    /// and in the 0xf0 heap (the image entries) only what matches [`TARGET_STATE_PAT`], so an entry that neither holds it nor can
    /// be the start or end of it takes no part.
    pub(crate) fn apart_from_patch(changes: &[(u64, Vec<u32>)]) -> bool {
        let p = TARGET_STATE_PAT;
        let part = |w: &[u32]| w.len() < 4 || w.windows(4).any(|x| *x == p) || (1..4).any(|k| w[..k] == p[4 - k..] || w[w.len() - k..] == p[..k]);
        !changes.is_empty() && changes.iter().all(|(va, w)| va >> 32 == 0xf0 && !part(w))
    }

    /// The first multiple of 16 MiB from `from` on with `size` bytes that no buffer of `snap` and none of the places of
    /// `guest_tex` lies in: for the buffers a job has only because its base has them.
    pub(crate) fn clear_of(snap: &Snapshot, from: u64, size: u64) -> Option<u64> {
        const STEP: u64 = 0x100_0000;
        let taken = |at: u64| crate::guest_tex::PLACES.start < at + size && at < crate::guest_tex::PLACES.end
            || snap.bufs.iter().any(|b| b.va < at + size && at < b.va + 4 * b.words.len() as u64);
        (from.next_multiple_of(STEP)..smelt_kmd::import::GUEST_WINDOW.0).step_by(STEP as usize).find(|&at| !taken(at))
    }

    impl ReplayKicker {
        pub fn target_va_for(base: &IosBase) -> u64 {
            if base.size == (32, 32) { base.target_va } else { RELOCATED_TARGET_VA }
        }

        pub fn new(exec: Arc<PvrExecutor>, desc: Desc, replay: Replay, base: &IosBase) -> Result<ReplayKicker, String> {
            let expected_va = Self::target_va_for(base);
            if desc.layout.image != expected_va || !desc.target.linear() {
                return Err(format!("Desc target {:#x} (linear {}): expected {:#x} linear", desc.layout.image, desc.target.linear(), expected_va));
            }
            let view = (desc.target.width, desc.target.height);
            Ok(ReplayKicker { exec, desc, replay, raw_pm4: None, view, screen: None, loaded: None, reused: 0 })
        }

        /// The next kicks draw into the linear dma-buf `fd`, `stride` pixels a row. The target is as wide as the row, the
        /// picture only `size`, so every row length in the job follows from the target's width as it always has.
        pub fn set_screen(&mut self, fd: i32, size: (u32, u32), stride: u32) -> Result<(), Step> {
            if size != self.view || stride < size.0 || stride > size.0.next_multiple_of(64) + 64 {
                return Err(Step::Refuse(format!("screen buffer {}x{} stride {stride}: the picture is {}x{}", size.0, size.1, self.view.0, self.view.1)));
            }
            if self.desc.target.width != stride {
                let image = self.desc.layout.image;
                let mut t = self.desc.target;
                t.width = stride;
                self.desc = Desc::new(t);
                self.desc.layout.image = image;
                // `check` refuses linear widths no capture has because of the partial-render program's USC words. This job has
                // that program from `ios_pass`, not from the target; what it takes from the target are the width fields of
                // `build::d3` and `build::target_state`, exact on every captured width (32 to 1080)
                // (test `a_target_as_wide_as_a_screen_row_changes_only_its_width`).
                self.desc.force = true;
            }
            self.screen = Some(fd);
            Ok(())
        }

        /// Builds a `ReplayKicker` for pm4's linear BGRA8 target (`SMELT_HYBRID_KICK=1` in Shadow mode).
        /// Relocates `desc.layout.image` to `RELOCATED_TARGET_VA` when `base.size != (32, 32)` so larger targets
        /// do not overlap pm4's `snap.buf[7..13]` (`0x8000370000..0x80003b7000`).
        #[cfg(any(target_os = "linux", target_os = "android"))]
        pub fn for_pm4(dir: &std::path::Path, base: &IosBase) -> Result<ReplayKicker, String> {
            use smelt_cmd::desc::{Format, Target, Tiling};
            unsafe extern "C" {
                fn mmap(addr: *mut std::ffi::c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut std::ffi::c_void;
                fn munmap(addr: *mut std::ffi::c_void, len: usize) -> i32;
            }
            const PROT_RW: i32 = 1 | 2;
            const MAP_PRIVATE_ANON: i32 = 0x02 | 0x20;
            let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
            desc.layout.image = Self::target_va_for(base);
            let len = (desc.layout.image_size as usize).max(4096);
            #[cfg(feature = "ui")]
            let len = len.max(crate::uishared::room()).max(crate::uipass::ROOM);
            let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_RW, MAP_PRIVATE_ANON, -1, 0) };
            if ptr == !0usize as *mut std::ffi::c_void {
                return Err(format!("mmap({len}) failed: {}", std::io::Error::last_os_error()));
            }
            // A pattern, not zeros: a pixel the GPU never wrote must not look like black (shadow97).
            unsafe { std::ptr::write_bytes(ptr as *mut u8, UNWRITTEN, len) };
            let addr = ptr as usize;
            let region = unsafe {
                crate::pvrexec::HostRegion::new(ptr as *mut u8, len, Some(Box::new(move || {
                    let _ = munmap(addr as *mut std::ffi::c_void, len);
                })))
            };
            let transport = Box::new(|| {
                smelt_kmd::transport::Ioctl::open()
                    .map(|t| Box::new(t) as Box<dyn smelt_kmd::Transport>)
                    .map_err(|e| format!("Ioctl::open: {e:?}"))
            });
            let exec = Arc::new(PvrExecutor::new(transport, dir.to_path_buf(), crate::pvrexec::KnownShaders::default(), region));
            let mut kicker = ReplayKicker::new(exec, desc, Replay::default(), base)?;
            if std::env::var("SMELT_KICK_PM4_32").map(|v| v == "1").unwrap_or(false) {
                kicker.raw_pm4 = Some(base.snap.clone());
            }
            Ok(kicker)
        }

        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        pub fn for_pm4(_dir: &std::path::Path, _base: &IosBase) -> Result<ReplayKicker, String> {
            Err("ReplayKicker::for_pm4 requires Linux/Android".into())
        }
    }

    impl ReplayKicker {
        /// The job `snap` is submitted as (None: as it is) and its Desc: a function of `snap`, the kicker's Desc and view, and the
        /// process's `SMELT_KICK_*` settings.
        pub(crate) fn patch(&self, snap: &Snapshot) -> (Desc, Option<Snapshot>) {
            self.patch_for(snap, true)
        }

        /// A job of `uipass::build` with the target's words in it: as [`patch`](Self::patch), but the stream, the draws' constants and the
        /// state record are the job's own and stay. `load`: the pass loads the target.
        pub fn finish(&self, snap: &Snapshot, load: bool) -> Result<(Desc, Snapshot), Step> {
            self.finish_as(crate::uipass::TARGET, snap, load)
        }

        /// [`finish`](Self::finish) for a job built for a target of `size`, the kicker's own.
        pub(crate) fn finish_as(&self, size: (u32, u32), snap: &Snapshot, load: bool) -> Result<(Desc, Snapshot), Step> {
            if self.view != (self.desc.target.width, self.desc.target.height) || self.view != size || self.screen.is_some() {
                return Err(Step::Refuse(format!("ui-target: the kicker draws {:?}", self.view)));
            }
            // The switches of the single draw's experiments leave out words this job needs.
            for (k, v) in [("SMELT_KICK_SR", "0"), ("SMELT_KICK_SKIP_D3_PATCH", "1"), ("SMELT_KICK_SKIP_TS_PATCH", "1"), ("SMELT_KICK_GREEN", "1"), ("SMELT_KICK_PM4_32", "1")] {
                if std::env::var(k).is_ok_and(|x| x == v) {
                    return Err(Step::Refuse(format!("ui-switch: {k}={v} is set")));
                }
            }
            let (mut desc, s) = self.patch_for(snap, false);
            let mut s = s.ok_or_else(|| Step::Refuse("ui-target: nothing to patch".into()))?;
            [desc.layout.geom_a, desc.layout.geom_b] = crate::kickopts::table(&mut s).map_err(Step::Refuse)?;
            if load {
                crate::uipass::load_state(&mut s, &smelt_cmd::build::target_state(&desc).words).map_err(Step::Refuse)?;
            }
            Ok((desc, s))
        }

        /// The target's first `n` bytes, after a kick.
        pub fn picture(&self, n: usize) -> Result<Vec<u8>, String> {
            self.exec.target_bytes(n).map_err(|e| format!("{e:?}"))
        }

        /// Submits a finished job ([`finish`](Self::finish), checked by `uipass::check`). `before`: the target's earlier rows (`row` bytes each)
        /// for a pass that loads them.
        pub fn kick_finished(&mut self, desc: &Desc, job: &Snapshot, before: Option<(&[u8], usize)>) -> Result<Kicked, Step> {
            let start = Instant::now();
            if crate::uisession::on() {
                let r = self.exec.run_ui(desc, job, UNWRITTEN, before.map(|(rows, row)| (rows, row, desc.target.row_pitch() as usize)));
                return self.answer(r, start, Instant::now());
            }
            self.exec.fill_target(UNWRITTEN).map_err(|e| Step::Fault(format!("{e:?}")))?;
            if let Some((rows, row)) = before {
                self.exec.write_target(rows, row, desc.target.row_pitch() as usize).map_err(|e| Step::Refuse(format!("ui-load: {e:?}")))?;
            }
            crate::uisession::lap("fill");
            let r = self.exec.run_replay(desc, job, &self.replay, &[]);
            crate::uisession::lap("close");
            self.answer(r, start, Instant::now())
        }

        /// A kicker for a target in rows of `size` and `format` where this one's lies.
        pub(crate) fn on(&self, size: (u32, u32), format: smelt_cmd::desc::Format) -> ReplayKicker {
            let mut d = Desc::new(smelt_cmd::desc::Target { width: size.0, height: size.1, tiling: smelt_cmd::desc::Tiling::Linear, format });
            d.layout.image = self.desc.layout.image;
            // As in `set_screen`: `check` asks for a captured size because of the partial-render program, which here is `ios_pass`'s.
            d.force = size != crate::uipass::TARGET || format == smelt_cmd::desc::Format::Rgba16f;
            self.beside(d)
        }

        /// A kicker for another target on the same executor: a hang or a refused import of either ends both.
        pub(crate) fn beside(&self, desc: Desc) -> ReplayKicker {
            let view = (desc.target.width, desc.target.height);
            ReplayKicker { exec: self.exec.clone(), desc, replay: self.replay.clone(), raw_pm4: None, view, screen: None, loaded: None, reused: 0 }
        }

        /// [`kick_finished`](Self::kick_finished) with `textures` mapped beside the job and `ta` as its TA command. `into`: the target is this
        /// dma-buf, which the CPU does not touch, and not the executor's region. `ask` is asked right before the kick. [`Step::Refuse`]: nothing was
        /// sent, and the next job may be; anything else is the end.
        #[allow(clippy::too_many_arguments)]
        pub(crate) fn kick_beside(&mut self, desc: &Desc, job: &Snapshot, ta: Vec<u32>, textures: &[(u64, Arc<crate::pvrexec::HostRegion>)],
            texels: &[crate::uisession::Texels], into: Option<i32>, landing: Option<&crate::uisession::Landing>, before: Option<(&[u8], usize)>, ask: Option<&crate::uisession::Ask>) -> Result<Kicked, Step> {
            let start = Instant::now();
            let unsent = |r: Result<crate::pvrexec::Timing, ExecError>| match r {
                Err(e) if e.unsent() => Err(Step::Refuse(match e { ExecError::Late(why) | ExecError::Overlap(why) => why, e => format!("{e:?}") })),
                r => Ok(r),
            };
            if crate::uisession::on() {
                // What another driver's memory holds before the job is its maker's affair.
                let own = into.is_none() && landing.is_none();
                let fill = own.then_some(UNWRITTEN);
                let before = before.filter(|_| own).map(|(rows, row)| (rows, row, desc.target.bytes_per_pixel() as usize * desc.row_pixels() as usize));
                let r = self.exec.run_ui_beside(desc, job, fill, before, crate::uisession::Beside { ta: &ta, textures, texels, into, landing, ask, pixels: false, ..Default::default() });
                return self.answer(unsent(r)?, start, Instant::now());
            }
            if landing.is_some() {
                return Err(Step::Refuse("ui-session: a landing, and no session".into()));
            }
            if !texels.is_empty() {
                return Err(Step::Refuse("ui-session: texels to keep, and no session".into()));
            }
            if into.is_none() {
                self.exec.fill_target(UNWRITTEN).map_err(|e| Step::Fault(format!("{e:?}")))?;
                if let Some((rows, row)) = before {
                    self.exec.write_target(rows, row, desc.target.bytes_per_pixel() as usize * desc.row_pixels() as usize).map_err(|e| Step::Refuse(format!("ui-load: {e:?}")))?;
                }
            }
            let r = self.exec.run_replay_to(desc, job, &Replay { ta, ..self.replay.clone() }, textures, into, ask);
            self.answer(unsent(r)?, start, Instant::now())
        }

        /// `single`: the job is one draw placed by `vcown::place`, whose stream, constants and state record follow the target too.
        fn patch_for(&self, snap: &Snapshot, single: bool) -> (Desc, Option<Snapshot>) {
            let view = self.view;
            let mut desc = self.desc.clone();
            // pm4's per-render state record is at 0x80_0002_0e00 (TA +0x18/+0x1c), whereas Desc::new defaults to
            // 0x80_0002_0d80 (all zeros in pm4). Copy the base TA's state_record VA so build::ta points at it.
            // Bisect switches for the ~60 ms TA (shadow58/59): SMELT_KICK_SR=0 keeps Desc's 0x80_0002_0d80 record,
            // SMELT_KICK_CONSTS=0 skips the consts tile/viewport patch.
            let env_off = |k: &str| std::env::var(k).map(|v| v == "0").unwrap_or(false);
            let env_on = |k: &str| std::env::var(k).map(|v| v == "1").unwrap_or(false);
            let (use_sr, use_consts) = (!env_off("SMELT_KICK_SR"), !env_off("SMELT_KICK_CONSTS"));
            let (skip_d3, skip_ts) = (env_on("SMELT_KICK_SKIP_D3_PATCH"), env_on("SMELT_KICK_SKIP_TS_PATCH"));
            klog!("smelt-hybrid: replay-kick: state_record_copy={use_sr} consts_patch={use_consts} skip_d3={skip_d3} skip_ts={skip_ts}");
            if let Some(ta) = snap.parts.get("TA").filter(|_| use_sr) {
                if ta.len() > 7 {
                    let sr = ta[6] as u64 | ((ta[7] & 0xff) as u64) << 32;
                    if sr != 0 {
                        desc.layout.state_record = sr;
                    }
                }
            }
            let needs_patch = desc.layout.image != PM4_TARGET_VA
                || desc.target.width != 32
                || desc.target.height != 32;
            let patched = needs_patch.then(|| {
                // Relocate hidden(d) vertex and readback above RELOCATED_TARGET_VA + image_size so they never
                // overlap vendor draw-state buffers (e.g. 0x80_0137_8000) in snap.bufs; keep ta_buf/ta_ctrl/extra.
                // Nor the vendor's pages, wherever this process has them (0x80_032c_5000 in shadow125, which lost its state block
                // to the readback buffer and hung).
                let base_hi = ((desc.layout.image + desc.layout.image_size + 0x00ff_ffff) & !0x00ff_ffff).max(0x80_0300_0000);
                let base_hi = clear_of(snap, base_hi, 0x1000 + desc.layout.readback_size).unwrap_or(base_hi);
                desc.layout.vertex = base_hi;
                desc.layout.readback = base_hi + 0x1000;

                let mut s = snap.clone();
                if desc.layout.image != PM4_TARGET_VA {
                    if let Some((i, at)) = s.find(smelt_cmd::fixed::U_EOR, 2) {
                        let [e0, e1] = smelt_cmd::size::usc_addr_words(desc.layout.image);
                        klog!("smelt-hybrid: kick-eor patched U_EOR {:#x} {:08x} {:08x} -> {:08x} {:08x}",
                            smelt_cmd::fixed::U_EOR, s.bufs[i].words[at], s.bufs[i].words[at + 1], e0, e1);
                        s.bufs[i].words[at] = e0;
                        s.bufs[i].words[at + 1] = e1;
                    } else {
                        klog!("smelt-hybrid: kick-eor U_EOR {:#x} NOT FOUND in snap", smelt_cmd::fixed::U_EOR);
                    }
                    if !skip_ts {
                        let ts = smelt_cmd::build::target_state(&desc);
                        let pat = TARGET_STATE_PAT;
                        let mut patched_ts = 0usize;
                        for b in &mut s.bufs {
                            for idx in 0..b.words.len().saturating_sub(3) {
                                if b.words[idx..idx + 4] == pat {
                                    let va = b.va + (idx as u64) * 4;
                                    klog!("smelt-hybrid: kick-target-state patched va={va:#x} old={:08x?} -> new={:08x?}",
                                        &b.words[idx..idx + 4], &ts.words[..4]);
                                    let n = (b.words.len() - idx).min(ts.words.len()).min(8);
                                    b.words[idx..idx + n].copy_from_slice(&ts.words[..n]);
                                    patched_ts += 1;
                                }
                            }
                        }
                        if patched_ts == 0 {
                            klog!("smelt-hybrid: kick-target-state pattern NOT FOUND in snap.bufs");
                        }
                    }
                }
                if let Some((i, at)) = s.find(0x80_0039_71d0, 4) {
                    let old = s.bufs[i].words[at..at + 4].to_vec();
                    let green = std::env::var("SMELT_KICK_GREEN").map(|v| v == "1").unwrap_or(false);
                    if green {
                        s.bufs[i].words[at] = 0xff00_ff00;
                    }
                    klog!("smelt-hybrid: kick-clear 0x80003971d0 old={old:08x?} green={green}");
                }
                if let Some((i, at)) = s.find(0xeb_0000_2000, 14).filter(|_| single) {
                    let w = &mut s.bufs[i].words[at..at + 14];
                    if w[7] == 0x0900_0000 && w[11] == 0x0900_0000 {
                        let ww = view.0 << 16;
                        let hh = view.1 << 16;
                        // The viewport rectangle of a y-flipped draw ends at 2 H (live: 16 -> 0x20, 1740 -> 0xd98; shadow101).
                        let flipped = w[9] != 0 && w[13] == 2 * w[9];
                        w[8] = ww;
                        w[9] = hh;
                        w[12] = ww;
                        w[13] = if flipped { 2 * hh } else { hh };
                    }
                }
                // Derive the active draw's consts base from VDM+0x48 (shifted << 2, minus 0x120).
                let active_consts_base = s.find(0xeb_0000_2000, 19).filter(|_| single).map(|(i, at)| {
                    0x80_0000_0000 | (((s.bufs[i].words[at + 18] as u64) << 2).saturating_sub(0x120))
                });
                // Patch the active consts buffer tile counts (+0x138/+0x13c, +0x1a4) and viewport (+0x140..+0x14c)
                // from 32x32 (1x1 tiles) to desc.target's dimensions, and point state_record at active_consts_base.
                if let Some(cb) = active_consts_base {
                    if let Some((i, at)) = s.find(desc.layout.state_record, 4).filter(|_| use_sr) {
                        let w = &mut s.bufs[i].words[at..at + 4];
                        w[0] = ((cb + 0x1b0) >> 3) as u32;
                        w[2] = (cb + 0x1c0) as u32;
                        klog!("smelt-hybrid: kick-sr patched -> cb={cb:#x} sr0={:#x} sr2={:#x}", w[0], w[2]);
                    }
                    if let Some((i, at)) = s.find(cb + 0x120, 0x90 / 4).filter(|_| use_consts) {
                        let (tx, ty) = desc.target.tiles();
                        let w = &mut s.bufs[i].words[at..at + 0x90 / 4];
                        klog!("smelt-hybrid: kick-consts patched cb={cb:#x} old=({:#x}, {:#x}, {:#x}) -> tx={tx} ty={ty}",
                            w[0x18 / 4], w[0x1c / 4], w[0x84 / 4]);
                        w[0x18 / 4] = 0x8000_0000 | (tx - 1);
                        w[0x1c / 4] = ty - 1;
                        let hw = (view.0 as f32 / 2.0).to_bits();
                        let hh = (view.1 as f32 / 2.0).to_bits();
                        w[0x20 / 4] = hw;
                        w[0x24 / 4] = hw;
                        w[0x28 / 4] = hh;
                        // The y scale keeps the draw's sign (live 780x1740: 44598000 c4598000).
                        w[0x2c / 4] = hh | (w[0x2c / 4] & 0x8000_0000);
                        w[0x84 / 4] = (ty - 1) | ((tx - 1) << 18);
                    } else if use_consts {
                        klog!("smelt-hybrid: kick-consts NOT FOUND cb={cb:#x} (+0x120={:#x})", cb + 0x120);
                    }
                }
                if !skip_d3 {
                    if let Some(d3) = s.parts.get_mut("3D") {
                        let built = smelt_cmd::build::d3(&desc);
                        let bw = &built.words;
                        for off in [0x68, 0x6c, 0x74, 0x78, 0x7c, 0x80, 0x84, 0x88, 0x90, 0x94, 0xf8, 0xfc, 0x100, 0x104, 0x10c] {
                            let idx = off / 4;
                            if idx < d3.len() && idx < bw.len() {
                                d3[idx] = bw[idx];
                            }
                        }
                    }
                }
                s
            });
            (desc, patched)
        }

        /// The whole way: patches `snap` and submits it. Also gives the patched job's Desc and parts.
        fn kick_full(&mut self, snap: &Snapshot, textures: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<(Kicked, Desc, Snapshot), Step> {
            let kick_start = Instant::now();
            self.loaded = None;
            if let Some(mut pm4_snap) = self.raw_pm4.take() {
                let is_780 = std::env::var("SMELT_KICK_PM4_780").map(|v| v == "1").unwrap_or(false);
                let (w, h) = if is_780 { (780u32, 1740u32) } else { (32u32, 32u32) };
                let mut d32 = smelt_cmd::desc::Desc::new(smelt_cmd::desc::Target {
                    width: w,
                    height: h,
                    tiling: smelt_cmd::desc::Tiling::Linear,
                    format: smelt_cmd::desc::Format::Bgra8,
                });
                let do_reloc = is_780 || std::env::var("SMELT_KICK_PM4_32_RELOC").map(|v| v == "1").unwrap_or(false);
                if do_reloc {
                    d32.layout.image = RELOCATED_TARGET_VA;
                    if is_780 {
                        let base_hi = ((d32.layout.image + d32.layout.image_size + 0x00ff_ffff) & !0x00ff_ffff).max(0x80_0300_0000);
                        d32.layout.vertex = base_hi;
                        d32.layout.readback = base_hi + 0x1000;
                    }
                    if let Some((i, at)) = pm4_snap.find(smelt_cmd::fixed::U_EOR, 2) {
                        let [e0, e1] = smelt_cmd::size::usc_addr_words(d32.layout.image);
                        pm4_snap.bufs[i].words[at] = e0;
                        pm4_snap.bufs[i].words[at + 1] = e1;
                    }
                    let ts = smelt_cmd::build::target_state(&d32);
                    let pat = TARGET_STATE_PAT;
                    for b in &mut pm4_snap.bufs {
                        for idx in 0..b.words.len().saturating_sub(3) {
                            if b.words[idx..idx + 4] == pat {
                                let n = (b.words.len() - idx).min(ts.words.len()).min(8);
                                b.words[idx..idx + n].copy_from_slice(&ts.words[..n]);
                            }
                        }
                    }
                }
                let replay32 = Replay {
                    ta: pm4_snap.parts.get("TA").cloned().unwrap_or_default(),
                    ..Replay::default()
                };
                unsafe extern "C" {
                    fn fork() -> i32;
                    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
                    fn _exit(status: i32) -> !;
                }
                let pid = unsafe { fork() };
                if pid == 0 {
                    let r32 = self.exec.run_replay(&d32, &pm4_snap, &replay32, &[]);
                    let nbytes = (w as usize) * (h as usize) * 4;
                    let px32 = self.exec.target_bytes(nbytes).unwrap_or_default();
                    let nz32 = px32.iter().filter(|&&b| b != 0).count();
                    klog!("smelt-hybrid: pm4-{}x{}-fork: res={r32:?} nonzero_bytes={nz32} first8={:02x?}", w, h, &px32[..px32.len().min(8)]);
                    unsafe { _exit(0) };
                } else if pid > 0 {
                    let mut st = 0i32;
                    unsafe { waitpid(pid, &mut st, 0) };
                }
                return Err(Step::Refuse("pm4-32x32 baseline done".into()));
            }
            // Each submit starts from the pattern, so `picture` sees this one's pixels only.
            if self.screen.is_none() {
                self.exec.fill_target(UNWRITTEN).map_err(|e| Step::Fault(format!("{e:?}")))?;
            }
            let (desc, patched) = self.patch(snap);
            let snap_ref = patched.as_ref().unwrap_or(snap);
            // SMELT_KICK_DUMP=dir: the job as submitted, in pm4's file format, to compare off the phone.
            if let Some(dir) = std::env::var_os("SMELT_KICK_DUMP").filter(|d| !d.is_empty()) {
                static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let d = std::path::Path::new(&dir).join(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string());
                klog!("smelt-hybrid: kick-dump {d:?}: {:?}", snap_ref.save_tri(&d));
            }
            if let Some((bi, at)) = snap_ref.find(0xeb_0000_2000, 34) {
                klog!("smelt-hybrid: kick-vdm: {:08x?}", &snap_ref.bufs[bi].words[at..at + 34]);
            }
            if let Some((bi, at)) = snap_ref.find(0x80_0039_7000, 0x1b0 / 4) {
                klog!("smelt-hybrid: kick-consts+120: {:08x?}", &snap_ref.bufs[bi].words[at + 0x120 / 4..at + 0x1b0 / 4]);
            }
            if let Some(d3) = snap_ref.parts.get("3D") {
                if d3.len() > 0x1e8 / 4 {
                    klog!(
                        "smelt-hybrid: kick-d3: rd={:#x} bg=({:#x},{:#x},{:#x}) eot=({:#x},{:#x},{:#x}) f8={:#x} h16={:#x} w16={:#x} row={:#x}",
                        d3[0x54 / 4],
                        d3[0x1c8 / 4], d3[0x1cc / 4], d3[0x1d0 / 4],
                        d3[0x1e0 / 4], d3[0x1e4 / 4], d3[0x1e8 / 4],
                        d3[0xf8 / 4], d3[0x100 / 4], d3[0x104 / 4], d3[0x10c / 4],
                    );
                }
            }
            let before = Instant::now();
            let r = match self.screen {
                Some(fd) => self.exec.run_screen(&desc, snap_ref, textures, fd),
                None => self.exec.run_replay(&desc, snap_ref, &self.replay, textures),
            };
            let kicked = Instant::now();
            klog!("smelt-hybrid: times: patch {} us, run_replay {} us", (before - kick_start).as_micros(), (kicked - before).as_micros());
            let parts = Snapshot { parts: snap_ref.parts.clone(), bufs: Vec::new() };
            self.answer(r, kick_start, kicked).map(|k| (k, desc, parts))
        }

        /// One frame into the buffer [`ReplayKicker::set_screen`] named. A frame that shares its `snap` with the one before it, for
        /// the same target, is that job with this one's changes written in.
        pub fn kick_screen(&mut self, job: &crate::screen::Job) -> Result<Kicked, Step> {
            let start = Instant::now();
            let reuse = crate::screen::reuse() && apart_from_patch(&job.changes);
            let loaded = self.loaded.take().filter(|l| reuse && Arc::ptr_eq(&l.base, &job.snap) && l.asked == self.desc
                && l.at.iter().copied().eq(job.changes.iter().map(|c| (c.0, c.1.len()))));
            let (k, l) = match loaded {
                Some(l) => {
                    let before = Instant::now();
                    let r = match self.screen {
                        Some(fd) => self.exec.run_screen_with_changes(&l.desc, &l.parts, &job.changes, &job.textures, fd).transpose(),
                        None => None,
                    };
                    match r {
                        Some(r) => {
                            let kicked = Instant::now();
                            self.reused += 1;
                            klog!("smelt-hybrid: times: patch {} us, run_replay {} us (job kept)", (before - start).as_micros(), (kicked - before).as_micros());
                            (self.answer(r, start, kicked)?, Some(l))
                        }
                        None => self.kick_first(job, reuse)?,
                    }
                }
                None => self.kick_first(job, reuse)?,
            };
            if matches!(k.fence.wait(Duration::ZERO), FenceWait::Signalled) {
                self.loaded = l;
            }
            Ok(k)
        }

        /// A frame's whole job, and what the next can start from.
        fn kick_first(&mut self, job: &crate::screen::Job, reuse: bool) -> Result<(Kicked, Option<Loaded>), Step> {
            let changed = with_changes(&job.snap, &job.changes).map_err(Step::Refuse)?;
            let (k, desc, parts) = self.kick_full(changed.as_ref().unwrap_or(&job.snap), &job.textures)?;
            // `patch` also writes at the state record's address, which the job's own words give.
            let l = (reuse && desc.layout.state_record >> 32 != 0xf0).then(|| Loaded { base: job.snap.clone(), asked: self.desc.clone(),
                at: job.changes.iter().map(|c| (c.0, c.1.len())).collect(), desc, parts });
            Ok((k, l))
        }

        /// A submit's result as the kick's answer.
        fn answer(&self, r: Result<crate::pvrexec::Timing, ExecError>, kick_start: Instant, kicked: Instant) -> Result<Kicked, Step> {
            let target_va = self.desc.layout.image;
            let size = (self.desc.target.width, self.desc.target.height);
            let (fence, kick_start) = match r {
                Ok(t) => {
                    PvrExecutor::note_late(&t);
                    klog!(
                        "smelt-hybrid: replay-kick: ok kick_us={} ta_us={} d3_us={} woke_us={} target_va={:#x} size={}x{}",
                        t.kick_us, t.ta_us, t.d3_us, t.woke_us, target_va, size.0, size.1,
                    );
                    (FenceWait::Signalled, kicked.checked_sub(Duration::from_micros(t.d3_us)).unwrap_or(kick_start))
                }
                Err(ExecError::Hang { what, after_us, timed_out, timing, picture_read }) => {
                    if picture_read {
                        let sm0 = self.exec.target_bytes(8).unwrap_or_default();
                        eprintln!(
                            "smelt-hybrid: replay-kick: hang what={what} after_us={after_us} timed_out={timed_out} kick_us={} ta_us={} d3_us={} woke_us={} picture_read={picture_read} sm0={sm0:02x?} target_va={:#x} size={}x{}",
                            timing.kick_us, timing.ta_us, timing.d3_us, timing.woke_us, target_va, size.0, size.1,
                        );
                    } else {
                        eprintln!(
                            "smelt-hybrid: replay-kick: hang what={what} after_us={after_us} timed_out={timed_out} kick_us={} ta_us={} d3_us={} woke_us={} picture_read={picture_read} target_va={:#x} size={}x{}",
                            timing.kick_us, timing.ta_us, timing.d3_us, timing.woke_us, target_va, size.0, size.1,
                        );
                    }
                    (if timed_out { FenceWait::TimedOut } else { FenceWait::Failed }, kick_start)
                }
                // Nothing was sent to the kernel.
                Err(ExecError::Overlap(why)) => {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| eprintln!("smelt-hybrid: session: the job is refused, Vulkan draws: {why}"));
                    return Err(Step::Refuse(why));
                }
                Err(e) => return Err(Step::Fault(format!("kick: {e:?}"))),
            };
            Ok(Kicked { fence: Box::new(Decided(fence)), kick_start, kicked })
        }
    }

    impl Kicker for ReplayKicker {
        /// The two 8-bit orders: the target's image state and 3D +0xf8 are built for it (`build::target_state`, `build::d3`).
        fn set_format(&mut self, mtl: u64) -> Result<(), Step> {
            self.desc.target.format = match mtl {
                70 => smelt_cmd::desc::Format::Rgba8,
                80 => smelt_cmd::desc::Format::Bgra8,
                f => return Err(Step::Refuse(format!("kick target: MTLPixelFormat {f} (RGBA8 70 and BGRA8 80 only)"))),
            };
            Ok(())
        }
        fn kick(&mut self, snap: &Snapshot, textures: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<Kicked, Step> {
            self.kick_full(snap, textures).map(|(k, _, _)| k)
        }
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step> {
            let row = 4 * w as usize;
            let data = self.exec.target_bytes(row * h as usize).map_err(|e| Step::Fault(format!("{e:?}")))?;
            let (mut unwritten, mut zero) = (0usize, 0usize);
            let mut other: Option<(usize, [u8; 4])> = None;
            for (i, p) in data.as_chunks::<4>().0.iter().enumerate() {
                match *p {
                    [UNWRITTEN, UNWRITTEN, UNWRITTEN, UNWRITTEN] => unwritten += 1,
                    [0, 0, 0, 0] => zero += 1,
                    px => { other.get_or_insert((i, px)); }
                }
            }
            if let Some(dir) = std::env::var_os("SMELT_KICK_DUMP").filter(|d| !d.is_empty()) {
                static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let d = std::path::Path::new(&dir).join(N.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string());
                let _ = std::fs::create_dir_all(&d);
                let _ = std::fs::write(d.join(format!("picture-{w}x{h}.raw")), &data);
            }
            if !super::QUIET.load(std::sync::atomic::Ordering::Relaxed) {
                eprintln!("smelt-hybrid: replay-kick: picture {w}x{h} pixels={} unwritten={unwritten} zero={zero} first_other={other:02x?} hash={:016x}", data.len() / 4, {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::hash::DefaultHasher::new();
                    data.hash(&mut h);
                    h.finish()
                });
            }
            // A pixel the GPU never wrote must not reach the screen; shadow mode compares it all the same.
            if unwritten > 0 && std::env::var("SMELT_HYBRID").ok().as_deref() == Some("replace") {
                return Err(Step::Refuse(format!("{unwritten} pixels not written")));
            }
            Ok(Pixels { width: w, height: h, bytes_per_row: row, data })
        }
        fn poison_keep(&self) {
            self.exec.poison_keep();
        }
        fn hung(&self) -> bool {
            self.exec.hung()
        }
    }

    /// Dry-run kicker: lets `IosExec::layout` run (`vcown::place`) without ever touching the GPU.
    pub struct NoKick;
    impl Kicker for NoKick {
        fn kick(&mut self, _: &Snapshot, _: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<Kicked, Step> {
            Err(Step::Refuse("shadow-planned: layout OK; no GPU kick (dry-run)".into()))
        }
        fn picture(&mut self, _: u32, _: u32) -> Result<Pixels, Step> {
            Err(Step::Fault("no GPU kick ran".into()))
        }
        fn poison_keep(&self) {}
        fn hung(&self) -> bool {
            false
        }
    }

    /// Wraps a `Kicker` so at most `shots` GPU submits (one, or `SMELT_KICK_PLAN`'s) can happen in a session.
    pub struct OneShotKicker<K: Kicker> {
        inner: K,
        used: usize,
        shots: usize,
        /// Replace mode: how long submits go on from the first one.
        time: Option<Duration>,
        first: Option<Instant>,
    }

    /// Replace mode's time limit, `SMELT_KICK_FOR_S` (60 s): after it every pass is Vulkan's again.
    pub fn kick_for() -> Duration {
        Duration::from_secs(std::env::var("SMELT_KICK_FOR_S").ok().and_then(|v| v.parse().ok()).unwrap_or(60))
    }

    impl<K: Kicker> OneShotKicker<K> {
        pub fn new(inner: K) -> Self {
            OneShotKicker { inner, used: 0, shots: kick_plan().len(), time: None, first: None }
        }
        /// Any number of submits for `time` from the first.
        pub fn for_a_while(inner: K, time: Duration) -> Self {
            OneShotKicker { inner, used: 0, shots: usize::MAX, time: Some(time), first: None }
        }
    }
    impl<K: Kicker> Kicker for OneShotKicker<K> {
        fn kick(&mut self, snap: &Snapshot, textures: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<Kicked, Step> {
            if self.used >= self.shots {
                return Err(Step::Refuse("single-shot submit already ran".into()));
            }
            let first = *self.first.get_or_insert_with(Instant::now);
            if self.time.is_some_and(|t| first.elapsed() > t) {
                return Err(Step::Refuse("the time for replacing is over".into()));
            }
            self.used += 1;
            if self.used == QUIET_AFTER {
                eprintln!("smelt-hybrid: {QUIET_AFTER} submits: no more lines per submit");
                super::QUIET.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.inner.kick(snap, textures)
        }
        fn set_format(&mut self, mtl: u64) -> Result<(), Step> {
            self.inner.set_format(mtl)
        }
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step> {
            self.inner.picture(w, h)
        }
        fn poison_keep(&self) {
            self.inner.poison_keep();
        }
        fn hung(&self) -> bool {
            self.inner.hung()
        }
    }

    /// The session's submits in order, `SMELT_KICK_PLAN` (at most [`MAX_SHOTS`]): `full` (the placed job), `skip` (without
    /// `ios_pass`'s blocks), `base` (pm4 alone, the control: it must write pixels); `full:30` is 30 of them. One `full` by default.
    pub fn kick_plan() -> Vec<String> {
        parse_plan(&std::env::var("SMELT_KICK_PLAN").unwrap_or_default())
    }

    /// `SMELT_MARK=1`: a green square at the left edge of our picture, drawn on the CPU, so a person can see on the screen
    /// that the frame is Smelt's (it is otherwise the same as Vulkan's).
    fn mark(px: &mut Pixels) {
        for y in 1440..1488usize.min(px.height as usize) {
            for x in 10..58usize.min(px.width as usize) {
                let at = y * px.bytes_per_row + 4 * x;
                px.data[at..at + 4].copy_from_slice(&[0, 255, 0, 255]);
            }
        }
    }

    /// Submits after which the per-submit lines stop (above [`MAX_SHOTS`]: only replace mode gets there).
    const QUIET_AFTER: usize = 100;

    /// The most submits of one session in shadow mode.
    pub const MAX_SHOTS: usize = 64;

    pub(super) fn parse_plan(s: &str) -> Vec<String> {
        let mut p: Vec<String> = Vec::new();
        for item in s.split(',') {
            let (what, n) = item.split_once(':').map_or((item, Some(1)), |(w, n)| (w, n.parse::<usize>().ok()));
            if let (true, Some(n)) = (["full", "skip", "base"].contains(&what), n) {
                p.extend(std::iter::repeat_n(what.to_string(), n.min(MAX_SHOTS)));
            }
        }
        p.truncate(MAX_SHOTS);
        if p.is_empty() { vec!["full".into()] } else { p }
    }

    /// An image entry's words (`smelt_cmd::texstate::guest_linear_image`).
    const ENTRY_WORDS: usize = 8;

    /// The display pass's job as it was queued for the screen: the next frame is the same but for its texture's image entry.
    pub struct Ready {
        snap: Arc<Snapshot>,
        /// The image entry's address, and its words in `snap`.
        entry: (u64, Vec<u32>),
        format: u64,
    }

    /// Binds the draws' guest textures: `guest_tex::bind_draw_textures`, or a test's.
    type Bind = fn(&mut Snapshot, &[crate::pvrexec::IosDrawPlan], &[Option<u64>]) -> Vec<(u64, Arc<crate::pvrexec::HostRegion>)>;
    type Queue = Box<dyn FnMut(crate::screen::Job) -> Step + Send>;

    /// The GPU side of hybrid's iOS path: a base and a kicker.
    pub struct IosExec<K: Kicker> {
        pub base: IosBase,
        pub kicker: K,
        ran: bool,
        /// Submits made so far (the index into [`kick_plan`]).
        shot: usize,
        /// When this pass's `layout` began, for the time line.
        began: Instant,
        /// The base with the vendor draw placed (from `layout`), and whether the job's data is the vendor job's.
        placed: Option<(crate::vcown::Placed, bool)>,
        /// Shadow-mode single-shot opt-in: allow kicking a placed vendor draw with the vendor scratch data.
        pub allow_vendor_data: bool,
        pub(crate) bind: Bind,
        /// Screen mode: where the prepared jobs go instead of the kicker.
        pub(crate) queue: Option<Queue>,
        /// The job just queued, until hybrid takes it.
        ready: Option<Ready>,
    }

    impl<K: Kicker> IosExec<K> {
        pub fn new(base: IosBase, kicker: K) -> Self {
            IosExec { base, kicker, ran: false, shot: 0, began: Instant::now(), placed: None, allow_vendor_data: false,
                bind: crate::guest_tex::bind_draw_textures, queue: crate::screen::wanted().then(|| Box::new(crate::screen::queue) as Queue), ready: None }
        }
    }

    impl<K: Kicker> IosGpu for IosExec<K> {
        fn layout(&mut self, job: &IosJob, progs: &[VendorPrograms]) -> Result<IosLayout, Step> {
            if self.kicker.hung() {
                return Err(Step::Fault("GPU side hung earlier".into()));
            }
            self.began = Instant::now();
            self.placed = None;
            let mut l = self.base.layout(job).map_err(Step::Refuse)?;
            let found: Vec<_> = progs.iter().filter_map(|p| p.placed.as_ref().map(|f| (f.as_ref(), p.data_is_the_jobs))).collect();
            if found.is_empty() {
                if job.draws.len() != l.ispa.len() {
                    return Err(Step::Refuse(format!("{} draws: the base has {} draw-state slot(s)", job.draws.len(), l.ispa.len())));
                }
                return Ok(IosLayout { places: l.places, inputs: l.inputs, ispa: l.ispa, linear: l.linear, load: l.load });
            }
            if found.len() != progs.len() || l.ispa.is_empty() {
                return Err(Step::Refuse(format!("vendor draw: {} draws with {} placed vendor draws", progs.len(), found.len())));
            }
            let own = found.iter().all(|&(_, o)| o);
            let fs: Vec<&crate::vcown::VendorFound> = found.iter().map(|&(f, _)| f).collect();
            let p = crate::vcown::place_many(&self.base.snap, l.ispa[0].0, l.places.bg_data, &fs).map_err(Step::Refuse)?;
            klog!("smelt-hybrid: vcown-place: {} ops, first={:?}", p.log.len(), &p.log[..p.log.len().min(20)]);
            static RANGES: std::sync::Once = std::sync::Once::new();
            RANGES.call_once(|| for (k, f) in fs.iter().enumerate() {
                let rs: Vec<_> = f.draw.iter().chain(&f.pds_data).map(|(r, _)| format!("{:x}..{:x} {}", r.start, r.end, r.why)).collect();
                klog!("smelt-hybrid: vcown-ranges: draw {k}: {rs:?}");
                let ops: Vec<_> = p.log.iter().filter(|l| !l.contains("vendor draw") && !l.contains("vendor PDS data") && !l.contains("VDM stream")).collect();
                klog!("smelt-hybrid: vcown-other-ops: {ops:?}");
            });
            // the pass's background words follow the moved DOUT D sources; the ISPA slots are the vendor state blocks'
            l.places.clear_values = p.clear_values;
            l.places.second_word = p.second_word;
            let mut ispas = Vec::with_capacity(p.ispa_vas.len());
            for &va in &p.ispa_vas {
                let w = p.snap.find(va, 1).map(|(i, at)| p.snap.bufs[i].words[at]).ok_or_else(|| Step::Refuse("vendor ISPA slot not mapped".into()))?;
                // As the vendor made it. Bit 25 is not c0's blending alone: a blending c1 or c2 and a partial write mask set it too
                // (pvr/DRAWS-NOTES.md, capst and capmix2), so it cannot be made again from c0 (`IosDraw::blend` only adds it).
                ispas.push((va, w));
            }
            l.ispa = ispas;
            klog!("smelt-hybrid: times: place {} us", self.began.elapsed().as_micros());
            self.placed = Some((p, own));
            Ok(IosLayout { places: l.places, inputs: l.inputs, ispa: l.ispa, linear: l.linear, load: l.load })
        }
        fn kick(&mut self, job: &IosJob, blocks: &[IosBlock]) -> Result<Kicked, Step> {
            self.ran = false;
            self.ready = None;
            let variant = kick_plan().get(self.shot).cloned().unwrap_or_else(|| "full".into());
            let skip_blocks = variant == "skip" || std::env::var("SMELT_KICK_SKIP_BLOCKS").map(|v| v == "1").unwrap_or(false);
            let (mut snap, tex_state_vas) = match &self.placed {
                // Shadow-mode single-shot opt-in: allow kicking a placed vendor draw with the vendor scratch data.
                Some((p, false)) if self.allow_vendor_data => {
                    let s = if skip_blocks { p.snap.clone() } else { assemble_on(&p.snap, blocks).map_err(Step::Refuse)?.0 };
                    (s, p.tex_state_vas.as_slice())
                }
                // vcown v2 proved the vendor job's own draw data only; a guest's buffers/textures are not placed
                Some((_, false)) => return Err(Step::Refuse("vendor draw placed, but the job's data (vertex/index buffers, \
                    textures) is not placed: v2 drew the vendor job's own data; writing the guest's there is not measured".into())),
                Some((p, true)) => {
                    let s = if skip_blocks { p.snap.clone() } else { assemble_on(&p.snap, blocks).map_err(Step::Refuse)?.0 };
                    (s, p.tex_state_vas.as_slice())
                }
                None => {
                    if let Some(why) = self.base.data_refusal(job) {
                        return Err(Step::Refuse(why));
                    }
                    (self.base.assemble(blocks).map_err(Step::Refuse)?.0, &[][..])
                }
            };
            let textures = (self.bind)(&mut snap, &job.draws, tex_state_vas);
            // A draw that samples must have the guest's texture: the scratch one's memory is not mapped in our job.
            // SMELT_KICK_COLOUR=n: submit only when at least n per mille of the guest's texture is coloured.
            if let Some(min) = std::env::var("SMELT_KICK_COLOUR").ok().and_then(|v| v.parse::<usize>().ok()) {
                let c = job.draws.first().and_then(|d| d.fragment_tex0_bytes.as_deref()).map_or(0, crate::guest_tex::colour_per_mille);
                if c < min {
                    return Err(Step::Refuse(format!("waiting for a coloured frame ({min} per mille)")));
                }
                klog!("smelt-hybrid: coloured frame: {c} per mille");
            }
            crate::guest_tex::bind_present_vertices(&mut snap, &job.draws).map_err(Step::Refuse)?;
            let need = job.draws.iter().zip(tex_state_vas).filter(|(d, _)| !d.fragment_textures.is_empty()).count();
            if textures.len() < need {
                return Err(Step::Refuse(format!("{} of {need} sampling draws have the guest's texture bound", textures.len())));
            }
            let blocks_info: Vec<String> = blocks.iter().map(|b| format!("{:#x}({}w:{})", b.va, b.words.len(), b.name)).collect();
            klog!("smelt-hybrid: ios-exec: skip_blocks={skip_blocks} blocks={} {:?}", blocks.len(), blocks_info);
            // Preserve pm4's BG (clear) and EOT (store) PDS/USC programs by copying them from self.base.snap
            // to free offsets so vcown::place's draw programs at 0xda0001d680..d800 / 0xe000249280 don't clobber them.
            if self.placed.is_some() && std::env::var("SMELT_KICK_RELOC_BG").map(|v| v == "1").unwrap_or(false) {
                let mut copied = 0usize;
                let copy_block = |dst_snap: &mut Snapshot, src_snap: &Snapshot, src_va: u64, dst_va: u64, nwords: usize| -> bool {
                    let Some((si, sat)) = src_snap.find(src_va, nwords) else { return false };
                    let Some((di, dat)) = dst_snap.find(dst_va, nwords) else { return false };
                    let words = src_snap.bufs[si].words[sat..sat + nwords].to_vec();
                    dst_snap.bufs[di].words[dat..dat + nwords].copy_from_slice(&words);
                    true
                };
                const NEW_P_BG_DESC: u32 = 0x1dc80;
                const NEW_P_BG_CODE: u32 = 0x1dd00;
                const NEW_P_EOT_DESC: u32 = 0x1dd80;
                const NEW_P_EOT_CODE: u32 = 0x1de00;
                const NEW_U_BG: u64 = 0xe0_0024_9e80;
                const NEW_U_PRBG: u64 = 0xe0_0024_9f00;
                let pds_base = 0xda_0000_0000u64;
                copied += copy_block(&mut snap, &self.base.snap, pds_base + 0x1d680, pds_base + NEW_P_BG_DESC as u64, 32) as usize;
                copied += copy_block(&mut snap, &self.base.snap, pds_base + 0x1d700, pds_base + NEW_P_BG_CODE as u64, 32) as usize;
                copied += copy_block(&mut snap, &self.base.snap, pds_base + 0x1d780, pds_base + NEW_P_EOT_DESC as u64, 32) as usize;
                copied += copy_block(&mut snap, &self.base.snap, pds_base + 0x1d800, pds_base + NEW_P_EOT_CODE as u64, 32) as usize;
                copied += copy_block(&mut snap, &self.base.snap, 0xe0_0024_9280, NEW_U_BG, 64) as usize;
                copied += copy_block(&mut snap, &self.base.snap, 0xe0_0024_9300, NEW_U_PRBG, 64) as usize;
                if copied == 6 {
                    if let Some((i, at)) = snap.find(pds_base + NEW_P_BG_DESC as u64, 4) {
                        let old = snap.bufs[i].words[at..at + 4].to_vec();
                        snap.bufs[i].words[at] = ((NEW_U_BG & 0x0fff_ffff) >> 2) as u32;
                        klog!("smelt-hybrid: pm4 BG_DESC old={old:08x?} new0={:#x}", snap.bufs[i].words[at]);
                    }
                    if let Some((i, at)) = snap.find(pds_base + NEW_P_EOT_DESC as u64, 4) {
                        let old = snap.bufs[i].words[at..at + 4].to_vec();
                        snap.bufs[i].words[at] = ((NEW_U_PRBG & 0x0fff_ffff) >> 2) as u32;
                        klog!("smelt-hybrid: pm4 EOT_DESC old={old:08x?} new0={:#x}", snap.bufs[i].words[at]);
                    }
                    if let Some(d3) = snap.parts.get_mut("3D") {
                        if d3.len() > 0x1e4 / 4 {
                            d3[0x1c8 / 4] = NEW_P_BG_DESC;
                            d3[0x1cc / 4] = NEW_P_BG_CODE;
                            d3[0x1e0 / 4] = NEW_P_EOT_DESC;
                            d3[0x1e4 / 4] = NEW_P_EOT_CODE;
                        }
                    }
                    klog!("smelt-hybrid: pm4 BG/EOT relocated (6/6) -> pds=0x1dc80..0x1de00 usc=0x249e80/0x249f00");
                } else {
                    klog!("smelt-hybrid: pm4 BG/EOT relocate incomplete ({copied}/6)");
                }
            }
            if let Ok(restore) = std::env::var("SMELT_KICK_RESTORE_BUFS") {
                for tok in restore.split(',').filter(|s| !s.is_empty()) {
                    if tok == "TA" || tok == "3D" {
                        let key: &'static str = if tok == "TA" { "TA" } else { "3D" };
                        if let Some(bw) = self.base.snap.parts.get(key) {
                            snap.parts.insert(key, bw.clone());
                            klog!("smelt-hybrid: restore-part {key} ({}w)", bw.len());
                        }
                    } else if let Ok(va_prefix) = u64::from_str_radix(tok.trim_start_matches("0x"), 16) {
                        let mut n = 0usize;
                        for b in &self.base.snap.bufs {
                            if b.va == va_prefix {
                                if let Some(d) = snap.bufs.iter_mut().find(|x| x.va == b.va) {
                                    d.words = b.words.clone();
                                    n += 1;
                                }
                            }
                        }
                        klog!("smelt-hybrid: restore-buf {va_prefix:#x} ({n})");
                    }
                }
            }
            if std::env::var("SMELT_KICK_SNAP_DIFF").map(|v| v == "1").unwrap_or(false) {
                let mut diff_vas = Vec::new();
                for b in &self.base.snap.bufs {
                    if let Some(d) = snap.bufs.iter().find(|x| x.va == b.va) {
                        if d.words != b.words {
                            let dw = d.words.iter().zip(b.words.iter()).filter(|(x, y)| x != y).count();
                            diff_vas.push(format!("{:#x}({dw}w/{}->{})", b.va, b.words.len(), d.words.len()));
                        }
                    } else {
                        diff_vas.push(format!("{:#x}(MISSING)", b.va));
                    }
                }
                let ta_diff = snap.parts.get("TA") != self.base.snap.parts.get("TA");
                let d3_diff = snap.parts.get("3D") != self.base.snap.parts.get("3D");
                klog!("smelt-hybrid: snap-diff: ta_diff={ta_diff} d3_diff={d3_diff} bufs={}", diff_vas.join(", "));
                if let (Some(sw), Some(bw)) = (snap.parts.get("3D"), self.base.snap.parts.get("3D")) {
                    let mut d3d = Vec::new();
                    for (idx, (x, y)) in sw.iter().zip(bw.iter()).enumerate() {
                        if x != y {
                            d3d.push(format!("+{:#x}:{y:#x}->{x:#x}", idx * 4));
                        }
                    }
                    klog!("smelt-hybrid: snap-diff-3D: {}", d3d.join(" "));
                }
            }
            let use_base = variant == "base" || std::env::var("SMELT_KICK_USE_BASE_SNAP").map(|v| v == "1").unwrap_or(false);
            if let Some(queue) = &mut self.queue {
                klog!("smelt-hybrid: times: prepared {} us after layout began", self.began.elapsed().as_micros());
                let snap = Arc::new(snap);
                let mut changes = Vec::new();
                if let ([Some(va)], [_], [d]) = (tex_state_vas, &textures[..], &job.draws[..])
                    && !d.fragment_textures.is_empty()
                    && crate::screen::reuse()
                    && let Ok(words) = word(&snap, *va, ENTRY_WORDS)
                {
                    changes.push((*va, words.clone()));
                    self.ready = Some(Ready { snap: snap.clone(), entry: (*va, words), format: job.target.format });
                }
                return Err(queue(crate::screen::Job { snap, changes, textures, format: job.target.format }));
            }
            self.kicker.set_format(job.target.format)?;
            let k = if use_base {
                klog!("smelt-hybrid: ios-exec: USE_BASE_SNAP=1 (bypassing vcown::place_many)");
                self.kicker.kick(&self.base.snap, &[])?
            } else {
                self.kicker.kick(&snap, &textures)?
            };
            klog!("smelt-hybrid: kick-plan: shot {} = {variant}, {} us from layout to the fence", self.shot, self.began.elapsed().as_micros());
            self.shot += 1;
            self.ran = true;
            Ok(k)
        }
        fn keeps(&self) -> bool {
            self.queue.is_some() && crate::screen::reuse()
        }
        fn ready(&mut self) -> Option<Ready> {
            self.ready.take()
        }
        fn again(&mut self, r: &Ready, draw: crate::pvrexec::IosDrawPlan) -> Step {
            let began = Instant::now();
            if self.kicker.hung() {
                return Step::Fault("GPU side hung earlier".into());
            }
            // The entry alone, for `bind` to write as it does in a whole job.
            let (va, words) = &r.entry;
            let mut entry = Snapshot { parts: Default::default(), bufs: vec![smelt_cmd::snap::Buf { va: *va, flags: 0, words: words.clone() }] };
            let textures = (self.bind)(&mut entry, std::slice::from_ref(&draw), &[Some(*va)]);
            let (Some(b), false) = (entry.bufs.pop(), textures.is_empty()) else {
                return Step::Refuse("0 of 1 sampling draws have the guest's texture bound".into());
            };
            klog!("smelt-hybrid: times: prepared {} us after layout began (job kept)", began.elapsed().as_micros());
            match &mut self.queue {
                Some(queue) => queue(crate::screen::Job { snap: r.snap.clone(), changes: vec![(*va, b.words)], textures, format: r.format }),
                None => Step::Refuse("not in screen mode".into()),
            }
        }
        fn pixels(&mut self, job: &IosJob) -> Result<Pixels, Step> {
            if !self.ran {
                return Err(Step::Fault("no iOS job ran".into()));
            }
            let mut px = self.kicker.picture(job.target.width as u32, job.target.height as u32)?;
            if std::env::var("SMELT_MARK").ok().as_deref() == Some("1") {
                mark(&mut px);
            }
            Ok(px)
        }
        fn poison_keep(&self) {
            self.kicker.poison_keep();
        }
    }
}

#[cfg(all(test, feature = "hybrid"))]
mod tests {
    use super::*;
    use crate::hybrid::{IosGpu, Kicked, Step};
    use crate::pvrexec::IosAttachment;
    use crate::sync::{FenceWait, Limits, Sync, SyncError};
    use reims_vgpu_vulkan::offload::Pixels;
    use smelt_cmd::passes::IosOrigin;
    use smelt_cmd::snap::Buf;
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    /// Fake kicker: records the snapshot, answers with a decided fence.
    struct Fake {
        fence: FenceWait,
        got: Arc<Mutex<Option<Snapshot>>>,
        poisoned: Arc<Mutex<u32>>,
    }
    impl Kicker for Fake {
        fn kick(&mut self, snap: &Snapshot, _: &[(u64, Arc<crate::pvrexec::HostRegion>)]) -> Result<Kicked, Step> {
            *self.got.lock().unwrap() = Some(snap.clone());
            let t = Instant::now();
            Ok(Kicked { fence: Box::new(Decided(self.fence)), kick_start: t, kicked: t })
        }
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step> {
            Ok(Pixels { width: w, height: h, bytes_per_row: 4 * w as usize, data: vec![0; (4 * w * h) as usize] })
        }
        fn poison_keep(&self) {
            *self.poisoned.lock().unwrap() += 1;
        }
        fn hung(&self) -> bool {
            *self.poisoned.lock().unwrap() > 0
        }
    }

    fn base() -> IosBase {
        let snap = Snapshot { parts: Default::default(), bufs: vec![Buf { va: 0x1000, flags: 0, words: vec![7; 16] }] };
        IosBase { snap, size: (32, 32), linear: true, target_va: 0, places: IosPlaces::rawtex_pm4(), ispa_slots: vec![],
            base_data_is_the_jobs: true, allow_any_size: false, reload_prog: None }
    }
    fn job() -> IosJob {
        let target = IosAttachment { index: 0, format: 80, width: 32, height: 32, load: 2, store: 1 };
        IosJob { target, more: vec![], draws: vec![], build: String::new(), clear_abgr: Some(0) }
    }
    fn blk(va: u64, words: Vec<u32>) -> IosBlock {
        IosBlock { va, words, origin: IosOrigin::Compiler, name: "t" }
    }

    /// hybrid's order: kick, `Sync` finish under the limits, `poison_keep` on a hang, then pixels.
    fn run(fence: FenceWait) -> (Result<(), SyncError>, u32, Option<Snapshot>, Result<Pixels, Step>) {
        let got = Arc::new(Mutex::new(None));
        let poisoned = Arc::new(Mutex::new(0));
        let mut g = IosExec::new(base(), Fake { fence, got: got.clone(), poisoned: poisoned.clone() });
        let hung = Cell::new(false);
        let r = {
            let mut s = Sync::new(Limits::default(), Box::new(|_, _| false), Box::new(|| hung.set(true)));
            let k = g.kick(&job(), &[blk(0x1004, vec![1, 2])]).map_err(|_| ()).unwrap();
            let j = s.submitted(k.fence, k.kick_start, k.kicked, &[], &[]);
            s.finish(j)
        };
        if hung.get() {
            IosGpu::poison_keep(&g);
        }
        let px = g.pixels(&job());
        let n = *poisoned.lock().unwrap();
        (r, n, got.lock().unwrap().take(), px)
    }

    #[test]
    fn a_signalled_fence_gives_pixels_and_the_blocks_are_written() {
        let (r, n, snap, px) = run(FenceWait::Signalled);
        assert!(r.is_ok());
        assert_eq!(n, 0);
        assert_eq!(snap.unwrap().bufs[0].words[..4], [7, 1, 2, 7]);
        assert_eq!(px.map(|p| p.data.len()).ok(), Some(4096));
    }

    #[test]
    fn a_timed_out_or_failed_fence_poisons_once() {
        for f in [FenceWait::TimedOut, FenceWait::Failed] {
            let (r, n, _, _) = run(f);
            assert!(r.is_err(), "{f:?}");
            assert_eq!(n, 1, "{f:?}");
        }
    }

    #[test]
    fn after_a_hang_layout_faults() {
        let poisoned = Arc::new(Mutex::new(1));
        let mut g = IosExec::new(base(), Fake { fence: FenceWait::Signalled, got: Default::default(), poisoned });
        assert!(matches!(g.layout(&job(), &[]), Err(Step::Fault(_))));
    }

    #[test]
    fn blocks_outside_the_base_or_overlapping_are_refused_before_the_kick() {
        let got = Arc::new(Mutex::new(None));
        let mut g = IosExec::new(base(), Fake { fence: FenceWait::Signalled, got: got.clone(), poisoned: Default::default() });
        assert!(matches!(g.kick(&job(), &[blk(0x2000, vec![1])]), Err(Step::Refuse(_))));
        assert!(matches!(g.kick(&job(), &[blk(0x1000, vec![1, 2]), blk(0x1004, vec![3])]), Err(Step::Refuse(_))));
        assert!(got.lock().unwrap().is_none());
        assert!(matches!(g.pixels(&job()), Err(Step::Fault(_))));
    }

    #[test]
    fn the_jobs_own_data_is_refused_unless_it_is_the_bases() {
        let mut b = base();
        b.base_data_is_the_jobs = false;
        let mut g = IosExec::new(b, Fake { fence: FenceWait::Signalled, got: Default::default(), poisoned: Default::default() });
        assert!(matches!(g.kick(&job(), &[]), Err(Step::Refuse(w)) if w.contains("not placed")));
    }

    fn job1() -> IosJob {
        use crate::objects::{FnRef, VertexLayout};
        use crate::translate::IndexDesc;
        let f = FnRef { library_hash: [0; 32], function: "m2v_fixed".into(), constants: Vec::new() };
        let index = IndexDesc { index_type: 0, buffer: reims_vgpu_vulkan::core::platform::ObjId(0), offset: 0, values: vec![] };
        let d = crate::pvrexec::IosDrawPlan { vertex: f.clone(), fragment: f, blend: true, blends: vec![], primitive: 3, index, vertices: (0, 0),
            layout: VertexLayout { layouts: vec![], attributes: vec![] }, vertex_buffers: vec![], fragment_buffers: vec![],
            fragment_textures: vec![], fragment_samplers: vec![], viewport: [0.0; 6], scissor: [0; 4],
            vertex_program: String::new(), fragment_program: String::new(), fragment_tex0_bytes: None, vertex_data: vec![] };
        IosJob { draws: vec![d], ..job() }
    }

    /// vcown v2 (PHONE-RUNS 2026-12-18 03:08, PASS) through the driver path: DumpCompiler finds the vendor draw in
    /// vcomp's dump, IosExec places it over pm4 in `layout`, ios_pass builds pm4's pass words at the moved places, the
    /// fake kicker gets the snapshot; every word of vcown/v2/tri_va.bin must be in it, equal. Inputs from $PVRSP at
    /// run time (skipped if absent).
    #[test]
    fn vcown_v2_job_words_through_the_vendor_draw_path() {
        use crate::hybrid::{DumpCompiler, ProgKey, VendorCompiler};
        use smelt_cmd::passes::{ios_pass, IosDraw};
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = std::path::PathBuf::from(sp);
        let (pm4, dump, v2) = (sp.join("ios3pm/pm4"), sp.join("vcomp/out/m2v_fixed.va.ta3d"), sp.join("vcown/v2"));
        if !pm4.join("tri.cmd").exists() || !dump.exists() || !v2.join("tri_va.bin").exists() {
            return println!("SKIP: no pm4 / vcomp / vcown v2 in $PVRSP");
        }
        let j = job1();
        let key = ProgKey { vertex: j.draws[0].vertex.clone(), fragment: j.draws[0].fragment.clone(), colors: vec![(0, 80)], blends: vec![], layout: Default::default() };
        let mut c = DumpCompiler::load(&dump, key.clone(), true).unwrap();
        // The 2x2 texture is not in vcomp's dump; mkvcown synthesised its page (all texels 0xff2060a0), so does the test.
        Arc::get_mut(&mut c.found).unwrap().bufs.push(Buf { va: 0x80_0038_5000, flags: 0xa900_0000_0000_0033, words: vec![0xff20_60a0; 0x400] });
        let mut other = key.clone();
        other.colors = vec![(0, 81)];
        assert!(matches!(c.programs(&other), Err(Step::Refuse(_))));
        let progs = vec![c.programs(&key).unwrap()];
        assert_eq!(progs[0].vertex.va >> 32, 0xe0);

        let got = Arc::new(Mutex::new(None));
        let base = IosBase::load_pm4(&pm4).unwrap();
        let mut g = IosExec::new(base, Fake { fence: FenceWait::Signalled, got: got.clone(), poisoned: Default::default() });
        let l = g.layout(&j, &progs).unwrap();
        let d = IosDraw { ispa_va: l.ispa[0].0, ispa: l.ispa[0].1, blend: true, programs: vec![] };
        let blocks = ios_pass(32, 32, true, Some(crate::vcown::PM4_SPM.0), 0xff40_0000, &[d], &l.places, &l.inputs).unwrap();
        g.kick(&j, &blocks).map_err(|e| format!("{e:?}")).unwrap();
        let snap = got.lock().unwrap().take().unwrap();
        let want = Snapshot::load_tri(&v2).unwrap();
        let (mut same, mut diff, mut missing) = (0, Vec::new(), Vec::new());
        for b in &want.bufs {
            for (k, &x) in b.words.iter().enumerate() {
                let a = b.va + 4 * k as u64;
                match snap.find(a, 1) {
                    Some((i, at)) if snap.bufs[i].words[at] == x => same += 1,
                    Some((i, at)) => diff.push((a, snap.bufs[i].words[at], x)),
                    None => missing.push(a),
                }
            }
        }
        println!("vcown v2: {same} words equal, {} differ, {} unmapped", diff.len(), missing.len());
        assert!(diff.is_empty(), "first differing (va, ours, v2): {:x?}", &diff[..diff.len().min(8)]);
        assert!(missing.is_empty(), "first unmapped: {:x?}", &missing[..missing.len().min(8)]);

        // the same vendor draw for a guest job whose data is not the vendor job's: refused at the kick
        let mut c2 = DumpCompiler { key: key.clone(), found: c.found.clone(), data_is_the_jobs: false };
        let progs = vec![c2.programs(&key).unwrap()];
        g.layout(&j, &progs).unwrap();
        assert!(matches!(g.kick(&j, &blocks), Err(Step::Refuse(w)) if w.contains("not placed")));
    }

    /// shadow125: the vendor's state block at 0x80_032c_5000 lay under the readback buffer, which a job has only because its base
    /// has one. Every other run's lay below 0x80_0300_0000.
    #[test]
    fn the_bases_own_buffers_go_where_the_vendor_has_nothing() {
        let page = |va| Buf { va, flags: 0x333, words: vec![0; 0x400] };
        let at = |vas: &[u64], from| clear_of(&Snapshot { parts: Default::default(), bufs: vas.iter().map(|&v| page(v)).collect() }, from, 0x55_1000);
        assert_eq!(at(&[0x80_02da_4000], 0x80_0300_0000), Some(0x80_0300_0000));
        // Past the frames' own places too.
        let places = crate::guest_tex::PLACES;
        assert_eq!((places.start, places.end), (0x80_0400_0000, 0x80_0a00_0000));
        assert_eq!(at(&[0x80_032c_5000], 0x80_0300_0000), Some(0x80_0a00_0000));
        assert_eq!(at(&[0x80_032c_5000, 0x80_0a55_0000, 0x80_0b00_0000], 0x80_0300_0000), Some(0x80_0c00_0000));
        assert_eq!(at(&[0x80_032c_5000, 0x80_0a55_1000], 0x80_0300_0000), Some(0x80_0a00_0000));
        assert_eq!(at(&[], 0x80_3fff_0000), None);
    }

    /// The draw's ISPA word goes into the job as the vendor made it, bit 25 on or off, where c0 does not blend: a blending c1
    /// or c2 and a partial write mask set the bit too.
    #[test]
    fn the_vendors_ispa_word_is_kept_whole() {
        use crate::hybrid::{DumpCompiler, ProgKey, VendorCompiler};
        use smelt_cmd::passes::{ios_pass, IosDraw};
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = std::path::PathBuf::from(sp);
        let (pm4, dump) = (sp.join("ios3pm/pm4"), sp.join("vcomp/out/m2v_fixed.va.ta3d"));
        if !pm4.join("tri.cmd").exists() || !dump.exists() {
            return println!("SKIP: no pm4 / vcomp in $PVRSP");
        }
        let mut j = job1();
        j.draws[0].blend = false;
        let key = ProgKey { vertex: j.draws[0].vertex.clone(), fragment: j.draws[0].fragment.clone(), colors: vec![(0, 80)], blends: vec![], layout: Default::default() };
        let mut c = DumpCompiler::load(&dump, key.clone(), true).unwrap();
        for word in [0x022e_0f00, 0x002e_0f00] {
            let f = Arc::get_mut(&mut c.found).unwrap();
            let at = f.state_block + 8;
            let b = f.bufs.iter_mut().find(|b| b.va <= at && at < b.va + 4 * b.words.len() as u64).unwrap();
            b.words[((at - b.va) / 4) as usize] = word;
            let progs = vec![c.programs(&key).unwrap()];
            let mut g = IosExec::new(IosBase::load_pm4(&pm4).unwrap(), Fake { fence: FenceWait::Signalled, got: Default::default(), poisoned: Default::default() });
            let l = g.layout(&j, &progs).unwrap();
            assert_eq!(l.ispa, [(at, word)]);
            let d = IosDraw { ispa_va: at, ispa: l.ispa[0].1, blend: j.draws[0].blend, programs: vec![] };
            let blocks = ios_pass(32, 32, true, Some(crate::vcown::PM4_SPM.0), 0, &[d], &l.places, &l.inputs).unwrap();
            assert_eq!(blocks.iter().find(|b| b.va == at).map(|b| &b.words[..]), Some(&[word][..]));
        }
    }

    /// vcomp2 (PHONE-RUNS 2026-12-18 03:23): each shifted-layout dump through the same driver path as vcown v2. The
    /// kick takes it; the vendor buffers are in the kicked memory at their own (moved) VAs with the vendor's words,
    /// except the background slots, which carry the base's words (place step 5); the ISPA slot is the moved one.
    #[test]
    fn vcomp2_layouts_place_through_the_vendor_draw_path() {
        use crate::hybrid::{DumpCompiler, ProgKey, VendorCompiler};
        use smelt_cmd::passes::{ios_pass, IosDraw};
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = std::path::PathBuf::from(sp);
        let pm4 = sp.join("ios3pm/pm4");
        for job in ["tex0", "pad1", "pad2", "pad5"] {
            let dump = sp.join(format!("vcomp2/out/m2v_{job}.va.ta3d"));
            if !pm4.join("tri.cmd").exists() || !dump.exists() { println!("SKIP: no pm4 / {}", dump.display()); continue }
            let j = job1();
            let key = ProgKey { vertex: j.draws[0].vertex.clone(), fragment: j.draws[0].fragment.clone(), colors: vec![(0, 80)], blends: vec![], layout: Default::default() };
            let mut c = DumpCompiler::load(&dump, key.clone(), true).unwrap();
            let f = c.found.clone();
            let progs = vec![c.programs(&key).unwrap()];
            let got = Arc::new(Mutex::new(None));
            let mut g = IosExec::new(IosBase::load_pm4(&pm4).unwrap(), Fake { fence: FenceWait::Signalled, got: got.clone(), poisoned: Default::default() });
            let l = match g.layout(&j, &progs) {
                Err(Step::Refuse(w)) if w.contains("inside the base's SPM") => { println!("vcomp2 {job}: refused, {w}"); continue }
                l => l.unwrap(),
            };
            assert_eq!(l.ispa[0].0, f.state_block + 8, "{job}");
            let d = IosDraw { ispa_va: l.ispa[0].0, ispa: l.ispa[0].1, blend: true, programs: vec![] };
            let blocks = ios_pass(32, 32, true, Some(crate::vcown::PM4_SPM.0), 0xff40_0000, &[d], &l.places, &l.inputs).unwrap();
            g.kick(&j, &blocks).map_err(|e| format!("{job}: {e:?}")).unwrap();
            let snap = got.lock().unwrap().take().unwrap();
            let bg = f.bg_src[0]..f.bg_src[1] + 4;
            let mut n = 0;
            for b in &f.bufs {
                for (k, &x) in b.words.iter().enumerate() {
                    let a = b.va + 4 * k as u64;
                    if b.va >> 32 == 0xf0 && b.va >= 0xf0_4000_0000 && 4 * k >= 0x20000 {
                        break; // image-state array cut at 0x20000 (place checks the rest is zero)
                    }
                    if b.va < crate::vcown::PM4_SPM.0 && a >= crate::vcown::PM4_SPM.0 {
                        break; // cut before the base's SPM (place checks the rest is zero)
                    }
                    let (i, at) = snap.find(a, 1).unwrap_or_else(|| panic!("{job}: {a:#x} unmapped"));
                    if !bg.contains(&a) {
                        assert_eq!(snap.bufs[i].words[at], x, "{job}: {a:#x}");
                        n += 1;
                    }
                }
            }
            println!("vcomp2 {job}: {} vendor buffers, {n} words placed equal", f.bufs.len());
        }
    }

    /// `SMELT_KICK_DUMP`'s files read back as the same job.
    #[test]
    fn a_saved_job_loads_back_equal() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let pm4 = std::path::PathBuf::from(sp).join("ios3pm/pm4");
        if !pm4.join("tri.cmd").exists() { return println!("SKIP: no pm4") }
        let a = Snapshot::load_tri(&pm4).unwrap();
        let d = std::env::temp_dir().join(format!("smelt-save-tri-{}", std::process::id()));
        a.save_tri(&d).unwrap();
        let b = Snapshot::load_tri(&d).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!((a.parts, a.bufs), (b.parts, b.bufs));
    }

    /// shadow103's displayPresent grab placed over pm4 with a guest strip's vertices: the pushed block names our copy, laid
    /// out as the strip's triangles, and a block that is not the scratch draw's is refused.
    #[test]
    fn present_vertices_replace_the_scratch_draws() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = std::path::PathBuf::from(sp);
        let g = sp.join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0");
        if !g.join("tri_va.bin").exists() { return println!("SKIP: no shadow103") }
        let base = IosBase::load_pm4(&sp.join("ios3pm/pm4")).unwrap();
        let f = crate::vcown::find(&Snapshot::load_tri(&g).unwrap()).unwrap();
        let mut s = crate::vcown::place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f).unwrap().snap;
        let mut d = job1().draws.remove(0);
        d.vertex.function = crate::guest_tex::PRESENT_VERTEX.into();
        d.index.values = vec![0, 1, 2, 2, 1, 3];
        let b = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        d.vertex_data = vec![(0, b(&(0..16).map(|x| x as f32).collect::<Vec<_>>())), (1, b(&(0..8).map(|x| x as f32).collect::<Vec<_>>()))];
        crate::guest_tex::bind_present_vertices(&mut s, std::slice::from_ref(&d)).unwrap();
        let sb = f.state_block & !0xfff;
        let w = |a: u64, n| word(&s, a, n).unwrap();
        assert_eq!(w(sb, 4), [0x8f00_0000, 0x7f, 0x8f00_0800, 0x7f]);
        assert_eq!((w(sb + 0x1c, 1)[0], w(sb + 0x3c, 1)[0], w(f.state_block + 0x60, 2)), (96, 48, vec![6, 1]));
        let fl = |a, n| w(a, n).into_iter().map(f32::from_bits).collect::<Vec<_>>();
        assert_eq!(fl(0x80_0f00_0000 + 16 * 5, 4), [12.0, 13.0, 14.0, 15.0]); // the last index, 3
        assert_eq!(fl(0x80_0f00_0800 + 8 * 3, 2), [4.0, 5.0]); // the fourth, 2
        assert!(crate::guest_tex::bind_present_vertices(&mut s, &[d]).unwrap_err().contains("not the scratch draw's"));
    }

    /// The real display job, and the same with one more page where shadow125 had its state block: the base's own buffers move out of
    /// its way, the page is kept, and not a word of the TA command, the 3D command or any other buffer changes.
    #[test]
    fn a_page_where_the_readback_buffer_was_changes_no_word_of_the_job() {
        use smelt_cmd::desc::{Desc, Format, Target, Tiling};
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = std::path::PathBuf::from(sp);
        let g = sp.join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0");
        if !g.join("tri_va.bin").exists() { return println!("SKIP: no shadow103") }
        let mut base = IosBase::load_pm4(&sp.join("ios3pm/pm4")).unwrap();
        base.size = (780, 1740);
        let f = crate::vcown::find(&Snapshot::load_tri(&g).unwrap()).unwrap();
        let job = crate::vcown::place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f).unwrap().snap;
        let mut more = job.clone();
        const PAGE: u64 = 0x80_032c_5000;
        more.bufs.push(Buf { va: PAGE, flags: 0x333, words: vec![7; 0x400] });
        more.bufs.sort_by_key(|b| b.va);
        // SAFETY: never read, as nothing is submitted.
        let region = unsafe { crate::pvrexec::HostRegion::new(std::ptr::null_mut(), 0, None) };
        let exec = crate::pvrexec::PvrExecutor::new(Box::new(|| Err("no phone".into())), "".into(), Default::default(), region);
        let mut desc = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Rgba8 });
        desc.layout.image = ReplayKicker::target_va_for(&base);
        let mut k = ReplayKicker::new(Arc::new(exec), desc, Default::default(), &base).unwrap();
        k.set_screen(3, (780, 1740), 800).unwrap();
        let ((da, a), (db, b)) = (k.patch(&job), k.patch(&more));
        let (a, mut b) = (a.unwrap(), b.unwrap());
        assert_eq!((da.layout.vertex, da.layout.readback), (0x80_0300_0000, 0x80_0300_1000));
        assert_eq!((db.layout.vertex, db.layout.readback), (0x80_0a00_0000, 0x80_0a00_1000));
        assert_eq!([crate::pvrexec::lost(&da, &a, &[]), crate::pvrexec::lost(&db, &b, &[])], [None, None]);
        assert!(crate::pvrexec::lost(&da, &b, &[]).unwrap().contains("rawtri readback"), "what shadow125 submitted");
        assert_eq!(smelt_cmd::build::ta(&da, 0x1234).words, smelt_cmd::build::ta(&db, 0x1234).words);
        let i = b.bufs.iter().position(|b| b.va == PAGE).unwrap();
        assert_eq!(b.bufs.remove(i).words, [7; 0x400]);
        assert_eq!(a.parts, b.parts);
        assert_eq!(a.bufs, b.bufs);
    }

    /// An entry that is, or could be part of, the words `patch` looks for is never written in after it.
    #[test]
    fn an_entry_like_the_target_state_goes_the_whole_way() {
        let p = [0xf806_221cu32, 0x0000_7c00, 0x0036_f000, 0x4007_c080];
        let ok = |va, w: &[u32]| super::gpu::apart_from_patch(&[(va, w.to_vec())]);
        const E: u64 = 0xf0_4020_fbc0;
        assert!(ok(E, &[p[0], 1, 2, 3, 4, 0, 0, 0]), "a texture 32 n wide begins as pm4's target does");
        assert!(!ok(E, &[p[0], p[1], p[2], p[3], 0x100, 0, 0, 0]) && !ok(E, &[0, 0, p[0], p[1], p[2], p[3], 0, 0]));
        assert!(!ok(E, &[p[3], 0, 0, 0, 0, 0, 0, 0]) && !ok(E, &[p[2], p[3], 0, 0, 0, 0, 0, 0]) && !ok(E, &[0, 0, 0, 0, 0, 0, 0, p[0]]));
        assert!(!ok(0x80_0039_7000, &[0; 8]) && !super::gpu::apart_from_patch(&[]));
    }

    #[test]
    fn grey_pixels_are_not_colour() {
        let c = crate::guest_tex::colour_per_mille;
        assert_eq!(c(&[9, 9, 9, 255, 200, 0, 0, 255, 0, 0, 200, 255, 0, 200, 0, 255]), 500);
        assert_eq!((c(&[]), c(&[255; 8])), (0, 0));
    }

    /// shadow109: a c0 of RGBA8 drawn as BGRA8 had red and blue exchanged. The words the kick builds follow the format.
    #[test]
    fn the_target_words_follow_the_channel_order() {
        use smelt_cmd::desc::{Desc, Format, Target, Tiling};
        let d = |format| Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format });
        let w = |f| (smelt_cmd::build::d3(&d(f)).words[0xf8 / 4], smelt_cmd::build::target_state(&d(f)).words[0], smelt_cmd::build::target_state(&d(f)).words[4]);
        let (b, r) = (w(Format::Bgra8), w(Format::Rgba8));
        assert_eq!((b.0, b.1, b.2), (0x0018_2900, 0x5806_221c, 0x100)); // kick-d3 and kick-target-state, shadow108
        assert_eq!((r.0 ^ b.0, r.1 ^ b.1, r.2), (1 << 17 | 1 << 11, 1 << 13 | 1 << 7, 0));
    }

    #[test]
    fn the_plan_counts_and_stops_at_the_cap() {
        let p = |s| super::gpu::parse_plan(s);
        assert_eq!(p("full:2,base"), ["full", "full", "base"]);
        assert_eq!(p("full:9999").len(), super::gpu::MAX_SHOTS);
        assert_eq!((p(""), p("nonsense:3"), p("full:x")), (vec!["full".to_string()], vec!["full".to_string()], vec!["full".to_string()]));
    }

    /// A screen buffer's rows are wider than the picture (780 in rows of 800, shadow116): the target takes the row's width, and
    /// of the words a kick takes from it only the known width fields change.
    #[test]
    fn a_target_as_wide_as_a_screen_row_changes_only_its_width() {
        use smelt_cmd::desc::{Desc, Format, Target, Tiling};
        let d = |width| {
            let mut d = Desc::new(Target { width, height: 1740, tiling: Tiling::Linear, format: Format::Rgba8 });
            d.layout.image = RELOCATED_TARGET_VA;
            d.force = true;
            d.check().unwrap();
            d
        };
        let (a, b) = (d(780), d(800));
        let diff = |x: &[u32], y: &[u32]| (0..x.len()).filter(|&i| x[i] != y[i]).map(|i| 4 * i).collect::<Vec<_>>();
        // The offsets `kick` copies, without those that hold the caller's addresses.
        let used = [0x68, 0x6c, 0x74, 0x78, 0x7c, 0x80, 0x84, 0x88, 0xf8, 0xfc, 0x100, 0x104, 0x10c];
        let (x, y) = (smelt_cmd::build::d3(&a), smelt_cmd::build::d3(&b));
        let changed: Vec<usize> = diff(&x.words, &y.words).into_iter().filter(|o| used.contains(o)).collect();
        println!("3D words that change with the width: {changed:x?}");
        assert!(changed.iter().all(|o| [0x68, 0x6c, 0x74, 0x7c, 0x78, 0x80, 0x84, 0x88, 0x104, 0x10c].contains(o)), "{changed:x?}");
        assert_eq!((y.words[0x68 / 4], y.words[0x10c / 4], y.words[0x104 / 4]), (1739 << 16 | 799, 799, 799));
        let (x, y) = (smelt_cmd::build::target_state(&a), smelt_cmd::build::target_state(&b));
        assert_eq!(diff(&x.words[..8], &y.words[..8]), [0, 0xc]);
        assert_eq!((y.words[0] >> 27, y.words[1] & 0x3ff, y.words[3] >> 14 & 0xffff), (799 & 31, 799 >> 5, 799));
        assert_eq!(a.target.tiles(), b.target.tiles(), "the tile counts in the draw state stay");
    }
}
