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
//!
//! The kick goes through a [`Kicker`]: [`ReplayKicker`] is `PvrExecutor::run_replay` (smelt-kmd: imports, the
//! target wrapped from host memory, fences, hang = poison and keep), synchronous, so its fence is already decided
//! when `Sync` waits; tests use fakes.

use smelt_cmd::passes::{IosBlock, IosInputs, IosPlaces};
use smelt_cmd::snap::Snapshot;

use crate::pvrexec::IosJob;

/// pm2's draw-state ISPA slot in the rawtex base (PHONE-RUNS 2026-12-18 00:07).
pub const PM4_ISPA_VA: u64 = 0x80_0039_7128;
/// pm4's target (pm4.sh `--guest 0x8000370000`, dry.txt "prepared buffer at 0x8000370000"), BGRA8 32x32 linear.
pub const PM4_TARGET_VA: u64 = 0x80_0037_0000;

/// What the GPU side needs from a job: places, inputs, one ISPA slot per draw, linear target.
#[derive(Clone, Debug)]
pub struct Layout {
    pub places: IosPlaces,
    pub inputs: IosInputs,
    pub ispa: Vec<(u64, u32)>,
    pub linear: bool,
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
}

fn word(s: &Snapshot, va: u64, n: usize) -> Result<Vec<u32>, String> {
    let (i, at) = s.find(va, n).ok_or_else(|| format!("base: {n} words at {va:#x} not in a buffer"))?;
    Ok(s.bufs[i].words[at..at + n].to_vec())
}

impl IosBase {
    /// The pm4 rawtex input in `dir` (tri.cmd + tri_va.bin).
    pub fn load_pm4(dir: &std::path::Path) -> Result<IosBase, String> {
        let snap = Snapshot::load_tri(dir)?;
        let b = IosBase { snap, size: (32, 32), linear: true, target_va: PM4_TARGET_VA, places: IosPlaces::rawtex_pm4(),
            ispa_slots: vec![PM4_ISPA_VA], base_data_is_the_jobs: false };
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
        if (w, h) != self.size {
            return Err(format!("target {w}x{h}: the only iOS-layout base measured (pm4) is {}x{}", self.size.0, self.size.1));
        }
        if job.draws.len() != self.ispa_slots.len() {
            return Err(format!("{} draws: the base has {} draw-state slot(s)", job.draws.len(), self.ispa_slots.len()));
        }
        Ok(Layout { places: self.places, inputs: self.inputs()?, ispa: self.ispa()?, linear: self.linear })
    }

    /// The base with `blocks` written in: every block must lie inside a buffer of the base and Compiler blocks may
    /// not overlap any other block. Returns (snapshot, words written, words changed).
    pub fn assemble(&self, blocks: &[IosBlock]) -> Result<(Snapshot, usize, usize), String> {
        let span = |b: &IosBlock| (b.va, b.va + 4 * b.words.len() as u64);
        for (i, a) in blocks.iter().enumerate() {
            for b in &blocks[i + 1..] {
                let ((a0, a1), (b0, b1)) = (span(a), span(b));
                if a0 < b1 && b0 < a1 {
                    return Err(format!("{} at {a0:#x} overlaps {} at {b0:#x}", a.name, b.name));
                }
            }
        }
        let mut s = self.snap.clone();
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
        }
        Ok((s, n, changed))
    }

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

#[cfg(feature = "hybrid")]
pub use gpu::*;

#[cfg(feature = "hybrid")]
mod gpu {
    use super::*;
    use crate::hybrid::{IosGpu, IosLayout, Kicked, Step};
    use crate::pvrexec::{ExecError, PvrExecutor, Replay};
    use crate::sync::{FenceWait, GpuFence};
    use reims_vgpu_vulkan::offload::Pixels;
    use smelt_cmd::Desc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Submits an assembled snapshot. `picture` gives c0 (BGRA8 rows) after the fence.
    pub trait Kicker: Send {
        fn kick(&mut self, snap: &Snapshot) -> Result<Kicked, Step>;
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step>;
        fn poison_keep(&self);
        fn hung(&self) -> bool;
    }

    /// A fence whose outcome is already known (a synchronous kick).
    pub struct Decided(pub FenceWait);
    impl GpuFence for Decided {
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
    }

    impl ReplayKicker {
        pub fn new(exec: Arc<PvrExecutor>, desc: Desc, replay: Replay, base: &IosBase) -> Result<ReplayKicker, String> {
            if desc.layout.image != base.target_va || !desc.target.linear() {
                return Err(format!("Desc target {:#x} (linear {}): the base's is {:#x} linear", desc.layout.image, desc.target.linear(), base.target_va));
            }
            Ok(ReplayKicker { exec, desc, replay })
        }
    }

    impl Kicker for ReplayKicker {
        fn kick(&mut self, snap: &Snapshot) -> Result<Kicked, Step> {
            let kick_start = Instant::now();
            let r = self.exec.run_replay(&self.desc, snap, &self.replay, &[]);
            let kicked = Instant::now();
            let fence = match r {
                Ok(_) => FenceWait::Signalled,
                Err(ExecError::Hang { timed_out, .. }) => if timed_out { FenceWait::TimedOut } else { FenceWait::Failed },
                Err(e) => return Err(Step::Fault(format!("kick: {e:?}"))),
            };
            Ok(Kicked { fence: Box::new(Decided(fence)), kick_start, kicked })
        }
        fn picture(&mut self, w: u32, h: u32) -> Result<Pixels, Step> {
            let row = 4 * w as usize;
            let data = self.exec.target_bytes(row * h as usize).map_err(|e| Step::Fault(format!("{e:?}")))?;
            Ok(Pixels { width: w, height: h, bytes_per_row: row, data })
        }
        fn poison_keep(&self) {
            self.exec.poison_keep();
        }
        fn hung(&self) -> bool {
            self.exec.hung()
        }
    }

    /// The GPU side of hybrid's iOS path: a base and a kicker.
    pub struct IosExec<K: Kicker> {
        pub base: IosBase,
        pub kicker: K,
        ran: bool,
    }

    impl<K: Kicker> IosExec<K> {
        pub fn new(base: IosBase, kicker: K) -> Self {
            IosExec { base, kicker, ran: false }
        }
    }

    impl<K: Kicker> IosGpu for IosExec<K> {
        fn layout(&mut self, job: &IosJob) -> Result<IosLayout, Step> {
            if self.kicker.hung() {
                return Err(Step::Fault("GPU side hung earlier".into()));
            }
            let l = self.base.layout(job).map_err(Step::Refuse)?;
            Ok(IosLayout { places: l.places, inputs: l.inputs, ispa: l.ispa, linear: l.linear })
        }
        fn kick(&mut self, job: &IosJob, blocks: &[IosBlock]) -> Result<Kicked, Step> {
            self.ran = false;
            if let Some(why) = self.base.data_refusal(job) {
                return Err(Step::Refuse(why));
            }
            let (snap, _, _) = self.base.assemble(blocks).map_err(Step::Refuse)?;
            let k = self.kicker.kick(&snap)?;
            self.ran = true;
            Ok(k)
        }
        fn pixels(&mut self, job: &IosJob) -> Result<Pixels, Step> {
            if !self.ran {
                return Err(Step::Fault("no iOS job ran".into()));
            }
            self.kicker.picture(job.target.width as u32, job.target.height as u32)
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
        fn kick(&mut self, snap: &Snapshot) -> Result<Kicked, Step> {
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
            base_data_is_the_jobs: true }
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
        assert!(matches!(g.layout(&job()), Err(Step::Fault(_))));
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
}
