//! iOS's UI passes at iOS's pace (`uilive`): the time of each step of a job, and the session that keeps what every job needs.
//!
//! # The steps' times
//! [`begin`], [`lap`] and [`line`] time one job on its thread. A lap outside a job costs nothing and says nothing, so the paths this shares with the
//! screen (`pvrexec`) have theirs without a switch.
//!
//! # The session (`SMELT_UI_SESSION=1`)
//! Finished and checked jobs go through [`Session`] instead of a connection each (`ReplayKicker::kick_finished`). It has up to `SMELT_UI_SLOTS` slots. A slot
//! is an address space with all a job needs, at the addresses of every job so far: connection, contexts, free lists, GPU-only buffers, a target, and the
//! memory of the jobs, which only grows. A job's words are compared with a copy of what the slot holds, and what differs is written.
//!
//! - A slot's memory changes only when its job is done and its picture let go.
//! - Two jobs can fly at once only in two slots, so in two address spaces: nothing of one is mapped in the other. Nobody asks for that yet, and it has not
//!   run on the phone. A job that reads another's target waits for it on the CPU.
//! - No slot runs a program where it had another one, or none: such a job gets another slot, so each new compile makes one. New words of data at an old address are what every job after the first
//!   brings; that the GPU sees them is known of the screen's session for an image entry, of the rest only by the first run.
//! - Pages the GPU writes are found by reading back, and written whole before each kick.
//! - A job of [`make`] is made in the memory of the one before (`uipool`) and says where it differs from its base; only there is it compared with what the slot
//!   holds. The first jobs of a slot and every power of two are compared whole, and one word found so ends the belief for that slot.
//! - Any error after the first call for a job ends the session and the executor, and nothing of either is freed.

use std::cell::RefCell;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

thread_local!(static LAPS: RefCell<Option<Laps>> = const { RefCell::new(None) });

struct Laps {
    start: Instant,
    last: Instant,
    /// In the order first seen; a step that comes again adds to its first.
    steps: Vec<(&'static str, Duration)>,
    /// What else the line says.
    said: Vec<(&'static str, u64)>,
    /// [`used`] at [`mark`].
    mark: (u64, u64, u64),
}

/// What this thread used so far: pages touched for the first time (minor faults), and microseconds on a CPU; and the CPU it is on. Zeros where the system does not
/// say it of a thread.
fn used() -> (u64, u64, u64) {
    // For the tests: the whole process's faults, whose struct begins the same.
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" { fn getrusage(who: i32, usage: *mut i64) -> i32; }
        let mut u = [0i64; 18];
        // SAFETY: room for the whole struct.
        unsafe { getrusage(0, u.as_mut_ptr()) };
        return (u[8] as u64, 0, 0);
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unsafe extern "C" {
            fn getrusage(who: i32, usage: *mut i64) -> i32;
            fn clock_gettime(clock: i32, t: *mut i64) -> i32;
            fn sched_getcpu() -> i32;
        }
        // struct rusage on 64-bit Linux: two timevals, then 14 longs, of which ru_minflt is the fifth. RUSAGE_THREAD is 1, CLOCK_THREAD_CPUTIME_ID 3.
        let (mut u, mut t) = ([0i64; 18], [0i64; 2]);
        // SAFETY: room for each whole struct.
        let cpu = unsafe { (getrusage(1, u.as_mut_ptr()), clock_gettime(3, t.as_mut_ptr()), sched_getcpu()).2 };
        return (u[8] as u64, t[0] as u64 * 1_000_000 + t[1] as u64 / 1000, cpu.max(0) as u64);
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    (0, 0, 0)
}

/// From here to [`mark_end`] the thread's own use is counted: wall time far above `cpu-us` is time off the CPU; many faults, fresh memory; neither, a slow core.
pub fn mark() {
    LAPS.with_borrow_mut(|l| if let Some(l) = l { l.mark = used() });
}

pub fn mark_end() {
    let Some(m) = LAPS.with_borrow(|l| l.as_ref().map(|l| l.mark)) else { return };
    let u = used();
    // The Mac counts the whole process and may count down; a small wrong number, not a panic.
    say("faults", u.0.saturating_sub(m.0));
    say("cpu-us", u.1.saturating_sub(m.1));
    say("core", u.2);
}

/// A job starts on this thread; what an earlier one left unsaid is dropped.
pub fn begin() {
    let now = Instant::now();
    LAPS.set(Some(Laps { start: now, last: now, steps: Vec::with_capacity(32), said: Vec::new(), mark: (0, 0, 0) }));
    crate::ways::next_job().for_each(|(name, on)| say(name, on as u64));
}

/// The steps from here on, for a tool that has taken those of the making already ([`steps`]). No job begins with it.
#[cfg(feature = "timing")]
pub fn again() {
    let now = Instant::now();
    LAPS.set(Some(Laps { start: now, last: now, steps: Vec::with_capacity(16), said: Vec::new(), mark: (0, 0, 0) }));
}
/// Those, in nanoseconds, and what was said beside them.
#[cfg(feature = "timing")]
pub fn inside() -> (Vec<(&'static str, u64)>, Vec<(&'static str, u64)>) {
    LAPS.take().map(|l| (l.steps.iter().map(|(n, d)| (*n, d.as_nanos() as u64)).collect(), l.said)).unwrap_or_default()
}
/// A step that only the timing tool tells apart: the forecast of a row (`uilive::row`) counts by the names of the others.
fn part(_name: &'static str) {
    #[cfg(feature = "timing")]
    lap(_name);
}

/// What the steps on this thread said so far (`turn`'s line has steps of its own): it is not said again.
pub fn said() -> String {
    LAPS.with_borrow_mut(|l| {
        let Some(l) = l else { return String::new() };
        let all = |v: Vec<(&'static str, u64)>| v.into_iter().map(|(n, x)| format!(" {n}={x}")).collect::<String>();
        let steps = std::mem::take(&mut l.steps).into_iter().map(|(n, d)| (n, d.as_micros() as u64)).collect();
        format!(" in the session us:{};{}", all(steps), all(std::mem::take(&mut l.said)))
    })
}

/// What `f` does is none of this thread's job: its steps are not counted.
pub fn apart<T>(f: impl FnOnce() -> T) -> T {
    let was = LAPS.take();
    let r = f();
    LAPS.set(was);
    from_here();
    r
}

/// The next step of this thread's job begins here: `turn` counts what was before it.
pub fn from_here() {
    LAPS.with_borrow_mut(|l| if let Some(l) = l { l.last = Instant::now() });
}

/// The step `name` ends here: it took the time since the one before it.
pub fn lap(name: &'static str) {
    LAPS.with_borrow_mut(|l| {
        let Some(l) = l else { return };
        let now = Instant::now();
        let d = now - l.last;
        l.last = now;
        match l.steps.iter_mut().find(|s| s.0 == name) {
            Some(s) => s.1 += d,
            None => l.steps.push((name, d)),
        }
    });
}

/// A number for the job's line.
pub fn say(name: &'static str, n: u64) {
    LAPS.with_borrow_mut(|l| if let Some(l) = l { l.said.push((name, n)) });
}

/// The job's steps in microseconds, and its end. None: no job began on this thread.
pub fn steps() -> Option<(Vec<(&'static str, u64)>, u64)> {
    let l = LAPS.take()?;
    Some((l.steps.iter().map(|(n, d)| (*n, d.as_micros() as u64)).collect(), l.start.elapsed().as_micros() as u64))
}

/// What these steps of the job on this thread took so far, in microseconds.
pub fn took(steps: &[&str]) -> u64 {
    LAPS.with_borrow(|l| l.iter().flat_map(|l| &l.steps).filter(|s| steps.contains(&s.0)).map(|s| s.1.as_micros() as u64).sum())
}

/// [`steps`] as one line for the log.
pub fn line() -> Option<String> {
    let said: String = LAPS.with_borrow(|l| l.iter().flat_map(|l| &l.said).map(|(n, x)| format!(" {n}={x}")).collect());
    let (s, all) = steps()?;
    let (n, us) = (PLANS.0.load(Relaxed), PLANS.1.load(Relaxed));
    let s: Vec<String> = s.iter().map(|(n, us)| format!("{n}={us}")).collect();
    Some(format!("steps us: {} all={all};{said} plan={}ns mean of {n}", s.join(" "), us.checked_div(n).unwrap_or(0)))
}

/// Passes planned, and the nanoseconds that took. On iOS's own thread, so not a step of a job.
static PLANS: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));

/// Times `f`, which decides about one pass at its end.
pub fn planned<T>(f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    PLANS.0.fetch_add(1, Relaxed);
    PLANS.1.fetch_add(t.elapsed().as_nanos() as u64, Relaxed);
    r
}

// ---- The session ----

use crate::pvrexec::draw::job::{self, is_ts, Flight, Ground, Timing};
use crate::pvrexec::{ExecError, HostRegion};
use smelt_cmd::snap::{Buf, Snapshot};
use smelt_cmd::Desc;
use smelt_kmd::{Buffer, Place, Transport};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Whether finished UI jobs go through the session (`SMELT_UI_SESSION=1`).
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SMELT_UI_SESSION").is_ok_and(|v| v == "1"))
}

/// Whether jobs are also built without what never changes ([`make`]): `SMELT_UI_SLIM=1`, in the session only.
pub fn slim() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    on() && *ON.get_or_init(|| std::env::var("SMELT_UI_SLIM").is_ok_and(|v| v == "1"))
}

/// A job's own windows (`uipass`: constants, then what the pass reads): memory there is mapped in whole [`CHUNK`]s, as each job is of another size.
const GROWING: std::ops::Range<u64> = 0x80_1000_0000..0x80_4000_0000;
/// The largest buffer (`render` takes no larger one).
const CHUNK: u64 = 0x10_0000;
const PAGE: u64 = 0x1000;
/// The base's vertex and readback buffers, which no word of a job names (`iosgpu` moves them for every job): here for all jobs of a slot. Below
/// [`GROWING`], above every address of the vendor's in the grabs.
const UNUSED_VA: u64 = 0x80_0c00_0000;
/// The most memory a job has, and a slot holds, of all its jobs: one that would grow past it makes room for a new one.
const JOB_MOST: u64 = 0x700_0000;
const HELD_MOST: u64 = 0x800_0000;
/// With `SMELT_UI_LOOK=0`: after each of a slot's first jobs, and later at every power of two, all its memory is read back; after the others one page.
const LEARN: u32 = 3;
/// The pages the GPU writes in every job with the tail pointer array at its old place (shadow118 and all screen sessions after it).
const OLD_TAIL_PAGES: [u64; 3] = [0x80_0002_0000, 0x80_0002_1000, 0x80_0002_2000];
/// The buffer the fragment context's data names (`build::ctx_frag`). The GPU wrote 136 words of its first page once in 110 jobs (sess2): probably a context switch.
const CONTEXT_PAGES: [u64; 2] = [0x80_0012_0000, 0x80_0012_1000];

/// Addresses the GPU runs programs from: USC and PDS code, and the 0xed entries that name them. The PDS buffer at 0xda00020000 is data.
fn code(va: u64) -> bool {
    match va >> 32 {
        0xe0 | 0xed => true,
        0xda => !(0xda_0002_0000..0xda_0004_0000).contains(&va),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub wait_ms: i32,
    pub hang_us: u64,
    pub total_us: u64,
}

/// The run's switches of the session.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// `SMELT_UI_SLOTS` (3, at most 6): address spaces, each with a connection, contexts, memory and a target of its own.
    pub slots: usize,
    /// The tail pointer array in the buffer the vendor gives it (`Layout::extra`), as in every long run so far (all1 to all3: 930 equal submits).
    /// `SMELT_UI_TAILS=0`: over pm4's state record and the pages behind it, as before that.
    pub tails: bool,
    /// All of a slot's memory is read back after every job, so no job runs on a page the GPU changed unseen. `SMELT_UI_LOOK=0`: see [`LEARN`].
    pub look: bool,
    /// `SMELT_UI_APPEND=1`: a slot also takes a job that has new programs where it held zeros. Else each new compile brings a new slot.
    pub append: bool,
    /// `SMELT_UI_TIMELINES=1`: a slot's two timelines are kept for all its kicks. Else each kick makes its own, as every job so far.
    pub timelines: bool,
    /// `SMELT_UI_FENCES=1`: a job that must come after others goes to the kernel at once, and the GPU waits for them ([`smelt_kmd::Fence::after`]). Else the CPU does.
    pub fences: bool,
}

impl Settings {
    fn from_env() -> Settings {
        let var = |k: &str| std::env::var(k).ok();
        Settings { slots: var("SMELT_UI_SLOTS").and_then(|v| v.trim().parse().ok()).unwrap_or(3).clamp(1, 6), tails: var("SMELT_UI_TAILS").is_none_or(|v| v != "0"),
            look: var("SMELT_UI_LOOK").is_none_or(|v| v != "0"), append: var("SMELT_UI_APPEND").is_some_and(|v| v == "1"),
            timelines: var("SMELT_UI_TIMELINES").is_some_and(|v| v == "1"), fences: var("SMELT_UI_FENCES").is_some_and(|v| v == "1") }
    }
}

/// How many jobs a session of this process takes at once.
pub fn slots() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| Settings::from_env().slots)
}

/// A finished job (`ReplayKicker::finish`, checked by `uipass::check`).
pub struct Job<'a> {
    pub desc: &'a Desc,
    pub snap: &'a Snapshot,
    /// The target's bytes before the job (None: as the job before left them), then its earlier rows: (rows, bytes of one, bytes from one to the next).
    pub fill: Option<u8>,
    pub before: Option<(&'a [u8], usize, usize)>,
    /// Jobs that must be done first.
    pub after: &'a [u64],
    /// What the pass reads is written whole, as another pass's would be, though it may be there already ([`burst`]).
    pub anew: bool,
    /// Where it differs from its base, if that is known (`uipool`): the rest need not be compared with what the slot holds.
    pub changes: Option<crate::uipool::Changes>,
    /// It samples the target of another job of this session.
    pub source: Option<Source>,
    /// It draws into the target of this other job, over what is there: a pass that loads the picture of the one before. `after` names every job on its way that draws there or
    /// samples it.
    pub onto: Option<u64>,
    /// It may read that picture before it is drawn. For a tool that shows what waiting is worth, never for a picture anybody uses.
    pub unordered: bool,
    pub beside: Beside<'a>,
}

/// Jobs that are to go at once, tried one after the other ([`Session::make_room`]).
pub struct Trial<'a> {
    /// Asked before each slot that is made. An error: it is not, and nothing is over.
    pub may: &'a mut dyn FnMut() -> Result<(), String>,
    /// Where what the next one reads will lie in its address space: address and bytes.
    pub clear: Vec<(u64, u64)>,
    /// The slots that are taken, by their numbers, and how many were made.
    pub taken: Vec<u32>,
    pub made: usize,
}

/// The most slots for jobs that bring their target.
pub const ROOM_MOST: usize = 32;

/// Asked right before a kick whether the job may go. An error: it is not sent.
pub type Ask<'a> = dyn Fn() -> Result<(), String> + 'a;

/// A buffer that was made for pictures of ours to land in (SHARED-TARGETS.md, "Where the other passes land"): another driver made its memory and copies out of it, but nobody else draws
/// there, and nothing of iOS's is in it. So a job into one may be sent while an earlier one still runs, which a job into iOS's own image may not.
///
/// It gives one [`Landing`] at a time, and the next only when nobody holds the last one: not the job, whose picture may not be drawn yet, and not whoever copies the picture out
/// ([`Landing::reader`]). So no job can draw over a picture that is still wanted, and after a job that never ended the buffer gives nothing any more.
pub struct LandingBuffer(Arc<Memory>);

struct Memory {
    fd: i32,
    /// What holds the descriptor open and the memory there.
    _keep: Arc<dyn std::any::Any + Send + Sync>,
}

impl LandingBuffer {
    /// The dma-buf `fd`, open while `keep` lives. **Said by whoever made the memory for this, at the place where it is made, and by nobody else:** where a descriptor came from cannot
    /// be seen on it.
    pub fn made(fd: i32, keep: Arc<dyn std::any::Any + Send + Sync>) -> LandingBuffer {
        LandingBuffer(Arc::new(Memory { fd, _keep: keep }))
    }

    /// The buffer for one more job; None: the last one's picture is still drawn or read.
    pub fn next(&mut self) -> Option<Landing> {
        Arc::get_mut(&mut self.0)?;
        Some(Landing { memory: self.0.clone(), used: AtomicBool::new(false), on: None })
    }
}

/// A [`LandingBuffer`] for one job.
pub struct Landing {
    memory: Arc<Memory>,
    /// A job was laid out for it.
    used: AtomicBool,
    /// The job that drew there before, and that this one goes on after.
    on: Option<u64>,
}

impl Landing {
    /// The same buffer for one job more, which goes on in the picture that job `t` leaves there. A session refuses it if it does not come after `t`.
    pub fn on(&self, t: u64) -> Landing {
        Landing { memory: self.memory.clone(), used: AtomicBool::new(false), on: Some(t) }
    }

    /// Held by whoever reads the picture, another driver's command buffer say, until it is done.
    pub fn reader(&self) -> LandingReader {
        LandingReader { _memory: self.memory.clone() }
    }
}

/// While it lives the picture stays as it is.
pub struct LandingReader {
    _memory: Arc<Memory>,
}

/// Memory of this process, whole pages, at `va` of a job: mapped at the first job that names it, and left there while the slot's next ones do. Nobody writes to it while such a job runs.
#[derive(Clone, Copy)]
pub struct Host<'a> {
    pub va: u64,
    pub memory: &'a Arc<HostRegion>,
    /// The kernel writes the CPU's lines of it back, after [`Beside::ask`] and before the kick.
    pub clean: bool,
}

/// What of a job is another driver's, handed over for as long as the job runs (`uishared`). Nothing, by default.
#[derive(Clone, Copy, Default)]
pub struct Beside<'a> {
    /// Its TA command, if not `build::ta(desc)`.
    pub ta: &'a [u32],
    /// Pictures in dma-bufs, whole, each at its address: `uishared` gives a memory the same one every time.
    pub textures: &'a [(u64, Arc<HostRegion>)],
    /// Texels of ours that later jobs will name again, each at its address: written where a slot does not have them yet.
    pub texels: &'a [Texels],
    /// The target is this dma-buf, not the slot's own memory. The CPU touches neither.
    pub into: Option<i32>,
    /// The target is this buffer. Not with `into`, and one job for each [`Landing`].
    pub landing: Option<&'a Landing>,
    pub ask: Option<&'a Ask<'a>>,
    /// What the job must come after holds back its 3D alone; its TA runs at once. Only for a job whose vertices read nothing of those jobs: `kick-3d-fence-vertex-reads` is the caller's to refuse, who knows
    /// the pass. Refused as `kick-3d-fence-unproven` unless a tool said [`Session::let_pixels_wait`]: no job of ours has shown yet that the GPU keeps to it.
    pub pixels: bool,
    /// Memory of this process that the job reads where it lies. For a tool (examples/ui_inplace.rs): no pass of iOS's has any.
    pub host: Option<Host<'a>>,
    /// Its number, one of those that [`Session::numbers`] set aside: it may be laid before one that goes before it.
    pub number: Option<u64>,
    /// The slot it was tried with ([`Session::make_room`]), if that is free and takes it still. Jobs that are not laid in their order would else take each other's.
    pub slot: Option<u32>,
}

/// Texels that never change, by a number that stands for them alone (`uishared::PLACED`).
#[derive(Clone)]
pub struct Texels {
    pub va: u64,
    pub id: u64,
    pub bytes: Arc<Vec<u8>>,
}

/// Memory in a slot's address space that is not one job's: another driver's, or [`Texels`].
struct Brought {
    va: u64,
    /// Its number (`LateDmaBuf::id`, [`Texels::id`]): another's at the address takes its place.
    id: u64,
    len: u64,
    /// The last job that named it.
    used: u64,
    memory: Vec<Buffer<'static>>,
    /// A block of iOS's buffers ([`crate::uirings`]), behind the wrap of it, and when a job last named it. As long as we have it iOS's own release of that memory waits, so it goes after [`BLOCK_FOR`].
    block: Option<(Arc<HostRegion>, Instant)>,
}
const BLOCK_FOR: std::time::Duration = std::time::Duration::from_secs(2);
/// As `uishared::BLOCK`: a block's number is no dma-buf's.
const BLOCK: u64 = 1 << 61;
/// How much of it a slot keeps for later jobs. An import keeps the memory alive after its owner let go of it, so what no job named lately goes.
/// The number: one pass of iOS's largest names 31, and two frames of it came in turn; with 48 each threw the other's out, every time (picture2, 2027-01-01).
const BROUGHT_MOST: (usize, u64) = (128, 0x600_0000);

/// Memory of a slot that stays mapped, and what it holds.
struct Held {
    words: Vec<u32>,
    /// None: a texture-state page (written through the heap).
    buf: Option<&'static Buffer<'static>>,
}

enum State {
    Free,
    /// Laid out, not given to the kernel yet.
    Laid(u64, Box<Laid>),
    /// On its way to the GPU or on it.
    Flying(u64, Flight, bool),
    /// Done; the picture is still wanted, or nobody asked for it (false) and the CPU cannot read it.
    Done(u64, Timing, bool),
}

/// The first `len` bytes (whole pages) of job `job`'s target, at `va` in the address space of the one that reads it. `Job::after` must name `job` while it is not done.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub va: u64,
    pub len: u64,
    pub job: u64,
}

/// When a job was sent and ended, by the kernel's clock (ns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ends {
    /// The kick call's begin and end: the kernel had the job at some time between.
    pub kicked: u64,
    pub returned: u64,
    pub ta: u64,
    pub d3: u64,
    /// How many fences that were not done the kernel was told to wait for.
    pub waits: usize,
}

/// What a kick needs of a job in its slot.
struct Laid {
    desc: Desc,
    d3: Vec<u32>,
    /// Its TA command, if not `build::ta(desc)`.
    ta: Vec<u32>,
    after: Vec<u64>,
    read: bool,
    /// It is not sent unasked ([`Beside::ask`]).
    asks: bool,
    /// [`Beside::pixels`].
    pixels: bool,
    /// Into a [`Landing`].
    lands: bool,
}

