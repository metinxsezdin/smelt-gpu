//! Smelt draws straight into the buffer the phone shows (`SMELT_SCREEN=1`, replace mode).
//!
//! gpu-host's window is an `AImageReader`'s (iDroid `gpu/host/display_out.hpp`): each frame Vulkan presents comes back as an
//! `AHardwareBuffer`, whose handle goes to the app. gpu-host resolves the reader's functions in our library first (it is
//! first in its DT_NEEDED), so hybrid-lib's `AImageReader_acquireNextImageAsync` sees each frame before it is sent. There,
//! after Vulkan's fence, our job for that frame draws over it: no copy of the picture, and no use of an image Vulkan owns.
//!
//! Order: at the display pass's `endEncoding` a [`Slot`] is opened for it ([`expect`]) and Vulkan's command buffer copies the frame
//! it samples into linear memory. The commit waits for nobody. The hook's executor fills the slot with the pass's job
//! ([`queue`]) in its own time; the present hook ties the slot to the present by the window image ([`presented`]); the
//! reader gives the frames in the order presented, waits for the slot, for Vulkan's fence and for the copy, and draws
//! ([`draw`]). A frame with no job, a refusal or a fault keeps Vulkan's picture. A hang or a fault turns this off for the
//! session.
//!
//! The buffers must be linear: `AImageReader_newWithUsage` is given a CPU usage too ([`USAGE`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use reims_vgpu_vulkan::offload::PassRecord;
use smelt_cmd::snap::Snapshot;

use crate::hybrid::Step;
use crate::iosgpu::{Kicker, ReplayKicker};
use crate::pvrexec::HostRegion;
use crate::sync::FenceWait;

/// CPU_READ_OFTEN | GPU_FRAMEBUFFER: a buffer the CPU may lock is linear.
pub const USAGE: u64 = 3 | 1 << 9;

/// One frame's job, ready to submit: `snap` with `changes` (address, words) in it. Frames that differ only in their changes
/// share one `snap` (`iosgpu::Ready`), by which the kicker knows them.
pub struct Job {
    pub snap: Arc<Snapshot>,
    pub changes: Vec<(u64, Vec<u32>)>,
    pub textures: Vec<(u64, Arc<HostRegion>)>,
    pub format: u64,
}

/// The place of one pass's job, opened before the executor has the pass.
struct Slot {
    /// The pass's number (`PassView::seq`).
    seq: u64,
    state: Mutex<Slotted>,
    changed: Condvar,
}

enum Slotted {
    /// The executor is not done with the pass.
    Open,
    Job(Job),
    /// No job, and why; or taken.
    None(String),
}

impl Slot {
    fn answer(&self, a: Slotted) {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(*s, Slotted::Open) {
            *s = a;
        }
        drop(s);
        self.changed.notify_all();
    }
    /// Takes the job, waited for at most `most`.
    fn take(&self, most: Duration) -> Result<Job, String> {
        let s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let mut s = self.changed.wait_timeout_while(s, most, |s| matches!(s, Slotted::Open)).unwrap_or_else(|p| p.into_inner()).0;
        match std::mem::replace(&mut *s, Slotted::None("taken".into())) {
            Slotted::Job(j) => Ok(j),
            Slotted::None(why) => Err(why),
            Slotted::Open => Err(format!("no job after {most:?}")),
        }
    }
}

#[derive(Default)]
struct State {
    /// The slots the executor has not answered.
    open: Vec<Arc<Slot>>,
    /// The passes not presented yet: the window image's texture and the pass's slot.
    passes: VecDeque<(u64, Arc<Slot>)>,
    /// One entry a present, oldest first: the window image's texture and its slot.
    frames: VecDeque<(u64, Option<Arc<Slot>>)>,
    /// Which buffer each window image was, to notice a present that never came to the reader.
    buffers: Vec<(u64, u64)>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
/// Apart from the queue, so the next frame is prepared while this one is drawn.
static KICKER: OnceLock<Mutex<ReplayKicker>> = OnceLock::new();
static TIME: OnceLock<Duration> = OnceLock::new();
/// The first frame's time.
static FIRST: OnceLock<Instant> = OnceLock::new();
static OFF: AtomicBool = AtomicBool::new(false);
static DRAWN: AtomicU64 = AtomicU64::new(0);
/// Those of them that sampled the picture where Vulkan put it (`guest_tex::late_dmabufs`).
static IN_PLACE: AtomicU64 = AtomicU64::new(0);
/// Frames drawn in a row, back to 0 when one was not.
static ROW: AtomicU64 = AtomicU64::new(0);
/// Frames whose Vulkan draw was left out, and those of them that Smelt then did not draw (a visible fault).
static ALONE: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);
/// Frames in a row before Vulkan stops drawing the pass.
const TRUST_AFTER: u64 = 30;
/// The longest the reader waits for the executor.
const JOB_WAIT: Duration = Duration::from_millis(50);
/// Passes kept that were never presented, and presents the reader never asked for.
const MOST: usize = 16;

