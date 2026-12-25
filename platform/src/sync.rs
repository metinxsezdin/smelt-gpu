//! Synchronisation between our PowerVR jobs and the vendor Vulkan path inside gpu-host (hybrid mode).
//!
//! - [`Tracker`]: per resource, the last writer and the readers since (Metal's implicit hazard tracking,
//!   METAL-DESIGN.md). A pass waits on the last writer of what it reads, and on the writer and all readers
//!   of what it writes (RAW, WAR, WAW). Resources made with `hazardTrackingModeUntracked` are skipped.
//!   Writers/readers are our jobs ([`Dep::Ours`]) or Vulkan's submissions as opaque fences ([`Dep::Vulkan`]).
//! - [`GpuFence`]: wait-with-timeout; implemented for smelt-kmd's `Fence` (a sync_file fd) and fakes.
//!   Vulkan's fences are waited on the CPU through a callback the hybrid layer gives ([`VulkanWait`]).
//! - Hang policy ([`Limits`], the guarded runs' STOP limits): a job whose fence is not signalled within
//!   `total` counting the kick, or later than `after_kick` after the kick call returned, poisons the layer.
//!   The `on_hang` cleanup runs once (the executor's path: device poisoned, nothing freed, mappings kept,
//!   as in the guarded runners), and every later call answers [`SyncError::FallBack`]: Vulkan does the rest
//!   of the session. Every wait is bounded, so a hang never blocks the UI thread longer than the limits.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// A guest resource (buffer, texture, heap) as the hybrid layer names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceId(pub u64);

/// One of our submitted jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// Something a pass may have to wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dep {
    Ours(JobId),
    /// An opaque Vulkan fence / timeline point, waited through [`VulkanWait`].
    Vulkan(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceWait {
    Signalled,
    TimedOut,
    Failed,
}

/// A GPU fence that can be waited with a timeout.
pub trait GpuFence {
    fn wait(&self, timeout: Duration) -> FenceWait;
    /// The outcome was decided, and its time checked against the limits, where the job ran: only the GPU's time counts
    /// there. [`Sync::finish`] must not time it again (shadow113: 1.5 ms on the GPU, called hung because the CPU was busy).
    fn decided(&self) -> bool {
        false
    }
}

/// smelt-kmd's fence. Note: its own `wait` poisons the device on a timeout, which is what a hang wants.
impl GpuFence for smelt_kmd::Fence<'_> {
    fn wait(&self, timeout: Duration) -> FenceWait {
        let ms = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
        match smelt_kmd::Fence::wait(self, ms) {
            Ok(()) => FenceWait::Signalled,
            Err(smelt_kmd::Error::FenceTimeout(_)) => FenceWait::TimedOut,
            Err(_) => FenceWait::Failed,
        }
    }
}

/// CPU wait for a Vulkan fence (hybrid layer): true when signalled within the timeout.
pub type VulkanWait<'a> = Box<dyn FnMut(u64, Duration) -> bool + 'a>;