/// One address space, and the job in it. Its memory changes only while it is [`State::Free`]: so never before the fence of the job that reads it.
struct Slot {
    /// Which it was of those made.
    number: u32,
    settings: Settings,
    ground: Ground,
    held: BTreeMap<u64, Held>,
    contexts: (Vec<u32>, Vec<u32>),
    image: (u64, u64),
    /// Memory behind a partial render, for the jobs that name it (3D +0x220): address, bytes and the kernel's object. It goes with the connection.
    spill: Option<(u64, u64, smelt_kmd::SpillBuffer<'static>)>,
    /// Its own target. None: every job of it brings one ([`Beside::into`]), which is in the address space while that job runs.
    target: Option<Arc<HostRegion>>,
    into: Option<Buffer<'static>>,
    /// The landing its job draws into, held until the job is done; for good if it never is.
    landing: Option<Arc<Memory>>,
    brought: Vec<Brought>,
    tails: Option<&'static Buffer<'static>>,
    /// Pages the GPU was seen to write: written whole before each kick.
    dirty: BTreeSet<u64>,
    /// The page read back next.
    next: u64,
    jobs: u32,
    /// The ticket it was last given.
    used: u64,
    /// What it was given when it was made of what every job comes without ([`Session::rest`]).
    rest: Arc<Vec<Buf>>,
    /// What the job before said of itself; `trust`: such words were right so far.
    last: Option<crate::uipool::Changes>,
    trust: bool,
    /// Another slot's target, mapped for this one's last job to read.
    source: Option<(Buffer<'static>, Arc<HostRegion>)>,
    /// Memory of the process's own, mapped for its last job to read ([`Beside::host`]); and whether the next kick cleans it.
    host: Option<(Buffer<'static>, Arc<HostRegion>)>,
    clean: bool,
    /// Another slot's target, into which its last job drew; `into` maps it.
    onto: Option<Arc<HostRegion>>,
    /// The last job that drew into its own target, of whichever slot.
    drawn: u64,
    /// The last job's times ([`Session::ends`]).
    ends: Option<Ends>,
    /// Its last job's writes were not looked for yet: in all of its memory, or in one page.
    unlooked: Option<bool>,
    /// Somebody waits for its job's end ([`Beside::ask`]).
    waited_for: bool,
    /// Another driver's sync file its job on its way was told to wait for ([`Session::kick_behind_another_driver`]).
    behind: Option<OwnedFd>,
    state: State,
}

pub struct Session {
    slots: Vec<Slot>,
    limits: Limits,
    pub settings: Settings,
    /// What every job has beside its own buffers, always the same: it goes into a slot when that is made.
    pub rest: Arc<Vec<Buf>>,
    tickets: u64,
    /// Numbers that were set aside and no job has yet ([`Session::numbers`]).
    aside: std::collections::BTreeSet<u64>,
    /// When the last finished job ended (the kernel's clock, ns).
    ended_ns: u64,
    /// Why it runs nothing more.
    over: Option<String>,
    made: u32,
    /// Of the last kicks ([`Session::kicks`]): how long nothing of ours had run before it, and how long the call took, in microseconds.
    kicks: std::collections::VecDeque<(u64, u64)>,
    /// A tool said that its kicks may wait for another driver ([`Session::let_kicks_wait_for_others`]).
    others: bool,
    /// Slots for jobs that bring their target, and as many as this beside the others: [`Session::make_room`]. 0: they share `Settings::slots` with the others, first come, first served.
    room: usize,
    /// No more of them are made: [`Session::make_none`].
    full: bool,
    /// How often one of them came or went.
    changed: u32,
    /// [`Session::let_one_be_dropped`].
    dropped: Option<u64>,
    /// [`Session::let_pixels_wait`].
    pixels: bool,
}

// SAFETY: as `job::Session`: the raw pointers inside belong to the session alone, which is used under the executor's lock.
unsafe impl Send for Session {}

fn kmd(e: smelt_kmd::Error) -> ExecError {
    ExecError::Kmd(e.to_string())
}

type Open = dyn Fn() -> Result<Box<dyn Transport>, String> + Send + Sync;

/// What a slot for `d` maps besides the job (what the GPU has to itself, the target, the memory behind a partial render) and lies over something that every job brings along (`rest`): that place, and where the
/// other begins. The layout goes by the target's size: behind a small target of its own the buffer of the tail pointers can come to lie over pm4's. No slot can be made then, for the kernel gives no address
/// twice, and to try it would end the session.
fn over_rest(d: &Desc, snap: &Snapshot, rest: &[Buf]) -> Option<((u64, u64), u64)> {
    job::places(d, snap).into_iter().find_map(|p| Some((p, rest.iter().find(|b| b.va < p.0 + p.1 && p.0 < b.va + 4 * b.words.len() as u64)?.va)))
}

// What [`Session::rewrite`] wrote on this thread, and where.
#[cfg(test)]
thread_local!(pub(crate) static REWRITTEN: RefCell<Vec<(u64, Vec<u8>)>> = const { RefCell::new(Vec::new()) });

impl Session {
    pub fn new(limits: Limits) -> Session {
        Session::with(limits, Settings::from_env())
    }

    /// (from the kick's return, with the kick), us.
    #[cfg(test)]
    pub(crate) fn limits(&self) -> (u64, u64) { (self.limits.hang_us, self.limits.total_us) }

    pub fn with(limits: Limits, settings: Settings) -> Session {
        eprintln!("smelt-hybrid: ui session: on, {settings:?}");
        Session { slots: Vec::new(), limits, settings, rest: Arc::default(), tickets: 0, aside: Default::default(), ended_ns: 0, over: None, made: 0, kicks: Default::default(), others: false, pixels: false, dropped: None, room: 0, full: false, changed: 0 }
    }

    /// Whether every slot still believes what jobs say of where they wrote, and how many jobs the busiest had.
    #[cfg(test)]
    pub(crate) fn trusted(&self) -> (bool, u32) {
        (self.slots.iter().all(|s| s.trust), self.slots.iter().map(|s| s.jobs as u32).max().unwrap_or(0))
    }

    /// It met an error after its first call for a job, or a hang. Nothing of it may be freed.
    pub fn ended(&self) -> bool {
        self.over.is_some()
    }

    fn end<T>(&mut self, e: ExecError) -> Result<T, ExecError> {
        if self.over.is_none() {
            let sent = self.slots.iter().filter(|s| matches!(s.state, State::Flying(..))).count();
            eprintln!("smelt-hybrid: ui session: OVER: {e:?}; {sent} jobs were with the kernel, all of them count as broken; nothing is freed and nothing more is sent");
            self.over = Some(format!("{e:?}"));
            // Their jobs may write yet, whoever outlives this session: those buffers give no landing any more.
            self.slots.iter().filter_map(|s| s.landing.clone()).for_each(std::mem::forget);
        }
        Err(e)
    }

    /// The memory job `t` was drawn into, while its picture is still what lies there, and nothing on its way does to it what `after` does not name: draw there, or, with
    /// `alone`, sample it.
    fn drawn(&self, t: u64, after: &[u64], alone: bool, unordered: bool) -> Result<Arc<HostRegion>, ExecError> {
        let no = |e: String| Err(ExecError::Region(e));
        let ticket = |s: &Slot| match &s.state { State::Laid(n, _) | State::Flying(n, ..) | State::Done(n, ..) => Some(*n), State::Free => None };
        let Some(target) = self.slots.iter().find(|s| ticket(s) == Some(t)).and_then(|s| s.region().cloned()) else { return no(format!("job {t} is not here, or its picture is another driver's")) };
        let is = |x: Option<&Arc<HostRegion>>| x.is_some_and(|x| Arc::ptr_eq(x, &target));
        if let Some(s) = self.slots.iter().find(|s| is(s.target.as_ref()) && s.drawn != t) {
            return no(format!("job {} drew over job {t}'s picture", s.drawn));
        }
        let open = self.slots.iter().filter(|s| matches!(s.state, State::Laid(..) | State::Flying(..)) && (is(s.region()) || alone && is(s.source.as_ref().map(|x| &x.1))));
        match open.filter_map(ticket).find(|n| !after.contains(n)) {
            Some(n) if !unordered => no(format!("it needs job {t}'s picture, which job {n} is not done with, and does not wait for it")),
            _ => Ok(target),
        }
    }

    /// How many jobs that bring their target go at once.
    pub fn others_at_once(&self) -> usize { if self.room > 0 { self.room } else { self.settings.slots } }

    /// From now on up to `n` slots are for jobs that bring their target (at most [`ROOM_MOST`]), whatever the others have.
    pub fn room_for(&mut self, n: usize) { self.room = self.room.max(n.min(ROOM_MOST)) }

    /// Finds the slot that `job` would get, or makes it and writes the job there; **nothing is sent.** So when its like comes in a turn the slot is there. For several jobs that are to go at once the same `t`.
    pub fn make_room(&mut self, open: &Open, (desc, snap): (&Desc, &Snapshot), t: &mut Trial) -> Result<(), ExecError> {
        if self.room == 0 { return Err(ExecError::Region("no room was asked for".into())) }
        self.lay_or_try(open, &Job { desc, snap, fill: None, before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }, Some(t)).map(drop)
    }

    /// While this is said, a job that brings its target and finds no slot is refused as `row-room`, and none is made. Returns what was said before.
    pub fn make_none(&mut self, on: bool) -> bool { std::mem::replace(&mut self.full, on) }

    /// How often a slot for jobs that bring their target came or went: what [`Session::make_room`] found holds as long as this stands still.
    pub fn room_changed(&self) -> u32 { self.changed }

    /// Gives those slots back that no job is in, with their memory, and how many. The others go on as before [`Session::room_for`].
    pub fn give_back_room(&mut self) -> Result<usize, ExecError> {
        if self.over.is_some() { return Ok(0) }
        self.room = 0;
        let mut n = 0;
        while let Some(i) = self.slots.iter().position(|s| s.target.is_none() && matches!(s.state, State::Free)) {
            let s = self.slots.remove(i);
            (n, self.changed) = (n + 1, self.changed + 1);
            if let Err(e) = s.close() { return self.end(kmd(e)) }
        }
        Ok(n)
    }

    /// Lays the job into a free slot and gives it to the kernel. Its number.
    pub fn submit(&mut self, open: &Open, j: &Job) -> Result<u64, ExecError> {
        let t = self.lay(open, j)?;
        self.kick(t, j.beside.ask)?;
        Ok(t)
    }

    /// Sets aside `n` numbers that follow each other, for jobs that are to go in this order and are not laid in it ([`Beside::number`]); the first of them. None of them goes before each one ahead of it
    /// was laid and sent. To be ended by [`clear`](Self::clear).
    pub fn numbers(&mut self, n: usize) -> u64 {
        let first = self.tickets + 1;
        self.tickets += n as u64;
        self.aside.extend(first..=self.tickets);
        first
    }

    /// Of the `n` numbers from `first` on none is set aside any more, and what was laid of them and not sent is let go: its slot is free, and nothing of another driver's is mapped in it. How many.
    pub fn clear(&mut self, first: u64, n: usize) -> usize {
        let of = first..first + n as u64;
        self.aside.retain(|t| !of.contains(t));
        if self.over.is_some() { return 0 }
        let mut gone = 0;
        for s in self.slots.iter_mut().filter(|s| matches!(&s.state, State::Laid(t, _) if of.contains(t))) {
            (s.state, s.into, s.onto, s.landing) = (State::Free, None, None, None);
            gone += 1;
        }
        gone
    }

    /// Writes `bytes` over the texels at `va` of job `t`, which is laid and not sent: for what is known only right before it goes ([`Texels`] whose number stands for the place and not for what is there).
    pub fn rewrite(&mut self, t: u64, va: u64, bytes: &[u8]) -> Result<(), ExecError> {
        if self.over.is_some() { return Err(ExecError::Hung) }
        let of = self.slots.iter().find(|s| matches!(s.state, State::Laid(n, _) if n == t)).and_then(|s| s.brought.iter().find(|b| b.va == va && b.used == t && b.block.is_none()));
        let long = (bytes.len() as u64).next_multiple_of(PAGE);
        let Some(b) = of.filter(|b| b.len == long && bytes.len() % 4 == 0 && b.memory.iter().map(|m| m.size()).sum::<u64>() == long) else {
            return Err(ExecError::Region(format!("job {t} has no texels of {long:#x} bytes at {va:#x} to be written")));
        };
        let good = b.memory.iter().zip(bytes.chunks(CHUNK as usize)).all(|(m, part)| {
            let words: Vec<u32> = part.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
            m.write_words(0, &words)
        });
        lap("rewrite");
        #[cfg(test)]
        REWRITTEN.with_borrow_mut(|r| r.push((va, bytes.to_vec())));
        if good { Ok(()) } else { self.end(ExecError::Kmd(format!("ui session: texels {va:#x} are not mapped"))) }
    }

    /// Lays the job into a free slot. [`kick`](Self::kick) gives it to the kernel: in the order of the numbers, so none waits for one that comes later.
    pub fn lay(&mut self, open: &Open, j: &Job) -> Result<u64, ExecError> { self.lay_or_try(open, j, None) }

    /// `trial`: only as far as its slot ([`make_room`](Self::make_room)), and the number means nothing.
    fn lay_or_try(&mut self, open: &Open, j: &Job, mut trial: Option<&mut Trial>) -> Result<u64, ExecError> {
        if self.over.is_some() {
            return Err(ExecError::Hung);
        }
        if j.beside.pixels && !self.pixels {
            return Err(ExecError::Region("refused: kick-3d-fence-unproven: no job of ours has shown that the GPU holds back a 3D alone".into()));
        }
        if let Some(t) = j.beside.number.filter(|t| !self.aside.contains(t)) {
            return Err(ExecError::Region(format!("number {t} was not set aside, or a job has it")));
        }
        // Everything that can be refused comes before the first call. The unused buffers are the slot's, wherever this job's Desc has them.
        let mut d = j.desc.clone();
        (d.layout.vertex, d.layout.readback) = (UNUSED_VA, UNUSED_VA + PAGE);
        let source = match j.source {
            None => None,
            Some(Source { va, len, job: t }) => {
                let target = self.drawn(t, j.after, false, j.unordered)?;
                if len == 0 || len % PAGE != 0 || len > target.len() as u64 {
                    return Err(ExecError::Region(format!("{len:#x} bytes of job {t}'s target, which holds {:#x}", target.len())));
                }
                if va % PAGE != 0 || self.rest.iter().any(|b| b.va < va + len && va < b.va + 4 * b.words.len() as u64) || d.layout.image < va + len && va < d.layout.image + d.layout.image_size {
                    return Err(ExecError::Overlap(format!("the picture's place {va:#x}+{len:#x} is taken")));
                }
                Some((va, len, target))
            }
        };
        let onto = j.onto.map(|t| self.drawn(t, j.after, true, false)).transpose()?;
        if j.beside.into.is_some() && j.beside.landing.is_some() {
            return Err(ExecError::Region("a job into another's image and into a landing".into()));
        }
        if j.beside.landing.is_some_and(|l| l.used.load(Relaxed)) {
            return Err(ExecError::Region("a second job into one landing".into()));
        }
        if j.beside.landing.and_then(|l| l.on).is_some_and(|t| !j.after.contains(&t)) {
            return Err(ExecError::Region("a job goes on in a landing, but not after the one that drew there".into()));
        }
        let into = j.beside.into.or(j.beside.landing.map(|l| l.memory.fd));
        if onto.as_ref().is_some_and(|o| into.is_some() || d.layout.image_size > o.len() as u64 || source.as_ref().is_some_and(|s| Arc::ptr_eq(&s.2, o))) {
            return Err(ExecError::Region("another job's target is too small, is sampled too, or is not the only one".into()));
        }
        let own = into.is_none() && onto.is_none() && trial.is_none();
        if !own && (j.fill.is_some() || j.before.is_some()) {
            return Err(ExecError::Region("another's target is not this job's to fill".into()));
        }
        let mut textures = Vec::new();
        for (va, r) in j.beside.textures {
            if r.block().is_some() {
                if r.is_empty() || r.len() as u64 % PAGE != 0 || va % PAGE != 0 || r.ptr() as u64 % PAGE != 0 { return Err(ExecError::Region(format!("the block at {va:#x} is no whole pages"))) }
                // Neither a dma-buf nor texels: `bring` finds it by its address.
                textures.push(job::Tex { va: *va, ptr: std::ptr::null_mut(), len: r.len() as u64, dmabuf: None });
                continue;
            }
            let Some(b) = r.dmabuf().filter(|b| b.offset == 0 && b.fd >= 0 && r.len() as u64 % PAGE == 0 && va % PAGE == 0) else {
                return Err(ExecError::Region(format!("the picture at {va:#x} is no whole dma-buf")));
            };
            textures.push(job::Tex { va: *va, ptr: std::ptr::null_mut(), len: r.len() as u64, dmabuf: Some((b.id, b.fd)) });
        }
        for t in j.beside.texels {
            if t.va % PAGE != 0 || t.bytes.is_empty() || t.bytes.len() % 4 != 0 {
                return Err(ExecError::Region(format!("{} bytes of texels at {:#x}", t.bytes.len(), t.va)));
            }
            textures.push(job::Tex { va: t.va, ptr: std::ptr::null_mut(), len: (t.bytes.len() as u64).next_multiple_of(PAGE), dmabuf: None });
        }
        // Neither a dma-buf nor texels: `bring` passes it over.
        textures.extend(source.iter().map(|(va, len, _)| job::Tex { va: *va, ptr: std::ptr::null_mut(), len: *len, dmabuf: None }));
        if let Some(h) = &j.beside.host {
            if h.va % PAGE != 0 || h.memory.is_empty() || h.memory.len() as u64 % PAGE != 0 || h.memory.dmabuf().is_some() || textures.iter().any(|t| t.va < h.va + h.memory.len() as u64 && h.va < t.va + t.len) {
                return Err(ExecError::Region(format!("{:#x} bytes of the process's own at {:#x}", h.memory.len(), h.va)));
            }
            textures.push(job::Tex { va: h.va, ptr: std::ptr::null_mut(), len: h.memory.len() as u64, dmabuf: None });
        }
        if let Some(t) = &trial { textures.extend(t.clear.iter().map(|&(va, len)| job::Tex { va, ptr: std::ptr::null_mut(), len, dmabuf: None })) }
        if let Some(why) = job::lost(&d, j.snap, &textures) {
            return Err(ExecError::Overlap(why));
        }
        let clear: Vec<u64> = textures.iter().map(|t| t.va).collect();
        let under = |va: u64, n: u64| textures.iter().find(|t| va < t.va + t.len && t.va < va + n);
        if let Some(t) = self.rest.iter().find_map(|b| under(b.va, 4 * b.words.len() as u64)).or_else(|| textures.iter().find(|t| t.va < d.layout.image + d.layout.image_size && d.layout.image < t.va + t.len)) {
            return Err(ExecError::Overlap(format!("the picture at {:#x}+{:#x} lies over what every job has", t.va, t.len)));
        }
        for (k, b) in j.snap.bufs.iter().enumerate() {
            let n = 4 * b.words.len() as u64;
            if n == 0 || n % PAGE != 0 || b.va % PAGE != 0 || !is_ts(b) && (n > CHUNK || b.flags & 0x30 != 0x30) {
                return Err(ExecError::Overlap(format!("record {k}: {:#x}+{n:#x}, flags {:#x}", b.va, b.flags)));
            }
        }
        if let Some((a, b)) = j.snap.bufs.iter().find_map(|a| Some((a, self.rest.iter().find(|b| a.va < b.va + 4 * b.words.len() as u64 && b.va < a.va + 4 * a.words.len() as u64)?)))
            && a != b
        {
            return Err(ExecError::Overlap(format!("the job's buffer {:#x} lies over the base's {:#x}", a.va, b.va)));
        }
        if let Some(((va, n), at)) = over_rest(&d, j.snap, &self.rest) {
            return Err(ExecError::Overlap(format!("own-size-over-base: for a target of {}x{} the GPU has {va:#x}+{n:#x} to itself, and every job has something at {at:#x}", d.target.width, d.target.height)));
        }
        // Whoever made the job: where the table of its scissors ends, which the GPU writes. With a short one the GPU drops the pass and says nothing.
        let [from, end] = crate::kickopts::ends(j.snap).map_err(ExecError::Region)?;
        let ta = |at: usize, or: u64| if j.beside.ta.is_empty() { or as u32 } else { j.beside.ta.get(at / 4).copied().unwrap_or(0) };
        let d3 = |at: usize| j.snap.parts.get("3D").and_then(|w| w.get(at / 4)).copied().unwrap_or(0);
        let names = [ta(0x48, d.layout.geom_a), d3(0x98), ta(0x50, d.layout.geom_b), d3(0xa0), d3(0xa8)];
        let with = |end: u64| [from as u32, from as u32, end as u32, end as u32, end as u32];
        if names != with(end) && !self.dropped.is_some_and(|short| short < end && names == with(short)) {
            return Err(ExecError::Region(format!("refused: ui-scissors: the table must end at {end:#x}, the commands say {names:08x?}")));
        }
        let Some([frag, geom, d3]) = ["ctxF", "ctxG", "3D"].map(|p| j.snap.parts.get(p)).into_iter().collect::<Option<Vec<_>>>().and_then(|v| <[_; 3]>::try_from(v).ok()) else {
            return Err(ExecError::VendorData("a job without contexts or 3D command".into()));
        };
        if let Some((rows, row, stride)) = j.before
            && (row == 0 || row > stride || rows.len() % row != 0 || (rows.len() / row * stride) as u64 > d.layout.image_size)
        {
            return Err(ExecError::Region(format!("{} bytes in rows of {row} (apart: {stride})", rows.len())));
        }
        let bytes: u64 = j.snap.bufs.iter().map(|b| 4 * b.words.len() as u64).sum();
        if bytes > JOB_MOST {
            return Err(ExecError::Region(format!("a job of {bytes:#x} bytes (at most {JOB_MOST:#x})")));
        }

        let spills = spill(&d, j.snap)?;
        if let Some((va, len)) = spills
            && let Some(at) = j.snap.bufs.iter().chain(self.rest.iter()).map(|b| (b.va, 4 * b.words.len() as u64)).chain(textures.iter().map(|t| (t.va, t.len))).chain([(d.layout.image, d.layout.image_size)])
                .find(|b| b.0 < va + len && va < b.0 + b.1)
        {
            return Err(ExecError::Overlap(format!("{:#x}+{:#x} lies over the memory behind a partial render", at.0, at.1)));
        }

        part("slot-checks");
        let places = job::places(&d, j.snap);
        let i = loop {
            let fits = |s: &Slot| Arc::ptr_eq(&s.rest, &self.rest) && s.spill.as_ref().map(|m| (m.0, m.1)) == spills && s.target.is_some() == own && !s.held.iter().any(|(a, h)| under(*a, 4 * h.words.len() as u64).is_some()) && s.contexts.0 == *frag && s.contexts.1 == *geom && s.image == (d.layout.image, d.layout.image_size) && s.ground.hidden == places && s.takes(j.snap, j.changes.as_ref());
            // Its target is sampled by a job on its way, or holds another's picture that is still wanted: it cannot be drawn into, nor go.
            let lent = |s: &Slot| s.target.as_ref().is_some_and(|t| self.slots.iter().any(|o| {
                matches!(o.state, State::Laid(..) | State::Flying(..)) && o.source.as_ref().is_some_and(|x| Arc::ptr_eq(&x.1, t)) || !matches!(o.state, State::Free) && o.onto.as_ref().is_some_and(|x| Arc::ptr_eq(x, t))
            }));
            let free = |s: &Slot| matches!(s.state, State::Free) && !lent(s) && !trial.as_ref().is_some_and(|t| t.taken.contains(&s.number));
            let fit = (0..self.slots.len()).filter(|&i| free(&self.slots[i]) && fits(&self.slots[i]));
            #[cfg(feature = "hybrid")]
            let kept = crate::uikeep::on();
            #[cfg(not(feature = "hybrid"))]
            let kept = false;
            let tried = j.beside.slot.and_then(|n| fit.clone().find(|&i| self.slots[i].number == n));
            let i = if tried.is_some() { tried } else if kept {
                // Where the same kept job was last, only its patches differ. Else where nothing was for longest: what the others hold may be asked for again.
                let last = |s: &Slot| s.last.as_ref().zip(j.changes.as_ref()).is_some_and(|(a, b)| (a.stamp, &a.wrote) == (b.stamp, &b.wrote));
                // Asked first, for it is quickly told: whether a slot takes the job is a look at all of its programs, and there may be twenty.
                let same = (0..self.slots.len()).find(|&i| free(&self.slots[i]) && last(&self.slots[i]) && fits(&self.slots[i]));
                same.or_else(|| fit.min_by_key(|&i| self.slots[i].used))
            } else {
                let mut fit = fit;
                fit.next()
            };
            if i.is_some() {
                break i;
            }
            for s in self.slots.iter().filter(|s| matches!(s.state, State::Free)) {
                eprintln!("smelt-hybrid: ui session: slot {} does not take the job: {}", s.number, s.changes(j.snap).unwrap_or_else(|| "another target, or too much memory".into()));
            }
            if !own && self.full && trial.is_none() { return Err(ExecError::Region("refused: row-room: no slot takes this job, and none is made while others wait".into())) }
            // With room of their own the two kinds do not take each other's.
            let with = |s: &Slot| self.room == 0 || s.target.is_some() == own;
            if self.slots.iter().filter(|s| with(s)).count() < if own { self.settings.slots } else { self.others_at_once() } {
                break None;
            }
            // No slot is right: the one unused for longest makes room, or the oldest job's when it is done and its picture was taken.
            if let Some(i) = (0..self.slots.len()).filter(|&i| free(&self.slots[i]) && with(&self.slots[i])).min_by_key(|&i| self.slots[i].used) {
                if let Some(t) = &mut trial { (t.may)().map_err(ExecError::Region)? }
                // With room in their order: who looks for a slot takes the first that fits, and is to find the one it was tried with.
                let s = if self.room == 0 { self.slots.swap_remove(i) } else { self.slots.remove(i) };
                self.changed += s.target.is_none() as u32;
                eprintln!("smelt-hybrid: ui session: slot {} of {} jobs makes room", s.number, s.jobs);
                if let Err(e) = s.close() {
                    return self.end(kmd(e));
                }
                break None;
            }
            return Err(ExecError::Region("every slot has a job whose picture was not released or is still read".into()));
        };
        lap("slot");
        let found = i.is_some();
        if let (None, Some(t)) = (i, &mut trial) { (t.may)().map_err(ExecError::Region)? }
        let i = match i {
            Some(i) => i,
            None => {
                let began = Instant::now();
                let made = open().map_err(ExecError::Kmd).and_then(|t| Slot::new(t, &d, j.snap, own, (frag, geom), &self.rest, &clear, self.settings, self.made + 1));
                match made {
                    Ok(s) => self.slots.push(s),
                    Err(e) => return self.end(e),
                }
                self.made += 1;
                self.changed += !own as u32;
                eprintln!("smelt-hybrid: ui session: slot {} made in {} us, {} held", self.made, began.elapsed().as_micros(), self.slots.len());
                lap("new-slot");
                self.slots.len() - 1
            }
        };
        if let Some(t) = trial {
            // Its programs are in it then, and the job's like finds nothing new there.
            if !found { if let Err(e) = self.slots[i].prepare(j.snap, false, None, &clear) { return self.end(e) } }
            t.taken.push(self.slots[i].number);
            t.made += !found as usize;
            return Ok(0);
        }
        // What is mapped of others' already stays, if it is the same: a wrap goes through all its pages.
        let s = &mut self.slots[i];
        let same = |a: Option<&Arc<HostRegion>>, b: Option<&Arc<HostRegion>>| match (a, b) { (Some(a), Some(b)) => Arc::ptr_eq(a, b), _ => false };
        if !s.source.as_ref().zip(source.as_ref()).is_some_and(|(h, n)| (h.0.va(), h.0.size()) == (n.0, n.1) && Arc::ptr_eq(&h.1, &n.2)) { s.source = None }
        if !s.host.as_ref().zip(j.beside.host.as_ref()).is_some_and(|(h, n)| h.0.va() == n.va && Arc::ptr_eq(&h.1, n.memory)) { s.host = None }
        if !same(s.onto.as_ref(), onto.as_ref()) { (s.into, s.onto) = (None, None) }
        if let Err(e) = self.slots[i].prepare(j.snap, j.anew, j.changes.as_ref(), &clear) {
            return self.end(e);
        }
        if let Some((va, len, target)) = source.filter(|_| self.slots[i].source.is_none()) {
            // SAFETY: `target` is kept beside the buffer, whose slot is not reused while this one's job reads it (`lent`); after an error both stay for good.
            self.slots[i].brought.retain(|b| b.va + b.len <= va || va + len <= b.va);
            match unsafe { self.slots[i].ground.wrap(va, target.ptr(), len) } {
                Ok(b) => self.slots[i].source = Some((b, target)),
                Err(e) => return self.end(kmd(e)),
            }
        }
        lap("write");
        self.slots[i].clean = j.beside.host.is_some_and(|h| h.clean);
        if let Some(h) = j.beside.host.filter(|_| self.slots[i].host.is_none()) {
            let len = h.memory.len() as u64;
            self.slots[i].brought.retain(|b| b.va + b.len <= h.va || h.va + len <= b.va);
            // SAFETY: the region is kept beside the buffer, which goes first (`Slot::close`); after an error both stay for good.
            match unsafe { self.slots[i].ground.wrap_to_read(h.va, h.memory.ptr(), len) } {
                Ok(b) => self.slots[i].host = Some((b, h.memory.clone())),
                Err(e) => return self.end(kmd(e)),
            }
            lap("wrap");
        }
        if let Err(e) = self.slots[i].target(j.fill, j.before) {
            return self.end(e);
        }
        lap("target");
        let named = j.beside.number.unwrap_or(self.tickets + 1);
        if let Err(e) = self.slots[i].bring(&textures, j.beside.texels, j.beside.textures, into, named) {
            return self.end(e);
        }
        if let Some(target) = onto.filter(|_| self.slots[i].onto.is_none()) {
            // SAFETY: `target` is kept beside the buffer; its slot is not reused while this one's job or its picture is there (`lent`); after an error both stay for good.
            match unsafe { self.slots[i].ground.wrap(d.layout.image, target.ptr(), d.layout.image_size) } {
                Ok(b) => (self.slots[i].into, self.slots[i].onto) = (Some(b), Some(target)),
                Err(e) => return self.end(kmd(e)),
            }
        }
        self.slots[i].landing = j.beside.landing.map(|l| { l.used.store(true, Relaxed); l.memory.clone() });
        lap("bring");
        if j.beside.number.is_none() { self.tickets += 1 }
        self.aside.remove(&named);
        let t = named;
        if let Some(target) = self.slots[i].region().cloned() {
            self.slots.iter_mut().filter(|s| s.target.as_ref().is_some_and(|x| Arc::ptr_eq(x, &target))).for_each(|s| s.drawn = t);
        }
        self.slots[i].used = t;
        self.slots[i].state = State::Laid(t, Box::new(Laid { desc: d, d3: d3.clone(), ta: j.beside.ta.to_vec(), after: j.after.to_vec(), read: j.fill.is_some() || j.onto.is_some(), asks: j.beside.ask.is_some(), pixels: j.beside.pixels, lands: j.beside.landing.is_some() }));
        Ok(t)
    }

    /// Gives job `t` to the kernel, the oldest that is laid out. What it must come after is done before it starts: the CPU waits for that here, or the GPU
    /// (`Settings::fences`). `ask`, last of all: an error, and the job is not sent and its slot is free. A job into another driver's image has nothing left to wait for
    /// when it is asked: its driver may take the image back meanwhile.
    pub fn kick(&mut self, t: u64, ask: Option<&Ask>) -> Result<(), ExecError> {
        self.kick_when(t, ask, None)
    }

    /// Before the first job, for a tool (examples/vk_long.rs) and never while iOS runs: this session's kicks may wait for another driver's fences. No switch turns it on.
    pub fn let_kicks_wait_for_others(&mut self) -> Result<(), ExecError> {
        if self.made > 0 || self.over.is_some() { return Err(ExecError::Region("refused: others-fence: only before the first job".into())) }
        self.others = true;
        Ok(())
    }

    /// Before the first job, for the tool that must send one job the GPU drops (`ui_two`), and never while iOS runs: a job's table of scissors may end at `end`, too early, in both commands alike. No switch
    /// turns it on, and any other wrong end stays refused.
    pub fn let_one_be_dropped(&mut self, end: u64) -> Result<(), ExecError> {
        if self.made > 0 || self.over.is_some() || self.dropped.is_some() { return Err(ExecError::Region("refused: ui-scissors: said once, before the first job".into())) }
        self.dropped = Some(end);
        Ok(())
    }

    /// Before the first job, for the tool that asks whether it holds (`ui_trap`), and never while iOS runs: jobs may hold back their 3D alone ([`Beside::pixels`]). No switch turns it on.
    pub fn let_pixels_wait(&mut self) -> Result<(), ExecError> {
        if self.made > 0 || self.over.is_some() || !self.settings.fences { return Err(ExecError::Region("refused: kick-3d-fence: before the first job, in a session whose GPU waits".into())) }
        self.pixels = true;
        Ok(())
    }

    /// [`kick`](Self::kick), but the GPU starts the job when `file` is done, a sync file of ANOTHER driver's. Refused unless [`Session::let_kicks_wait_for_others`] was called: who waits
    /// for another driver may wait for ever, or in a circle. A file that is done, or ended with an error, is refused too: the caller wants to see the job wait. The job must come after no other of
    /// ours, and its limits count from the end of `file`.
    pub fn kick_behind_another_driver(&mut self, t: u64, file: OwnedFd) -> Result<(), ExecError> {
        if !self.others { return Err(ExecError::Region("refused: others-fence: a job of ours waits for no other driver".into())) }
        self.kick_when(t, None, Some(file))
    }

    fn kick_when(&mut self, t: u64, ask: Option<&Ask>, file: Option<OwnedFd>) -> Result<(), ExecError> {
        if self.over.is_some() {
            return Err(ExecError::Hung);
        }
        let first = self.slots.iter().enumerate().filter_map(|(i, s)| match &s.state { State::Laid(n, _) => Some((*n, i)), _ => None }).min();
        let Some((_, i)) = first.filter(|f| f.0 == t) else {
            return Err(ExecError::Region(format!("job {t} is not the next to be sent, {first:?}")));
        };
        if let Some(a) = self.aside.first().filter(|a| **a < t) {
            return Err(ExecError::Region(format!("job {t} is not the next to be sent: {a} is not laid yet")));
        }
        if matches!(&self.slots[i].state, State::Laid(_, l) if l.asks && ask.is_none()) {
            return Err(ExecError::Region(format!("job {t} is to be asked for before it is sent")));
        }
        if let Some(f) = &file {
            // Everything of ours is over, so nothing the other driver may wait for is behind this job.
            if self.slots.iter().any(|s| matches!(s.state, State::Flying(..))) || matches!(&self.slots[i].state, State::Laid(_, l) if !l.after.is_empty()) {
                return Err(ExecError::Region("refused: others-fence: other jobs of ours are on their way".into()));
            }
            let status = self.slots[i].ground.status(f.as_fd());
            if status != Some(0) { return Err(ExecError::Region(format!("refused: others-fence: the file is not open but {status:?}"))) }
        }
        let State::Laid(_, job) = std::mem::replace(&mut self.slots[i].state, State::Free) else { return Err(ExecError::Hung) };
        let Laid { desc: d, d3, ta, after, read, asks, pixels, lands } = *job;
        // Into iOS's own image nothing goes before the job ahead of it was seen done. A landing is ours alone: the GPU's waiting is enough.
        if let Some(&t) = after.iter().max().filter(|_| !self.settings.fences || asks || self.slots[i].foreign() && !lands) {
            self.land(t)?;
        }
        lap("after");
        if let Some(ask) = ask {
            let r = ask();
            lap("ask");
            if let Err(why) = r {
                // The slot is as it was, but for what it holds now: the next job writes over it.
                (self.slots[i].into, self.slots[i].onto, self.slots[i].landing) = (None, None, None);
                return Err(ExecError::Late(why));
            }
        }
        if let Some((b, h)) = self.slots[i].host.as_ref().filter(|_| self.slots[i].clean) {
            if let Err(e) = b.cache_op(smelt_kmd::CacheOp::Clean, h.ptr(), 0, b.size()) { return self.end(kmd(e)) }
            lap("clean");
        }
        let busy = self.slots.iter().any(|s| matches!(s.state, State::Flying(..)));
        // Those still on their way; the others are done.
        let wait: Vec<&smelt_kmd::Fence> = self.slots.iter().filter_map(|s| match &s.state { State::Flying(n, f, _) if after.contains(n) => Some(&f.d3), _ => None }).collect();
        let r = self.slots[i].ground.kick(&d, &d3, &ta, self.slots[i].jobs + 1, &wait, file.as_ref().map(|f| f.as_fd()), self.slots[i].spill.as_ref().map(|m| &m.2), pixels);
        let s = &mut self.slots[i];
        match r {
            Ok(f) => {
                let idle = if busy { 0 } else { f.began_ns.saturating_sub(self.ended_ns) / 1000 };
                say("idle-us", idle);
                say("kick-call-us", f.kick_us);
                say("gpu-waits-for", f.waits as u64);
                if self.kicks.len() == 64 { self.kicks.pop_front(); }
                self.kicks.push_back((idle, f.kick_us));
                s.state = State::Flying(t, f, read);
                (s.waited_for, s.behind) = (asks || ask.is_some(), file);
                (s.jobs, s.used) = (s.jobs + 1, t);
            }
            Err(e) => return self.end(kmd(e)),
        }
        lap("kick");
        Ok(())
    }

    /// Waits for job `t`, and for those before it first, so each is held to the limits from the end of the one before.
    pub fn wait(&mut self, t: u64) -> Result<Timing, ExecError> {
        self.land(t)?;
        self.slots.iter().find_map(|s| match &s.state { State::Done(n, r, _) if *n == t => Some(*r), _ => None })
            .ok_or_else(|| ExecError::Region(format!("job {t} is not here")))
    }

    /// Job `t` and all before it are done.
    fn land(&mut self, t: u64) -> Result<(), ExecError> {
        if self.over.is_some() {
            return Err(ExecError::Hung);
        }
        loop {
            let Some((n, i)) = self.slots.iter().enumerate().filter_map(|(i, s)| match &s.state { State::Flying(n, ..) if *n <= t => Some((*n, i)), _ => None }).min() else { return Ok(()) };
            let r = self.slots[i].land(&self.limits, &mut self.ended_ns);
            match r {
                Ok((timing, read)) => self.slots[i].state = State::Done(n, timing, read),
                Err(e) => return self.end(e),
            }
        }
    }

    /// The first `n` bytes of the target of job `t`, which is done and was not released.
    pub fn picture(&self, t: u64, n: usize) -> Result<Vec<u8>, ExecError> {
        let s = self.slots.iter().find(|s| matches!(s.state, State::Done(m, _, true) if m == t)).ok_or_else(|| ExecError::Region(format!("job {t} is not here")))?;
        let target = self.drawn(t, &[], false, true)?;
        let target = Some(target).filter(|t| n <= t.len()).ok_or_else(|| ExecError::Region(format!("{n:#x} bytes asked, the slot's target holds {:#x}", s.region().map_or(0, |t| t.len()))))?;
        let mut v = vec![0u8; n];
        // SAFETY: the region holds `len >= n` bytes and its job is done.
        unsafe { std::ptr::copy_nonoverlapping(target.ptr(), v.as_mut_ptr(), n) };
        Ok(v)
    }

    /// Finds what the GPU wrote in the jobs that somebody waited for, where that was put off ([`Beside::ask`]).
    pub fn look_due(&mut self) {
        if self.over.is_none() {
            self.slots.iter_mut().for_each(Slot::look_once);
        }
    }

    /// The last kicks (at most 64), each told once: whether a long call comes after an idle GPU. Vulkan's work is not known here.
    pub fn kicks(&mut self) -> Vec<(u64, u64)> {
        self.kicks.drain(..).collect()
    }

    /// Reads back all memory of every free slot.
    pub fn look(&mut self) {
        self.slots.iter_mut().filter(|s| matches!(s.state, State::Free)).for_each(|s| s.look(true));
    }

    /// When job `t` was sent and ended; the job is done and was not released.
    pub fn ends(&self, t: u64) -> Option<Ends> {
        self.slots.iter().find(|s| matches!(s.state, State::Done(n, ..) if n == t))?.ends
    }

    /// A descriptor of the 3D fence of job `t`, which is on its way: the caller's to close, or to give to a driver that takes it. The job is still to be waited for here:
    /// until then its slot keeps all that is mapped, another driver's image too. A job that the GPU dropped signals it as any other.
    pub fn fence(&self, t: u64) -> Result<i32, ExecError> {
        match self.slots.iter().find_map(|s| match &s.state { State::Flying(n, f, _) if *n == t => Some(&f.d3), _ => None }) {
            Some(f) if self.over.is_none() => f.share().map_err(kmd),
            _ => Err(ExecError::Region(format!("job {t} is not on its way"))),
        }
    }

    /// For who has nothing to do: iOS's memory that no job of ours named lately is let go ([`BLOCK_FOR`]). None is touched after a hang.
    pub fn idle(&mut self) {
        if self.over.is_none() { self.slots.iter_mut().for_each(|s| s.let_go(BLOCK_FOR)) }
    }

    /// The slot of job `t`, which is done, may take another.
    pub fn release(&mut self, t: u64) {
        if let Some(s) = self.slots.iter_mut().find(|s| matches!(s.state, State::Done(m, ..) if m == t)) {
            s.state = State::Free;
        }
    }
}

/// Jobs laid by what the last patches changed, on this thread.
#[cfg(test)]
thread_local!(pub(crate) static SINCE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

impl Slot {
    /// `own`: with a target of its own. `contexts`: the fragment's and the geometry's data.
    #[allow(clippy::too_many_arguments)]
    fn new(t: Box<dyn Transport>, d: &Desc, snap: &Snapshot, own: bool, (frag, geom): (&[u32], &[u32]), rest: &Arc<Vec<Buf>>, clear: &[u64], settings: Settings, number: u32) -> Result<Slot, ExecError> {
        let target = if own { Some(Arc::new(pages(d.layout.image_size as usize)?)) } else { None };
        // SAFETY: `target` is kept in the slot, which lives until its `close` or for good (`Session::end`); on an error it is leaked here.
        let ground = match unsafe { Ground::open(t, d, snap, target.as_ref().map(|t| t.ptr())) } {
            Ok(g) => g,
            Err(e) => {
                std::mem::forget(target);
                return Err(kmd(e));
            }
        };
        // Vendor captures, 60 sizes: the array of the data set a kick uses lies behind the state record in small passes, else in a buffer of its own
        // (0x10000 bytes at 780x1740, right behind the TA's). `Layout::extra` is that buffer.
        let extra = (settings.tails && d.layout.extra_size != 0).then_some(d.layout.extra);
        let tails = extra.and_then(|a| ground.bufs.iter().find(|b| b.va() == a));
        let mut s = Slot { number, settings, ground, held: BTreeMap::new(), contexts: (frag.to_vec(), geom.to_vec()), image: (d.layout.image, d.layout.image_size), spill: None, target, into: None, landing: None, brought: vec![], tails,
            dirty: CONTEXT_PAGES.into_iter().chain(OLD_TAIL_PAGES.into_iter().filter(|_| tails.is_none())).collect(), next: 0, jobs: 0, used: 0, rest: rest.clone(), last: None, trust: true, source: None, host: None, clean: false, onto: None, drawn: 0, ends: None, unlooked: None, waited_for: false, behind: None, state: State::Free };
        let le = |w: &[u32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        if let Some(m) = spill(d, snap)? {
            match smelt_kmd::SpillBuffer::new(s.ground.mem, m.0, m.1) {
                Ok(b) => s.spill = Some((m.0, m.1, b)),
                Err(e) => { std::mem::forget(s); return Err(kmd(e)) }
            }
        }
        let r = s.hold(rest, clear).and_then(|()| s.hold(&snap.bufs, clear)).and_then(|()| s.ground.contexts(&le(frag), &le(geom), tails.map_or(Ground::OLD_TAILS, |b| b.va())).map_err(kmd)).and_then(|()| {
            if rest.iter().chain(&snap.bufs).any(is_ts) {
                s.ground.heap = Some(smelt_kmd::TextureStateHeap::new(s.ground.mem).map_err(kmd)?);
            }
            if settings.timelines {
                s.ground.timelines = Some(s.ground.new_timelines().map_err(kmd)?);
            }
            s.write(rest, false).map(drop)
        });
        match r {
            Ok(()) => Ok(s),
            Err(e) => {
                // Its connection is dead or its memory is half made: nothing of it goes.
                std::mem::forget(s);
                Err(e)
            }
        }
    }

    /// The held memory that lies in `[va, va + n)`: (its start, first word in it, address, words).
    fn parts(&self, va: u64, n: u64) -> impl Iterator<Item = (u64, usize, u64, usize)> + '_ {
        let from = self.held.range(..=va).next_back().map_or(va, |(a, _)| *a);
        self.held.range(from..va + n).filter_map(move |(&a, h)| {
            let (s, e) = (a.max(va), (a + 4 * h.words.len() as u64).min(va + n));
            (s < e).then(|| (a, ((s - a) / 4) as usize, s, ((e - s) / 4) as usize))
        })
    }

    /// Whether the job runs no program from an address where this address space already had another, or zeros the GPU may have read with a program or
    /// an entry beside them: whether it then sees the new words at once was never measured. A clearing and a loading pass have different programs at one place (`fixed::U_BG`), so each has its slot.
    fn takes(&self, snap: &Snapshot, now: Option<&crate::uipool::Changes>) -> bool {
        let new = |b: &Buf| 4 * b.words.len() - self.parts(b.va, 4 * b.words.len() as u64).map(|p| 4 * p.3).sum::<usize>();
        let held: usize = self.held.values().map(|h| 4 * h.words.len()).sum();
        if (held + snap.bufs.iter().map(new).sum::<usize>()) as u64 > HELD_MOST {
            return false;
        }
        // The same programs as the job before: only what either wrote itself can be another.
        if let Some(l) = self.like(now) {
            let same = |&(va, n): &(u64, u32)| {
                let Some((i, k)) = snap.find(va, n as usize) else { return false };
                self.parts(va, 4 * n as u64).all(|(a, at, p, n)| {
                    let (old, new) = (&self.held[&a].words[at..at + n], &snap.bufs[i].words[k + ((p - va) / 4) as usize..][..n]);
                    old.iter().zip(new).all(|(&o, &n)| o == n || o == 0 && self.settings.append)
                })
            };
            if let Some(mut spans) = self.since(now) { return spans.all(|w| !code(w.0) || same(w)) }
            let old = if now.is_some_and(|n| n.wrote == l.wrote) { &[][..] } else { &l.wrote[..] };
            return old.iter().chain(&now.map(|n| &n.wrote[..]).unwrap_or_default()[..]).filter(|w| code(w.0)).all(same);
        }
        snap.bufs.iter().filter(|b| code(b.va)).all(|b| self.parts(b.va, 4 * b.words.len() as u64).all(|(a, at, va, n)| {
            let (old, new) = (&self.held[&a].words[at..at + n], &b.words[((va - b.va) / 4) as usize..][..n]);
            old == new || old.iter().zip(new).all(|(&o, &n)| o == n || o == 0 && self.settings.append)
        }))
    }

    /// The job before, if this one differs from it only where they say.
    fn like(&self, now: Option<&crate::uipool::Changes>) -> Option<&crate::uipool::Changes> {
        self.last.as_ref().filter(|l| self.trust && now.is_some_and(|n| n.stamp == l.stamp && n.base == l.base))
    }

    /// Where the job differs from the one before, if that was the same kept job a few patches ago. Only of one it is [`like`](Self::like).
    fn since<'a>(&self, now: Option<&'a crate::uipool::Changes>) -> Option<impl Iterator<Item = &'a (u64, u32)> + use<'a>> {
        now?.since.as_ref()?.from(self.like(now)?.since.as_ref()?)
    }

    /// The first program the job has where this slot has another, or none, for the log.
    fn changes(&self, snap: &Snapshot) -> Option<String> {
        snap.bufs.iter().filter(|b| code(b.va)).find_map(|b| self.parts(b.va, 4 * b.words.len() as u64).find_map(|(a, at, va, n)| {
            let (old, new) = (&self.held[&a].words[at..at + n], &b.words[((va - b.va) / 4) as usize..][..n]);
            let i = old.iter().zip(new).position(|(&o, &n)| o != n && (o != 0 || !self.settings.append))?;
            Some(format!("{} program at {:#x}", if old[i] == 0 { "a new" } else { "another" }, va + 4 * i as u64))
        }))
    }

    /// Maps what the job has and the slot does not. A new page is zero, as is its copy here. `clear`: where places begin that stay free, for pictures of others: no buffer lies in one.
    fn hold(&mut self, bufs: &[Buf], clear: &[u64]) -> Result<(), ExecError> {
        for b in bufs {
            let end = b.va + 4 * b.words.len() as u64;
            let mut at = b.va;
            while at < end {
                if let Some((a, h)) = self.held.range(..=at).next_back().map(|(a, h)| (*a, a + 4 * h.words.len() as u64)).filter(|h| at < h.1) {
                    debug_assert!(a <= at);
                    at = h;
                    continue;
                }
                let next = self.held.range(at..).next().map_or(u64::MAX, |(a, _)| *a);
                let to = if GROWING.contains(&at) { (at + 1).next_multiple_of(CHUNK) } else { end }.min(next).min(clear.iter().copied().filter(|&c| at < c).min().unwrap_or(u64::MAX));
                self.map(b, at, to - at)?;
                at = to;
            }
        }
        Ok(())
    }

    fn map(&mut self, b: &Buf, va: u64, n: u64) -> Result<(), ExecError> {
        let buf = if is_ts(b) { None } else {
            let flags = if b.flags >> 32 != 0 { 0x333 } else { b.flags };
            Some(self.ground.bufs.add(self.ground.mem.alloc(Place::At(va), n, flags, "PMR sub-allocated").map_err(kmd)?))
        };
        let words = vec![0; (n / 4) as usize];
        // New memory is the kernel's to clear only where the flags ask for it (bit 31): written once, whole.
        if buf.is_some_and(|g| !g.write_words(0, &words)) {
            return Err(ExecError::Kmd(format!("ui session: buffer {va:#x} is not mapped")));
        }
        self.held.insert(va, Held { words, buf });
        Ok(())
    }

    /// The job's words into the slot's memory, every page the GPU writes, and no tail pointers.
    fn prepare(&mut self, snap: &Snapshot, anew: bool, now: Option<&crate::uipool::Changes>, clear: &[u64]) -> Result<(), ExecError> {
        debug_assert!(matches!(self.state, State::Free));
        self.look_once();
        self.hold(&snap.bufs, clear)?;
        part("write-hold");
        let (mut wrote, mut programs) = (0, 0);
        // The first ones, and every power of two, are looked at whole.
        let whole = self.jobs < 8 || (self.jobs + 1).is_power_of_two();
        let all = |s: &mut Slot| -> Result<(usize, usize), ExecError> {
            let (w, p) = s.write(&snap.bufs, false)?;
            if w > 0 {
                eprintln!("smelt-hybrid: ui session: slot {}: {w} words of job {} were not where it said: all are compared from now on", s.number, s.jobs + 1);
                s.trust = false;
            }
            Ok((w, p))
        };
        if let Some(spans) = self.since(now).filter(|_| !anew) {
            #[cfg(test)]
            SINCE.set(SINCE.get() + 1);
            for &(va, n) in spans {
                // What an older patch wrote may lie where the job has no buffer any more.
                let Some((i, k)) = snap.find(va, n as usize) else { continue };
                let (w, p) = self.put(va, &snap.bufs[i].words[k..k + n as usize], false)?;
                (wrote, programs) = (wrote + w, programs + p);
            }
            if whole { let (w, p) = all(self)?; (wrote, programs) = (wrote + w, programs + p) }
        } else if let Some(l) = self.like(now).map(|l| l.wrote.clone()) {
            let now = now.cloned().unwrap_or_default();
            // The same kept job as before wrote the same places: once is enough.
            let old = if l == now.wrote { &[][..] } else { &l[..] };
            for &(va, n) in old.iter().chain(&now.wrote) {
                let Some((i, k)) = snap.find(va, n as usize) else { continue };
                let (w, p) = self.put(va, &snap.bufs[i].words[k..k + n as usize], false)?;
                (wrote, programs) = (wrote + w, programs + p);
            }
            for b in snap.bufs.iter().filter(|b| !code(b.va) && !now.base.contains(&b.va)) {
                let (w, p) = self.put(b.va, &b.words, anew && GROWING.contains(&b.va))?;
                (wrote, programs) = (wrote + w, programs + p);
            }
            if whole { let (w, p) = all(self)?; (wrote, programs) = (wrote + w, programs + p) }
        } else {
            (wrote, programs) = self.write(&snap.bufs, anew)?;
        }
        part("write-words");
        self.last = now.cloned();
        say("slot", self.number as u64);
        say("job", self.jobs as u64 + 1);
        say("wrote-bytes", 4 * wrote as u64);
        say("of-programs", 4 * programs as u64);
        say("dirty-pages", self.dirty.len() as u64);
        for &p in &self.dirty {
            if let Some((a, h)) = self.held.range(..=p).next_back()
                && let Some(g) = h.buf
            {
                let at = ((p - a) / 4) as usize;
                // A page this slot does not have is not written.
                if let Some(w) = h.words.get(at..at + (PAGE / 4) as usize) { g.write_words(at, w); }
            }
        }
        if let Some(t) = self.tails {
            // Zero, as a fresh job has it.
            static ZEROS: [u32; 0x400] = [0; 0x400];
            (0..(t.size() / 4) as usize).step_by(ZEROS.len()).for_each(|at| { t.write_words(at, &ZEROS); });
        }
        Ok(())
    }

    /// The words of `bufs`, all held, that differ from what is there: how many, and how many of them programs'. `anew`: all of what the pass reads.
    fn write(&mut self, bufs: &[Buf], anew: bool) -> Result<(usize, usize), ExecError> {
        let (mut wrote, mut programs) = (0, 0);
        for b in bufs {
            let (w, p) = self.put(b.va, &b.words, anew && GROWING.contains(&b.va))?;
            (wrote, programs) = (wrote + w, programs + p);
        }
        Ok((wrote, programs))
    }

    /// `words` at `va`, all held: those that differ, or `all`.
    fn put(&mut self, va: u64, words: &[u32], all: bool) -> Result<(usize, usize), ExecError> {
        let (mut wrote, mut programs) = (0, 0);
        let (start, mut from) = (va, va);
        let end = va + 4 * words.len() as u64;
        while from < end {
            let Some((&a, h)) = self.held.range_mut(..=from).next_back().filter(|(a, h)| from < **a + 4 * h.words.len() as u64) else {
                return Err(ExecError::Kmd(format!("ui session: {from:#x} is not held")));
            };
            let to = end.min(a + 4 * h.words.len() as u64);
            let (at, n) = (((from - a) / 4) as usize, ((to - from) / 4) as usize);
            let new = &words[((from - start) / 4) as usize..][..n];
            from = to;
            if !all && h.words[at..at + n] == *new {
                continue;
            }
            let Some(g) = h.buf else {
                h.words[at..at + n].copy_from_slice(new);
                let heap = self.ground.heap.as_ref().ok_or_else(|| ExecError::Kmd("ui session: no texture-state heap".into()))?;
                heap.write(a, &h.words).map_err(kmd)?;
                wrote += h.words.len();
                continue;
            };
            for (k, (old, new)) in h.words[at..at + n].chunks_mut(64).zip(new.chunks(64)).enumerate() {
                if all || old != new {
                    g.write_words(at + 64 * k, new);
                    old.copy_from_slice(new);
                    wrote += new.len();
                    programs += if code(a) { new.len() } else { 0 };
                }
            }
        }
        Ok((wrote, programs))
    }

    /// New memory with `x`, in buffers of at most [`CHUNK`]. What of the last page it leaves is zero.
    fn texels(&self, x: &Texels) -> Result<Vec<Buffer<'static>>, ExecError> {
        x.bytes.chunks(CHUNK as usize).enumerate().map(|(i, part)| {
            let va = x.va + CHUNK * i as u64;
            let b = self.ground.mem.alloc(Place::At(va), (part.len() as u64).next_multiple_of(PAGE), 0x333, "PMR sub-allocated").map_err(kmd)?;
            let mut words: Vec<u32> = part.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
            words.resize((part.len().next_multiple_of(PAGE as usize)) / 4, 0);
            if !b.write_words(0, &words) {
                return Err(ExecError::Kmd(format!("ui session: texels {va:#x} are not mapped")));
            }
            Ok(b)
        }).collect()
    }

    /// The job's pictures into the address space: those there already stay. For what no job named lately, see [`BROUGHT_MOST`].
    fn bring(&mut self, textures: &[job::Tex], texels: &[Texels], given: &[(u64, Arc<HostRegion>)], into: Option<i32>, job: u64) -> Result<(), ExecError> {
        debug_assert!(matches!(self.state, State::Free) && !self.foreign());
        let (mut new, mut wrote) = (0, 0);
        for t in textures {
            let ours = texels.iter().find(|x| x.va == t.va);
            let block = given.iter().find(|g| g.0 == t.va).and_then(|g| Some((&g.1, g.1.block()? | BLOCK)));
            let Some(id) = t.dmabuf.map(|d| d.0).or(ours.map(|x| x.id)).or(block.map(|b| b.1)) else { continue };
            // A block's number is one device's of iDroid's: the memory must be the same, too.
            let same = |b: &Brought| match (&b.block, &block) { (Some(b), Some(n)) => b.0.ptr() == n.0.ptr(), _ => true };
            if let Some(b) = self.brought.iter_mut().find(|b| (b.va, b.id, b.len) == (t.va, id, t.len) && same(b)) {
                b.used = job;
                // The same block, for it lives as long as we hold it, and its number with it.
                if let Some(b) = &mut b.block { b.1 = Instant::now() }
                continue;
            }
            // The address is another memory's now, whatever part of it that had.
            self.brought.retain(|b| b.va + b.len <= t.va || t.va + t.len <= b.va);
            let memory = match (t.dmabuf, ours) {
                (Some((_, fd)), _) => vec![self.ground.import(t.va, fd, t.len).map_err(kmd)?],
                (None, Some(x)) => {
                    wrote += x.bytes.len() as u64;
                    self.texels(x)?
                }
                // SAFETY: the region is kept beside the buffer, which goes first; after an error both stay for good, as all of the slot does.
                (None, None) => match block {
                    Some((r, _)) => vec![unsafe { self.ground.wrap_to_read(t.va, r.ptr(), t.len) }.map_err(kmd)?],
                    None => continue,
                },
            };
            self.brought.push(Brought { va: t.va, id, len: t.len, used: job, memory, block: block.map(|b| (Arc::clone(b.0), Instant::now())) });
            new += 1;
        }
        self.brought.sort_by_key(|b| std::cmp::Reverse(b.used));
        let mut bytes = 0;
        let mut n = 0;
        self.brought.retain(|b| { (n, bytes) = (n + 1, bytes + b.len); b.used == job || n <= BROUGHT_MOST.0 && bytes <= BROUGHT_MOST.1 });
        if !textures.is_empty() {
            say("brought", new);
            say("pictures", self.brought.len() as u64);
            say("texel-bytes-kept", wrote);
        }
        if let Some(fd) = into {
            self.into = Some(self.ground.import(self.image.0, fd, self.image.1).map_err(kmd)?);
        }
        Ok(())
    }

    /// Lets go of iOS's blocks that no job named for so long.
    fn let_go(&mut self, long: std::time::Duration) {
        if matches!(self.state, State::Free) { self.brought.retain(|b| b.block.as_ref().is_none_or(|b| b.1.elapsed() < long)) }
    }

    /// The memory its job draws into, where that is a target of ours.
    fn region(&self) -> Option<&Arc<HostRegion>> {
        self.onto.as_ref().or(self.target.as_ref())
    }

    /// Its job draws into another driver's image.
    fn foreign(&self) -> bool {
        self.into.is_some() && self.onto.is_none()
    }

    fn target(&mut self, fill: Option<u8>, before: Option<(&[u8], usize, usize)>) -> Result<(), ExecError> {
        let Some(target) = &self.target else { return Ok(()) };
        // SAFETY: the region holds the target (`Slot::new`), `submit` holds the rows to it, and the slot has no job.
        unsafe {
            if let Some(fill) = fill {
                std::ptr::write_bytes(target.ptr(), fill, target.len());
            }
            if let Some((rows, row, stride)) = before {
                for (y, r) in rows.chunks_exact(row).enumerate() {
                    std::ptr::copy_nonoverlapping(r.as_ptr(), target.ptr().add(y * stride), row);
                }
            }
        }
        if fill.is_none() && before.is_none() {
            return Ok(());
        }
        self.ground.imports.clean_all().map_err(kmd)
    }

    /// The end of the slot's job, held to the limits: the kernel's times of the fences where it gives them. A job behind others is given its
    /// time from the end of the one before (`last_ns`).
    fn land(&mut self, limits: &Limits, last_ns: &mut u64) -> Result<(Timing, bool), ExecError> {
        let State::Flying(_, f, read) = &self.state else { return Err(ExecError::Region("no job to wait for".into())) };
        let us = || f.began.elapsed().as_micros() as u64;
        let mut t = Timing { kick_us: f.kick_us, ..Timing::default() };
        let behind = self.behind.take();
        let late = |what, t: Timing| ExecError::Hang { what, after_us: us(), timed_out: true, timing: t, picture_read: false };
        f.ta.wait(limits.wait_ms).map_err(|e| { job::told(&e); late("TA", t) })?;
        t.ta_us = us();
        f.d3.wait(limits.wait_ms).map_err(|e| { job::told(&e); late("3D", t) })?;
        if let Some(s) = f.d3.status() {
            say("fence", s as u64);
        }
        t.d3_us = us();
        // What it waited for is to it as a job before it.
        if let Some(ns) = behind.and_then(|b| self.ground.signalled_at(b.as_fd())) { *last_ns = ns.max(*last_ns) }
        let mut end_ns = f.began_ns + 1000 * t.d3_us;
        self.ends = None;
        if let (Some(a), Some(b)) = (f.ta.signalled_at(), f.d3.signalled_at()) {
            t = Timing { woke_us: t.d3_us, ta_us: a.saturating_sub(f.began_ns) / 1000, d3_us: b.saturating_sub(f.began_ns) / 1000, ..t };
            end_ns = b;
            self.ends = Some(Ends { kicked: f.began_ns, returned: f.began_ns + 1000 * f.kick_us, ta: a, d3: b, waits: f.waits });
        }
        let waited = (last_ns.saturating_sub(f.began_ns) / 1000).min(t.d3_us);
        *last_ns = end_ns.max(*last_ns);
        lap("gpu");
        if t.d3_us.saturating_sub(t.kick_us.max(waited)) > limits.hang_us || t.d3_us - waited > limits.total_us {
            self.ground.poison();
            return Err(ExecError::Hang { what: "3D", after_us: t.d3_us, timed_out: false, timing: t, picture_read: false });
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        let read = *read;
        if read {
            self.ground.imports.invalidate_all().map_err(kmd)?;
            if let (Some(b), Some(t)) = (&self.into, &self.onto) {
                b.cache_op(smelt_kmd::CacheOp::Invalidate, t.ptr(), 0, b.size()).map_err(kmd)?;
            }
        }
        // Another driver's target is its again: nothing of this address space may reach it any more.
        if self.foreign() { (self.into, self.landing) = (None, None) }
        lap("invalidate");
        // Of a job that is timed one page, whatever the settings: all of a slot takes 5 to 7 ms on the phone, and the burst's end reads it.
        // A job into another driver's image is no timed one, though it filled nothing.
        self.unlooked = Some((read || self.target.is_none()) && (self.settings.look || self.jobs <= LEARN || self.jobs.is_power_of_two()));
        if !self.waited_for {
            self.look_once();
            lap("look");
        }
        Ok((t, read))
    }

    /// After a job, once: what the GPU wrote ([`look`](Self::look)). Where somebody waits for the job's end, not before that.
    fn look_once(&mut self) {
        if let Some(all) = self.unlooked.take() {
            self.look(all);
        }
    }

    /// Finds pages the GPU wrote: in all of the slot's memory, or in the next page alone.
    fn look(&mut self, all: bool) {
        #[cfg(all(test, feature = "hybrid"))]
        if all { tests::READ_BACK.with(|n| if let State::Free = self.state { n.set((n.get().0 + 1, n.get().1)) } else { n.set((n.get().0, n.get().1 + 1)) }) }
        let mut found = Vec::new();
        let mut page = [0u32; (PAGE / 4) as usize];
        let mut one = |a: u64, h: &Held, at: usize| {
            let Some(g) = h.buf else { return };
            let p = a + 4 * at as u64;
            if g.read_words(at, &mut page) && page != h.words[at..at + page.len()] && !self.dirty.contains(&p) {
                found.push((p, page.iter().zip(&h.words[at..]).filter(|(x, y)| x != y).count()));
            }
        };
        if all {
            for (a, h) in &self.held {
                (0..h.words.len()).step_by((PAGE / 4) as usize).for_each(|at| one(*a, h, at));
            }
        } else {
            // What the job's own window holds is read only: left to the times all is read.
            let at = |p: u64| self.held.range(..=p).next_back().filter(|(a, h)| p < **a + 4 * h.words.len() as u64).map(|(a, h)| (*a, h, p))
                .or_else(|| self.held.range(p..).next().map(|(a, h)| (*a, h, *a)));
            if let Some((a, h, p)) = at(self.next).filter(|x| !GROWING.contains(&x.2) || x.2 < GROWING.start + CHUNK).or_else(|| at(0)) {
                one(a, h, ((p - a) / 4) as usize);
                self.next = p + PAGE;
            }
        }
        for (p, n) in found {
            eprintln!("smelt-hybrid: ui session: the GPU wrote {n} words of page {p:#x} by job {} of the slot: written anew before each kick", self.jobs);
            self.dirty.insert(p);
        }
    }

    fn close(self) -> smelt_kmd::Result<()> {
        debug_assert!(matches!(self.state, State::Free));
        let Slot { ground, held, target, source, host, into, onto, brought, .. } = self;
        // The buffer before the memory it maps.
        drop((held, source, host, into, brought));
        // SAFETY: the slot is free, so its last job is done, and `held` and `tails`, the borrowers, are gone.
        let r = unsafe { ground.close() };
        if r.is_err() {
            std::mem::forget((target, onto));
        }
        r
    }
}

/// The memory behind a partial render that a job's 3D command says it has: address and bytes.
fn spill(d: &Desc, snap: &Snapshot) -> Result<Option<(u64, u64)>, ExecError> {
    if snap.parts.get("3D").and_then(|w| w.get(0x220 / 4)).is_none_or(|w| w & crate::kickopts::HAS_SPILL == 0) { return Ok(None) }
    let m = crate::kickopts::spill(d.target.width, d.target.height).map_err(ExecError::VendorData)?;
    Ok(Some((m.va, m.size)))
}

/// `len` bytes of pages of our own for a target.
pub(crate) fn pages(len: usize) -> Result<HostRegion, ExecError> {
    unsafe extern "C" {
        fn mmap(addr: *mut std::ffi::c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut std::ffi::c_void;
        fn munmap(addr: *mut std::ffi::c_void, len: usize) -> i32;
    }
    // MAP_PRIVATE | MAP_ANONYMOUS.
    let flags = if cfg!(target_os = "macos") { 0x1002 } else { 0x22 };
    let len = len.next_multiple_of(0x4000);
    // SAFETY: a fresh mapping; nothing else is touched.
    let p = unsafe { mmap(std::ptr::null_mut(), len, 3, flags, -1, 0) };
    if p as isize == -1 || p.is_null() {
        return Err(ExecError::Region(format!("mmap({len:#x}): {}", std::io::Error::last_os_error())));
    }
    // Every page is there before the kernel pins them, as in every wrap so far.
    // SAFETY: the mapping just made.
    unsafe { std::ptr::write_bytes(p as *mut u8, 0, len) };
    let addr = p as usize;
    // SAFETY: the mapping just made, unmapped when the region is dropped.
    Ok(unsafe { HostRegion::new(p as *mut u8, len, Some(Box::new(move || { munmap(addr as *mut std::ffi::c_void, len); }))) })
}

// ---- Jobs without what never changes ----

#[cfg(feature = "hybrid")]
pub use maker::{burst, bursts, chain, done, fences, make, make_anew, make_beside, whole, Drawn, Link, Made};

/// `uipass::build`, `ReplayKicker::finish` and `uipass::check` for the session. The first two copy 3.4 MB for each job that are the same in all of them: pm4's own
/// memory, and the program areas, mostly empty. Here a job is built on the part of pm4 that a job's words lie in; the rest goes into a slot when that is
/// made (`Session::rest`), and counts as taken in the check. What `finish` writes is a function of the target, so it is taken once from `finish` itself.
#[cfg(feature = "hybrid")]
mod maker {
    use super::*;
    use crate::hybrid::Step;
    use crate::iosgpu::{IosBase, ReplayKicker};
    use crate::uipass::{self, Outside, Pipes, Reload, Span, Ui};

    /// The TA command of a pass at its target's own size (`uishared::round_to_8`). Only the feature `ui` makes such passes.
    #[cfg(feature = "ui")]
    fn rounded(desc: &Desc, snap: &mut Snapshot) -> Result<Vec<u32>, String> {
        crate::uishared::round_to_8(desc, snap).map_err(|e| format!("refused: {}: {}", e.0, e.1))
    }

    #[cfg(not(feature = "ui"))]
    fn rounded(_: &Desc, _: &mut Snapshot) -> Result<Vec<u32>, String> {
        Err("refused: shared-base: a pass at its target's own size needs the feature `ui`".into())
    }

    /// The memory of pm4 that jobs write: the TA's state record; the pass's PDS code and data; its fixed USC programs; the stream; the 0xed entries; the texture states.
    /// A job that writes elsewhere is refused by `build` (`ui-memory`).
    const OURS: [std::ops::Range<u64>; 6] = [0x80_0002_0000..0x80_0002_3000, 0xda_0001_a000..0xda_0004_0000, 0xe0_0024_6000..0xe0_0025_b000, 0xeb_0000_2000..0xeb_0002_2000,
        0xed_0000_0000..0xed_0000_6000, 0xf0_0000_0000..0xf1_0000_0000];

    /// What `finish` changes for one target, loaded or not.
    struct Known {
        asked: Desc,
        load: bool,
        desc: Desc,
        /// Address and word; word of the 3D command and word.
        memory: Vec<(u64, u32)>,
        d3: Vec<(usize, u32)>,
    }

    impl Known {
        fn finish(&self, job: &mut uipass::Job) -> Result<(), String> {
            for &(va, w) in &self.memory {
                let (b, at) = job.snap.find(va, 1).ok_or_else(|| format!("refused: ui-memory: {va:#x} is not in the job"))?;
                job.snap.bufs[b].words[at] = w;
                crate::uipool::wrote(va, 1);
            }
            let d3 = job.snap.parts.get_mut("3D").ok_or("refused: ui-base: no 3D command")?;
            for &(i, w) in &self.d3 {
                *d3.get_mut(i).ok_or("refused: ui-base: a short 3D command")? = w;
            }
            Ok(())
        }
    }

    pub struct Maker {
        slim: IosBase,
        pub rest: Arc<Vec<Buf>>,
        known: Vec<Known>,
        /// The programs' of the job made last.
        stamp: u64,
        /// `SMELT_UI_KEEP=1`: jobs kept for the next pass like theirs.
        pub(crate) shelf: crate::uikeep::Shelf,
    }

    pub use crate::uikeep::Lent as Made;

    fn said(e: Step) -> String {
        let (Step::Refuse(e) | Step::Fault(e)) = e;
        e
    }

    impl Maker {
        pub fn new(base: &IosBase) -> Maker {
            let mut slim = base.clone();
            let (ours, rest) = slim.snap.bufs.drain(..).partition(|b| OURS.iter().any(|r| r.contains(&b.va)));
            slim.snap.bufs = ours;
            Maker { slim, rest: Arc::new(rest), known: Vec::new(), stamp: 0, shelf: Default::default() }
        }

        /// What a job is checked against.
        #[cfg(test)]
        pub(crate) fn base(&self) -> &IosBase { &self.slim }

        fn known(&mut self, base: &IosBase, kicker: &ReplayKicker, load: bool) -> Result<usize, String> {
            if let Some(i) = self.known.iter().position(|k| k.load == load && k.asked == kicker.desc) {
                return Ok(i);
            }
            let (desc, s) = kicker.finish_as((kicker.desc.target.width, kicker.desc.target.height), &base.snap, load).map_err(said)?;
            let mut memory = Vec::new();
            for (a, b) in base.snap.bufs.iter().zip(&s.bufs) {
                if a.va != b.va || a.words.len() != b.words.len() {
                    return Err("refused: ui-base: finish moves a buffer".into());
                }
                memory.extend(a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, (_, y))| (a.va + 4 * i as u64, *y)));
            }
            if let Some((a, _)) = memory.iter().find(|(a, _)| self.rest.iter().any(|b| b.va <= *a && *a < b.va + 4 * b.words.len() as u64)) {
                return Err(format!("refused: ui-base: finish writes at {a:#x}"));
            }
            let words = |s: &Snapshot| s.parts.get("3D").cloned().unwrap_or_default();
            let d3 = words(&base.snap).iter().zip(words(&s)).enumerate().filter(|(_, (x, y))| *x != y).map(|(i, (_, y))| (i, y)).collect();
            self.known.push(Known { asked: kicker.desc.clone(), load, desc, memory, d3 });
            Ok(self.known.len() - 1)
        }

        /// [`done`] for a job of this one.
        pub fn done(&mut self, s: Snapshot) {
            if let Some(s) = self.shelf.back(s) { crate::uipool::give_as(s, Some((&self.slim.snap, self.stamp))) }
        }

        /// The job of `ui` for `kicker`'s target: a kept one with the words of this pass, or [`anew`](Self::anew).
        pub fn make(&mut self, base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, outside: &Outside) -> Result<Made, String> {
            crate::uikeep::serves(false);
            if !crate::uikeep::on() { return self.anew(base, kicker, pipes, ui, reload, outside) }
            let (asked, rest) = (kicker.desc.clone(), self.rest.clone());
            let mut shelf = std::mem::take(&mut self.shelf);
            let taken = |d: &Desc| crate::pvrexec::reserved(d).into_iter().chain(rest.iter().map(|b| (b.va, 4 * b.words.len() as u64))).collect::<Vec<_>>();
            // Both of the proof's jobs are there at once; the one made anew is given back when it was looked at.
            let me = RefCell::new(&mut *self);
            let made = shelf.job(&asked, pipes, ui, outside, &taken, &mut || me.borrow_mut().anew(base, kicker, pipes, ui, reload, outside), &mut |s| me.borrow_mut().done(s));
            let r = match made {
                Err(e) => Err(e),
                Ok(Some(m)) => {
                    crate::uikeep::serves(true);
                    lap("kept");
                    if shelf.counts.borrow().patched.is_power_of_two() { eprintln!("smelt-hybrid: ui: keep: {}", shelf.line()) }
                    Ok(m)
                }
                Ok(None) if crate::uikeep::is_quick() => self.anew(base, kicker, pipes, ui, reload, outside),
                Ok(None) => self.anew(base, kicker, pipes, ui, reload, outside).inspect(|m| shelf.learn(&asked, pipes, ui, outside, m)),
            };
            self.shelf = shelf;
            r
        }

        /// The job of `ui` for `kicker`'s target, built and checked. `base`: the one this was made of.
        /// `outside`: what of the pass is another driver's (`uishared`).
        pub fn anew(&mut self, base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, outside: &Outside) -> Result<Made, String> {
            let i = self.known(base, kicker, ui.load)?;
            let k = &self.known[i];
            let build = || -> Result<uipass::Job, String> {
                let mut job = uipass::build_beside(&self.slim, pipes, ui, reload, &Outside { tight: true, ..outside.clone() })?;
                k.finish(&mut job)?;
                Ok(job)
            };
            self.stamp = pipes.programs.stamp;
            crate::uipool::data_us();
            let mut job = build()?;
            lap("build");
            say("build-data-us", crate::uipool::data_us());
            if crate::uipool::due() {
                let other = crate::uipool::copied(build)?;
                if !crate::uipool::holds(&job.snap, &other.snap) {
                    job = other;
                }
                lap("against-a-copy");
            }
            let mut desc = k.desc.clone();
            [desc.layout.geom_a, desc.layout.geom_b] = crate::kickopts::table(&mut job.snap)?;
            (desc.layout.vertex, desc.layout.readback) = (UNUSED_VA, UNUSED_VA + PAGE);
            let ta = if outside.own_size { rounded(&desc, &mut job.snap)? } else { vec![] };
            lap("finish");
            // Nothing of the job may lie where the slot has something else: the GPU-only buffers, and what the job was built without.
            let mut taken = crate::pvrexec::reserved(&desc);
            taken.extend(self.rest.iter().map(|b| (b.va, 4 * b.words.len() as u64)));
            let checked = uipass::check_beside(&self.slim, &job.snap, &job, ui, pipes, &desc, &taken, outside)?;
            lap("check");
            Ok(Made { desc, job, checked, ta })
        }
    }

    thread_local!(static MAKER: RefCell<Option<Maker>> = const { RefCell::new(None) });

    /// [`Maker::make`] with this thread's, of the first `base` it is given; the executor learns what the jobs come without.
    pub fn make(base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>) -> Result<Made, String> {
        make_beside(base, kicker, pipes, ui, reload, &Outside::default())
    }

    /// [`make`] of a pass with pictures of another driver's.
    pub fn make_beside(base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, outside: &Outside) -> Result<Made, String> {
        MAKER.with_borrow_mut(|m| {
            let m = m.get_or_insert_with(|| Maker::new(base));
            // Every executor, not the first alone: a job without the rest has memory missing.
            kicker.exec.ui_rest(m.rest.clone());
            m.make(base, kicker, pipes, ui, reload, outside)
        })
    }

    /// [`make_beside`] past the kept jobs: made anew, and none is kept of it. For what a job is held against, which may itself be a kept one on its way.
    pub fn make_anew(base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, outside: &Outside) -> Result<Made, String> {
        MAKER.with_borrow_mut(|m| {
            let m = m.get_or_insert_with(|| Maker::new(base));
            kicker.exec.ui_rest(m.rest.clone());
            m.anew(base, kicker, pipes, ui, reload, outside)
        })
    }

    /// The memory of a job of [`make`] that is done with, for the next one.
    pub fn done(s: Snapshot) {
        MAKER.with_borrow_mut(|m| match m { Some(m) => m.done(s), None => crate::uipool::give(s) });
    }

    /// `SMELT_UI_BURST=n` (at most 64): how often the first pass of each shape is drawn again if it came out equal ([`burst`]: 3 or, with several slots, 5 times `n` submits). These submits come on top of `SMELT_UI_MAX`. Only with `SMELT_UI_SLIM=1`.
    pub fn bursts() -> usize {
        static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        if slim() { *N.get_or_init(|| std::env::var("SMELT_UI_BURST").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0).min(64)) } else { 0 }
    }

    /// The same pass again and again, each time built and checked anew. First `n` times, as many at once as there are slots, every picture held against `ours`, the
    /// target's bytes when it was equal. Then for the time: `n` one at a time, twice `n` with every slot, `n` one at a time, so that a clock that rises or falls helps neither.
    /// In these the pass's own data is written whole each time, and nobody fills or reads the target, which only shadow mode does. What the log is to say; an error is
    /// the end, as for any submit.
    #[allow(clippy::too_many_arguments)]
    pub fn burst(n: usize, base: &IosBase, kicker: &ReplayKicker, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, fill: u8, before: Option<(&[u8], usize, usize)>, ours: &[u8]) -> Result<String, String> {
        static MORE: AtomicU64 = AtomicU64::new(0);
        let (exec, e) = (&kicker.exec, |e: ExecError| format!("{e:?}"));
        // Microseconds a job, its steps, how many pictures were wrong, and how many jobs the GPU was told to hold back. `row`: each job after the one before it.
        type Round = (u64, Vec<(&'static str, u64)>, usize, usize);
        let round = |deep: usize, check: bool, row: bool| -> Result<Round, String> {
            let (mut wrong, mut held, mut last, mut flying) = (0, 0, None, std::collections::VecDeque::new());
            begin();
            mark();
            for i in 0..n + deep {
                if flying.len() == deep || i >= n {
                    let Some(t) = flying.pop_front() else { break };
                    exec.ui_wait(t).map_err(e)?;
                    held += exec.ui_ends(t).is_some_and(|e| e.waits > 0) as usize;
                    if check {
                        wrong += (exec.ui_picture(t, ours.len()).map_err(e)? != ours) as usize;
                    }
                    exec.ui_release(t);
                }
                if i < n {
                    let j = make(base, kicker, pipes, ui, reload)?;
                    let t = exec.ui_submit(&j.desc, &j.job.snap, check.then_some(fill), before.filter(|_| check), last.as_slice(), !check).map_err(e)?;
                    flying.push_back(t);
                    last = Some(t).filter(|_| row);
                    done(j.job.snap);
                    lap("free");
                }
            }
            MORE.fetch_add(n as u64, Relaxed);
            mark_end();
            let used: Vec<_> = LAPS.with_borrow(|l| l.iter().flat_map(|l| &l.said).filter(|x| ["faults", "cpu-us", "wrote-bytes"].contains(&x.0)).copied().collect());
            let (s, all) = steps().unwrap_or_default();
            if !check { exec.ui_look() }
            // `wrote-bytes` comes with each job.
            let mut each: Vec<(&'static str, u64)> = s;
            for (k, x) in used { match each.iter_mut().find(|e| e.0 == k) { Some(e) => e.1 += x, None => each.push((k, x)) } }
            Ok((all / n as u64, each.into_iter().map(|(k, x)| (k, x / n as u64)).collect(), wrong, held))
        };
        let slots = exec.ui_slots();
        let wrong = round(slots, true, false)?.2;
        let pace = |r: &[Round]| {
            let all = (r.iter().map(|r| r.0).sum::<u64>() / r.len() as u64).max(1);
            let one = |r: &Round| format!("{} ({})", r.0, r.1.iter().map(|(k, us)| format!("{k}={us}")).collect::<Vec<_>>().join(" "));
            format!("{} a second, us each: {}", 1_000_000 / all, r.iter().map(one).collect::<Vec<_>>().join(", "))
        };
        let _ = exec.ui_kicks();
        let first = round(1, false, false)?;
        let calls: Vec<String> = exec.ui_kicks().iter().map(|(idle, us)| format!("{idle}/{us}")).collect();
        let many = if slots > 1 { vec![round(slots, false, false)?, round(slots, false, false)?] } else { vec![] };
        let one = [first, round(1, false, false)?];
        let many = if many.is_empty() { String::new() } else { format!("; {slots} at once {}", pace(&many)) };
        // The same as a chain, though none reads another's picture: what waiting costs, on the CPU and on the GPU.
        let row = if slots > 1 && fences() {
            let checked = round(slots, true, true)?;
            let by = |gpu: bool| { exec.ui_fences(gpu); let r = round(slots, false, true); exec.ui_fences(true); r };
            let (cpu, gpu) = ([by(false)?, by(true)?], [by(true)?, by(false)?]);
            let (cpu, gpu) = ([cpu[0].clone(), gpu[1].clone()], [cpu[1].clone(), gpu[0].clone()]);
            format!("; each after the one before, {slots} at once: {}, {} of {n} given a fence not done; the GPU waits ({} and {} of {n}) {}; the CPU waits {}",
                if checked.2 == 0 { "ALL EQUAL".to_string() } else { format!("{} DIFFERENT", checked.2) }, checked.3, gpu[0].3, gpu[1].3, pace(&gpu), pace(&cpu))
        } else { String::new() };
        Ok(format!("burst: {n} times, {slots} at once: {}; for the time: one at a time {}{many}{row}; idle before/time of the kick call, one at a time: {}; {} submits by bursts so far, not counted in SMELT_UI_MAX",
            if wrong == 0 { "ALL EQUAL".to_string() } else { format!("{wrong} DIFFERENT") }, pace(&one), calls.join(" "), MORE.load(Relaxed)))
    }

    /// `SMELT_UI_FENCES=1`, with the settings that need it: what must come in order is held back by the GPU, and shadow mode draws chains ([`chain`]).
    pub fn fences() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        slim() && *ON.get_or_init(|| Settings::from_env().fences)
    }

    /// A pass that came out equal, for a [`chain`].
    pub struct Drawn {
        pub submit: u32,
        pub kicker: ReplayKicker,
        pub ui: Ui,
        /// The earlier picture where it loads, and its own: rows without gaps.
        pub before: Option<Vec<u8>>,
        pub picture: Vec<u8>,
    }

    /// How the second pass of a [`chain`] has the first's picture.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Link {
        /// As this texture.
        Samples(usize),
        /// It loads it and draws over it.
        Loads,
    }

    impl Drawn {
        /// How it has `other`'s picture, byte for byte. A picture of one colour is none.
        pub fn links(&self, other: &Drawn) -> Vec<Link> {
            let loads = self.ui.load && (self.ui.width, self.ui.height, self.ui.format) == (other.ui.width, other.ui.height, other.ui.format) && self.before.as_ref() == Some(&other.picture)
                && self.kicker.desc.target == other.kicker.desc.target && self.picture != other.picture
                && uipass::texel_bytes(other.ui.format as u32).is_some_and(|n| other.picture.chunks_exact(n as usize).any(|p| *p != other.picture[..n as usize]));
            self.samples(other).map(Link::Samples).into_iter().chain(loads.then_some(Link::Loads)).collect()
        }

        /// Which of its textures is `other`'s picture.
        fn samples(&self, other: &Drawn) -> Option<usize> {
            let (o, bpp) = (&other.ui, uipass::texel_bytes(other.ui.format as u32)? as usize);
            // Longer rows are known of these alone.
            if ![70, 80, 115].contains(&o.format) || other.picture.chunks_exact(bpp).all(|p| *p == other.picture[..bpp]) { return None }
            self.ui.textures.iter().position(|t| (t.format as u64, t.width, t.height, t.levels) == (o.format, o.width, o.height, 1) && *t.bytes == other.picture)
        }

        pub fn bytes(&self) -> usize {
            self.picture.len() + self.before.as_ref().map_or(0, |b| b.len()) + self.ui.textures.iter().map(|t| t.bytes.len()).chain(self.ui.buffers.iter().map(|b| b.len())).sum::<usize>()
        }
    }

    /// Two passes of iOS's as they hang together in a frame: `b` samples `a`'s picture, or loads it, here not its copy but the memory `a` is drawn into, which holds `fill`, or
    /// what `a` loads, until then.
    /// Both are laid out, then sent one behind the other; `n` times with the GPU waiting and `n` times with the CPU waiting, in turn. What the log is to say; an error is
    /// the end, as for any submit.
    pub fn chain(n: usize, base: &IosBase, pipes: &Pipes, a: &Drawn, b: &Drawn, link: Link, reload: Option<&Reload>, fill: u8) -> Result<String, String> {
        const AT: u64 = smelt_kmd::import::GUEST_WINDOW.0;
        let (exec, e) = (&a.kicker.exec, |e: ExecError| format!("{e:?}"));
        if !b.links(a).contains(&link) { return Err("refused: ui-chain: the second has no picture of the first's".into()) }
        let bpp = |d: &Drawn| uipass::texel_bytes(d.ui.format as u32).unwrap_or(4) as usize;
        let (row, rows) = (a.kicker.desc.target.row_pitch(), a.ui.height as u64);
        let len = (row * rows).next_multiple_of(PAGE);
        let ma = make(base, &a.kicker, pipes, &a.ui, reload)?;
        let outside = match link { Link::Samples(i) => BTreeMap::from([(i, Span { va: AT, size: len, row: (row / bpp(a) as u64) as u32, placed: false })]), Link::Loads => BTreeMap::new() };
        let mb = make_beside(base, &b.kicker, pipes, &b.ui, reload, &Outside { textures: outside, ..Outside::default() })?;
        if exec.ui_slots() < 2 { return Err("refused: ui-chain: one slot".into()) }
        let lay = |m: &Made, d: &Drawn, before: Option<&[u8]>, after: Option<u64>| {
            let stride = d.kicker.desc.target.row_pitch() as usize;
            let (source, onto) = match link { Link::Samples(_) => (after.map(|job| Source { va: AT, len, job }), None), Link::Loads => (None, after) };
            exec.ui_lay(&Job { desc: &m.desc, snap: &m.job.snap, fill: onto.is_none().then_some(fill), before: before.filter(|_| onto.is_none()).map(|b| (b, bpp(d) * d.ui.width as usize, stride)), after: after.as_slice(),
                anew: false, changes: None, source, onto, unordered: false, beside: Beside::default() }).map_err(e)
        };
        // Whether the job's picture is the one that was equal to Vulkan's.
        let right = |t: u64, d: &Drawn| -> Result<bool, String> {
            let (stride, row) = (d.kicker.desc.target.row_pitch() as usize, bpp(d) * d.ui.width as usize);
            Ok(exec.ui_picture(t, stride * d.ui.height as usize).map_err(e)?.chunks_exact(stride).zip(d.picture.chunks_exact(row)).all(|(x, y)| x[..row] == *y))
        };
        // First what the picture says: with a blank in the first's place it must be another, or a job that did not wait would look right too.
        let mut blank = b.ui.clone();
        let mut empty = b.before.clone();
        match link {
            Link::Samples(i) => blank.textures[i].bytes = Arc::new(vec![fill; blank.textures[i].bytes.len()]),
            Link::Loads => empty = Some(vec![fill; a.picture.len()]),
        }
        let m = make(base, &b.kicker, pipes, &blank, reload)?;
        let t = lay(&m, b, empty.as_deref(), None)?;
        exec.ui_kick(t, None).map_err(e)?;
        exec.ui_wait(t).map_err(e)?;
        let tells = !right(t, b)?;
        exec.ui_release(t);
        done(m.job.snap);
        // By who waits: wrong first and second pictures, jobs held back by the GPU, how long after a's 3D b's TA ended, and from the first kick to b's end.
        let mut got: [(usize, usize, usize, Vec<i64>, Vec<i64>); 2] = Default::default();
        let was = exec.ui_fences(true);
        for k in 0..2 * n {
            let gpu = k % 2 == 0;
            exec.ui_fences(gpu);
            let r = (|| {
                let ta = lay(&ma, a, a.before.as_deref(), None)?;
                let tb = lay(&mb, b, b.before.as_deref(), Some(ta))?;
                exec.ui_kick(ta, None).map_err(e)?;
                exec.ui_kick(tb, None).map_err(e)?;
                exec.ui_wait(tb).map_err(e)?;
                let g = &mut got[gpu as usize];
                // Where the second drew over it, the first's picture is gone.
                g.0 += (link != Link::Loads && !right(ta, a)?) as usize;
                g.1 += !right(tb, b)? as usize;
                if let (Some(x), Some(y)) = (exec.ui_ends(ta), exec.ui_ends(tb)) {
                    g.2 += (y.waits > 0) as usize;
                    g.3.push((y.ta as i64 - x.d3 as i64) / 1000);
                    g.4.push((y.d3 as i64 - x.kicked as i64) / 1000);
                }
                exec.ui_release(ta);
                exec.ui_release(tb);
                Ok::<(), String>(())
            })();
            exec.ui_fences(was);
            r?;
        }
        done(ma.job.snap);
        done(mb.job.snap);
        got.iter_mut().for_each(|g| { g.3.sort(); g.4.sort() });
        let mid = |v: &[i64]| v.get(v.len() / 2).map_or("?".into(), |x| x.to_string());
        let [cpu, gpu] = &got;
        Ok(format!("CHAIN submit {} then {}, which {} its picture ({}x{}): {}; the GPU waits: {} of {n} given a fence not done, pictures wrong {} and {}, its TA ended {:?} us after the first's 3D, both in {} us; the CPU waits: wrong {} and {}, both in {} us; {} submits, not counted in SMELT_UI_MAX",
            a.submit, b.submit, if link == Link::Loads { "loads" } else { "samples" }, a.ui.width, a.ui.height,
            match (tells, gpu.1 == 0, gpu.2) { (_, false, _) => "DIFFERENT", (false, ..) => "says nothing, a blank gives the same picture", (.., 0) => "says nothing, the first was always done", _ => "EQUAL" },
            gpu.2, gpu.0, gpu.1, gpu.3, mid(&gpu.4), cpu.0, cpu.1, mid(&cpu.4), 4 * n + 1))
    }

    /// A job as the GPU has it, for a file: with what it was built without.
    pub fn whole(s: &Snapshot) -> std::borrow::Cow<'_, Snapshot> {
        let Some(rest) = MAKER.with_borrow(|m| m.as_ref().map(|m| m.rest.clone())) else { return std::borrow::Cow::Borrowed(s) };
        let mut s = s.clone();
        let more: Vec<Buf> = rest.iter().filter(|r| !s.bufs.iter().any(|b| b.va == r.va)).cloned().collect();
        s.bufs.extend(more);
        s.bufs.sort_by_key(|b| b.va);
        std::borrow::Cow::Owned(s)
    }
    #[cfg(test)]
    pub(crate) use Maker as TestMaker;
}

#[cfg(all(test, feature = "hybrid"))]
pub(crate) use maker::TestMaker;

#[cfg(all(test, feature = "hybrid"))]
pub(crate) mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    /// Whether this process has the switches of a run on the phone: a session, slim jobs, three slots. They are read once from the environment, so if it has not, the test `name` is run
    /// alone in a process that has, its lines KIND and SKIP are printed here, its failure fails this one, and the caller has nothing more to do.
    #[cfg(feature = "ui")]
    pub(crate) fn as_on_the_phone(name: &str) -> bool { as_on_the_phone_with(name, &[]) }