thread_local! {
    /// The pass this thread (the executor's) works on.
    static PASS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `SMELT_SCREEN=1`.
pub fn wanted() -> bool {
    static W: OnceLock<bool> = OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_SCREEN").ok().as_deref() == Some("1"))
}

pub fn install(kicker: ReplayKicker, time: Duration) {
    let _ = KICKER.set(Mutex::new(kicker));
    let _ = TIME.set(time);
    let _ = STATE.set(Mutex::new(State::default()));
}

/// Whether frames are still taken (not off, and the time is not over).
pub fn active() -> bool {
    !OFF.load(Ordering::Relaxed) && TIME.get().is_some_and(|t| FIRST.get().is_none_or(|f| f.elapsed() <= *t))
}

fn is_present(rec: &PassRecord) -> bool {
    rec.pipelines.len() == 1 && rec.pipelines.values().all(|p| p.vertex.name == crate::guest_tex::PRESENT_VERTEX)
}

/// Asked at a window pass's `endEncoding`, before the executor has it (`offload::set_late_textures`): true opens its slot.
pub fn expect(seq: u64, rec: &PassRecord) -> bool {
    let Some(target) = rec.colors.first().filter(|_| is_present(rec) && active()) else { return false };
    let Some(mut s) = state() else { return false };
    s.expect(seq, target.texture);
    true
}

/// The executor was too busy to take pass `seq`.
pub fn dropped(seq: u64) {
    if let Some(mut s) = state() {
        s.answer(seq, Slotted::None("the executor was busy".into()));
    }
}

/// The executor starts on pass `seq`.
pub fn begin(seq: u64) {
    PASS.set(seq);
}

/// The executor is done with the pass; `why` is for one that [`queue`] was not called for.
pub fn end(why: impl FnOnce() -> String) {
    let seq = PASS.replace(0);
    if let Some(mut s) = state()
        && s.open.iter().any(|o| o.seq == seq)
    {
        s.answer(seq, Slotted::None(why()));
    }
}

impl State {
    fn expect(&mut self, seq: u64, surface: u64) {
        let slot = Arc::new(Slot { seq, state: Mutex::new(Slotted::Open), changed: Condvar::new() });
        self.open.push(slot.clone());
        self.passes.push_back((surface, slot));
        if self.passes.len() > MOST {
            self.passes.pop_front();
        }
    }
    /// False: no slot of that pass is open.
    fn answer(&mut self, seq: u64, a: Slotted) -> bool {
        let Some(i) = self.open.iter().position(|o| o.seq == seq) else { return false };
        self.open.remove(i).answer(a);
        true
    }
    fn presented(&mut self, surface: u64) {
        // The last pass into that image; one before it was drawn over.
        let slot = self.passes.iter().rposition(|p| p.0 == surface).and_then(|i| self.passes.remove(i));
        self.passes.retain(|p| p.0 != surface);
        self.frames.push_back((surface, slot.map(|s| s.1)));
        if self.frames.len() > MOST {
            // The reader takes no frames (the app shows nothing): nothing to keep.
            self.frames.clear();
        }
    }
}

/// `SMELT_ALONE=1`: asked at each draw of an offered pass. True for the display's own pass once Smelt drew
/// [`TRUST_AFTER`] frames in a row: Vulkan then does not draw it. A frame Smelt misses gives the pass back at once.
pub fn draws_alone(rec: &PassRecord) -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    if !*WANTED.get_or_init(|| std::env::var("SMELT_ALONE").ok().as_deref() == Some("1")) || ROW.load(Ordering::Relaxed) < TRUST_AFTER {
        return false;
    }
    // Not while the executor still works on an earlier frame: it may not take this one.
    if !is_present(rec) || !active() || state().is_none_or(|s| !s.open.is_empty()) {
        return false;
    }
    let n = ALONE.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n % 100 == 0 {
        eprintln!("smelt-hybrid: screen: {n} frames without Vulkan's draw, {} missed", MISSED.load(Ordering::Relaxed));
    }
    true
}

/// The reader's four steps, summed since the last mean.
static TIMES: Times = Times([const { AtomicU64::new(0) }; 5]);
struct Times([AtomicU64; 5]);
impl Times {
    fn note(&self, t: [Duration; 4]) {
        self.0[4].fetch_add(1, Ordering::Relaxed);
        for (sum, d) in self.0.iter().zip(t) {
            sum.fetch_add(d.as_micros() as u64, Ordering::Relaxed);
        }
    }
    fn mean(&self) -> [u64; 4] {
        let n = self.0[4].swap(0, Ordering::Relaxed).max(1);
        std::array::from_fn(|i| self.0[i].swap(0, Ordering::Relaxed) / n)
    }
}

