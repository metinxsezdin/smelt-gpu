//! Smelt draws straight into the buffer the phone shows (`SMELT_SCREEN=1`, replace mode).
//!
//! gpu-host's window is an `AImageReader`'s (iDroid `gpu/host/display_out.hpp`): each frame Vulkan presents comes back as an
//! `AHardwareBuffer`, whose handle goes to the app. gpu-host resolves the reader's functions in our library first (it is
//! first in its DT_NEEDED), so hybrid-lib's `AImageReader_acquireNextImageAsync` sees each frame before it is sent. There,
//! after Vulkan's fence, our job for that frame draws over it: no copy of the picture, and no use of an image Vulkan owns.
//!
//! Order: the hook's executor prepares the display pass's job ([`queue`]) while the commit waits for its answer; the present
//! hook ties it to the present ([`presented`]); the reader gives the frames in the order presented ([`draw`]). A frame
//! with no job, a refusal or a fault keeps Vulkan's picture. A hang or a fault turns this off for the session.
//!
//! The buffers must be linear: `AImageReader_newWithUsage` is given a CPU usage too ([`USAGE`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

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

struct State {
    /// The job prepared since the last present.
    latest: Option<Job>,
    /// One entry a present, oldest first: the window image's texture and its job.
    frames: VecDeque<(u64, Option<Job>)>,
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
/// Frames drawn in a row, back to 0 when one was not.
static ROW: AtomicU64 = AtomicU64::new(0);
/// Frames whose Vulkan draw was left out, and those of them that Smelt then did not draw (a visible fault).
static ALONE: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);
/// Frames in a row before Vulkan stops drawing the pass.
const TRUST_AFTER: u64 = 30;

/// `SMELT_SCREEN=1`.
pub fn wanted() -> bool {
    static W: OnceLock<bool> = OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_SCREEN").ok().as_deref() == Some("1"))
}

pub fn install(kicker: ReplayKicker, time: Duration) {
    let _ = KICKER.set(Mutex::new(kicker));
    let _ = TIME.set(time);
    let _ = STATE.set(Mutex::new(State { latest: None, frames: VecDeque::new(), buffers: Vec::new() }));
}

/// Whether frames are still taken (not off, and the time is not over).
pub fn active() -> bool {
    !OFF.load(Ordering::Relaxed) && TIME.get().is_some_and(|t| FIRST.get().is_none_or(|f| f.elapsed() <= *t))
}

/// `SMELT_ALONE=1`: asked at each draw of an offered pass. True for the display's own pass once Smelt drew
/// [`TRUST_AFTER`] frames in a row: Vulkan then does not draw it. A frame Smelt misses gives the pass back at once.
pub fn draws_alone(rec: &reims_vgpu_vulkan::offload::PassRecord) -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    if !*WANTED.get_or_init(|| std::env::var("SMELT_ALONE").ok().as_deref() == Some("1")) || ROW.load(Ordering::Relaxed) < TRUST_AFTER {
        return false;
    }
    let present = rec.pipelines.len() == 1 && rec.pipelines.values().all(|p| p.vertex.name == crate::guest_tex::PRESENT_VERTEX);
    if !present || !active() {
        return false;
    }
    let n = ALONE.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n % 100 == 0 {
        eprintln!("smelt-hybrid: screen: {n} frames without Vulkan's draw, {} missed", MISSED.load(Ordering::Relaxed));
    }
    true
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

/// The executor's end: keeps `job` for the next present. The answer is always a refusal, so Vulkan's picture is not touched.
pub fn queue(job: Job) -> Step {
    FIRST.get_or_init(Instant::now);
    if !active() {
        return Step::Refuse("screen: off or the time is over".into());
    }
    let Some(mut s) = state() else { return Step::Refuse("screen: off".into()) };
    s.latest = Some(job);
    Step::Refuse("screen: queued".into())
}

/// The present hook: `surface` is about to be presented, with the job prepared for it or none.
pub fn presented(surface: u64) {
    if let Some(mut s) = state() {
        let job = s.latest.take();
        s.frames.push_back((surface, job));
        if s.frames.len() > 16 {
            // The reader takes no frames (the app shows nothing): nothing to keep.
            s.frames.clear();
        }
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
    let Some((surface, job)) = s.frames.pop_front() else {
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
    let Some(job) = job else {
        missed("no job");
        return false;
    };
    drop(s);
    let began = Instant::now();
    if !vulkan_done() {
        missed("Vulkan's fence");
        return false;
    }
    let waited = began.elapsed();
    let mut reused = 0;
    let drawn = (|| -> Result<(), Step> {
        let mut kicker = KICKER.get().and_then(|k| k.lock().ok()).ok_or_else(|| Step::Fault("no kicker".into()))?;
        kicker.set_format(job.format)?;
        kicker.set_screen(b.fd, (b.width, b.height), b.stride)?;
        let k = kicker.kick_screen(&job)?;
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
            if n <= 5 || n % 100 == 0 {
                eprintln!("smelt-hybrid: screen: {n} frames drawn ({reused} from the job before); this one: Vulkan's fence {} us, ours {} us", waited.as_micros(), (began.elapsed() - waited).as_micros());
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

    #[test]
    fn a_window_image_keeps_its_buffer() {
        let mut seen = Vec::new();
        assert!(same_buffer(&mut seen, 1, 10) && same_buffer(&mut seen, 2, 20) && same_buffer(&mut seen, 1, 10));
        assert!(!same_buffer(&mut seen, 1, 20), "two images swapped: a frame was lost");
        assert!(!same_buffer(&mut seen, 3, 10));
    }
}