/// Hang limits. Defaults are the guarded runs' STOP limits (PHONE-RUNS.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Fence must signal at most this long after the kick call returned.
    pub after_kick: Duration,
    /// ... and at most this long counting the kick call.
    pub total: Duration,
    /// Longest CPU wait for a Vulkan dependency.
    pub vulkan: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { after_kick: Duration::from_millis(5), total: Duration::from_millis(20), vulkan: Duration::from_millis(20) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// This job hung (or its fence failed); the layer is now poisoned.
    Hung { job: JobId, why: &'static str },
    /// A Vulkan dependency did not signal in time; our pass is not kicked (no poison: our GPU is fine).
    VulkanTimeout(u64),
    /// Poisoned earlier: use Vulkan for the rest of the session.
    FallBack,
}

#[derive(Default, Debug)]
struct Access {
    writer: Option<Dep>,
    readers: Vec<Dep>,
}

/// Last writer / readers per resource.
#[derive(Default, Debug)]
pub struct Tracker {
    map: HashMap<ResourceId, Access>,
    untracked: HashSet<ResourceId>,
}

impl Tracker {
    /// `hazardTrackingModeUntracked`: the app synchronises it itself.
    pub fn set_untracked(&mut self, r: ResourceId, untracked: bool) {
        if untracked {
            self.untracked.insert(r);
            self.map.remove(&r);
        } else {
            self.untracked.remove(&r);
        }
    }

    /// What a pass reading `reads` and writing `writes` must wait for (sorted, no duplicates).
    pub fn deps(&self, reads: &[ResourceId], writes: &[ResourceId]) -> Vec<Dep> {
        let mut out = Vec::new();
        for r in reads.iter().chain(writes) {
            if let Some(a) = self.map.get(r) {
                out.extend(a.writer);
            }
        }
        for w in writes {
            if let Some(a) = self.map.get(w) {
                out.extend(a.readers.iter().copied());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Record that `by` reads `reads` and writes `writes` (after it was submitted).
    pub fn record(&mut self, by: Dep, reads: &[ResourceId], writes: &[ResourceId]) {
        for r in reads {
            if self.untracked.contains(r) || writes.contains(r) {
                continue;
            }
            let a = self.map.entry(*r).or_default();
            if !a.readers.contains(&by) {
                a.readers.push(by);
            }
        }
        for w in writes {
            if self.untracked.contains(w) {
                continue;
            }
            self.map.insert(*w, Access { writer: Some(by), readers: Vec::new() });
        }
    }

    /// A dependency is complete: drop it everywhere.
    pub fn retire(&mut self, d: Dep) {
        self.map.retain(|_, a| {
            if a.writer == Some(d) {
                a.writer = None;
            }
            a.readers.retain(|x| *x != d);
            a.writer.is_some() || !a.readers.is_empty()
        });
    }
}

/// The layer: tracker, our in-flight fences, Vulkan waits, hang policy.
pub struct Sync<'f> {
    pub tracker: Tracker,
    pub limits: Limits,
    fences: HashMap<JobId, (Box<dyn GpuFence + 'f>, Instant, Instant)>,
    vulkan_wait: VulkanWait<'f>,
    on_hang: Option<Box<dyn FnOnce() + 'f>>,
    poisoned: bool,
    next: u64,
}

impl<'f> Sync<'f> {
    /// `on_hang` is the executor's cleanup (poison the device, free nothing, keep mappings); runs once.
    pub fn new(limits: Limits, vulkan_wait: VulkanWait<'f>, on_hang: Box<dyn FnOnce() + 'f>) -> Self {
        Sync { tracker: Tracker::default(), limits, fences: HashMap::new(), vulkan_wait, on_hang: Some(on_hang), poisoned: false, next: 1 }
    }

    pub fn poisoned(&self) -> bool {
        self.poisoned
    }

    fn poison(&mut self) {
        self.poisoned = true;
        if let Some(f) = self.on_hang.take() {
            f();
        }
    }

    /// Before kicking a pass: wait for everything it depends on. Vulkan deps wait on the CPU (bounded);
    /// our own pending jobs are finished with the hang policy.
    pub fn before(&mut self, reads: &[ResourceId], writes: &[ResourceId]) -> Result<(), SyncError> {
        if self.poisoned {
            return Err(SyncError::FallBack);
        }
        for d in self.tracker.deps(reads, writes) {
            match d {
                Dep::Ours(j) => {
                    if self.fences.contains_key(&j) {
                        self.finish(j)?;
                    }
                }
                Dep::Vulkan(v) => {
                    if !(self.vulkan_wait)(v, self.limits.vulkan) {
                        return Err(SyncError::VulkanTimeout(v));
                    }
                    self.tracker.retire(d);
                }
            }
        }
        Ok(())
    }

    /// After the kick: `kick_start` is before the kick call, `kicked` after it returned.
    pub fn submitted(&mut self, fence: Box<dyn GpuFence + 'f>, kick_start: Instant, kicked: Instant, reads: &[ResourceId], writes: &[ResourceId]) -> JobId {
        let j = JobId(self.next);
        self.next += 1;
        self.fences.insert(j, (fence, kick_start, kicked));
        self.tracker.record(Dep::Ours(j), reads, writes);
        j
    }

    /// A Vulkan submission touched these resources (opaque fence `v`).
    pub fn vulkan_used(&mut self, v: u64, reads: &[ResourceId], writes: &[ResourceId]) {
        self.tracker.record(Dep::Vulkan(v), reads, writes);
    }

    /// Wait for our job under the limits. A hang poisons the layer and runs the cleanup once.
    pub fn finish(&mut self, j: JobId) -> Result<(), SyncError> {
        if self.poisoned {
            return Err(SyncError::FallBack);
        }
        let Some((fence, start, kicked)) = self.fences.remove(&j) else { return Ok(()) };
        let deadline = (start + self.limits.total).min(kicked + self.limits.after_kick);
        let left = deadline.saturating_duration_since(Instant::now());
        let why = match fence.wait(left) {
            FenceWait::Signalled if fence.decided() || Instant::now() <= deadline => None,
            FenceWait::Signalled => Some("signalled after the limit"),
            FenceWait::TimedOut => Some("not signalled within the limit"),
            FenceWait::Failed => Some("fence wait failed"),
        };
        // The fence is dropped only when signalled; a hung one is leaked with the device (nothing is freed).
        match why {
            None => {
                self.tracker.retire(Dep::Ours(j));
                Ok(())
            }
            Some(why) => {
                std::mem::forget(fence);
                self.poison();
                Err(SyncError::Hung { job: j, why })
            }
        }
    }

    /// Finish every job still in flight (end of frame / before handing resources to Vulkan).
    pub fn finish_all(&mut self) -> Result<(), SyncError> {
        let mut js: Vec<JobId> = self.fences.keys().copied().collect();
        js.sort();
        js.into_iter().try_for_each(|j| self.finish(j))
    }

    /// What a Vulkan submission touching these must wait for: our jobs are finished here (bounded);
    /// returned are the Vulkan deps the hybrid layer orders itself (same queue / semaphores).
    pub fn before_vulkan(&mut self, reads: &[ResourceId], writes: &[ResourceId]) -> Result<Vec<u64>, SyncError> {
        let mut out = Vec::new();
        for d in self.tracker.deps(reads, writes) {
            match d {
                Dep::Ours(j) => {
                    if self.poisoned {
                        // Hung job's writes are lost anyway; Vulkan must not wait on it.
                        self.tracker.retire(d);
                    } else {
                        self.finish(j)?;
                    }
                }
                Dep::Vulkan(v) => out.push(v),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct Fake {
        after: Option<Duration>,
        since: Instant,
    }
    impl GpuFence for Fake {
        fn wait(&self, timeout: Duration) -> FenceWait {
            match self.after {
                Some(a) => {
                    let ready = self.since + a;
                    let now = Instant::now();
                    if ready <= now + timeout {
                        std::thread::sleep(ready.saturating_duration_since(now));
                        FenceWait::Signalled
                    } else {
                        std::thread::sleep(timeout);
                        FenceWait::TimedOut
                    }
                }
                None => {
                    std::thread::sleep(timeout);
                    FenceWait::TimedOut
                }
            }
        }
    }
    fn fake(after: Option<u64>) -> Box<dyn GpuFence> {
        Box::new(Fake { after: after.map(Duration::from_millis), since: Instant::now() })
    }
    const A: ResourceId = ResourceId(1);
    const B: ResourceId = ResourceId(2);
    const C: ResourceId = ResourceId(3);

    fn layer<'a>(hangs: Rc<Cell<u32>>, vk: Rc<Cell<bool>>) -> Sync<'a> {
        Sync::new(
            Limits::default(),
            Box::new(move |_, _| vk.get()),
            Box::new(move || hangs.set(hangs.get() + 1)),
        )
    }

    /// Limits that a busy Mac keeps, for a test in which a job must come in time: its fence is a `sleep` by the real clock, and a sleep of 1 ms may well end after the 5 ms of the defaults (2026-12-24: 1 of 50 with
    /// the Mac awake, at a load of 18). That a job which comes too late is a hang is `late_signal_is_a_hang`'s to say, by the defaults.
    fn widened(s: &mut Sync<'_>) {
        (s.limits.after_kick, s.limits.total) = (Duration::from_millis(500), Duration::from_secs(1));
    }

    /// The numbers are the user's safety limits (PHONE-RUNS.md): 5 ms from the kick's return, 20 ms with the kick, 20 ms for Vulkan.
    #[test]
    fn the_defaults_are_the_agreed_limits() {
        let ms = Duration::from_millis;
        assert_eq!(Limits::default(), Limits { after_kick: ms(5), total: ms(20), vulkan: ms(20) });
        assert_eq!(layer(Rc::default(), Rc::default()).limits, Limits::default());
    }

    #[test]
    fn hazards_raw_war_waw() {
        let mut t = Tracker::default();
        let (j1, j2, v) = (Dep::Ours(JobId(1)), Dep::Ours(JobId(2)), Dep::Vulkan(7));
        t.record(j1, &[], &[A]);
        assert_eq!(t.deps(&[A], &[]), vec![j1]); // RAW
        t.record(v, &[A], &[B]);
        t.record(j2, &[A], &[]);
        assert_eq!(t.deps(&[], &[A]), vec![j1, j2, v]); // WAW + WAR
        assert_eq!(t.deps(&[B], &[C]), vec![v]);
        assert!(t.deps(&[C], &[]).is_empty());
        t.retire(j1);
        assert_eq!(t.deps(&[], &[A]), vec![j2, v]);
    }

    #[test]
    fn untracked_resources_are_skipped() {
        let mut t = Tracker::default();
        t.set_untracked(A, true);
        t.record(Dep::Ours(JobId(1)), &[], &[A]);
        assert!(t.deps(&[A], &[A]).is_empty());
    }

    #[test]
    fn on_time_job_completes_and_retires() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
        let mut s = layer(h.clone(), vk);
        widened(&mut s);
        let now = Instant::now();
        let j = s.submitted(fake(Some(1)), now, now, &[], &[A]);
        assert_eq!(s.before(&[A], &[]), Ok(()));
        assert!(s.tracker.deps(&[A], &[]).is_empty());
        let _ = j;
        assert_eq!(h.get(), 0);
    }

    #[test]
    fn never_signalled_poisons_once_and_falls_back_quickly() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
        let mut s = layer(h.clone(), vk);
        let now = Instant::now();
        let j = s.submitted(fake(None), now, now, &[], &[A]);
        let t0 = Instant::now();
        assert!(matches!(s.finish(j), Err(SyncError::Hung { .. })));
        assert!(t0.elapsed() < Duration::from_millis(200), "bounded wait");
        assert!(s.poisoned());
        assert_eq!(s.before(&[B], &[]), Err(SyncError::FallBack));
        assert_eq!(s.finish(JobId(99)), Err(SyncError::FallBack));
        assert_eq!(h.get(), 1);
    }

    #[test]
    fn late_signal_is_a_hang() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
        let mut s = layer(h.clone(), vk);
        // Kick call itself took 18 ms: 5 ms after it would be 23, but the 20 ms total cuts first.
        let start = Instant::now() - Duration::from_millis(18);
        let j = s.submitted(fake(Some(10)), start, Instant::now(), &[], &[]);
        assert!(matches!(s.finish(j), Err(SyncError::Hung { .. })));
        assert_eq!(h.get(), 1);
    }

    #[test]
    fn configurable_limits() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
        let mut s = layer(h.clone(), vk);
        // By the defaults a job of 10 ms is a hang.
        widened(&mut s);
        let now = Instant::now();
        let j = s.submitted(fake(Some(10)), now, now, &[], &[]);
        assert_eq!(s.finish(j), Ok(()));
        assert_eq!(h.get(), 0);
    }

    #[test]
    fn vulkan_deps_wait_through_callback() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let mut s = layer(h.clone(), vk.clone());
        s.vulkan_used(5, &[], &[A]);
        assert_eq!(s.before(&[A], &[]), Err(SyncError::VulkanTimeout(5)));
        assert!(!s.poisoned());
        vk.set(true);
        assert_eq!(s.before(&[A], &[]), Ok(()));
        assert!(s.tracker.deps(&[A], &[]).is_empty());
    }

    #[test]
    fn vulkan_after_ours_finishes_ours_and_returns_vulkan_deps() {
        let (h, vk) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(true)));
        let mut s = layer(h, vk);
        widened(&mut s);
        let now = Instant::now();
        s.vulkan_used(3, &[], &[B]);
        s.submitted(fake(Some(0)), now, now, &[B], &[A]);
        // Vulkan writes A (WAW on ours) and B (WAR on ours, WAW on vk 3).
        assert_eq!(s.before_vulkan(&[], &[A, B]), Ok(vec![3]));
        assert!(s.finish_all().is_ok());
    }

    /// A decided fence is not timed again; one that is not, is.
    #[test]
    fn a_decided_fence_is_not_hung_by_a_slow_cpu() {
        struct F(bool);
        impl GpuFence for F {
            fn wait(&self, _: Duration) -> FenceWait {
                FenceWait::Signalled
            }
            fn decided(&self) -> bool {
                self.0
            }
        }
        let long_ago = Instant::now() - Duration::from_secs(1);
        for (decided, ok) in [(true, true), (false, false)] {
            let mut s = Sync::new(Limits::default(), Box::new(|_, _| false), Box::new(|| {}));
            let j = s.submitted(Box::new(F(decided)), long_ago, long_ago, &[], &[]);
            assert_eq!(s.finish(j).is_ok(), ok);
        }
    }
}