/// A frame Smelt did not draw.
fn missed(why: &str) {
    let row = ROW.swap(0, Ordering::Relaxed);
    if row >= TRUST_AFTER {
        let n = MISSED.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 10 {
            eprintln!("smelt-hybrid: screen: a frame was not drawn after {row} in a row ({why}); Vulkan draws again");
        }
    }
}

fn off(why: &str) {
    if !OFF.swap(true, Ordering::Relaxed) {
        eprintln!("smelt-hybrid: screen: off for the session: {why}");
    }
}

fn state() -> Option<std::sync::MutexGuard<'static, State>> {
    if OFF.load(Ordering::Relaxed) {
        return None;
    }
    STATE.get()?.lock().ok()
}

/// Whether a frame may be made from the one before it (`iosgpu::Ready`). Off with `SMELT_SCREEN_REUSE=0`, and with the settings
/// that look at every frame's whole job or texture.
pub fn reuse() -> bool {
    static R: OnceLock<bool> = OnceLock::new();
    *R.get_or_init(|| {
        let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
        std::env::var("SMELT_SCREEN_REUSE").ok().as_deref() != Some("0") && !["SMELT_KICK_DUMP", "SMELT_KICK_COLOUR", "SMELT_KICK_SNAP_DIFF"].into_iter().any(set)
    })
}

/// The executor's end: `job` is the pass's it works on. The answer is always a refusal, so Vulkan's picture is not touched.
pub fn queue(job: Job) -> Step {
    FIRST.get_or_init(Instant::now);
    if !active() {
        return Step::Refuse("screen: off or the time is over".into());
    }
    let Some(mut s) = state() else { return Step::Refuse("screen: off".into()) };
    let queued = s.answer(PASS.get(), Slotted::Job(job));
    Step::Refuse(if queued { "screen: queued" } else { "screen: no slot for the pass" }.into())
}

/// The present hook: `surface` is about to be presented, with the slot of the pass that drew it or none.
pub fn presented(surface: u64) {
    if let Some(mut s) = state() {
        s.presented(surface);
    }
}

/// A frame's buffer as the reader gives it.
pub struct Buffer {
    pub id: u64,
    pub fd: i32,
    pub width: u32,
    pub height: u32,
    /// Pixels a row.
    pub stride: u32,
}

/// Whether the frame `(surface, buffer)` fits what was seen: a window image is always the same buffer.
fn same_buffer(seen: &mut Vec<(u64, u64)>, surface: u64, buffer: u64) -> bool {
    match seen.iter().find(|(s, b)| *s == surface || *b == buffer) {
        Some(&(s, b)) => (s, b) == (surface, buffer),
        None => {
            seen.push((surface, buffer));
            true
        }
    }
}