    /// The same with `more` switches, which go before the usual ones.
    pub(crate) fn as_on_the_phone_with(name: &str, more: &[(&str, &str)]) -> bool {
        const PHONE: [(&str, &str); 5] = [("SMELT_UI_SESSION", "1"), ("SMELT_UI_SLIM", "1"), ("SMELT_UI_SLOTS", "3"), ("SMELT_UI_TAILS", "1"), ("SMELT_UI_LOAD", "1")];
        let all: BTreeMap<&str, &str> = PHONE.iter().chain(more).copied().collect();
        // What the loader of the libraries takes for itself (`DYLD_`) may be gone from the environment.
        if all.iter().filter(|x| !x.0.starts_with("DYLD_")).all(|(k, v)| std::env::var(k).is_ok_and(|x| x == *v)) { return true }
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--nocapture"]).envs(&all).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        said.lines().filter(|l| l.starts_with("KIND") || l.starts_with("SKIP")).for_each(|l| println!("{l}"));
        let loud = |l: &&str| !l.starts_with("smelt-hybrid: replay-kick") && !l.starts_with("smelt-hybrid: kick-");
        assert!(out.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&out.stderr).lines().filter(loud).collect::<Vec<_>>().join("\n"));
        false
    }

    #[test]
    fn laps_add_up_and_end_with_the_job() {
        lap("before any job");
        assert_eq!(steps(), None);
        begin();
        lap("a");
        lap("b");
        std::thread::sleep(Duration::from_millis(3));
        lap("a");
        let (s, all) = steps().unwrap();
        assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), ["a", "b"]);
        assert!(s[0].1 >= 3000 && s.iter().map(|x| x.1).sum::<u64>() <= all);
        lap("after it");
        assert_eq!(steps(), None);
    }

    /// Where the CPU's time of a job goes, on this machine: every recorded pass the old way, one connection a job, on a kernel that does nothing.
    #[cfg(feature = "hybrid")]
    #[test]
    fn the_steps_of_the_recorded_passes() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (mut kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let mut all: Vec<(&'static str, Vec<u64>)> = Vec::new();
        let mut add = |n: &'static str, us: u64| match all.iter_mut().find(|x| x.0 == n) { Some(x) => x.1.push(us), None => all.push((n, vec![us])) };
        let mut bytes = Vec::new();
        for (_, ui) in &passes {
            begin();
            let job = crate::uipass::build(&base, &pipes, ui, None).unwrap();
            lap("build");
            let (desc, finished) = kicker.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
            lap("finish");
            crate::uipass::check(&base, &finished, &job, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            lap("check");
            kicker.kick_finished(&desc, &finished, None).map_err(|e| format!("{e:?}")).unwrap();
            let (s, t) = steps().unwrap();
            s.into_iter().for_each(|(n, us)| add(n, us));
            add("all", t);
            kicks.lock().unwrap().clear();
            bytes.push(4 * finished.bufs.iter().map(|b| b.words.len()).sum::<usize>());
        }
        let mut kept: Vec<(&'static str, Vec<u64>)> = Vec::new();
        {
            let (k, w) = self::kicker(&dir, &base);
            for (_, ui) in &passes {
                let (d, s) = k.finish(&crate::uipass::build(&base, &pipes, ui, None).unwrap().snap, false).map_err(|e| format!("{e:?}")).unwrap();
                begin();
                k.exec.run_ui(&d, &s, 0x5a, None).unwrap();
                LAPS.with_borrow_mut(|l| { let l = l.as_mut().unwrap(); let n = l.said.iter().find(|x| x.0 == "wrote-bytes").unwrap().1; l.steps.push(("(kB written)", Duration::from_micros(n >> 10))) });
                for (n, us) in steps().unwrap().0 { match kept.iter_mut().find(|x| x.0 == n) { Some(x) => x.1.push(us), None => kept.push((n, vec![us])) } }
                w.lock().unwrap().kicks.clear();
            }
            drop(k);
            w.lock().unwrap().clear();
        }
        bytes.sort();
        println!("STEPS {} passes; {:#x} bytes a job at the median, {:#x} at most", passes.len(), bytes[bytes.len() / 2], bytes[bytes.len() - 1]);
        for (n, v) in &mut all {
            v.sort();
            println!("STEPS {n:12} median {:6} us, most {:6}", v[v.len() / 2], v[v.len() - 1]);
        }
        for (n, v) in &mut kept {
            v.sort();
            println!("STEPS in the session: {n:12} median {:6} us, most {:6} ({} jobs)", v[v.len() / 2], v[v.len() - 1], v.len());
        }
    }

    /// Where the time of making a job goes, for a profiler and for a comparison: the recorded passes of 8 draws and more, each made again and again as in a session. `SMELT_BENCH=seconds`; a
    /// release build says something. Silent otherwise.
    #[test]
    fn jobs_made_over_and_over() {
        let Some(secs) = std::env::var("SMELT_BENCH").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (k, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
        let mut maker = TestMaker::new(&base);
        // `SMELT_UI_KEEP=1`: out of kept jobs. What is measured has the proofs of the first ones in it, so the median tells, not the mean.
        crate::uikeep::ON.set(std::env::var("SMELT_UI_KEEP").is_ok_and(|v| v == "1"));
        let large: Vec<_> = passes.iter().filter(|p| p.1.draws.len() >= 8).collect();
        // As in a turn: the pictures are another driver's, so no texel goes through the job.
        let outside: Vec<_> = large.iter().map(|(_, ui)| {
            let (mut at, mut o) = (0x80_4000_0000, crate::uipass::Outside::default());
            for (i, t) in ui.textures.iter().enumerate().filter(|t| t.1.levels == 1) {
                let size = (t.bytes.len() as u64).next_multiple_of(PAGE);
                o.textures.insert(i, crate::uipass::Span { va: at, size, row: t.width, placed: false });
                at += size;
            }
            o
        }).collect();
        assert!(!large.is_empty());
        let (until, mut laps): (_, BTreeMap<&'static str, Vec<u64>>) = (Instant::now() + Duration::from_secs(secs), BTreeMap::new());
        while Instant::now() < until {
            for ((name, ui), outside) in large.iter().zip(&outside) {
                // The second time as the first: what a pass finds left of the one before is what a slot's next job finds.
                for _ in 0..2 {
                    begin();
                    let began = Instant::now();
                    let m = maker.make(&base, &k, &pipes, ui, None, outside).unwrap_or_else(|e| panic!("{name}: {e}"));
                    let all = began.elapsed();
                    maker.done(m.job.snap);
                    laps.entry("all").or_default().push(all.as_nanos() as u64);
                    LAPS.with_borrow(|l| for (n, d) in &l.as_ref().unwrap().steps { laps.entry(n).or_default().push(d.as_nanos() as u64) });
                }
            }
        }
        let draws: Vec<usize> = large.iter().map(|p| p.1.draws.len()).collect();
        println!("BENCH {} passes of {:?} draws", large.len(), draws);
        for (n, mut v) in laps { v.sort(); println!("BENCH {n:14} median {:7.1} us, 90 % {:7.1}, {} times", v[v.len() / 2] as f64 / 1000.0, v[v.len() * 9 / 10] as f64 / 1000.0, v.len()) }
    }

    /// `SMELT_UI_FAST` changes no job and no check: every recorded pass, made without and with it, as a session makes them (in the memory of the job before, each way in its own thread's) and
    /// whole: the same memory, commands and what the check counted, and the same list of what was written, by which a slot knows what to compare.
    #[test]
    fn fewer_copies_make_the_same_jobs() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let made = |fast: bool| {
            crate::uipool::FAST.set(Some(fast));
            let (k, _) = crate::hybrid::tests::kicker_into(&dir, crate::uipass::tests::region());
            let mut maker = TestMaker::new(&base);
            let mut out = Vec::new();
            for (name, ui) in passes.iter().chain(passes.iter().rev()) {
                let hash = |s: &Snapshot| {
                    use sha2::Digest;
                    let mut h = sha2::Sha256::new();
                    for b in &s.bufs { h.update(format!("{:x} {:x} {}", b.va, b.flags, b.words.len())); b.words.iter().for_each(|w| h.update(w.to_le_bytes())) }
                    for (p, w) in s.parts.iter().collect::<BTreeMap<_, _>>() { h.update(format!("{p} {w:x?}")) }
                    h.finalize().to_vec()
                };
                let m = maker.make(&base, &k, &pipes, ui, None, &crate::uipass::Outside::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
                let wrote = crate::uipool::changes(&m.job.snap).map(|c| (c.wrote, c.base));
                let whole = crate::uipass::build(&base, &pipes, ui, None).unwrap();
                out.push((name, hash(&m.job.snap), format!("{:?} {:?}", m.checked, m.job.built == whole.built), wrote, hash(&whole.snap)));
                maker.done(m.job.snap);
            }
            crate::uipool::FAST.set(None);
            out
        };
        std::thread::scope(|s| {
            let (slow, fast) = (s.spawn(|| made(false)), s.spawn(|| made(true)));
            let (slow, fast) = (slow.join().unwrap(), fast.join().unwrap());
            assert!(slow.len() >= 200 && slow.iter().any(|x| x.3.is_some()));
            for (i, (a, b)) in slow.iter().zip(&fast).enumerate() { assert!(a == b, "pass {i}, {}: {:?} {:?}", a.0, (a.1 == b.1, a.2 == b.2, a.3 == b.3, a.4 == b.4), (&a.2, &b.2)) }
            println!("FAST {} jobs of a session and as many whole ones, the same", slow.len());
        });
    }

    use crate::iosgpu::{IosBase, ReplayKicker};
    use crate::pvrexec::PvrExecutor;
    use smelt_kmd::abi;
    use std::sync::Mutex;

    thread_local! {
        /// Whole slots read back on this thread: free ones, and those whose job just ended.
        pub(crate) static READ_BACK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    }

    /// The fake GPU's side of every connection: what is mapped, what was kicked, which fences are open.
    #[derive(Default)]
    pub(crate) struct World {
        connections: usize,
        closed: usize,
        /// Calls to the kernel, and the one that fails.
        calls: usize,
        kinds: Vec<(u32, u32)>,
        /// Tail pointer arrays of the data sets made.
        tails: Vec<u64>,
        fail: Option<usize>,
        /// Fences never signal.
        dead: bool,
        pub(crate) kicks: Vec<Kick>,
        /// Fence -> its kick.
        fences: BTreeMap<i32, usize>,
        /// The open descriptors of fences, each with the kicks it stands for.
        open: BTreeMap<i32, Vec<usize>>,
        merged: i32,
        /// This kick's fence ends with an error.
        bad: Option<usize>,
        /// Where a job finds the picture it samples: the fake GPU draws its first byte, one more.
        source: u64,
        /// Every job adds one to its target's first byte, as a pass that loads would draw over what is there.
        adds: bool,
        pub(crate) log: Vec<(&'static str, usize)>,
        /// The byte a job fills its target with, out of what it found in its memory; the first pixel gets another, so that the picture has two colours.
        pub(crate) draws: Option<Box<dyn Fn(&BTreeMap<u64, Vec<u8>>) -> u8 + Send>>,
        /// CPU memory given back while a job of its connection was running.
        freed_early: usize,
        /// Every range of CPU memory a connection had, by connection.
        ranges: BTreeSet<(usize, usize, usize)>,
        /// Wrapped memory (22.0), by connection and handle; and how the GPU sees such: its CPU address, and the flags of every map of it (6.16).
        wrapped: BTreeSet<(usize, u64)>,
        pub(crate) seen: Vec<(usize, u64)>,
        /// Pages the GPU writes at the end of a job.
        writes: Vec<u64>,
        /// Other drivers' memory by its descriptor: address, bytes. An import without one here is refused.
        pub(crate) dmabufs: BTreeMap<i32, (usize, usize)>,
        /// CPU memory of the kernel's: address, bytes. What a session leaves for good, a test gives back ([`World::clear`]).
        memory: BTreeMap<usize, usize>,
    }
    impl World {
        /// How many slots' address spaces have the memory at `p` now.
        /// The flags of every map of the wrapped memory at `p`.
        pub(crate) fn mapped_with(&self, p: usize) -> Vec<u64> { self.seen.iter().filter(|s| s.0 == p).map(|s| s.1).collect() }
        pub(crate) fn wraps(&self, p: usize) -> usize { self.ranges.iter().filter(|r| r.0 == p).count() }
        /// How often the kernel was asked for this.
        pub(crate) fn made(&self, group: u32, func: u32) -> usize { self.kinds.iter().filter(|k| **k == (group, func)).count() }
        const ALIGN: usize = 0x4000;
        fn give_back(p: usize, n: usize) {
            // SAFETY: allocated in `Fake::map` with this layout, and taken out of `memory` by the caller.
            unsafe { std::alloc::dealloc(p as *mut u8, std::alloc::Layout::from_size_align(n, World::ALIGN).unwrap()) }
        }
        /// The end of a test's run, its session gone: every job's copy and all the kernel's memory go. Leaked connections keep the world alive, and hundreds of
        /// runs of 50 MB each would fill the machine.
        fn clear(&mut self) {
            self.kicks = Vec::new();
            std::mem::take(&mut self.memory).into_iter().for_each(|(p, n)| World::give_back(p, n));
        }
    }
    pub(crate) struct Kick {
        connection: usize,
        pub(crate) memory: BTreeMap<u64, Vec<u8>>,
        maps: BTreeMap<u64, (usize, usize)>,
        pub(crate) ta: Vec<u8>,
        pub(crate) d3: Vec<u8>,
        /// The memory behind a partial render: its object, 0 for none.
        pub(crate) spill: u64,
        /// The kicks the kernel was told to wait for.
        pub(crate) after: Vec<usize>,
        /// By its 3D alone.
        pixels: bool,
        done: bool,
    }
    struct Fake {
        inner: smelt_kmd::transport::Recorder,
        world: Arc<Mutex<World>>,
        me: usize,
        /// PMR -> CPU memory; address -> PMR; reservation -> address.
        cpu: RefCell<BTreeMap<u64, (usize, usize)>>,
        at: RefCell<BTreeMap<u64, u64>>,
        reserved: RefCell<BTreeMap<u64, u64>>,
    }

    fn copy((p, n): (usize, usize)) -> Vec<u8> {
        // SAFETY: a live mapping of the fake's.
        crate::pushbind::grabs::thin(unsafe { std::slice::from_raw_parts(p as *const u8, n) })
    }

    impl Fake {
        fn maps(&self) -> BTreeMap<u64, (usize, usize)> {
            let cpu = self.cpu.borrow();
            self.at.borrow().iter().filter_map(|(va, pmr)| Some((*va, *cpu.get(pmr)?))).collect()
        }
    }

    impl Transport for Fake {
        fn drm_version(&self, v: &mut abi::DrmVersion) -> Result<(), i32> {
            self.inner.drm_version(v)
        }
        fn bridge(&self, call: &abi::Call, input: &[u8], output: &mut [u8]) -> Result<(), i32> {
            use std::mem::offset_of;
            let i = |at: usize| u64::from_le_bytes(input[at..at + 8].try_into().unwrap());
            let i32 = |at: usize| u32::from_le_bytes(input[at..at + 4].try_into().unwrap());
            {
                let mut w = self.world.lock().unwrap();
                w.calls += 1;
                w.kinds.push((call.group, call.func));
                if w.fail == Some(w.calls) {
                    return Err(22);
                }
                w.closed += ((call.group, call.func) == (1, 1)) as usize;
            }
            let dmabuf = if (call.group, call.func) == (11, 0) {
                let fd = i32(offset_of!(abi::InImportDmaBuf, fd)) as i32;
                let mut w = self.world.lock().unwrap();
                w.log.push(("import", fd as usize));
                Some(*w.dmabufs.get(&fd).ok_or(22)?)
            } else { None };
            self.inner.bridge(call, input, output)?;
            if let Some(m) = dmabuf {
                output[8..16].copy_from_slice(&(m.1 as u64).to_le_bytes());
                self.cpu.borrow_mut().insert(u64::from_le_bytes(output[16..24].try_into().unwrap()), m);
            }
            let o = |at: usize| u64::from_le_bytes(output[at..at + 8].try_into().unwrap());
            match (call.group, call.func) {
                (22, 0) => {
                    let (p, n) = (i(offset_of!(abi::InWrapExtMem, cpu_va)) as usize, i(offset_of!(abi::InWrapExtMem, size)) as usize);
                    self.cpu.borrow_mut().insert(o(offset_of!(abi::OutHandle, h)), (p, n));
                    let mut w = self.world.lock().unwrap();
                    w.ranges.insert((p, p + n, self.me));
                    w.wrapped.insert((self.me, o(offset_of!(abi::OutHandle, h))));
                }
                (6, 16) => {
                    let va = i(offset_of!(abi::InMap, addr));
                    let pmr = i(offset_of!(abi::InMap, pmr));
                    self.at.borrow_mut().insert(va, pmr);
                    let mut w = self.world.lock().unwrap();
                    if w.wrapped.contains(&(self.me, pmr)) { w.seen.push((self.cpu.borrow()[&pmr].0, i(offset_of!(abi::InMap, flags)))) }
                    drop(w);
                    self.reserved.borrow_mut().insert(o(offset_of!(abi::OutHandle, h)), va);
                }
                (6, 31) => { self.reserved.borrow_mut().insert(o(offset_of!(abi::OutHandle, h)), i(offset_of!(abi::InReserveRange, base))); }
                (6, 33) => {
                    let va = self.reserved.borrow()[&i(offset_of!(abi::InMapPages, res))] + PAGE * i32(offset_of!(abi::InMapPages, index)) as u64;
                    self.at.borrow_mut().insert(va, i(offset_of!(abi::InMapPages, pmr)));
                }
                (6, 17) => if let Some(va) = self.reserved.borrow_mut().remove(&i(offset_of!(abi::InHandle, h))) {
                    self.at.borrow_mut().remove(&va);
                },
                // SAFETY: the caller's one address, alive during the call.
                (130, 11) => self.world.lock().unwrap().tails.push(unsafe { *(i(offset_of!(abi::InHwrt, tail_ptrs)) as *const u64) }),
                (130, 10) => {
                    let cmd = |p, n| copy((i(p) as usize, i32(n) as usize));
                    let mut w = self.world.lock().unwrap();
                    assert!(!w.kicks.iter().any(|k| k.connection == self.me && !k.done), "two jobs in one address space");
                    let (maps, n) = (self.maps(), w.kicks.len());
                    // As in the vendor's kicks: one place or the other, never a word in both (`vkrows/out/calls.log`, 12 kicks with the second alone).
                    assert_eq!([offset_of!(abi::InRender, check_ta), offset_of!(abi::InRender, check_3d)], [176, 180]);
                    let [all, pixels] = [i32(176) as i32, i32(180) as i32];
                    assert!(all == -1 || pixels == -1);
                    assert!(pixels == -1 || input[offset_of!(abi::InRender, kick_pr)] == 1);
                    let after = match all.max(pixels) { -1 => vec![], fd => w.open.get(&fd).expect("an open fence").clone() };
                    w.kicks.push(Kick { connection: self.me, memory: maps.iter().map(|(va, m)| (*va, copy(*m))).collect(), maps, done: false, after, pixels: pixels != -1, spill: i(offset_of!(abi::InRender, msaa)),
                        ta: cmd(offset_of!(abi::InRender, cmd_ta), offset_of!(abi::InRender, size_ta)),
                        d3: cmd(offset_of!(abi::InRender, cmd_3d), offset_of!(abi::InRender, size_3d)) });
                    w.log.push(("kick", n));
                    let fd = 1000 + 2 * n as i32;
                    w.fences.extend([(fd, n), (fd + 1, n)]);
                    w.open.extend([(fd, vec![n]), (fd + 1, vec![n])]);
                    output[offset_of!(abi::OutRender, fence_ta)..][..4].copy_from_slice(&fd.to_le_bytes());
                    output[offset_of!(abi::OutRender, fence_3d)..][..4].copy_from_slice(&(fd + 1).to_le_bytes());
                }
                _ => {}
            }
            Ok(())
        }
        fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, i32> {
            // SAFETY: a layout of nonzero size.
            let p = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(size, World::ALIGN).unwrap()) };
            self.cpu.borrow_mut().insert(pmr, (p as usize, size));
            let mut w = self.world.lock().unwrap();
            w.memory.insert(p as usize, size);
            w.ranges.insert((p as usize, p as usize + size, self.me));
            Ok(p)
        }
        unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
            let mut w = self.world.lock().unwrap();
            if w.kicks.iter().any(|k| k.connection == self.me && !k.done) {
                w.freed_early += 1;
                return;
            }
            self.cpu.borrow_mut().retain(|_, m| m.0 != ptr as usize);
            w.ranges.remove(&(ptr as usize, ptr as usize + size, self.me));
            if w.memory.remove(&(ptr as usize)).is_some() { World::give_back(ptr as usize, size) }
        }
        fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, i32> {
            self.inner.open_timeline(name)
        }
        /// The job ends when its 3D fence is waited for, not before. Until then the CPU must have left its memory alone.
        fn poll(&self, fd: i32, _: i32) -> Result<bool, i32> {
            let mut w = self.world.lock().unwrap();
            if w.dead {
                return Ok(false);
            }
            let n = w.fences[&fd];
            if fd % 2 == 1 { w.finish(n) }
            Ok(true)
        }
        fn status(&self, fd: i32) -> Option<i32> {
            let w = self.world.lock().unwrap();
            let k = w.open.get(&fd)?;
            Some(if k.iter().any(|&n| w.bad == Some(n)) { -5 } else { k.iter().all(|&n| w.kicks[n].done) as i32 })
        }
        /// Of a fence that was waited for: it ended just now.
        fn signalled_at(&self, _: i32) -> Option<u64> {
            Some(smelt_kmd::transport::monotonic_ns())
        }
        fn dup(&self, fd: i32) -> Result<i32, i32> {
            let mut w = self.world.lock().unwrap();
            let k = w.open.get(&fd).ok_or(9)?.clone();
            w.merged += 1;
            let fd = 5000 + w.merged;
            w.open.insert(fd, k);
            Ok(fd)
        }
        fn merge(&self, a: i32, b: i32) -> Result<i32, i32> {
            let mut w = self.world.lock().unwrap();
            let both = [w.open[&a].clone(), w.open[&b].clone()].concat();
            w.merged += 1;
            let fd = 5000 + w.merged;
            w.open.insert(fd, both);
            Ok(fd)
        }
        fn close(&self, fd: i32) {
            self.world.lock().unwrap().open.remove(&fd);
            self.inner.close(fd)
        }
    }

    impl World {
        /// The GPU does job `n`, and first those it waits for.
        fn finish(&mut self, n: usize) {
            let w = self;
            for k in w.kicks[n].after.clone() { w.finish(k) }
            if !w.kicks[n].done {
                let source = w.source;
                for (va, m) in &w.kicks[n].maps {
                    // What it samples is another job's to write.
                    // So is the target of one that waits: it may be the other's too.
                    if *va == source || *va == crate::iosgpu::RELOCATED_TARGET_VA && !w.kicks[n].after.is_empty() { continue }
                    assert!(copy(*m) == w.kicks[n].memory[va], "{va:#x} was changed under kick {n}");
                }
                if let (Some(s), Some(t)) = (w.kicks[n].maps.get(&source), w.kicks[n].maps.get(&crate::iosgpu::RELOCATED_TARGET_VA)) {
                    // SAFETY: live mappings of the fake's.
                    unsafe { (t.0 as *mut u8).write((s.0 as *const u8).read().wrapping_add(1)) };
                }
                if let (true, Some(t)) = (w.adds, w.kicks[n].maps.get(&crate::iosgpu::RELOCATED_TARGET_VA)) {
                    // SAFETY: as above.
                    unsafe { (t.0 as *mut u8).write((t.0 as *const u8).read().wrapping_add(1)) };
                }
                if let (Some(f), Some(t)) = (&w.draws, w.kicks[n].maps.get(&crate::iosgpu::RELOCATED_TARGET_VA)) {
                    let v = f(&w.kicks[n].memory);
                    // SAFETY: as above, of its whole length.
                    unsafe {
                        std::ptr::write_bytes(t.0 as *mut u8, v, t.1);
                        std::ptr::write_bytes(t.0 as *mut u8, !v, 4);
                    }
                }
                let own = w.writes.clone();
                for va in own {
                    if let Some(m) = w.kicks[n].maps.get(&va) {
                        // SAFETY: a live mapping of at least a page.
                        unsafe { std::ptr::write_bytes((m.0 + 0xe00) as *mut u8, 0xa7, 0x200) };
                    }
                }
                w.kicks[n].done = true;
                w.log.push(("done", n));
            }
        }
    }

    fn world() -> (Arc<Mutex<World>>, Box<Open>) {
        let w = Arc::new(Mutex::new(World::default()));
        let v = w.clone();
        (w, Box::new(move || {
            let me = { let mut w = v.lock().unwrap(); w.connections += 1; w.connections };
            Ok(Box::new(Fake { inner: smelt_kmd::transport::Recorder::new(false), world: v.clone(), me, cpu: Default::default(), at: Default::default(),
                reserved: Default::default() }) as Box<dyn Transport>)
        }))
    }

    /// A kicker on a fake GPU of its own.
    pub(crate) fn kicker(dir: &std::path::Path, base: &IosBase) -> (ReplayKicker, Arc<Mutex<World>>) {
        use smelt_cmd::desc::{Format, Target, Tiling};
        let (w, open) = world();
        let mut exec = PvrExecutor::new(open, dir.into(), Default::default(), crate::uipass::tests::region());
        (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
        let mut desc = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Bgra8 });
        desc.layout.image = ReplayKicker::target_va_for(base);
        (ReplayKicker::new(Arc::new(exec), desc, Default::default(), base).unwrap(), w)
    }

    /// The `n` bytes at `va` in a kick's memory, in whatever pieces that is mapped.
    pub(crate) fn at(m: &BTreeMap<u64, Vec<u8>>, va: u64, n: usize) -> Option<Vec<u8>> {
        let mut v = Vec::with_capacity(n);
        while v.len() < n {
            let a = va + v.len() as u64;
            let (b, w) = m.range(..=a).next_back()?;
            let from = (a - b) as usize;
            v.extend_from_slice(w.get(from..(from + n - v.len()).min(w.len())).filter(|x| !x.is_empty())?);
        }
        Some(v)
    }

    /// `kept` is `fresh`: every buffer of the fresh job is in it, word for word, at its address, and the commands are the same. The two buffers no word of a job names lie elsewhere.
    fn same(fresh: &Kick, kept: &Kick, d: &Desc, what: &str) {
        assert!(fresh.ta == kept.ta && fresh.d3 == kept.d3, "{what}: commands");
        for (va, w) in &fresh.memory {
            if [d.layout.vertex, d.layout.readback].contains(va) { continue }
            let k = at(&kept.memory, *va, w.len()).unwrap_or_else(|| panic!("{what}: {va:#x} is not mapped"));
            if let Some(i) = w.iter().zip(&k).position(|(a, b)| a != b) { panic!("{what}: {:#x} differs", va + i as u64) }
        }
    }

    type Finished = (Desc, Snapshot);
    /// A clearing pass and one that loads, finished.
    fn two() -> Option<(std::path::PathBuf, IosBase, [Finished; 2])> {
        let (dir, _) = crate::uipass::tests::base()?;
        let (base, _, _, _, d, clear) = crate::uipass::tests::small(None)?;
        let (_, _, _, _, e, load) = crate::uipass::tests::small(Some(2))?;
        Some((dir, base, [(d, clear), (e, load)]))
    }

    /// Another driver's memory of `n` bytes, each `with`, for good.
    fn dmabuf(w: &Mutex<World>, fd: i32, n: usize, with: u8) {
        let b = Box::leak(vec![with; n].into_boxed_slice());
        w.lock().unwrap().dmabufs.insert(fd, (b.as_ptr() as usize, n));
    }

    /// As `uishared` names one.
    fn brought(va: u64, id: u64, fd: i32, n: usize) -> (u64, Arc<HostRegion>) {
        (va, Arc::new(HostRegion::of_dmabuf(reims_vgpu_vulkan::offload::LateDmaBuf { id, fd, offset: 0, size: n as u64 }, n, ())))
    }

    /// A pass on other drivers' pictures through a session: at each kick the memory and the commands are those of a job of its own with the same pictures,
    /// whole or slim, into memory of ours and into theirs; and what never changes is only left out.
    #[cfg(feature = "ui")]
    #[test]
    fn a_pass_beside_another_drivers_is_a_fresh_job() {
        use crate::uishared::tests::case;
        for (w, h, row) in [(100, 36, 128), (780, 1740, 800)] {
            for (load, into) in [(false, false), (true, false), (false, true)] {
                let Some(mut c) = case(w, h, row) else { return println!("SKIP: no pm4 or grabs") };
                if load { c.load() }
                let (rec, plan, ui) = c.made();
                let ((mut fresh, a), (kept, b)) = (kicker(&c.dir, &c.base), kicker(&c.dir, &c.base));
                for w in [&a, &b] { c.sizes().iter().for_each(|&(fd, n)| dmabuf(w, fd, n as usize, fd as u8)) }
                let pics = crate::uishared::pictures(&rec, &plan).unwrap();
                let fd = into.then(|| pics.target.as_ref().unwrap().fd);
                let rows = vec![9u8; (4 * w * h) as usize];
                let before = load.then_some((&rows[..], 4 * w as usize));
                let (m, stride) = (c.maker(&kept), 4 * row as usize);
                let whole = crate::uishared::prepare(&m, &ui, &pics, &rec).unwrap();
                fresh.kick_beside(&whole.desc, &whole.snap, whole.ta.clone(), &whole.textures, &whole.texels, fd, None, before, None).map_err(|e| format!("{e:?}")).unwrap();
                let crate::uishared::Laid { kicker: k, outside, textures, .. } = crate::uishared::lay(&m, &ui, &pics, &rec).unwrap();
                let mut maker = maker::TestMaker::new(&c.base);
                let slim = maker.make(&c.base, &k, m.pipes, &ui, m.reload, &outside).unwrap();
                assert_eq!((&whole.checked, &whole.ta), (&slim.checked, &slim.ta));
                let run = |d: &Desc, s: &Snapshot, ta: &[u32]| {
                    let before = before.map(|(r, n)| (r, n, stride));
                    kept.exec.run_ui_beside(d, s, (!into).then_some(0x5a), before, Beside { ta, textures: &textures, into: fd, ..Beside::default() }).unwrap();
                };
                run(&whole.desc, &whole.snap, &whole.ta);
                kept.exec.ui_rest(maker.rest.clone());
                let what = format!("{w}x{h} load {load} into {into}");
                {
                    let (a, b) = (a.lock().unwrap(), b.lock().unwrap());
                    same(&a.kicks[0], &b.kicks[0], &whole.desc, &what);
                }
                // The slim one into a session that knows what it lacks.
                let (kept, b) = kicker(&c.dir, &c.base);
                c.sizes().iter().for_each(|&(fd, n)| dmabuf(&b, fd, n as usize, fd as u8));
                kept.exec.ui_rest(maker.rest.clone());
                let before = before.map(|(r, n)| (r, n, stride));
                for _ in 0..2 {
                    kept.exec.run_ui_beside(&slim.desc, &slim.job.snap, (!into).then_some(0x5a), before, Beside { ta: &slim.ta, textures: &textures, into: fd, ..Beside::default() }).unwrap();
                }
                let (a, b) = (a.lock().unwrap(), b.lock().unwrap());
                let empty = |k: &Kick| Kick { spill: k.spill, pixels: k.pixels, memory: k.memory.iter().map(|(va, m)| {
                    // The ends of the program areas, which a slim job leaves out, are zeros.
                    let n = if code(*va) { m.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1) } else { m.len() };
                    (*va, m[..n].to_vec())
                }).filter(|x| !x.1.is_empty()).collect(), maps: BTreeMap::new(), ta: k.ta.clone(), d3: k.d3.clone(), after: vec![], connection: 0, done: true };
                for k in &b.kicks { same(&empty(&a.kicks[0]), k, &whole.desc, &format!("slim, {what}")) }
                assert_eq!((b.connections, b.kicks.len()), (1, 2));
                // The source came once, the target each time.
                let imports = |fd: i32| b.log.iter().filter(|x| **x == ("import", fd as usize)).count();
                assert_eq!(c.sizes().iter().map(|x| imports(x.0)).collect::<Vec<_>>(), [if into { 2 } else { 0 }, 1], "{what}");
                drop((a, b));
                // Made again in the memory of the one before, whether that had pictures of another driver's or not: word for word the same.
                let words = |s: &Snapshot| (s.parts.clone(), s.bufs.iter().map(|b| (b.va, b.words.clone())).collect::<Vec<_>>());
                let first = words(&slim.job.snap);
                maker.done(slim.job.snap);
                for own in [false, true, false] {
                    let (k, outside) = if own { (&kept, crate::uipass::Outside::default()) } else { (&k, outside.clone()) };
                    let again = maker.make(&c.base, k, m.pipes, &ui, m.reload, &outside).unwrap();
                    assert!((words(&again.job.snap) == first) != own, "{what}, {own}");
                    maker.done(again.job.snap);
                }
            }
        }
    }

    /// A session's kicker that a failed test leaves as it is: to take a broken session down can panic again, which would end the whole process and with it the other tests' results.
    struct Whole(std::mem::ManuallyDrop<ReplayKicker>);
    impl Whole {
        fn new(k: ReplayKicker) -> Whole { Whole(std::mem::ManuallyDrop::new(k)) }
    }
    impl std::ops::Deref for Whole {
        type Target = ReplayKicker;
        fn deref(&self) -> &ReplayKicker { &self.0 }
    }
    impl Drop for Whole {
        fn drop(&mut self) {
            // SAFETY: dropped here alone, once.
            if !std::thread::panicking() { unsafe { std::mem::ManuallyDrop::drop(&mut self.0) } }
        }
    }

    /// Passes that read levels, with these held by the session: the entry names them there, they are the bytes `uimips` places, and they are written once for all jobs of a slot. None of
    /// the recorded passes has a texture with levels, so each that samples a BGRA8 picture gets a chain of iOS's size in its place, in which every texel is another.
    #[test]
    fn levels_are_written_once() {
        use crate::uipass::{Outside, Span};
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (k, w) = kicker(&dir, &base);
        let k = Whole::new(k);
        let mut maker = maker::TestMaker::new(&base);
        k.exec.ui_rest(maker.rest.clone());
        let (mut n, mut bytes) = (0u64, 0);
        let (cw, ch, cl) = (68, 72, 4);
        let chain = Arc::new((1..=crate::uimips::rows_bytes(cw, ch, cl, 4) as u32 / 4).flat_map(u32::to_le_bytes).collect::<Vec<u8>>());
        for (name, ui) in &passes {
            let mut ui = ui.clone();
            for t in ui.textures.iter_mut().filter(|t| t.format as u64 == crate::uipass::BGRA8) { (t.width, t.height, t.levels, t.bytes) = (cw, ch, cl, chain.clone()) }
            let ui = &ui;
            let mut at = 0x80_4000_0000;
            let (mut outside, mut texels) = (Outside::default(), Vec::new());
            for (i, t) in ui.textures.iter().enumerate().filter(|x| x.1.levels > 1) {
                let b = Arc::new(crate::uimips::place(&t.bytes, t.width, t.height, t.levels, crate::uipass::texel_bytes(t.format).unwrap()).unwrap());
                let size = (b.len() as u64).next_multiple_of(PAGE);
                outside.textures.insert(i, Span { va: at, size, row: 0, placed: true });
                n += 1;
                bytes += b.len();
                texels.push(Texels { va: at, id: 1 << 62 | n, bytes: b });
                at += size.next_multiple_of(0x1_0000);
            }
            if texels.is_empty() { continue }
            let m = maker.make(&base, &k, &pipes, ui, None, &outside).unwrap_or_else(|e| panic!("{name}: {e}"));
            for again in [false, true] {
                begin();
                k.exec.run_ui_beside(&m.desc, &m.job.snap, Some(0x5a), None, Beside { texels: &texels, ..Beside::default() }).unwrap();
                let wrote: u64 = if again { 0 } else { texels.iter().map(|t| t.bytes.len() as u64).sum() };
                assert!(said().contains(&format!("texel-bytes-kept={wrote}")), "{name}");
                let world = w.lock().unwrap();
                let kick = world.kicks.last().unwrap();
                for t in &texels { assert!(at_(kick, t.va, t.bytes.len()) == *t.bytes, "{name}: {:#x}", t.va) }
            }
            // An address of one that is not there is refused, as is a picture too small for the levels.
            let mut short = outside.clone();
            short.textures.values_mut().for_each(|s| s.size = PAGE);
            if texels.iter().any(|t| t.bytes.len() as u64 > PAGE) { assert!(maker.make(&base, &k, &pipes, ui, None, &short).err().unwrap().contains("ui-mipmaps"), "{name}") }
            let mut w = w.lock().unwrap();
            w.kicks.clear();
            w.fences.clear();
        }
        println!("SESSION {n} textures with levels, {bytes} bytes, held");
        assert!(n > 0, "no pass samples a BGRA8 picture: nothing was checked");
        drop(k);
        w.lock().unwrap().clear();
    }

    fn at_(k: &Kick, va: u64, n: usize) -> Vec<u8> {
        at(&k.memory, va, n).unwrap()
    }

    /// Texels that are written once the job is laid: right before each kick the job's own memory holds them, though the slot had others there under the same number; a job that has gone, or a place or a length that
    /// is not its own, is refused, and nothing is over.
    #[test]
    fn texels_are_written_over_before_the_kick() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: true });
        const VA: u64 = 0x80_4000_0000;
        // More than one buffer long, and no whole page.
        let n = CHUNK as usize + 0x1234;
        let texels = [Texels { va: VA, id: 7, bytes: Arc::new(vec![0; n]) }];
        for round in 1..3u8 {
            let want: Vec<u8> = (0..n).map(|i| (i % 251) as u8 ^ round).collect();
            let t = s.lay(&open, &Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { texels: &texels, ..Beside::default() } }).unwrap();
            for (t, va, n) in [(t + 1, VA, n), (t, VA + PAGE, n), (t, VA, n - PAGE as usize)] { assert!(matches!(s.rewrite(t, va, &want[..n]), Err(ExecError::Region(_)))) }
            s.rewrite(t, VA, &want).unwrap();
            s.kick(t, None).unwrap();
            assert!(at_(w.lock().unwrap().kicks.last().unwrap(), VA, n) == want, "round {round}");
            assert!(matches!(s.rewrite(t, VA, &want), Err(ExecError::Region(_))), "it has gone");
            s.wait(t).unwrap();
            s.release(t);
        }
        assert!(!s.ended());
    }

    /// A no right before the kick: nothing is sent, iOS's image is mapped no longer, and the next job goes into the same slot.
    #[test]
    fn a_no_before_the_kick_costs_nothing() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (d, snap) = &jobs[0];
        let (w, open) = world();
        dmabuf(&w, 50, d.layout.image_size as usize, 50);
        let mut s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: true, append: false, timelines: false, fences: false });
        let late = || Err("late".to_string());
        let good = || Ok(());
        for into in [None, Some(50)] {
            for (ask, kicks) in [(&late as &Ask, 0), (&good, 1), (&late, 1), (&good, 2)] {
                let r = s.submit(&open, &Job { desc: d, snap, fill: into.is_none().then_some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { into, ask: Some(ask), ..Beside::default() } });
                match r {
                    Ok(t) => { s.wait(t).unwrap(); assert!(s.slots.iter().any(|s| s.unlooked == Some(true)), "all of it, into {into:?}"); s.look_due(); assert!(s.slots.iter().all(|s| s.unlooked.is_none())); s.release(t) }
                    Err(e) => assert!(e == ExecError::Late("late".into()) && e.unsent()),
                }
                assert!(!s.ended() && s.slots.iter().all(|s| s.into.is_none() && matches!(s.state, State::Free)));
                assert_eq!(w.lock().unwrap().kicks.len(), kicks + if into.is_some() { 2 } else { 0 });
            }
        }
        assert_eq!(w.lock().unwrap().connections, 2);
        drop(s);
        w.lock().unwrap().clear();
    }

    /// Other drivers' pictures in a slot: they stay for the jobs after, another memory takes an address over, what no job names goes, and a target of theirs
    /// is reachable while its job runs and no longer.
    #[test]
    fn a_slot_keeps_the_pictures_its_jobs_name() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (d, snap) = &jobs[0];
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: true, append: false, timelines: false, fences: false });
        const AT: u64 = 0x80_4000_0000;
        let image = d.layout.image_size as usize;
        const MOST: i32 = BROUGHT_MOST.0 as i32;
        for fd in 0..MOST + 12 { dmabuf(&w, 100 + fd, 0x2000, fd as u8) }
        for fd in [50, 51] { dmabuf(&w, fd, image, fd as u8) }
        let mut go = |textures: &[(u64, Arc<HostRegion>)], into: Option<i32>| {
            let t = s.submit(&open, &Job { desc: d, snap, fill: into.is_none().then_some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { textures, into, ..Beside::default() } })?;
            let maps = |s: &Session| (s.slots.iter().map(|s| s.brought.len()).collect::<Vec<_>>(), s.slots.iter().any(|s| s.into.is_some()));
            let running = maps(&s);
            s.wait(t)?;
            s.release(t);
            Ok::<_, ExecError>((running, maps(&s)))
        };
        let seen = |va: u64| w.lock().unwrap().kicks.last().unwrap().memory.get(&va).map(|m| m[0]);
        let imports = || w.lock().unwrap().log.iter().filter(|x| x.0 == "import").count();
        let one = |i: i32| brought(AT, i as u64, 100 + i, 0x2000);
        go(&[one(1)], None).unwrap();
        go(&[], None).unwrap();
        go(&[one(1), brought(AT + 0x1_0000, 2, 102, 0x2000)], None).unwrap();
        assert_eq!((imports(), seen(AT), seen(AT + 0x1_0000)), (2, Some(1), Some(2)));
        go(&[one(3)], None).unwrap();
        assert_eq!((imports(), seen(AT)), (3, Some(3)), "the address is another's now");
        // Two frames of a pass with 31 pictures each, in turn: each is brought once (picture2: every time).
        let frame = |k: i32| (0..31).map(|i| brought(AT + 0x1_0000 * (4 + 31 * k + i) as u64, (4 + 31 * k + i) as u64, 104 + 31 * k + i, 0x2000)).collect::<Vec<_>>();
        for k in [0, 1, 0, 1, 0] { go(&frame(k), None).unwrap(); }
        assert_eq!(imports(), 3 + 62);
        for i in 4..MOST + 12 { go(&[brought(AT + 0x1_0000 * i as u64, i as u64, 100 + i, 0x2000)], None).unwrap(); }
        let ((held, _), _) = go(&[], None).unwrap();
        assert_eq!(held, [BROUGHT_MOST.0]);
        assert_eq!(seen(AT), None, "the one named longest ago went");
        // Into theirs: a slot without a target of its own, and nothing of it is left mapped.
        for fd in [50, 51, 50] {
            assert_eq!(go(&[one(1)], Some(fd)).unwrap(), ((vec![BROUGHT_MOST.0, 1], true), (vec![BROUGHT_MOST.0, 1], false)));
            assert_eq!(seen(d.layout.image), Some(fd as u8));
        }
        assert_eq!(w.lock().unwrap().connections, 2);
        // What cannot be is refused without a call; an import the kernel refuses is the end.
        let calls = w.lock().unwrap().calls;
        assert!(matches!(go(&[brought(d.layout.image, 9, 109, 0x2000)], None), Err(ExecError::Overlap(_))));
        assert!(matches!(go(&[brought(snap.bufs[0].va, 9, 109, 0x2000)], None), Err(ExecError::Overlap(_))));
        assert!(matches!(go(&[brought(AT + 0x800, 9, 109, 0x2000)], None), Err(ExecError::Region(_))));
        assert_eq!(w.lock().unwrap().calls, calls);
        assert!(matches!(go(&[brought(AT, 9, 999, 0x2000)], None), Err(ExecError::Kmd(_))));
        assert_eq!(go(&[], None), Err(ExecError::Hung));
        w.lock().unwrap().kicks.iter_mut().for_each(|k| k.done = true);
        drop(s);
        w.lock().unwrap().clear();
    }

    /// A job's memory is mapped in whole chunks, but not over a picture right behind it (vk_long's display pass samples there): it was, and the session ended.
    #[test]
    fn a_picture_may_lie_right_behind_the_jobs_memory() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (d, snap) = &jobs[0];
        let end = snap.bufs.iter().map(|b| b.va + 4 * b.words.len() as u64).filter(|e| GROWING.contains(e)).max().unwrap();
        assert_ne!(end % CHUNK, 0);
        let (w, open) = world();
        for fd in [101, 102] { dmabuf(&w, fd, 0x2000, fd as u8) }
        let mut s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: true, append: false, timelines: false, fences: false });
        // The second time into a slot that has it; the last time not in the order of the addresses.
        for textures in [vec![brought(end, 1, 101, 0x2000)], vec![brought(end, 1, 101, 0x2000)], vec![brought(end + 0x4000, 2, 102, 0x2000), brought(end, 1, 101, 0x2000)]] {
            let t = s.submit(&open, &Job { desc: d, snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { textures: &textures, ..Beside::default() } }).unwrap();
            s.wait(t).unwrap();
            s.release(t);
            for (va, id) in textures.iter().map(|(va, r)| (*va, r.dmabuf().unwrap().fd as u8)) { assert_eq!(w.lock().unwrap().kicks.last().unwrap().memory.get(&va).map(|m| m[0]), Some(id)) }
        }
        assert_eq!(w.lock().unwrap().connections, 1);
        drop(s);
        w.lock().unwrap().clear();
    }

    /// All recorded passes through one session, on a GPU that writes into the pages it wrote on the phone: at each kick the memory and the commands are
    /// those of a fresh job of the same pass.
    #[test]
    fn a_session_is_a_fresh_job_at_every_kick() {
        if on() { return println!("SKIP: with SMELT_UI_SESSION=1 there is no job without a session to hold it against") }
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let ((mut fresh, a), (kept, b)) = (kicker(&dir, &base), kicker(&dir, &base));
        let worlds = [a.clone(), b.clone()];
        b.lock().unwrap().writes = vec![0x80_0002_0000, 0x80_0002_1000, 0x80_0002_2000];
        let mut words = BTreeSet::new();
        for (i, (name, ui)) in passes.iter().enumerate() {
            let job = crate::uipass::build(&base, &pipes, ui, None).unwrap();
            words.insert(job.colour0);
            let (d, s) = fresh.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
            let rows = vec![i as u8; 4 * 780 * 3];
            let before = (i % 2 == 1).then_some((&rows[..], 4 * 780usize));
            fresh.kick_finished(&d, &s, before).map_err(|e| format!("{e:?}")).unwrap();
            kept.exec.run_ui(&d, &s, 0x5a, before.map(|(r, n)| (r, n, 4 * 780))).unwrap();
            let (mut a, mut b) = (a.lock().unwrap(), b.lock().unwrap());
            same(a.kicks.last().unwrap(), b.kicks.last().unwrap(), &d, &format!("pass {i} of {name}"));
            drop((a.kicks.drain(..), b.kicks.drain(..)));
            (a.fences.clear(), b.fences.clear());
            drop((a, b));
            assert_eq!(fresh.picture(4 * 780 * 1740).unwrap(), kept.exec.target_bytes(4 * 780 * 1740).unwrap());
        }
        let (a, b) = (a.lock().unwrap(), b.lock().unwrap());
        println!("SESSION {} passes: {} connections, a fresh one each: {}; calls {} and {}", passes.len(), b.connections, a.connections, b.calls, a.calls);
        // One slot for each end-of-tile program: they store colour 0 from another tile word.
        assert_eq!((a.connections, b.connections), (passes.len(), words.len()));
        drop((a, b, fresh, kept));
        worlds.iter().for_each(|w| w.lock().unwrap().clear());
    }

    /// The session's job of `ui`, made in the memory of the one before, against the whole one made of copies, and as it lies in the slot when it is kicked. Its bytes.
    #[cfg(feature = "hybrid")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slim_is_whole(name: &str, (k, w): (&ReplayKicker, &Arc<Mutex<World>>), maker: &mut maker::TestMaker, base: &IosBase, pipes: &crate::uipass::Pipes, ui: &crate::uipass::Ui,
        reload: &crate::uipass::Reload, times: &mut BTreeMap<&'static str, Vec<u64>>) -> usize {
        use crate::uipass::ARENA;
        let programs = |va: u64| (ARENA.pds.0..ARENA.pds.1).contains(&va) || (ARENA.usc.0..ARENA.usc.1).contains(&va);
        let job = crate::uipass::build(base, pipes, ui, Some(reload)).unwrap();
        let (d, s) = k.finish(&job.snap, ui.load).map_err(|e| format!("{e:?}")).unwrap();
        let c = crate::uipass::check(base, &s, &job, ui, pipes, &d, &crate::pvrexec::reserved(&d)).unwrap();
        begin();
        let m = maker.make(base, k, pipes, ui, Some(reload), &crate::uipass::Outside::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        k.exec.run_ui(&m.desc, &m.job.snap, 0x5a, None).unwrap();
        steps().unwrap().0.into_iter().for_each(|(n, us)| times.entry(n).or_default().push(us));
        assert_eq!((c, &s.parts), (m.checked, &m.job.snap.parts), "{name}");
        let mut all = m.job.snap.bufs.clone();
        let size = 4 * all.iter().map(|b| b.words.len()).sum::<usize>();
        all.extend(maker.rest.iter().cloned());
        assert_eq!(all.len(), s.bufs.iter().filter(|b| !programs(b.va)).count() + all.iter().filter(|b| programs(b.va)).count());
        let mut world = w.lock().unwrap();
        for b in &s.bufs {
            let bytes: Vec<u8> = b.words.iter().flat_map(|x| x.to_le_bytes()).collect();
            match all.iter().find(|a| a.va == b.va) {
                Some(a) if programs(b.va) => assert!(b.words[..a.words.len()] == a.words[..] && b.words[a.words.len()..].iter().all(|&x| x == 0), "{name}: {:#x}", b.va),
                Some(a) => assert!(a == b, "{name}: {:#x}", b.va),
                None => { assert!(programs(b.va) && b.words.iter().all(|&x| x == 0), "{name}: {:#x} is missing", b.va); continue }
            }
            let n = all.iter().find(|a| a.va == b.va).map_or(0, |a| 4 * a.words.len());
            assert!(at(&world.kicks[0].memory, b.va, n).unwrap() == bytes[..n], "{name}: {:#x} at the kick", b.va);
        }
        world.kicks.clear();
        drop(world);
        // The next job is made in this one's memory; every one of them is held to a whole job here.
        maker.done(m.job.snap);
        size
    }

    /// A job made without what never changes is the job `build` and `finish` make, word for word, but for the empty end of the program areas: every recorded pass, and
    /// passes that load. Through a session it reaches the GPU as the whole job does.
    #[test]
    fn a_slim_job_is_the_whole_one() {
        use crate::uipass::Reload;
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (k, w) = kicker(&dir, &base);
        let k = Whole::new(k);
        let mut maker = maker::TestMaker::new(&base);
        k.exec.ui_rest(maker.rest.clone());
        let reload = Reload([((80, 0), vec![1; 19]), ((80, 2), vec![2; 18])].into());
        let (mut times, mut sizes) = (BTreeMap::<&str, Vec<u64>>::new(), Vec::new());
        for (i, (name, ui)) in passes.iter().enumerate() {
            for load in [false, true].into_iter().take(if i % 8 == 0 { 2 } else { 1 }) {
                let ui = crate::uipass::Ui { load, ..ui.clone() };
                sizes.push(slim_is_whole(name, (&k, &w), &mut maker, &base, &pipes, &ui, &reload, &mut times));
            }
        }
        sizes.sort();
        println!("SLIM {} jobs, {:#x} bytes at the median; {} connections", sizes.len(), sizes[sizes.len() / 2], w.lock().unwrap().connections);
        for (n, v) in &mut times {
            v.sort();
            println!("SLIM {n:12} median {:6} us, most {:6}", v[v.len() / 2], v[v.len() - 1]);
        }
        // A job over a page it was built without is refused before any call.
        let m = maker.make(&base, &k, &pipes, &passes[0].1, None, &crate::uipass::Outside::default()).unwrap();
        let (calls, mut j) = (w.lock().unwrap().calls, m.job.snap.clone());
        j.bufs.push(Buf { va: maker.rest[0].va, flags: 0x333, words: vec![1; 0x400] });
        assert!(matches!(k.exec.run_ui(&m.desc, &j, 0, None), Err(ExecError::Overlap(_))) && w.lock().unwrap().calls == calls);
        drop(k);
        w.lock().unwrap().clear();
    }

    /// A burst keeps as many jobs on their way as there are slots, holds each picture against the one given, and ends at a fault.
    #[test]
    fn a_burst_fills_every_slot() {
        let Some((dir, base)) = crate::uipass::tests::base() else { return println!("SKIP: no pm4") };
        let Some((_, pipes, ui, ..)) = crate::uipass::tests::small(None) else { return println!("SKIP: no grabs") };
        let (k, w) = kicker(&dir, &base);
        let all = vec![0x5a; 4 * 780 * 10];
        make(&base, &k, &pipes, &ui, None).unwrap();
        assert_eq!(k.exec.ui_slots(), 3);
        let l = burst(5, &base, &k, &pipes, &ui, None, 0x5a, None, &all).unwrap();
        assert!(l.contains("5 times, 3 at once: ALL EQUAL"), "{l}");
        {
            let mut w = w.lock().unwrap();
            let (mut flying, mut most) = (0, 0);
            for (what, _) in &w.log { if *what == "kick" { flying += 1; most = flying.max(most) } else { flying -= 1 } }
            // With `SMELT_UI_FENCES=1` five rounds more.
            let row = fences() as usize;
            assert_eq!((w.kicks.len(), w.connections, flying, most), (25 + 25 * row, 3, 0, 3));
            assert_eq!(w.kicks.iter().filter(|k| !k.after.is_empty()).count(), 12 * row, "all but the first of each round in which the GPU waits");
            assert_eq!(l.contains("3 at once: ALL EQUAL, 4 of 5 given a fence not done; the GPU waits (4 and 4 of 5)"), row == 1, "{l}");
            println!("BURST {l}");
            // What is timed reads no slot back.
            let timed = l.split("for the time").nth(1).unwrap();
            assert!(timed.contains("before-kick=") && timed.contains("wrote-bytes="));
            READ_BACK.with(|n| assert_eq!(n.get(), ((4 + 4 * row) * 3, 5 + 5 * row), "every slot after each timed round, and the slots of the 5 checked jobs"));
            w.log.clear();
        }
        assert!(burst(5, &base, &k, &pipes, &ui, None, 0x5b, None, &all).unwrap().contains("5 DIFFERENT"));
        w.lock().unwrap().dead = true;
        assert!(burst(5, &base, &k, &pipes, &ui, None, 0x5a, None, &all).unwrap_err().contains("Hang") && k.exec.hung());
        w.lock().unwrap().clear();
    }

    /// Two passes as they hang together in a frame: the second reads the first's memory, not a copy, and the fake GPU draws from there. A dead GPU is the end.
    #[test]
    fn a_chain_of_two_passes() {
        let Some((dir, base)) = crate::uipass::tests::base() else { return println!("SKIP: no pm4") };
        let Some((_, pipes, ui, ..)) = crate::uipass::tests::small(None) else { return println!("SKIP: no grabs") };
        let (k, w) = kicker(&dir, &base);
        w.lock().unwrap().source = smelt_kmd::import::GUEST_WINDOW.0;
        let on = || k.on((780, 1740), smelt_cmd::desc::Format::Bgra8);
        let n = 4 * ui.width as usize * ui.height as usize;
        // What the fake draws: the first untouched; the second one more in the first byte than what it reads. Not of one colour, so a first byte the first pass loads.
        let mut before = vec![0x5a; n];
        before[0] = 0x20;
        let mut first = ui.clone();
        first.load = false;
        let a = Drawn { submit: 1, kicker: on(), ui: first, before: Some(before.clone()), picture: before.clone() };
        let mut second = ui.clone();
        let t = &mut second.textures[1];
        (t.format, t.width, t.height, t.levels, t.bytes) = (80, ui.width, ui.height, 1, Arc::new(before.clone()));
        let mut picture = vec![0x5a; n];
        picture[0] = 0x21;
        let b = Drawn { submit: 2, kicker: on(), ui: second, before: None, picture: picture.clone() };
        assert_eq!((b.links(&a), a.links(&b)), (vec![Link::Samples(1)], vec![]));
        let l = chain(3, &base, &pipes, &a, &b, Link::Samples(1), None, 0x5a).unwrap();
        println!("{l}");
        assert!(l.contains("(780x1740): EQUAL; the GPU waits: 3 of 3 given") && l.contains("wrong 0 and 0, its TA") && l.contains("the CPU waits: wrong 0 and 0") && l.contains("13 submits"), "{l}");
        {
            let w = w.lock().unwrap();
            // The blank one, then pairs: with a fence and without in turn.
            assert_eq!(w.kicks.iter().map(|k| k.after.len()).collect::<Vec<_>>(), [0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0]);
            // The picture is in the second's memory once, as the first's target, and its copy is not.
            let at = smelt_kmd::import::GUEST_WINDOW.0;
            assert!(w.kicks[2].maps.contains_key(&at) && !w.kicks[1].maps.contains_key(&at) && !w.kicks[0].maps.contains_key(&at));
        }
        // One that loads it draws in the same memory.
        w.lock().unwrap().adds = true;
        let (mut over, mut start, mut last) = (ui.clone(), before.clone(), before.clone());
        over.load = true;
        (start[0], last[0]) = (0x1f, 0x21);
        let a2 = Drawn { submit: 1, kicker: on(), ui: a.ui.clone(), before: Some(start), picture: before.clone() };
        let c = Drawn { submit: 3, kicker: on(), ui: over, before: Some(before.clone()), picture: last };
        assert_eq!((c.links(&a2), a2.links(&c)), (vec![Link::Loads], vec![]));
        let kicks = w.lock().unwrap().kicks.len();
        let reload = crate::uipass::Reload(BTreeMap::from([((crate::uipass::BGRA8, 0), vec![1; 19]), ((crate::uipass::BGRA8, 2), vec![2; 18])]));
        let l = chain(3, &base, &pipes, &a2, &c, Link::Loads, Some(&reload), 0x5a).unwrap();
        println!("{l}");
        assert!(l.contains("which loads its picture (780x1740): EQUAL; the GPU waits: 3 of 3 given") && l.contains("the CPU waits: wrong 0 and 0"), "{l}");
        {
            let w = w.lock().unwrap();
            let target = |k: usize| w.kicks[kicks + k].maps[&crate::iosgpu::RELOCATED_TARGET_VA].0;
            assert!((0..6).all(|i| target(1 + 2 * i) == target(2 + 2 * i)), "both in one memory");
        }
        w.lock().unwrap().adds = false;
        // A picture that is another than it was is said.
        let mut other = Drawn { picture, ..b };
        other.picture[9] = 1;
        assert!(chain(1, &base, &pipes, &a, &other, Link::Samples(1), None, 0x5a).unwrap().contains("DIFFERENT"));
        // A picture of one colour, or another one, is no chain.
        assert_eq!(other.links(&Drawn { picture: vec![0x5a; n], kicker: on(), ui: a.ui.clone(), before: None, submit: 3 }), []);
        w.lock().unwrap().dead = true;
        assert!(chain(1, &base, &pipes, &a, &other, Link::Samples(1), None, 0x5a).unwrap_err().contains("Hang") && k.exec.hung());
        w.lock().unwrap().clear();
    }

    /// `SMELT_UI_SPILL`: a job has the memory behind a partial render as the vendor's has it, in two words of the 3D command, its image state and its store program, and is otherwise the same job; its
    /// kick hands the memory over, whether the job was made anew or kept; and a job without it never goes into a slot that has it, nor the other way round.
    #[test]
    fn a_partial_render_has_memory_behind_it() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Settings { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        let mut maker = maker::TestMaker::new(&base);
        k.exec.ui_rest(maker.rest.clone());
        // One that loads among them, and one with nothing to draw.
        let is = |load: bool| passes.iter().filter(move |p| p.1.format == crate::uipass::BGRA8 && p.1.load == load);
        let none = is(false).next().map(|p| ("no draw".to_string(), crate::uipass::Ui { draws: vec![], pipes: vec![], buffers: vec![], textures: vec![], samplers: vec![], undefined: false, ..p.1.clone() }));
        let few: Vec<_> = is(false).take(2).chain(is(true).take(1)).cloned().chain(none).collect();
        assert!(few.len() > 2);
        let want = crate::kickopts::spill(780, 1740).unwrap();
        crate::uikeep::ON.set(true);
        for (name, ui) in &few {
            let mut both = Vec::new();
            for on in [false, true, false, true, true] {
                crate::uipass::SPILL.set(Some(on));
                let m = maker.make(&base, &k, &pipes, ui, None, &crate::uipass::Outside::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
                k.exec.run_ui_beside(&m.desc, &m.job.snap, Some(0x5a), None, Beside { ta: &m.ta, ..Beside::default() }).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                let mut w = w.lock().unwrap();
                let kick = w.kicks.last_mut().unwrap();
                assert_eq!(kick.spill != 0, on, "{name}");
                let word = |b: Vec<u8>| b.chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).collect::<Vec<_>>();
                let there = |va: u64, n: usize| word(at(&kick.memory, va, 4 * n).unwrap());
                let (state, store) = (there(want.state.0, 8), there(want.store.0, 4));
                assert_eq!((state == want.state.1, store == want.store.2, store == want.store.1), (on, on, !on), "{name}");
                kick.memory.clear();
                drop(w);
                both.push((on, m.job.snap.clone()));
                maker.done(m.job.snap);
            }
            // Where nobody makes that memory such a job is refused.
            assert_eq!([&both[0], &both[1]].map(|b| crate::kickopts::homeless(&b.1).is_some()), [false, true], "{name}");
            // The same way twice is the same job; the other way it is another in those words alone.
            assert!(both[0].1.bufs == both[2].1.bufs && both[1].1.bufs == both[3].1.bufs && both[3].1.bufs == both[4].1.bufs, "{name}");
            let (a, b) = (&both[0].1, &both[1].1);
            let mut other = BTreeSet::new();
            for (x, y) in a.bufs.iter().zip(&b.bufs) {
                assert_eq!((x.va, x.words.len()), (y.va, y.words.len()));
                other.extend(x.words.iter().zip(&y.words).enumerate().filter(|(_, (p, q))| p != q).map(|(i, _)| x.va + 4 * i as u64));
            }
            let within = |v: u64| (want.state.0..want.state.0 + 32).contains(&v) || (want.store.0..want.store.0 + 16).contains(&v);
            assert!(!other.is_empty() && other.iter().all(|v| within(*v)), "{name}: {other:x?}");
            let d3: Vec<usize> = a.parts["3D"].iter().zip(&b.parts["3D"]).enumerate().filter(|(_, (p, q))| p != q).map(|(i, _)| 4 * i).collect();
            assert!(d3.iter().all(|o| [0x1f0, 0x220].contains(o)) && d3.contains(&0x220), "{name}: {d3:x?}");
            // What a tool makes of a recorded job is that job.
            let mut laid = a.clone();
            want.lay(&mut laid).unwrap();
            assert!(laid.bufs == b.bufs && laid.parts == b.parts && want.lay(&mut laid).is_err(), "{name}");
        }
        crate::uikeep::ON.set(false);
        crate::uipass::SPILL.set(None);
        let c = maker.shelf.counts.borrow();
        assert!(c.patched > 0 && !maker.shelf.over, "{}", maker.shelf.line());
        w.lock().unwrap().kicks.clear();
    }

    /// What the CPU does for a pass that reads little (under 0.7 MB), on this machine: each such recorded pass 3 times, its memory given back or not (what is given back is used from the
    /// second time on). With `SMELT_BENCH` set 12 times: the figures of three, of which the last alone counts, say little.
    #[test]
    fn the_making_of_small_passes() {
        let Some((dir, base, pipes, passes)) = crate::uipass::tests::recorded() else { return println!("SKIP: no pm4 or grabs") };
        let rounds = if std::env::var_os("SMELT_BENCH").is_some() { 12 } else { 3 };
        for kept in [false, true] {
            let (k, w) = kicker(&dir, &base);
            let mut maker = maker::TestMaker::new(&base);
            k.exec.ui_rest(maker.rest.clone());
            let mut times = BTreeMap::<&str, Vec<u64>>::new();
            let mut n = 0;
            for (_, ui) in &passes {
                if ui.buffers.iter().map(|b| b.len()).sum::<usize>() + ui.textures.iter().map(|t| t.bytes.len()).sum::<usize>() > 700_000 { continue }
                n += 1;
                for i in 0..rounds {
                    begin();
                    mark();
                    let m = maker.make(&base, &k, &pipes, ui, None, &crate::uipass::Outside::default()).unwrap();
                    mark_end();
                    let t = k.exec.ui_submit(&m.desc, &m.job.snap, None, None, &[], true).unwrap();
                    k.exec.ui_wait(t).unwrap();
                    k.exec.ui_release(t);
                    lap("wait");
                    if kept { maker.done(m.job.snap) } else { drop(m) }
                    lap("free");
                    let said: Vec<_> = LAPS.with_borrow(|l| l.as_ref().unwrap().said.iter().filter(|x| ["faults", "wrote-bytes"].contains(&x.0)).copied().collect());
                    if i > 1 { said.into_iter().chain(steps().unwrap().0).for_each(|(n, x)| times.entry(n).or_default().push(x)) }
                    w.lock().unwrap().kicks.clear();
                }
            }
            println!("SMALL {n} passes, memory given back {kept}: {}", times.iter_mut().map(|(k, v)| { v.sort(); format!("{k}={}", v[v.len() / 2]) }).collect::<Vec<_>>().join(" "));
            drop(k);
            w.lock().unwrap().clear();
        }
    }

    /// Clearing and loading passes in turn: each kind has its slot, so no program is ever another one at its address. With one slot, that one is taken down and made again.
    #[test]
    fn a_program_is_never_changed_where_it_lies() {
        let Some((dir, base, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        for (slots, connections) in [(3, 2), (1, 6)] {
            let (w, open) = world();
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots, tails: slots == 3, look: slots == 3, append: false, timelines: slots == 3, fences: false });
            for i in 0..6 {
                let (d, snap) = &jobs[i % 2];
                let t = s.submit(&open, &Job { desc: d, snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap();
                s.wait(t).unwrap();
                s.release(t);
            }
            let w = w.lock().unwrap();
            assert_eq!((w.connections, w.closed, w.freed_early), (connections, connections - s.slots.len(), 0));
            for c in 1..=connections {
                let k: Vec<_> = w.kicks.iter().filter(|k| k.connection == c).collect();
                for p in k.windows(2) {
                    for (va, x) in p[0].memory.iter().filter(|m| code(*m.0)) {
                        let y = at(&p[1].memory, *va, x.len()).unwrap();
                        assert!(x.as_chunks::<4>().0.iter().zip(y.as_chunks::<4>().0).all(|(a, b)| a == b || *a == [0; 4]), "{va:#x}");
                    }
                }
            }
            for (i, k) in w.kicks.iter().enumerate() {
                let (mut fresh, a) = kicker(&dir, &base);
                let (d, snap) = &jobs[i % 2];
                fresh.kick_finished(d, snap, None).map_err(|e| format!("{e:?}")).unwrap();
                same(&a.lock().unwrap().kicks[0], k, d, &format!("job {i}"));
            }
        }
    }

    /// Three jobs on their way at once: no memory of one is another's, none changes before its fence (`Fake::poll`), and one that reads another's target
    /// starts after it.
    #[test]
    fn jobs_that_overlap_share_nothing() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 3, tails: true, look: true, append: false, timelines: false, fences: false });
        let go = |s: &mut Session, i: usize, fill: u8, after: &[u64]| s.submit(&open, &Job { desc: &jobs[i].0, snap: &jobs[i].1, fill: Some(fill), before: None, after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() });
        let (a, b, c) = (go(&mut s, 0, 1, &[]).unwrap(), go(&mut s, 0, 2, &[]).unwrap(), go(&mut s, 1, 3, &[]).unwrap());
        assert_eq!(w.lock().unwrap().log, [("kick", 0), ("kick", 1), ("kick", 2)]);
        // No slot is free: refused, nothing happened, and the session goes on.
        let calls = w.lock().unwrap().calls;
        assert!(matches!(go(&mut s, 0, 4, &[]), Err(ExecError::Region(_))) && !s.ended() && w.lock().unwrap().calls == calls);
        {
            let w = w.lock().unwrap();
            let v: Vec<_> = w.ranges.iter().collect();
            assert!(v.windows(2).all(|p| p[0].1 <= p[1].0), "two connections have the same memory");
            assert_eq!(w.ranges.iter().map(|r| r.2).collect::<BTreeSet<_>>().len(), 3);
        }
        // The first: its picture is its own, and only it is done.
        s.wait(a).unwrap();
        assert_eq!((s.picture(a, 4).unwrap(), w.lock().unwrap().log[3..].to_vec()), (vec![1; 4], vec![("done", 0)]));
        assert!(s.picture(b, 4).is_err());
        s.release(b); // not done: nothing is given back
        s.release(a);
        // The next reads b's target: b ends before it is kicked, c need not.
        let d = go(&mut s, 0, 4, &[a, b]).unwrap();
        assert_eq!(w.lock().unwrap().log[4..], [("done", 1), ("kick", 3)]);
        // Waiting for the last ends all, in order.
        s.wait(d).unwrap();
        assert_eq!(w.lock().unwrap().log[6..], [("done", 2), ("done", 3)]);
        assert_eq!([b, c, d].map(|t| s.picture(t, 1).unwrap()[0]), [2, 3, 4]);
    }

    /// A job that holds back its 3D alone is refused by name unless a tool opened the session for it before its first job; then the kernel gets the fence at the 3D's place, and at no other; one that waits as
    /// ever gets it at the TA's.
    #[test]
    fn a_3d_waits_alone_only_for_a_tool() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let settings = |fences| Settings { slots: 3, tails: true, look: false, append: false, timelines: false, fences };
        let limits = || Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX };
        let named = |e: ExecError, n: &str| matches!(&e, ExecError::Region(e) if e.starts_with(n));
        fn job<'a>(j: &'a (Desc, Snapshot), after: &'a [u64], pixels: bool) -> Job<'a> {
            Job { desc: &j.0, snap: &j.1, fill: Some(1), before: None, after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { pixels, ..Beside::default() } }
        }
        let mut s = Session::with(limits(), settings(true));
        assert!(named(s.lay(&open, &job(&jobs[0], &[], true)).unwrap_err(), "refused: kick-3d-fence-unproven"));
        let t = s.submit(&open, &job(&jobs[0], &[], false)).unwrap();
        assert!(named(s.let_pixels_wait().unwrap_err(), "refused: kick-3d-fence") && !s.ended(), "too late");
        s.wait(t).unwrap();
        assert!(named(Session::with(limits(), settings(false)).let_pixels_wait().unwrap_err(), "refused: kick-3d-fence"), "there the CPU waits");
        w.lock().unwrap().kicks.clear();
        let mut s = Session::with(limits(), settings(true));
        s.let_pixels_wait().unwrap();
        // The first; one behind it as ever; one behind that by its 3D; and one that waits for nothing, though it may.
        let mut t: Vec<u64> = Vec::new();
        for (wait, pixels) in [(false, false), (true, false), (true, true)] {
            let after: Vec<u64> = if wait { vec![t[t.len() - 1]] } else { vec![] };
            t.push(s.lay(&open, &job(&jobs[0], &after, pixels)).unwrap());
        }
        for &x in &t { s.kick(x, None).unwrap() }
        for &x in &t { s.wait(x).unwrap(); s.release(x) }
        let last = s.submit(&open, &job(&jobs[0], &[], true)).unwrap();
        s.wait(last).unwrap();
        let w = w.lock().unwrap();
        assert_eq!(w.kicks.iter().map(|k| (k.after.clone(), k.pixels)).collect::<Vec<_>>(), [(vec![], false), (vec![0], false), (vec![1], true), (vec![], false)]);
        assert!(!s.ended());
    }

    /// A kick waits for another driver's file only in a session that a tool opened for it before its first job; and not behind other jobs of ours, nor for a file that is done or that ended
    /// with an error, or that is none. The kernel gets that file, and the job's limits count from its end.
    #[test]
    fn a_kick_waits_for_no_other_driver_but_for_a_tool() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let settings = || Settings { slots: 3, tails: true, look: false, append: false, timelines: false, fences: true };
        let limits = || Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX };
        let job = |fill: u8, after: &'static [u64]| Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: Some(fill), before: None, after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() };
        // The other driver: a job of a session of its own, on its way.
        let mut other = Session::with(limits(), settings());
        let theirs = other.submit(&open, &job(9, &[])).unwrap();
        // Real descriptors, whose numbers the fake kernel is told of.
        let file = |kicks: Option<Vec<usize>>| {
            let f = OwnedFd::from(std::fs::File::open("/dev/null").unwrap());
            if let Some(k) = kicks { w.lock().unwrap().open.insert(f.as_raw_fd(), k); }
            f
        };
        let named = |r: Result<(), ExecError>| matches!(&r, Err(ExecError::Region(e)) if e.starts_with("refused: others-fence"));

        let mut s = Session::with(limits(), settings());
        let t = s.lay(&open, &job(1, &[])).unwrap();
        assert!(named(s.kick_behind_another_driver(t, file(Some(vec![0])))) && named(s.let_kicks_wait_for_others()), "closed, and too late to open");
        s.kick(t, None).unwrap();
        s.wait(t).unwrap();
        assert!(w.lock().unwrap().kicks[1].after.is_empty() && !s.ended());

        let mut s = Session::with(limits(), settings());
        s.let_kicks_wait_for_others().unwrap();
        let t = s.lay(&open, &job(1, &[])).unwrap();
        // Kick 1 is done; no such file. Refused before anything, and the job is still there.
        for bad in [file(Some(vec![1])), file(None)] { assert!(named(s.kick_behind_another_driver(t, bad))) }
        s.kick_behind_another_driver(t, file(Some(vec![0]))).unwrap();
        assert_eq!(w.lock().unwrap().kicks[2].after, [0], "the kernel was told of the other driver's job");
        let next = s.lay(&open, &job(2, &[])).unwrap();
        assert!(named(s.kick_behind_another_driver(next, file(Some(vec![0])))), "one of ours is on its way");
        other.wait(theirs).unwrap();
        s.wait(t).unwrap();
        s.kick(next, None).unwrap();
        s.wait(next).unwrap();
        assert!(w.lock().unwrap().kicks[3].after.is_empty() && !s.ended());
        drop((s, other));
        w.lock().unwrap().clear();
    }

    /// A chain, each job sampling the target of the one before: with `fences` all are given to the kernel at once, each with the fence of what it reads, or of all it must
    /// come after as one; without, no kick ever names a fence, and each waits here.
    #[test]
    fn the_gpu_waits_or_the_cpu() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        const AT: u64 = 0x80_2000_0000;
        let from = |job| Source { va: AT, len: PAGE, job };
        for fences in [true, false] {
            let (w, open) = world();
            w.lock().unwrap().source = AT;
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 4, tails: true, look: true, append: false, timelines: false, fences });
            let job = |fill: u8, after: &'static [u64], source: Option<u64>, unordered: bool| Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: Some(fill), before: None, after, anew: false, changes: None, source: source.map(from), onto: None, unordered, beside: Beside::default() };
            // The first draws 40; the second and the third what they read, and one more.
            assert_eq!(s.submit(&open, &job(40, &[], None, false)), Ok(1));
            // Reading a job that is not done without waiting for it, or one that is not here: refused before any call.
            let calls = w.lock().unwrap().calls;
            for bad in [job(0, &[], Some(1), false), job(0, &[9], Some(9), false)] { assert!(matches!(s.submit(&open, &bad), Err(ExecError::Region(_)))) }
            assert_eq!((w.lock().unwrap().calls, s.ended()), (calls, false));
            assert_eq!(s.submit(&open, &job(0, &[1], Some(1), false)), Ok(2));
            assert_eq!(s.submit(&open, &job(0, &[1, 2], Some(2), false)), Ok(3));
            {
                let w = w.lock().unwrap();
                let after: Vec<_> = w.kicks.iter().map(|k| k.after.clone()).collect();
                let log: Vec<_> = w.log.iter().map(|x| x.0).collect();
                if fences {
                    let mut third = after[2].clone();
                    third.sort();
                    assert_eq!((&after[..2], third, log), (&[vec![], vec![0]][..], vec![0, 1], vec!["kick"; 3]));
                } else {
                    assert_eq!((after, log), (vec![vec![]; 3], vec!["kick", "done", "kick", "done", "kick"]));
                }
                // The merged one was closed behind the kick; the jobs' own are open.
                assert!(w.open.keys().all(|&fd| fd < 5000) && (w.merged > 0) == fences);
            }
            // The first job's target is read until the second is done: its slot is not given out before, though its picture was let go.
            s.wait(1).unwrap();
            assert_eq!(s.picture(1, 1).unwrap(), [40]);
            s.release(1);
            let t = s.submit(&open, &job(7, &[], None, false)).unwrap();
            assert!(s.slots.len() == 4 || !fences, "a slot whose target is still read was used again");
            s.wait(t).unwrap();
            assert_eq!([2, 3, t].map(|t| s.picture(t, 1).unwrap()[0]), [41, 42, 7]);
            // Laid out first, then kicked, in their order alone.
            [2, 3, t].map(|t| s.release(t));
            let a = s.lay(&open, &job(50, &[], None, false)).unwrap();
            let b = s.lay(&open, &Job { after: &[a], source: Some(from(a)), ..job(0, &[], None, false) }).unwrap();
            assert!(matches!(s.kick(b, None), Err(ExecError::Region(_))) && !s.ended());
            s.kick(a, None).unwrap();
            s.kick(b, None).unwrap();
            s.wait(b).unwrap();
            assert_eq!(s.picture(b, 1).unwrap(), [51]);
            let w = w.lock().unwrap();
            assert_eq!(w.kicks.last().unwrap().after, if fences { vec![w.kicks.len() - 2] } else { vec![] });
            drop(w);
        }
    }

    /// Memory of another driver's for a job of `d` under the descriptors `fds`: the fake kernel refuses an import of any other.
    fn lend(w: &Arc<Mutex<World>>, d: &Desc, fds: std::ops::Range<i32>) {
        let n = d.layout.image_size.next_multiple_of(PAGE) as usize;
        for fd in fds {
            let b = Box::leak(vec![0u8; n + PAGE as usize].into_boxed_slice());
            w.lock().unwrap().dmabufs.insert(fd, ((b.as_ptr() as usize).next_multiple_of(PAGE as usize), n));
        }
    }

    /// A run of jobs into landings goes to the kernel at once, each behind the one before on the GPU. The same jobs into another driver's images, which is what iOS's are, never do: each is seen done
    /// before the next is sent, whatever the settings say. So does one that is to be asked for.
    #[test]
    fn a_run_of_landings_is_sent_at_once_and_a_run_into_images_never() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        for (what, fences) in [("landings", true), ("landings", false), ("images", true), ("images", false), ("asked", true), ("image, landing, image", true)] {
            let (w, open) = world();
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 4, tails: true, look: true, append: false, timelines: false, fences });
            lend(&w, &jobs[0].0, 70..73);
            let yes = || Ok(());
            let ask: Option<&Ask> = (what == "asked").then_some(&yes);
            let mut buffers: Vec<LandingBuffer> = (70..73).map(|fd| LandingBuffer::made(fd, Arc::new(()))).collect();
            let landings: Vec<Landing> = buffers.iter_mut().map(|b| b.next().unwrap()).collect();
            let beside = |fd: i32| if what == "images" || what.starts_with("image,") && fd != 71 { Beside { into: Some(fd), ..Beside::default() } } else { Beside { landing: Some(&landings[fd as usize - 70]), ask, ..Beside::default() } };
            let mut laid: Vec<u64> = vec![];
            for k in 0..3 {
                let after: Vec<u64> = laid.last().copied().into_iter().collect();
                let job = Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: None, before: None, after: &after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: beside(70 + k) };
                laid.push(s.lay(&open, &job).unwrap());
            }
            for t in &laid { s.kick(*t, ask).unwrap() }
            let log: Vec<_> = w.lock().unwrap().log.iter().map(|x| x.0).filter(|x| matches!(*x, "kick" | "done")).collect();
            if what == "landings" && fences {
                assert_eq!(log, ["kick"; 3]);
                assert_eq!(w.lock().unwrap().kicks.iter().map(|k| k.after.len()).collect::<Vec<_>>(), [0, 1, 1], "the GPU waits for the one before");
            } else if what.starts_with("image,") {
                // Behind an image a landing need not wait; behind it the image waits for both.
                assert_eq!(log, ["kick", "kick", "done", "done", "kick"]);
            } else {
                assert_eq!(log, ["kick", "done", "kick", "done", "kick"], "{what}, fences {fences}");
            }
            for t in laid { s.wait(t).unwrap(); s.release(t) }
            // Not both, nor a second job for one landing, nor one that goes on there and is not said to come after the one before, and refused before any call.
            let calls = w.lock().unwrap().calls;
            let fresh = LandingBuffer::made(80, Arc::new(())).next().unwrap();
            let job = |into, landing| Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: None, before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
                beside: Beside { into, landing, ..Beside::default() } };
            assert!(matches!(s.lay(&open, &job(Some(70), Some(&fresh))), Err(ExecError::Region(_))));
            if what == "landings" {
                assert!(matches!(s.lay(&open, &job(None, Some(&landings[0]))), Err(ExecError::Region(_))));
                assert!(matches!(s.lay(&open, &job(None, Some(&landings[0].on(1)))), Err(ExecError::Region(w)) if w.contains("goes on")));
            }
            assert_eq!((w.lock().unwrap().calls, s.ended()), (calls, false));
        }
    }

    /// Jobs whose numbers were set aside are laid in any order and go in that of the numbers, each behind those it names, though they were not laid yet when it named them. None goes before each number ahead of
    /// it has gone; a number is one job's. A job gets the slot it asks for by its number, if that is free. What did not go is let go at once: its slot and its landing buffer are free, and the next job goes.
    #[test]
    fn jobs_with_numbers_set_aside_are_laid_in_any_order() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 4, tails: true, look: true, append: false, timelines: false, fences: true });
        lend(&w, &jobs[0].0, 70..74);
        let mut buffers: Vec<LandingBuffer> = (70..74).map(|fd| LandingBuffer::made(fd, Arc::new(()))).collect();
        let mut next = || -> Vec<Landing> { buffers.iter_mut().map(|b| b.next().expect("free")).collect() };
        fn job<'a>((desc, snap): (&'a Desc, &'a Snapshot), landing: &'a Landing, after: &'a [u64], number: Option<u64>, slot: Option<u32>) -> Job<'a> {
            Job { desc, snap, fill: None, before: None, after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { landing: Some(landing), number, slot, ..Beside::default() } }
        }
        let of = (&jobs[0].0, &jobs[0].1);
        let refused = |r: Result<u64, ExecError>| matches!(r, Err(ExecError::Region(_)));
        let l = next();
        let a = s.numbers(3);
        assert!(refused(s.lay(&open, &job(of, &l[0], &[], Some(a + 3), None))), "nobody set it aside");
        s.lay(&open, &job(of, &l[2], &[a + 1], Some(a + 2), None)).unwrap();
        s.lay(&open, &job(of, &l[1], &[a], Some(a + 1), None)).unwrap();
        assert!(refused(s.lay(&open, &job(of, &l[3], &[], Some(a + 1), None))), "another has it");
        assert!(refused(s.kick(a + 1, None).map(|()| 0)), "the first is not laid");
        s.lay(&open, &job(of, &l[0], &[], Some(a), None)).unwrap();
        assert!(refused(s.kick(a + 1, None).map(|()| 0)), "the first has not gone");
        for t in a..a + 3 { s.kick(t, None).unwrap() }
        assert_eq!(w.lock().unwrap().kicks.iter().map(|k| k.after.len()).collect::<Vec<_>>(), [0, 1, 1]);
        for t in a..a + 3 { s.wait(t).unwrap(); s.release(t) }
        assert_eq!(s.clear(a, 3), 0);
        drop(l);
        // The slot it asks for, whatever comes first; and one that is not free is no reason to refuse it.
        let l = next();
        let a = s.numbers(3);
        let slot = |s: &Session, t: u64| s.slots.iter().find(|x| matches!(x.state, State::Laid(n, _) if n == t)).unwrap().number;
        let last = s.slots.last().unwrap().number;
        s.lay(&open, &job(of, &l[2], &[], Some(a + 2), Some(last))).unwrap();
        s.lay(&open, &job(of, &l[1], &[], Some(a + 1), Some(last))).unwrap();
        assert!(slot(&s, a + 2) == last && slot(&s, a + 1) != last);
        // The first is never laid: the two others go nowhere, and a job after them is not held up.
        assert_eq!((s.clear(a, 3), s.clear(a, 3)), (2, 0));
        assert!(refused(s.kick(a + 1, None).map(|()| 0)));
        drop(l);
        let l = next();
        let t = s.submit(&open, &job(of, &l[0], &[], None, None)).unwrap();
        s.wait(t).unwrap();
        assert!(t > a + 2 && w.lock().unwrap().kicks.len() == 4 && !s.ended());
    }

    /// A landing buffer is given again only when neither the job nor the reader of its picture holds it any more, whoever of them ends first; and never after a job that did not end.
    #[test]
    fn a_landing_buffer_is_not_drawn_into_while_its_picture_is_wanted() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        fn job<'a>((desc, snap): (&'a Desc, &'a Snapshot), landing: &'a Landing) -> Job<'a> {
            Job { desc, snap, fill: None, before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { landing: Some(landing), ..Beside::default() } }
        }
        let of = (&jobs[0].0, &jobs[0].1);
        for reader_first in [true, false] {
            let (w, open) = world();
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: true, append: false, timelines: false, fences: true });
            lend(&w, &jobs[0].0, 70..71);
            let mut buffer = LandingBuffer::made(70, Arc::new(()));
            let landing = buffer.next().unwrap();
            assert!(buffer.next().is_none(), "one at a time");
            let reader = landing.reader();
            let t = s.lay(&open, &job(of, &landing)).unwrap();
            drop(landing);
            s.kick(t, None).unwrap();
            assert!(buffer.next().is_none(), "drawn into and read");
            if reader_first {
                drop(reader);
                assert!(buffer.next().is_none(), "the job still draws");
                s.wait(t).unwrap();
            } else {
                s.wait(t).unwrap();
                assert!(buffer.next().is_none(), "the picture is still read");
                drop(reader);
            }
            let again = buffer.next().expect("nobody holds it");
            s.release(t);
            // The job that never ends: the session is over, and the buffer gives nothing any more.
            let t = s.lay(&open, &job(of, &again)).unwrap();
            drop(again);
            s.kick(t, None).unwrap();
            w.lock().unwrap().dead = true;
            assert!(matches!(s.wait(t), Err(ExecError::Hang { .. })) && s.ended());
            drop(s);
            assert!(buffer.next().is_none(), "a late job may still write");
        }
    }

    /// Slots are made for jobs that will bring their target, and nothing is sent. Each of those that go at once has its own; tried again they find the same ones; the other jobs neither take them nor lose theirs;
    /// what may not be made is not; and while it is said, none is made for a job that finds nothing.
    #[cfg(feature = "ui")]
    #[test]
    fn slots_are_made_before_anybody_waits() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let [a, b] = [0, 1].map(|i| (&jobs[i].0, &jobs[i].1));
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: false });
        let mut left = 9;
        let mut go = |s: &mut Session, row: &[(&Desc, &Snapshot)], may: usize| -> (Vec<u32>, usize, bool) {
            left = may;
            let mut ask = || { if left == 0 { return Err("no memory".into()) } left -= 1; Ok(()) };
            let mut t = Trial { may: &mut ask, clear: vec![(0x80_3000_0000, 0x4000)], taken: vec![], made: 0 };
            let ok = row.iter().all(|j| s.make_room(&open, *j, &mut t).is_ok());
            (t.taken, t.made, ok)
        };
        assert!(!go(&mut s, &[a], 9).2, "no room was asked for");
        s.room_for(3);
        // One slot for its own target, whatever the others have.
        let own = |s: &mut Session| { let t = s.submit(&open, &Job { desc: a.0, snap: a.1, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap(); s.wait(t).unwrap(); s.release(t) };
        own(&mut s);
        assert_eq!(go(&mut s, &[a, a, b], 2), (vec![2, 3], 2, false), "the third may not be made");
        assert_eq!(go(&mut s, &[a, a, b], 1), (vec![2, 3, 4], 1, true));
        assert_eq!(go(&mut s, &[a, a, b], 0), (vec![2, 3, 4], 0, true), "nothing is made twice");
        own(&mut s);
        let (kicks, connections) = { let w = w.lock().unwrap(); (w.kicks.len(), w.connections) };
        assert_eq!((s.room_changed(), kicks, connections), (3, 2, 4));
        assert_eq!(go(&mut s, &[a, a, a, a], 9), (vec![2, 3, 5], 1, false), "three at once, and the fourth finds no room");
        // A job that brings its target finds no slot: none is made while that is said.
        assert!(!s.make_none(true));
        let fd = 77;
        let mut target = vec![0u64; a.0.layout.image_size as usize / 8 + 512];
        w.lock().unwrap().dmabufs.insert(fd, ((target.as_mut_ptr() as usize).next_multiple_of(0x1000), a.0.layout.image_size as usize));
        let into = |s: &mut Session, j: (&Desc, &Snapshot)| s.lay(&open, &Job { desc: j.0, snap: j.1, fill: None, before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { into: Some(fd), ..Beside::default() } });
        assert!(matches!(into(&mut s, b), Err(ExecError::Region(e)) if e.starts_with("refused: row-room")) && !s.ended());
        let t = into(&mut s, a).unwrap();
        s.kick(t, None).unwrap();
        s.wait(t).unwrap();
        s.release(t);
        assert!(s.make_none(false));
        assert_eq!((s.give_back_room().unwrap(), s.slots.len(), s.others_at_once()), (3, 1, 1), "the slot with a target of its own stays");
    }

    /// Memory of the process's own under a job that was cut out of it: at the kick the job reads there what the process wrote last, in `ask` too; it is mapped once for all jobs that name it, and
    /// anew where other memory takes the place.
    #[cfg(feature = "ui")]
    #[test]
    fn a_job_reads_the_processs_own_memory() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        const AT: u64 = crate::uipass::DATA;
        let (d, whole) = &jobs[0];
        let len = whole.bufs.iter().filter(|b| b.va >= AT && b.va < AT + 0x100_0000).map(|b| b.va + 4 * b.words.len() as u64 - AT).max().unwrap();
        let cut = crate::uireplay::without(whole, AT, len).unwrap();
        let bytes = crate::uireplay::held(whole, AT, len as usize).unwrap();
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: false });
        let (a, b) = (Arc::new(pages(len as usize).unwrap()), Arc::new(pages(len as usize).unwrap()));
        // SAFETY: `len` bytes of their own, and no job runs.
        let fill = |r: &HostRegion, x: &[u8]| unsafe { std::ptr::copy_nonoverlapping(x.as_ptr(), r.ptr(), x.len()) };
        let zeros = vec![0; len as usize];
        let wraps = || w.lock().unwrap().kinds.iter().filter(|k| **k == (22, 0)).count();
        let mut go = |r: &Arc<HostRegion>, x: &[u8], clean: bool| {
            let ask = || { fill(r, x); Ok(()) };
            let t = s.submit(&open, &Job { desc: d, snap: &cut, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
                beside: Beside { host: Some(Host { va: AT, memory: r, clean }), ask: Some(&ask), ..Beside::default() } }).unwrap();
            assert!(at(&w.lock().unwrap().kicks.last().unwrap().memory, AT, len as usize).unwrap() == x);
            s.wait(t).unwrap();
            s.release(t);
        };
        for (r, x, clean) in [(&a, &zeros, true), (&a, &bytes, false), (&a, &zeros, false), (&b, &bytes, true), (&a, &bytes, true)] { go(r, x, clean) }
        assert_eq!(wraps(), 4, "the target; and a, b, a");
        // The job that has all of its memory itself takes the place back.
        let t = s.submit(&open, &Job { desc: d, snap: whole, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap();
        assert!(at(&w.lock().unwrap().kicks.last().unwrap().memory, AT, len as usize).unwrap() == bytes);
        s.wait(t).unwrap();
    }

    /// Jobs that draw into the target of the one before, over what it drew: a row of three in one memory, given to the kernel at once or one by one. What would break the
    /// order, or read a picture that was drawn over, is refused.
    #[test]
    fn a_job_draws_over_anothers_picture() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        const AT: u64 = 0x80_2000_0000;
        for fences in [true, false] {
            let (w, open) = world();
            w.lock().unwrap().adds = true;
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 4, tails: true, look: true, append: false, timelines: false, fences });
            fn job<'a>(j: &'a (Desc, Snapshot), fill: Option<u8>, after: &'a [u64], onto: Option<u64>) -> Job<'a> {
                Job { desc: &j.0, snap: &j.1, fill, before: None, after, anew: false, changes: None, source: None, onto, unordered: false, beside: Beside::default() }
            }
            let go = |s: &mut Session, fill, after: &[u64], onto| s.submit(&open, &job(&jobs[0], fill, after, onto));
            for round in 0..2 {
                let a = go(&mut s, Some(40), &[], None).unwrap();
                // Not without waiting for it, not filled, not where nothing is.
                let calls = w.lock().unwrap().calls;
                for (fill, after, onto) in [(None, vec![], Some(a)), (Some(1), vec![a], Some(a)), (None, vec![a + 9], Some(a + 9))] { assert!(matches!(go(&mut s, fill, &after, onto), Err(ExecError::Region(_)))) }
                assert_eq!(w.lock().unwrap().calls, calls);
                let b = go(&mut s, None, &[a], Some(a)).unwrap();
                // a's picture is gone: over it only behind b, and by b's name.
                for (after, onto) in [(vec![a], a), (vec![a, b], a)] { assert!(matches!(go(&mut s, None, &after, Some(onto)), Err(ExecError::Region(_)))) }
                if fences { assert!(matches!(go(&mut s, None, &[a], Some(b)), Err(ExecError::Region(_)))) }
                let c = go(&mut s, None, &[a, b], Some(b)).unwrap();
                s.wait(c).unwrap();
                assert_eq!(s.picture(c, 2).unwrap(), [43, 40], "round {round}");
                assert!(s.picture(a, 1).is_err() && s.picture(b, 1).is_err());
                // a's and b's slots are free, but the memory holds c's picture: it is not given out.
                s.release(a);
                s.release(b);
                let d = go(&mut s, Some(7), &[], None).unwrap();
                s.wait(d).unwrap();
                assert_eq!((s.picture(c, 1).unwrap(), s.picture(d, 1).unwrap()), (vec![43], vec![8]));
                // One that samples it keeps others from drawing over it until it is done.
                s.release(d);
                let mut e = job(&jobs[0], Some(0), &[], None);
                e.source = Some(Source { va: AT, len: PAGE, job: c });
                let e = s.submit(&open, &e).unwrap();
                assert!(matches!(go(&mut s, None, &[], Some(c)), Err(ExecError::Region(_))));
                let f = go(&mut s, None, &[e], Some(c)).unwrap();
                s.wait(f).unwrap();
                assert_eq!(s.picture(f, 1).unwrap(), [44]);
                [c, e, f].map(|t| s.release(t));
            }
            let w = w.lock().unwrap();
            assert_eq!((w.kicks.iter().any(|k| !k.after.is_empty()), w.freed_early), (fences, 0));
        }
    }

    /// Two executors on one thread: the jobs of both come without what every job has, so the memory of both must have it. The second had it not, and nothing said so.
    #[test]
    fn a_second_executor_gets_the_whole_job_too() {
        let Some((dir, base)) = crate::uipass::tests::base() else { return println!("SKIP: no pm4") };
        let Some((_, pipes, ui, ..)) = crate::uipass::tests::small(None) else { return println!("SKIP: no grabs") };
        let mut had = Vec::new();
        for _ in 0..2 {
            let (k, w) = kicker(&dir, &base);
            let m = make(&base, &k, &pipes, &ui, None).unwrap();
            k.exec.run_ui(&m.desc, &m.job.snap, 0, None).unwrap();
            done(m.job.snap);
            let mut w = w.lock().unwrap();
            had.push(w.kicks[0].memory.keys().copied().collect::<Vec<_>>());
            w.clear();
        }
        assert!(!had[0].is_empty() && had[0] == had[1]);
    }

    /// A table of scissors that ends elsewhere than the vendor's would, in either command, is found before any call, whoever made the job.
    #[test]
    fn no_job_goes_out_with_a_wrong_table_of_scissors() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: false, append: false, timelines: false, fences: true });
        let ta = smelt_cmd::build::ta(&jobs[0].0, 0).words;
        let mut go = |change: &dyn Fn(&mut Desc, &mut Snapshot, &mut Vec<u32>), own: bool| {
            let (mut d, mut j, mut ta) = (jobs[0].0.clone(), jobs[0].1.clone(), ta.clone());
            change(&mut d, &mut j, &mut ta);
            let beside = Beside { ta: if own { &ta } else { &[] }, ..Beside::default() };
            s.lay(&open, &Job { desc: &d, snap: &j, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside })
        };
        let no = |r: Result<u64, ExecError>| matches!(r, Err(ExecError::Region(e)) if e.contains("ui-scissors"));
        assert!(no(go(&|d, _, _| d.layout.geom_b += 0x80, false)) && no(go(&|_, _, t| t[0x50 / 4] += 0x80, true)));
        for at in [0xa0, 0xa8] { assert!(no(go(&|_, j, _| j.parts.get_mut("3D").unwrap()[at / 4] += 0x80, false))) }
        assert_eq!(w.lock().unwrap().calls, 0);
        assert_eq!([go(&|_, _, _| (), false), go(&|_, _, _| (), true)], [Ok(1), Ok(2)]);
        std::mem::forget(s);
        w.lock().unwrap().clear();
    }

    /// The job others wait for goes wrong: none of theirs counts, nothing more is sent, and nothing is freed.
    #[test]
    fn what_waits_for_a_bad_job_is_bad() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let start = || {
            let (w, open) = world();
            let s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 3, tails: true, look: false, append: false, timelines: false, fences: true });
            (w, open, s)
        };
        let job = |after: &'static [u64]| Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: Some(1), before: None, after, anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() };
        // It never ends, or ends with an error, when the next is with the kernel already.
        for dead in [true, false] {
            let (w, open, mut s) = start();
            s.submit(&open, &job(&[])).unwrap();
            s.submit(&open, &job(&[1])).unwrap();
            if dead { w.lock().unwrap().dead = true } else { w.lock().unwrap().bad = Some(0) }
            let calls = w.lock().unwrap().calls;
            // Asked for the second alone: the first is looked at before it.
            assert!(matches!(s.wait(2), Err(ExecError::Hang { .. })));
            assert_eq!((s.ended(), s.wait(2), s.submit(&open, &job(&[2]))), (true, Err(ExecError::Hung), Err(ExecError::Hung)));
            let w = w.lock().unwrap();
            assert_eq!((w.calls, w.freed_early), (calls, 0));
            drop(w);
            std::mem::forget(s);
        }
        // Its fence for another driver: of its own, while the job is on its way and the session lives.
        let (w, open, mut s) = start();
        s.submit(&open, &job(&[])).unwrap();
        let fd = s.fence(1).unwrap();
        assert!(fd >= 5000 && w.lock().unwrap().open[&fd] == [0] && s.fence(2).is_err());
        s.wait(1).unwrap();
        assert!(s.fence(1).is_err() && w.lock().unwrap().open.contains_key(&fd), "not closed with the job's");
        std::mem::forget(s);
        // It ended with an error before the next is sent: that one is not.
        let (w, open, mut s) = start();
        s.submit(&open, &job(&[])).unwrap();
        w.lock().unwrap().bad = Some(0);
        assert!(matches!(s.submit(&open, &job(&[1])), Err(ExecError::Kmd(e)) if e.contains("ended with error")));
        assert_eq!((w.lock().unwrap().kicks.len(), s.ended()), (1, true));
        std::mem::forget(s);
    }

    /// The kernel says no at a call (the first and the last of each kind, and every 40th), or a fence never comes: an error, nothing more reaches the kernel, and no memory of a running job is freed.
    #[test]
    fn a_failure_anywhere_is_the_end() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let run = |fail: Option<usize>, dead_at: Option<usize>| {
            let (w, open) = world();
            w.lock().unwrap().fail = fail;
            let mut s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 2, tails: true, look: true, append: false, timelines: false, fences: false });
            // Two at once, the third in the first's place, the fourth where a slot must go.
            let mut e = None;
            let mut flying: Vec<u64> = Vec::new();
            for (n, i) in [0, 0, 0, 1].into_iter().enumerate() {
                if dead_at == Some(n) { w.lock().unwrap().dead = true }
                if flying.len() == 2 {
                    let t = flying.remove(0);
                    if let Err(x) = s.wait(t) { e = Some(x); break }
                    s.release(t);
                }
                match s.submit(&open, &Job { desc: &jobs[i].0, snap: &jobs[i].1, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }) { Ok(t) => flying.push(t), Err(x) => { e = Some(x); break } }
            }
            let calls = w.lock().unwrap().calls;
            if e.is_some() {
                assert!(s.ended(), "{e:?}");
                assert_eq!(s.submit(&open, &Job { desc: &jobs[0].0, snap: &jobs[0].1, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }), Err(ExecError::Hung));
                assert_eq!(s.wait(1), Err(ExecError::Hung));
                assert_eq!(w.lock().unwrap().calls, calls, "a call after the end");
            }
            // What the session alone would do is over: from here on the fake GPU is done, and the memory goes back.
            let (early, kicks) = { let w = w.lock().unwrap(); (w.freed_early, w.kicks.len()) };
            assert_eq!(early, 0);
            w.lock().unwrap().kicks.iter_mut().for_each(|k| k.done = true);
            w.lock().unwrap().fail = None;
            drop(s);
            w.lock().unwrap().clear();
            // Those of the drop just now are not the session's.
            let kinds = w.lock().unwrap().kinds[..calls].to_vec();
            (e, calls, kicks, kinds)
        };
        let (e, calls, kicks, kinds) = run(None, None);
        assert_eq!((e, kicks), (None, 4));
        // Not all of them: a slot whose making fails stays for good, 9 MB each, as it must.
        let end = |k: &(u32, u32)| [kinds.iter().position(|x| x == k), kinds.iter().rposition(|x| x == k)];
        let some: BTreeSet<usize> = kinds.iter().flat_map(end).flatten().chain((0..calls).step_by(40)).map(|i| i + 1).collect();
        for &n in &some {
            let (e, made, ..) = run(Some(n), None);
            assert!(matches!(e, Some(ExecError::Kmd(_))), "call {n}: {e:?}");
            assert_eq!(made, n);
        }
        assert!(matches!(run(None, Some(2)), (Some(ExecError::Hang { timed_out: true, .. }), _, 2, _)));
        println!("SESSION a failure at each of {} of {calls} calls ended it", some.len());
    }

    /// Which targets of a pass's own size have no place beside what every job brings along: all sizes up to the screen's in steps of 4 pixels, in both formats. None that iOS's shared images or landings
    /// had in any run so far, and not the full target.
    #[cfg(feature = "ui")]
    #[test]
    fn which_sizes_lie_over_the_base() {
        use smelt_cmd::desc::{Format, Target, Tiling};
        let Some((_, base, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let rest = maker::TestMaker::new(&base).rest.clone();
        let over = |w: u32, h: u32, format: Format| {
            let bpp = if format == Format::Rgba16f { 8 } else { 4u64 };
            let row = (w as u64 * bpp).next_multiple_of(128);
            let mut d = if (w, h) == (780, 1740) { Desc::new(Target { width: w, height: h, tiling: Tiling::Linear, format }) } else { Desc::with_rows(Target { width: w, height: h, tiling: Tiling::Linear, format }, (row / bpp) as u32) };
            (d.layout.image, d.layout.image_size) = (ReplayKicker::target_va_for(&base), (row * h as u64).next_multiple_of(0x10000).max(d.layout.image_size));
            (d.layout.vertex, d.layout.readback) = (UNUSED_VA, UNUSED_VA + PAGE);
            over_rest(&d, &jobs[0].1, &rest)
        };
        for format in [Format::Bgra8, Format::Rgba16f] {
            let mut hit = BTreeMap::<(u64, u64), Vec<(u32, u32)>>::new();
            let mut n = 0;
            for w in (4..=780).step_by(4) { for h in (4..=1740).step_by(4) {
                n += 1;
                if let Some(((va, _), at)) = over(w, h, format) { hit.entry((va, at)).or_default().push((w, h)) }
            } }
            let all: Vec<_> = hit.values().flatten().copied().collect();
            let range = |f: fn(&(u32, u32)) -> u32| all.iter().map(f).min().zip(all.iter().map(f).max());
            println!("SIZES {format:?}: {} of {n} lie over the base, widths {:?}, heights {:?}, at {} places; the first {:?}", all.len(), range(|s| s.0), range(|s| s.1), hit.len(), &all[..all.len().min(6)]);
            // Landings and iOS's images so far (3,012 of them 780x1740), and what Settings and home would land.
            for (w, h) in [(780, 1740), (126, 126), (68, 72), (34, 36), (17, 18), (8, 9), (512, 224), (256, 112), (128, 56), (64, 28), (32, 14), (16, 7), (178, 208), (164, 164), (104, 32), (52, 16), (26, 8), (390, 102), (92, 20)] {
                assert_eq!(over(w, h, format), None, "{format:?} {w}x{h}");
            }
        }
        assert!(over(136, 48, Format::Bgra8).is_some());
    }

    /// `SMELT_UI_TAILS=1` moves the tail pointer array of the set that is kicked, and nothing else: to the buffer the vendor gives it at this size (capsz
    /// `l780x1740`: 0x80015f0000, 0x10000 bytes), zero at every kick though the GPU writes it.
    #[test]
    fn the_tail_pointers_have_a_buffer_of_their_own() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        const OWN: u64 = 0x80_015f_0000;
        let (d, snap) = &jobs[0];
        assert_eq!((d.layout.extra, d.layout.extra_size), (OWN, 0x1_0000));
        let mut kicks = Vec::new();
        for (tails, at) in [(false, 0x80_0002_0e00), (true, OWN)] {
            let (w, open) = world();
            // Where the GPU would write: the fake one writes 0xe00 on in a page.
            w.lock().unwrap().writes = vec![at & !0xfff];
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails, look: true, append: false, timelines: false, fences: false });
            for _ in 0..3 {
                let t = s.submit(&open, &Job { desc: d, snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap();
                s.wait(t).unwrap();
                s.release(t);
            }
            assert_eq!(s.slots[0].dirty.len(), if tails { 2 } else { 5 });
            let mut w = w.lock().unwrap();
            assert_eq!(w.tails, [0x80_0002_0400, 0x80_0002_0b00, at]);
            assert!(w.kicks.iter().all(|k| k.memory == w.kicks[0].memory && k.memory[&OWN].iter().all(|&b| b == 0)));
            kicks.push(w.kicks.remove(0));
        }
        assert!(kicks[0].memory == kicks[1].memory && kicks[0].ta == kicks[1].ta && kicks[0].d3 == kicks[1].d3);
    }

    /// A pipeline compiled between two jobs: its programs lie where the slot held zeros. A new slot, unless `append` allows it; data there may change. And a page the
    /// GPU writes for the first time late is found after that very job.
    #[test]
    fn a_new_compile_brings_a_new_slot() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (d, snap) = &jobs[0];
        let with = |at: u64| {
            let mut s = snap.clone();
            let (i, k) = s.find(at, 4).unwrap();
            assert_eq!(s.bufs[i].words[k..k + 4], [0; 4], "{at:#x}");
            s.bufs[i].words[k..k + 4].fill(7);
            s
        };
        let (usc, entry, data) = (with(crate::uipass::ARENA.usc.1 - 0x100), with(0xed_0000_0000 + 16 * (crate::uipass::ARENA.entries.1 as u64 - 1)), with(crate::uipass::DATA_VA + 0x1000 - 16));
        for (append, slots) in [(false, [1, 2, 3, 3, 3]), (true, [1, 1, 2, 2, 2])] {
            let (w, open) = world();
            let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: true, look: true, append, timelines: append, fences: false });
            for (n, j) in [snap, &usc, &entry, &entry, &entry].into_iter().enumerate() {
                if n == 4 { w.lock().unwrap().writes = vec![0x80_0036_3000] }
                let t = s.submit(&open, &Job { desc: d, snap: j, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap();
                s.wait(t).unwrap();
                s.release(t);
                // The third lacks the second's program.
                assert_eq!(s.slots[0].number, slots[n], "job {n}, append {append}");
            }
            assert!(s.slots[0].dirty.len() == 3 && s.slots[0].dirty.contains(&0x80_0036_3000));
            let n = s.slots[0].number;
            let t = s.submit(&open, &Job { desc: d, snap: &data, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() });
            // `data` lacks the entry: gone, so another program again.
            t.unwrap();
            assert_eq!(s.slots[0].number, n + 1);
        }
    }

    /// A job says where it differs from its base, and only there is it compared. One that leaves a word out is found by the look at the whole, still reaches the GPU
    /// right, and from then on nothing is believed.
    #[test]
    fn a_job_that_says_too_little_is_found() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (d, snap) = &jobs[0];
        const PLACE: u64 = 0x80_0002_0f00;
        let with = |x: u32| { let mut s = snap.clone(); let (i, k) = s.find(PLACE, 1).unwrap(); s.bufs[i].words[k] = x; s };
        let says = |wrote: Vec<(u64, u32)>| Some(crate::uipool::Changes { wrote, stamp: 3, base: snap.bufs.iter().map(|b| b.va).filter(|va| !GROWING.contains(va)).collect(), since: None });
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 10, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: false });
        for (n, (x, changes, trust)) in [(1, says(vec![(PLACE, 1)]), true), (2, says(vec![(PLACE, 1)]), true), (2, says(vec![]), true), (3, says(vec![]), false), (4, says(vec![(PLACE, 1)]), false)].into_iter().enumerate() {
            let j = with(x);
            let t = s.submit(&open, &Job { desc: d, snap: &j, fill: Some(0), before: None, after: &[], anew: false, changes, source: None, onto: None, unordered: false, beside: Beside::default() }).unwrap();
            s.wait(t).unwrap();
            s.release(t);
            assert_eq!((s.slots[0].trust, s.slots.len()), (trust, 1), "job {n}");
            let k = w.lock().unwrap();
            assert_eq!(at(&k.kicks[n].memory, PLACE, 4).unwrap(), x.to_le_bytes(), "job {n}");
        }
        assert_eq!(w.lock().unwrap().connections, 1);
        w.lock().unwrap().clear();
    }

    /// What `submit` refuses before any call, and the windows it takes from `uipass`.
    #[test]
    fn a_job_that_does_not_fit_costs_nothing() {
        let Some((_, _, jobs)) = two() else { return println!("SKIP: no pm4 or grabs") };
        let (w, open) = world();
        let mut s = Session::with(Limits { wait_ms: 1, hang_us: u64::MAX, total_us: u64::MAX }, Settings { slots: 1, tails: false, look: true, append: false, timelines: false, fences: false });
        let (d, snap) = &jobs[0];
        let mut refused = |va: u64, words: usize, flags: u64| {
            let mut j = snap.clone();
            j.bufs.push(Buf { va, flags, words: vec![1; words] });
            matches!(s.submit(&open, &Job { desc: d, snap: &j, fill: Some(0), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() }), Err(ExecError::Overlap(_) | ExecError::Region(_)))
        };
        // Under the slot's unused buffers, the target, the tail pointers' buffer; not whole pages; too large; not the CPU's.
        assert!(refused(UNUSED_VA + 0x5000, 0x400, 0x333) && refused(d.layout.image + 0x1000, 0x400, 0x333) && refused(d.layout.extra, 0x400, 0x333));
        assert!(refused(0x80_0d00_0000, 0x3ff, 0x333) && refused(0x80_0d00_0000, 0x4_0400, 0x333) && refused(0x80_0d00_0000, 0x400, 0x303));
        assert_eq!((w.lock().unwrap().calls, s.ended()), (0, false));
        assert!(GROWING.contains(&crate::uipass::DATA_VA) && UNUSED_VA + 0x100_0000 <= GROWING.start);
    }
}