/// The reader's end, once per frame, in order: `vulkan_done` waits for Vulkan's picture (false: it did not come). True:
/// the buffer holds our picture.
pub fn draw(b: &Buffer, vulkan_done: impl FnOnce() -> bool) -> bool {
    crate::cpu::place_this_thread("the reader");
    let Some(mut s) = state() else { return false };
    let Some((surface, slot)) = s.frames.pop_front() else {
        missed("no present for it");
        return false;
    };
    if !same_buffer(&mut s.buffers, surface, b.id) {
        // A present was lost or the window was made again: start over with the next one.
        s.frames.clear();
        s.buffers.clear();
        missed("frame order lost, starting over");
        return false;
    }
    drop(s);
    let Some(slot) = slot else {
        missed("no pass for it");
        return false;
    };
    let began = Instant::now();
    let job = match slot.take(JOB_WAIT) {
        Ok(job) => job,
        Err(why) => {
            missed(&why);
            return false;
        }
    };
    let ready = began.elapsed();
    if !vulkan_done() {
        missed("Vulkan's fence");
        return false;
    }
    let waited = began.elapsed();
    let (mut reused, mut came, mut copied, mut in_place) = (0, waited, waited, false);
    let drawn = (|| -> Result<(), Step> {
        crate::guest_tex::wait_late(&job.textures).map_err(Step::Refuse)?;
        came = began.elapsed();
        let own = crate::guest_tex::late_dmabufs(&job.textures, &job.changes).map_err(Step::Refuse)?
            .map(|(textures, changes)| Job { snap: job.snap.clone(), changes, textures, format: job.format });
        if own.is_none() {
            crate::guest_tex::fill_late(&job.textures).map_err(Step::Refuse)?;
        }
        copied = began.elapsed();
        let mut kicker = KICKER.get().and_then(|k| k.lock().ok()).ok_or_else(|| Step::Fault("no kicker".into()))?;
        kicker.set_format(job.format)?;
        kicker.set_screen(b.fd, (b.width, b.height), b.stride)?;
        in_place = own.is_some();
        let k = match own.as_ref().map(|own| kicker.kick_screen(own)) {
            // Refused before anything ran: the same frame with our copy of its picture.
            Some(Err(Step::Refuse(why))) => {
                reims_vgpu_vulkan::offload::late_dmabufs_off(&why);
                in_place = false;
                crate::guest_tex::fill_late(&job.textures).map_err(Step::Refuse)?;
                kicker.kick_screen(&job)?
            }
            Some(k) => k?,
            None => kicker.kick_screen(&job)?,
        };
        reused = kicker.reused;
        match k.fence.wait(Duration::ZERO) {
            FenceWait::Signalled => Ok(()),
            f => Err(Step::Fault(format!("fence {f:?}"))),
        }
    })();
    match drawn {
        Ok(()) => {
            ROW.fetch_add(1, Ordering::Relaxed);
            let n = DRAWN.fetch_add(1, Ordering::Relaxed) + 1;
            let own = IN_PLACE.fetch_add(in_place as u64, Ordering::Relaxed) + in_place as u64;
            TIMES.note([ready, waited - ready, copied - waited, began.elapsed() - copied]);
            if n <= 5 || n % 100 == 0 {
                eprintln!("smelt-hybrid: screen: {n} frames drawn ({reused} from the job before); us for the job, Vulkan's fence, the copy, ours: this one {:?}, mean {:?}; {own} with no copy of ours, this one's picture came after {} us",
                    [ready, waited - ready, copied - waited, began.elapsed() - copied].map(|d| d.as_micros()), TIMES.mean(), (came - waited).as_micros());
            }
            if n == 100 {
                crate::iosgpu::QUIET.store(true, Ordering::Relaxed);
            }
            true
        }
        Err(Step::Refuse(why)) => {
            missed(&why);
            false
        }
        Err(Step::Fault(why)) => {
            missed(&why);
            off(&why);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(format: u64) -> Slotted {
        Slotted::Job(Job { snap: Arc::new(Snapshot { parts: Default::default(), bufs: Vec::new() }), changes: vec![], textures: vec![], format })
    }

    /// Passes and presents overlap: the executor answers late, and each present gets its own pass's job.
    #[test]
    fn a_present_gets_its_own_passs_job_whenever_it_comes() {
        let mut s = State::default();
        s.expect(7, 1);
        s.expect(9, 2);
        s.presented(1);
        assert!(s.answer(9, job(92)) && !s.answer(9, job(93)) && !s.answer(8, job(8)));
        s.presented(2);
        s.presented(3);
        let slot = |s: &mut State| s.frames.pop_front().unwrap();
        let (one, two) = (slot(&mut s), slot(&mut s));
        assert_eq!((one.0, two.0), (1, 2));
        assert_eq!(two.1.unwrap().take(Duration::ZERO).unwrap().format, 92);
        let one = one.1.unwrap();
        let late = std::thread::spawn({ let one = one.clone(); move || one.take(Duration::from_secs(5)).unwrap().format });
        assert!(s.answer(7, job(71)));
        assert_eq!(late.join().unwrap(), 71);
        assert_eq!(one.take(Duration::ZERO).err().unwrap(), "taken");
        assert!(slot(&mut s).1.is_none(), "a present with no pass of ours");
        assert!(s.open.is_empty() && s.passes.is_empty());
    }

    #[test]
    fn a_pass_without_a_job_says_why() {
        let mut s = State::default();
        s.expect(1, 5);
        s.expect(2, 5);
        s.answer(2, Slotted::None("refused".into()));
        s.presented(5);
        let slot = s.frames.pop_front().unwrap().1.unwrap();
        assert_eq!((slot.seq, slot.take(Duration::ZERO).err().unwrap()), (2, "refused".into()));
        assert!(s.passes.is_empty(), "the pass drawn over is gone");
        s.expect(3, 5);
        s.presented(5);
        assert!(s.frames.pop_front().unwrap().1.unwrap().take(Duration::from_millis(1)).err().unwrap().contains("no job after"));
        for i in 0..40 {
            s.expect(10 + i, i);
        }
        assert_eq!(s.passes.len(), MOST);
    }

    #[test]
    fn a_window_image_keeps_its_buffer() {
        let mut seen = Vec::new();
        assert!(same_buffer(&mut seen, 1, 10) && same_buffer(&mut seen, 2, 20) && same_buffer(&mut seen, 1, 10));
        assert!(!same_buffer(&mut seen, 1, 20), "two images swapped: a frame was lost");
        assert!(!same_buffer(&mut seen, 3, 10));
    }
}
