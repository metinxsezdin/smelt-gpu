//! What all passes of one picture of Settings cost our thread and the GPU, beside iOS (`SMELT_UI_PICTURE=1`, off by default, cargo feature `timing`; `$PVRSP/hybrid/picture/BAR.txt`). A tool, no way of drawing.
//! `=2`: a large picture, of 18 passes and more.
//!
//! `SMELT_UI_PICTURE_RINGS=1`: the same picture also with its vertices, indices and constants read where they lie (`uirings`), turn about with the copies, burst by burst; the lines of those rounds end in
//! `bytes=place`. They lie in memory of ours, written anew before each job as iOS would have, which is not counted; to write them back out of the CPU's caches is. Of a large picture those rounds alone: twice
//! its jobs are more than are kept. What it cannot say is how often iOS's own bytes may be read in place (`cpu2`: half of the turns).
//!
//! **Where a picture ends.** iOS draws into two screens in turn, and the display's pass comes whenever the display is ready: between two of those lie two pictures at times, or parts of them (`picture1c` and
//! `picture1d` timed two for one). So a picture goes from the first pass into one screen to the first into another: whatever iOS draws before it begins a screen is counted at the end of the one before, and the sum
//! of a picture that comes again and again is right. The display's own pass is its last. In run1 511 of 512 command buffers of Settings draw into one screen, none into two.
//!
//! Each pass is first drawn once or twice by copies, as ever, until the passes of one real picture are there, each equal to Vulkan's. Then all of them go behind each other, each waiting on the GPU for those
//! that iOS's order makes it wait for, **into memory of our own alone, and nobody waits for them: no turn is taken, Vulkan is never held.** What the GPU needs is timed while iOS shows a still picture and
//! gives Vulkan nothing to do; what our thread needs, then and while the screen moves. A job reads its own recorded source, not what the job before drew: the waiting is iOS's, the reading is not (as in `row`).

use super::*;
use crate::pvrexec::{ExecError, HostRegion};
use crate::uipass::{Outside, Span, Ui as Pass};
use crate::uisession::{Beside, Job, Texels};
use smelt_cmd::desc::{Desc, Target};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A picture has at least so many passes (with `=2` the second) and at most so many, came so often in the same order before it is taken, and no other came more often among at least so many.
const LEAST: (usize, usize) = (4, 18);
const MOST: usize = 32;
const OFTEN: u32 = 3;
const AMONG: u32 = if cfg!(test) { 3 } else { 300 };
/// Of a large one also among so many of its size: `picture4` took the first that came three times, among 1,512 of all sizes, and it did not come again.
const SIZED: (u32, u32) = (3, 100);
/// So long two of each pass are looked for, and one of each.
const TWO: Duration = Duration::from_secs(45);
const ONE: Duration = Duration::from_secs(120);
/// How many of the passes, and of their draws, have to be the picture's own and no stand-ins, in hundredths.
const OWN: usize = 90;
/// Rounds with the GPU to ourselves that are wanted, how many follow each other without a pause, and how long no pass of iOS's has to have come before them: Vulkan is done with the last one by then.
const STILL: usize = 48;
const BURST: usize = 12;
const QUIET: Duration = Duration::from_millis(80);
/// Rounds while the screen moves, for our thread's time alone, and the time between two: iOS shares the GPU with each.
const MOVING: usize = 12;
const APART: Duration = Duration::from_millis(500);
/// So long the rounds may take.
const LONG: Duration = Duration::from_secs(if cfg!(test) { 8 } else { 200 });
/// How often a pass is made before anything is timed: past the proofs of a kept job, those at 32 and 64 too; the one at 128 is not reached by 66 + 2 + 48 + 1.
const WARM: usize = 66;
/// The memory that has to be free, besides the pictures, before the slots are made, and before the first round (MB).
const FREE: (u64, u64) = (1200, 700);

/// What a pass is, but for its size and its number of draws.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Kind { shape: String, format: u64 }

#[derive(Clone, Debug, PartialEq)]
struct Step {
    kind: Kind,
    size: (u32, u32),
    draws: usize,
    /// Those before it whose end it waits for, by their places: they drew what it reads, or where it draws, or read where it draws.
    after: Vec<usize>,
}

impl Step {
    fn of(p: &Plan) -> Step { Step { kind: Kind { shape: p.shape.clone(), format: p.format }, size: (p.width, p.height), draws: p.draws.len(), after: vec![] } }
    fn area(&self) -> u64 { self.size.0 as u64 * self.size.1 as u64 }
    /// Whether a pass of this kind is that one again: iOS's blurred bars have another height in nearly every frame, and a list some draws more.
    fn fits(&self, o: &Step) -> bool {
        let near = |a: u64, b: u64, of: u64| a.abs_diff(b) * of <= b;
        self.kind == o.kind && near(self.area(), o.area(), 8) && (self.draws.abs_diff(o.draws) <= 2 || near(self.draws as u64, o.draws as u64, 5))
    }
}

/// A pass as it went by: what it reads, and the texture and level it draws.
struct Seen { step: Step, reads: Vec<u64>, target: (u64, u32) }

/// Whom each pass of a picture waits for.
fn order(seen: &[Seen]) -> Vec<Step> {
    seen.iter().enumerate().map(|(k, p)| {
        let after = (0..k).filter(|&j| { let q = &seen[j]; p.reads.contains(&q.target.0) || q.target == p.target || q.reads.contains(&p.target.0) }).collect();
        Step { after, ..p.step.clone() }
    }).collect()
}

#[derive(Debug, PartialEq)]
enum Phase {
    /// Until the same order of passes came [`OFTEN`] times.
    Look,
    /// Its passes are drawn by copies and kept.
    Gather(Instant),
    /// They are timed, or it is over: nothing of iOS's is drawn any more.
    Done,
}

/// What iOS's threads and ours both know of it.
struct Run {
    phase: Phase,
    going: Vec<Seen>,
    /// The screen it draws, and whether it was seen from its beginning.
    screen: Option<u64>,
    whole: bool,
    /// The display's passes that came meanwhile.
    shown: Vec<Result<Seen, String>>,
    /// Textures as large as a screen that a pass into a screen reads: they are none.
    layers: std::collections::BTreeSet<u64>,
    least: usize,
    /// A pass of the picture that goes by is not ours.
    foreign: Option<String>,
    tally: HashMap<Vec<Kind>, u32>,
    steps: Vec<Step>,
    /// How many of each are kept.
    have: Vec<usize>,
    /// Pictures that went by, and those with a pass that is not ours.
    pictures: (u32, u32),
    /// Those of them that are of the size looked for.
    sized: u32,
}

impl Default for Run {
    fn default() -> Run { Run { phase: Phase::Look, going: vec![], screen: None, whole: false, shown: vec![], layers: Default::default(), least: if large() { LEAST.1 } else { LEAST.0 }, foreign: None, tally: HashMap::new(), steps: vec![], have: vec![], pictures: (0, 0), sized: 0 } }
}

fn run() -> MutexGuard<'static, Run> {
    static RUN: OnceLock<Mutex<Run>> = OnceLock::new();
    RUN.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner())
}

/// How many passes of iOS's went by, and when the last did.
static PASSES: AtomicU64 = AtomicU64::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
fn quiet() -> Duration { LAST.lock().unwrap_or_else(|p| p.into_inner()).map_or(Duration::MAX, |at| at.elapsed()) }

fn large() -> bool { std::env::var("SMELT_UI_PICTURE").is_ok_and(|v| v == "2") }
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !std::env::var("SMELT_UI_PICTURE").is_ok_and(|v| v == "1" || v == "2") { return false }
        let good = uisession::slim() && uisession::on() && std::env::var("SMELT_UI_KEEP").is_ok_and(|v| v == "1") && std::env::var("SMELT_UI_TURN").is_err();
        say!("picture: {}", if good { "on: no turn is taken, Vulkan is never held" } else { "off: SMELT_UI_PICTURE needs SMELT_UI_SESSION=1, SMELT_UI_SLIM=1 and SMELT_UI_KEEP=1, and no SMELT_UI_TURN" });
        good
    })
}

fn seen(rec: &PassRecord, p: &Plan) -> Option<Seen> {
    let target = rec.colors.iter().find(|c| c.index == 0)?.texture;
    Some(Seen { step: Step::of(p), reads: p.textures.iter().map(|t| t.0).collect(), target: (target, rec.level) })
}

/// The format of the display's image: of the passes of that size once in every picture, and the last (landrows: 1.00 a picture). The tests have no compile for one, and end a picture with a pass of the usual format.
const SHOWN: u64 = if cfg!(test) { BGRA8 } else { RGBA8 };
/// Whether the pass draws the display's image, the last of a picture.
fn shows(rec: &PassRecord) -> bool {
    rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture)).is_some_and(|t| (t.pixel_format, t.width, t.height) == (SHOWN, TARGET.0 as u64, TARGET.1 as u64))
}

/// How large iOS's screens are; the tests' recorded passes are not.
const SCREEN: (u64, u64) = if cfg!(test) { (64, 48) } else { (TARGET.0 as u64, TARGET.1 as u64) };
/// The texture the pass draws into, if it is as large as a screen and not the display's: asked of the record, for a pass that is not ours to draw begins a picture, too.
fn screen(rec: &PassRecord) -> Option<u64> {
    let c = rec.colors.iter().find(|c| c.index == 0)?;
    let t = rec.textures.get(&c.texture)?;
    (!shows(rec) && (t.pixel_format, t.width, t.height) == (BGRA8, SCREEN.0, SCREEN.1)).then_some(c.texture)
}

impl Run {
    /// Another screen is begun: the picture that ends here, if it is one to count, with the display's pass behind it.
    fn ends(&mut self) -> Option<Vec<Seen>> {
        let (mut going, foreign, mut shown, whole) = (std::mem::take(&mut self.going), self.foreign.take(), std::mem::take(&mut self.shown), std::mem::replace(&mut self.whole, true));
        if !whole { return None }
        self.pictures.0 += 1;
        // None or two came meanwhile: the display is not in step, and the next picture will do.
        if shown.len() != 1 { return None }
        let foreign = match shown.remove(0) { Ok(s) => { going.push(s); foreign } Err(why) => foreign.or(Some(why)) };
        if let Some(why) = foreign {
            self.pictures.1 += 1;
            if self.pictures.1.is_power_of_two() { say!("picture: {} passes of ours and one that is not: {why} ({} such of {})", going.len(), self.pictures.1, self.pictures.0) }
            return None;
        }
        (self.least..=MOST).contains(&going.len()).then_some(going)
    }

    /// A pass went by, into `screen` if that is one. Whether it is wanted.
    fn pass(&mut self, one: Result<Seen, String>, screen: Option<u64>, last: bool, now: Instant) -> bool {
        match &self.phase {
            Phase::Look => {
                if last { self.shown.push(one); return false }
                let mut ended = None;
                if let Some(new) = screen.filter(|x| !self.layers.contains(x)) {
                    if let Some(old) = self.screen.replace(new).filter(|old| *old != new) {
                        if one.as_ref().is_ok_and(|s| s.reads.contains(&old)) {
                            // That was no screen, and what was cut at it no picture.
                            self.layers.insert(old);
                            self.tally.clear();
                            (self.going, self.shown, self.foreign, self.whole) = (vec![], vec![], None, false);
                        } else { ended = self.ends() }
                    }
                }
                match one { Ok(s) => self.going.push(s), Err(why) => { self.foreign.get_or_insert(why); } }
                // No second screen comes: nothing says where a picture ends.
                if self.going.len() > 8 * MOST { (self.going, self.shown, self.foreign, self.whole) = (vec![], vec![], None, false) }
                let Some(going) = ended else { return false };
                let n = self.tally.entry(going.iter().map(|s| s.step.kind.clone()).collect()).or_default();
                *n += 1;
                let n = *n;
                self.sized += 1;
                let sized = if self.least == LEAST.1 { SIZED.1 } else { SIZED.0 };
                if self.sized.is_power_of_two() { say!("picture: {} of the size looked for among {}, in {} orders, the most frequent {} times", self.sized, self.pictures.0, self.tally.len(), self.tally.values().max().unwrap_or(&0)) }
                if n >= OFTEN && self.pictures.0 >= AMONG && self.sized >= if cfg!(test) { SIZED.0 } else { sized } && self.tally.values().all(|m| *m <= n) {
                    (self.steps, self.have, self.phase) = (order(&going), vec![0; going.len()], Phase::Gather(now));
                    say!("picture: taken: {} passes, {} draws, seen {n} times among {} pictures, each from one screen to the next", self.steps.len(), self.steps.iter().map(|s| s.draws).sum::<usize>(), self.pictures.0);
                    for (k, s) in self.steps.iter().enumerate() { say!("picture: pass {k}: {}x{} format {} {} draws, after {:?}: {}", s.size.0, s.size.1, s.kind.format, s.draws, s.after, s.kind.shape) }
                }
                false
            }
            Phase::Gather(since) => {
                let late = now.duration_since(*since) > ONE;
                one.is_ok_and(|s| (0..self.steps.len()).any(|k| (late || self.have[k] < 2) && s.step.fits(&self.steps[k])))
            }
            Phase::Done => false,
        }
    }

    /// Whether what is kept will do.
    fn complete(&self, now: Instant) -> bool {
        let Phase::Gather(since) = self.phase else { return false };
        let (least, age) = (self.have.iter().copied().min().unwrap_or(0), now.duration_since(since));
        least >= 2 || least == 1 && age > TWO || age > ONE
    }

    /// Which step a pass that was drawn is kept for: the one that has the fewest.
    fn place(&mut self, s: &Step) -> Option<usize> {
        let k = (0..self.steps.len()).filter(|&k| self.have[k] < 2 && s.fits(&self.steps[k])).min_by_key(|&k| self.have[k])?;
        self.have[k] += 1;
        Some(k)
    }
}

/// [`super::Ui::after`]: None: the pass goes its usual way. Else whether its copies are wanted.
pub(super) fn offered(ui: &super::Ui, s: &mut State, seq: u64, rec: &PassRecord, plan: &Result<Plan, No>) -> Option<bool> {
    if !on() { return None }
    PASSES.fetch_add(1, Relaxed);
    *LAST.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
    let one = plan.as_ref().map_err(|e| format!("{}: {}", e.0, e.1)).and_then(|p| seen(rec, p).ok_or_else(|| "colour 0 is not recorded".into()));
    let (look, ours) = { let mut r = run(); (r.phase == Phase::Look, r.pass(one, screen(rec), shows(rec), Instant::now())) };
    // Until the picture is found, and until a clearing pass came out equal, without which none that loads is drawn, all goes on as in any run.
    if look || s.equal_clears == [0; 2] { return None }
    Some(match plan { Ok(p) if ours => ui.turn(s, seq, p, rec.before.is_some()), _ => false })
}

/// A pass of iOS's that came out equal.
#[derive(Clone)]
struct Shot { ui: Pass, before: Option<Vec<u8>>, picture: Vec<u8> }

/// A job of the picture.
struct Laid {
    step: Step,
    /// No pass of its own was found: the nearest of the others stands for it.
    stands: bool,
    kicker: ReplayKicker,
    /// One or two passes of it, of different frames, so that a kept job has something to patch, each with where its textures lie.
    shots: Vec<(Shot, Outside, Vec<Texels>)>,
    /// Where the bytes of its buffers lie, if the GPU reads them there.
    place: Option<Place>,
}

/// Memory as iOS's buffers lie in, and by shot what goes where in it.
struct Place { va: u64, block: Arc<HostRegion>, bytes: Vec<Vec<(usize, Arc<Vec<u8>>)>> }

impl Place {
    /// As iOS does while it makes the pass: so the CPU has the lines, and they must be written back.
    fn write(&self, shot: usize) {
        // SAFETY: `beside` laid them out within the block, apart from each other, and no job that reads them is on its way.
        for (at, b) in &self.bytes[shot] { unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), self.block.ptr().add(*at), b.len()) } }
    }
}

/// The job with its buffers in a block of memory of their own, behind its textures, and not in it. None: it has none, or one that is empty.
fn in_place(j: &Laid) -> Result<Option<Laid>, String> {
    static NUMBER: AtomicU64 = AtomicU64::new(1 << 40);
    if j.shots.iter().any(|s| s.0.ui.buffers.is_empty() || s.0.ui.buffers.iter().any(|b| b.is_empty())) { return Ok(None) }
    let (mut at, mut bytes) = (0usize, vec![]);
    for (s, ..) in &j.shots {
        // Each at a page and a little, and a page behind it.
        bytes.push(s.ui.buffers.iter().map(|b| { let x = at + 0x40; at = (x + b.len()).next_multiple_of(0x1000) + 0x1000; (x, Arc::clone(b)) }).collect::<Vec<_>>());
    }
    let own = Arc::new(uisession::pages(at).map_err(|e| format!("{e:?}"))?);
    // SAFETY: `own` is a mapping of whole pages and is kept by the region.
    let block = Arc::new(unsafe { HostRegion::of_block(own.ptr(), own.len(), NUMBER.fetch_add(1, Relaxed), Arc::clone(&own)) });
    let va = j.shots.iter().flat_map(|s| s.1.textures.values()).map(|s| s.va + s.size).max().unwrap_or(0).max(smelt_kmd::import::GUEST_WINDOW.0).next_multiple_of(0x1_0000);
    let shots = j.shots.iter().zip(&bytes).map(|((s, o, x), bytes)| {
        let (mut s, mut o) = (s.clone(), o.clone());
        for (i, (at, b)) in bytes.iter().enumerate() {
            o.buffers.insert(i, (va + *at as u64, crate::uirings::Ring::new(Arc::clone(&block), *at as u64, b.len() as u64).ok_or("a buffer that cannot be read in place")?));
            s.ui.buffers[i] = Arc::new(vec![]);
        }
        Ok((s, o, x.clone()))
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(Some(Laid { step: j.step.clone(), stands: j.stands, kicker: j.kicker.beside(j.kicker.desc.clone()), shots, place: Some(Place { va, block, bytes }) }))
}

/// What the jobs are made with.
struct Bench<'a> { base: &'a IosBase, pipes: &'a Pipes, reload: Option<&'a Reload> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// As a turn for a whole row would go: each job is made, laid and kicked before the next is made.
    Row,
    /// All are made and laid, then kicked together: the GPU's time alone.
    Laid,
    /// The same in three groups, the CPU waiting for each: what iDroid's cuts cost the GPU.
    Three,
}

/// The order of the ways: each as often early in a burst as late, for the clock rises within one.
fn way(round: usize) -> Way {
    use Way::*;
    [Row, Laid, Three, Three, Laid, Row][round % 6]
}

/// This thread's time on a core, us.
fn cpu_us() -> u64 {
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        unsafe extern "C" { fn clock_gettime(clock: i32, t: *mut i64) -> i32; }
        let mut t = [0i64; 2];
        // SAFETY: room for a whole timespec. CLOCK_THREAD_CPUTIME_ID.
        unsafe { clock_gettime(if cfg!(target_os = "macos") { 16 } else { 3 }, t.as_mut_ptr()) };
        t[0] as u64 * 1_000_000 + t[1] as u64 / 1000
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
    0
}

/// MB that Android says are to be had. None: it does not say.
fn free_mb() -> Option<u64> { free_of(&std::fs::read_to_string("/proc/meminfo").ok()?) }
fn free_of(t: &str) -> Option<u64> { Some(t.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.split_whitespace().next()?.parse::<u64>().ok()? / 1024) }

/// What is free, if that is known and less than `least`.
fn short(free: Option<u64>, least: u64) -> Option<u64> { free.filter(|f| *f < least) }

/// The target of a pass at its own size, as a landing buffer with rows of its own has it (`uishared::Buffer::target`), and whether that is another than the usual one.
fn own_target(d: &Desc, (w, h): (u32, u32)) -> (Desc, bool) {
    let (bpp, full) = (d.target.bytes_per_pixel(), d.target.bytes_per_pixel() * d.row_pixels() as u64);
    let own = (w as u64 * bpp).next_multiple_of(128);
    if own >= full { return (d.clone(), false) }
    let mut n = Desc::with_rows(Target { width: w, height: h, ..d.target }, (own / bpp) as u32);
    (n.layout.image, n.force) = (d.layout.image, true);
    n.layout.image_size = (own * h.next_multiple_of(32) as u64).next_multiple_of(0x1_0000);
    (n, true)
}

/// What the vendor's layout puts beside a target of this size and every job of ours brings along itself, both at one address: the kernel refuses the second, and that ends the session (136x48; none of
/// the sizes of Settings in the logs up to landrows).
fn clashes(d: &Desc, base: &IosBase) -> bool {
    let l = &d.layout;
    [(l.ta_buf, l.ta_buf_size), (l.extra, l.extra_size)].iter().filter(|x| x.1 > 0).any(|&(va, n)| base.snap.bufs.iter().any(|b| b.va < va + n && va < b.va + 4 * b.words.len() as u64))
}

/// Where the textures of a pass lie: each at an address of its own for as long as the slot lives, as iOS's in shared memory do. ASTC and two planes stay in the job.
fn outside(p: &Pass, own_size: bool, at: &mut u64) -> Result<(Outside, Vec<Texels>), String> {
    static NUMBER: AtomicU64 = AtomicU64::new(1 << 60);
    let (mut out, mut texels) = (Outside { own_size, ..Outside::default() }, vec![]);
    for (i, t) in p.textures.iter().enumerate() {
        let Some(bpp) = uipass::texel_bytes(t.format).filter(|_| t.format != uipass::ASTC && t.format != uipass::TWO_PLANES) else { continue };
        let bytes = if t.levels > 1 { Arc::new(uimips::place(&t.bytes, t.width, t.height, t.levels, bpp)?) } else { Arc::clone(&t.bytes) };
        if bytes.is_empty() || bytes.len() % 4 != 0 { continue }
        let size = (bytes.len() as u64).next_multiple_of(0x1000);
        out.textures.insert(i, Span { va: *at, size, row: if t.levels > 1 { 0 } else { t.width }, placed: t.levels > 1 });
        texels.push(Texels { va: *at, id: NUMBER.fetch_add(1, Relaxed), bytes });
        *at += size.next_multiple_of(0x1_0000);
    }
    Ok((out, texels))
}

/// A round's times, us; of our thread its own time on a core.
#[derive(Debug, Default)]
struct Times {
    kept: usize,
    /// Kept jobs that were made anew beside, for a proof: the round does not count.
    proofs: usize,
    /// From the first pass's making (`Row`) or the first call to the end of the last 3D as our thread saw it: how long a turn for all of them would hold Vulkan.
    all: u64,
    /// The bytes of the buffers read as a turn reads them today, and the making: of the passes that were kept, and of the others.
    read: [u64; 2],
    made: [u64; 2],
    lay: u64,
    kick: u64,
    /// From the return of the first call to the end of the first TA, and to the last end of a 3D.
    front: u64,
    gpu: u64,
    clock: [Option<u32>; 2],
    line: String,
    /// The steps inside `lay` and `kick`, nanoseconds, on the clock of the wall.
    inside: BTreeMap<&'static str, u64>,
    /// By job: the slot it went into, pictures that were not there, the bytes of those copied, how many the slot has then, and the nanoseconds of it. picture1d: 10.7 of a round's 13.4 ms went there, and
    /// nothing said for what.
    brought: Vec<[u64; 5]>,
}

impl Times {
    /// Of a laying (`laid`) also what was brought for it.
    fn add(&mut self, (steps, said): (Vec<(&'static str, u64)>, Vec<(&'static str, u64)>), laid: bool) {
        let of = |v: &[(&'static str, u64)], name| v.iter().filter(|s| s.0 == name).map(|s| s.1).sum::<u64>();
        if laid { self.brought.push([of(&said, "slot"), of(&said, "brought"), of(&said, "texel-bytes-kept"), of(&said, "pictures"), of(&steps, "bring")]) }
        for (n, ns) in steps { *self.inside.entry(n).or_default() += ns }
    }
}

/// Why a round ended, and whether nothing more may be submitted.
type Ended = (String, bool);

/// Makes the jobs, lays them, kicks them behind each other and waits. `look`: every target is filled first, and every picture has to be what the pass had when it was equal to Vulkan's; else it is timed.
fn round(b: &Bench, jobs: &[Laid], n: usize, way: Way, look: bool) -> Result<Times, Ended> {
    let (exec, mut t, mut tickets) = (Arc::clone(&jobs[0].kicker.exec), Times::default(), Vec::<u64>::new());
    let was = exec.ui_fences(true);
    let r = (|| -> Result<(), Ended> {
        let unsent = |x: ExecError| { let fault = !x.unsent(); (format!("{x:?}"), fault) };
        // Makes and lays job k; what it took goes to `t`. A timed one is filled with nothing: so no slot is read back whole as its job ends (some 6 ms), one page only. And it is not one to be asked for
        // (`Beside::ask`): the CPU would wait for the job before, and the row would be none.
        let lay = |k: usize, tickets: &[u64], t: &mut Times| -> Result<u64, Ended> {
            let j = &jobs[k];
            let shot = n % j.shots.len();
            let (s, out, texels) = &j.shots[shot];
            // The first round makes the slots, one a job: Android must not run short on the way.
            if look && let Some(f) = short(free_mb(), FREE.1) { return Err((format!("SAYS NOTHING: {f} MB free before job {k}, at least {} are kept", FREE.1), false)) }
            if let Some(p) = &j.place { p.write(shot) }
            let c = cpu_us();
            // As `turn::buffers` does out of iDroid's copy, every time: whole, into memory of its own.
            let ui = Pass { buffers: s.ui.buffers.iter().map(|b| Arc::new(b.to_vec())).collect(), ..s.ui.clone() };
            out.buffers.values().for_each(|r| r.1.clean());
            let given: Vec<_> = j.place.iter().map(|p| (p.va, Arc::clone(&p.block))).collect();
            let c1 = cpu_us();
            uisession::begin();
            let m = uisession::make_beside(b.base, &j.kicker, b.pipes, &ui, b.reload, out).map_err(|e| (format!("job {k}: {e}"), false))?;
            let laps = uisession::steps().map(|s| s.0).unwrap_or_default();
            let c2 = cpu_us();
            let has = |n: &str| laps.iter().any(|l| l.0 == n);
            let new = !has("kept") as usize;
            t.kept += 1 - new;
            t.proofs += (has("kept") && has("build")) as usize;
            t.read[new] += c1 - c;
            t.made[new] += c2 - c1;
            let bpp = j.kicker.desc.target.bytes_per_pixel() as usize;
            let stride = bpp * j.kicker.desc.row_pixels() as usize;
            let after: Vec<u64> = j.step.after.iter().map(|&a| tickets[a]).collect();
            uisession::again();
            let l = exec.ui_lay(&Job { desc: &m.desc, snap: &m.job.snap, fill: look.then_some(crate::iosgpu::UNWRITTEN), before: s.before.as_deref().filter(|_| look).map(|x| (x, bpp * s.ui.width as usize, stride)),
                after: &after, anew: false, changes: crate::uipool::changes(&m.job.snap), source: None, onto: None, unordered: false, beside: Beside { ta: &m.ta, texels, textures: &given, ..Beside::default() } }).map_err(unsent)?;
            uisession::done(m.job.snap);
            t.lay += cpu_us() - c2;
            t.add(uisession::inside(), true);
            Ok(l)
        };
        if way != Way::Row { for k in 0..jobs.len() { let x = lay(k, &tickets, &mut t)?; tickets.push(x) } }
        let from = Instant::now();
        t.clock[0] = crate::uiclock::now();
        let parts = if way == Way::Three { 3 } else { 1 };
        for k in 0..jobs.len() {
            if way == Way::Row { let x = lay(k, &tickets, &mut t)?; tickets.push(x) }
            // iDroid's cut: the next row begins when the jobs of this one are over.
            if k > 0 && k * parts / jobs.len() != (k - 1) * parts / jobs.len() { exec.ui_wait(tickets[k - 1]).map_err(unsent)?; }
            let c = cpu_us();
            uisession::again();
            exec.ui_kick(tickets[k], None).map_err(unsent)?;
            t.kick += cpu_us() - c;
            t.add(uisession::inside(), false);
        }
        let ends = tickets.iter().map(|&x| { exec.ui_wait(x).map_err(unsent)?; Ok(exec.ui_ends(x).unwrap_or_default()) }).collect::<Result<Vec<_>, Ended>>()?;
        t.all = from.elapsed().as_micros() as u64;
        t.clock[1] = crate::uiclock::now();
        let us = |f: fn(&uisession::Ends) -> u64| ends.iter().map(|x| f(x).saturating_sub(ends[0].returned) / 1000).collect::<Vec<_>>();
        (t.front, t.gpu) = (us(|x| x.ta)[0], us(|x| x.d3).into_iter().max().unwrap_or(0));
        t.line = format!("called {:?} TA {:?} 3D {:?} waits {:?}", us(|x| x.kicked), us(|x| x.ta), us(|x| x.d3), ends.iter().map(|x| x.waits).collect::<Vec<_>>());
        if !look { return Ok(()) }
        for (k, (&x, j)) in tickets.iter().zip(jobs).enumerate() {
            let s = &j.shots[n % j.shots.len()].0;
            let bpp = j.kicker.desc.target.bytes_per_pixel() as usize;
            let (stride, row) = (bpp * j.kicker.desc.row_pixels() as usize, bpp * s.ui.width as usize);
            let ours = exec.ui_picture(x, stride * s.ui.height as usize).map_err(unsent)?;
            let bad = ours.chunks(stride).zip(s.picture.chunks_exact(row)).filter(|(o, v)| o[..row] != **v).count();
            if bad > 0 { return Err((format!("DIFFERENT: job {k} ({}x{} {}): {bad} of {} rows are not the picture that was equal to Vulkan's", s.ui.width, s.ui.height, j.step.kind.shape, s.ui.height), true)) }
        }
        Ok(())
    })();
    if !matches!(&r, Err((_, true))) {
        // What was laid and did not go gives its slot back; what went is waited for.
        if r.is_err() { for &x in &tickets { let _ = exec.ui_kick(x, Some(&|| Err("the round is over".into()))); let _ = exec.ui_wait(x); } }
        tickets.iter().for_each(|&x| exec.ui_release(x));
        exec.ui_look_due();
    }
    exec.ui_fences(was);
    r.map(|()| t)
}

/// How much of the picture is its own: passes and draws, in hundredths.
fn own(jobs: &[Laid]) -> (usize, usize) {
    let of = |f: fn(&Laid) -> usize| 100 * jobs.iter().filter(|j| !j.stands).map(f).sum::<usize>() / jobs.iter().map(f).sum::<usize>().max(1);
    (of(|_| 1), of(|j| j.step.draws))
}

/// The jobs of a picture out of what was kept for each step: a step without any gets the nearest of the others.
fn jobs(kicker: &ReplayKicker, base: &IosBase, steps: &[Step], kept: Vec<Vec<Shot>>) -> Result<Vec<Laid>, String> {
    let near = |k: usize| (0..steps.len()).filter(|&j| !kept[j].is_empty() && steps[j].kind.format == steps[k].kind.format)
        .min_by_key(|&j| (steps[j].area().abs_diff(steps[k].area()), steps[j].draws.abs_diff(steps[k].draws)));
    steps.iter().enumerate().map(|(k, step)| {
        let stands = kept[k].is_empty();
        let from = if stands { near(k).ok_or_else(|| format!("pass {k}: nothing of its format was drawn"))? } else { k };
        let size = (kept[from][0].ui.width, kept[from][0].ui.height);
        let format = uipass::target_format(kept[from][0].ui.format).ok_or("no such target")?;
        let usual = kicker.on(uipass::target_for(size.0, size.1), format);
        let (desc, own) = own_target(&usual.desc, size);
        let (desc, own) = if own && clashes(&desc, base) {
            say!("picture: pass {k}: {}x{} goes into the usual target: one of its own would lie over what every job has", size.0, size.1);
            (usual.desc.clone(), false)
        } else { (desc, own) };
        let mut at = smelt_kmd::import::GUEST_WINDOW.0;
        // A second one of another size would want another target.
        let shots = kept[from].iter().filter(|s| (s.ui.width, s.ui.height) == size).map(|s| { let (o, t) = outside(&s.ui, own, &mut at)?; Ok((s.clone(), o, t)) }).collect::<Result<Vec<_>, String>>()?;
        Ok(Laid { step: step.clone(), stands, kicker: usual.beside(desc), shots, place: None })
    }).collect()
}

/// Each job made so often that its proofs are behind it. One that is never kept is made a few times and left.
fn warm(b: &Bench, jobs: &[Laid]) -> Result<(), String> {
    for j in jobs {
        let mut kept = 0;
        for n in 0..WARM {
            let (s, out, _) = &j.shots[n % j.shots.len()];
            if let Some(p) = &j.place { p.write(n % j.shots.len()) }
            uisession::begin();
            let m = uisession::make_beside(b.base, &j.kicker, b.pipes, &s.ui, b.reload, out)?;
            kept += uisession::steps().is_some_and(|s| s.0.iter().any(|l| l.0 == "kept")) as usize;
            uisession::done(m.job.snap);
            if n >= 8 && kept == 0 { break }
        }
    }
    Ok(())
}

// What our thread keeps: the passes of each step, and the pipelines they need.
thread_local!(static MINE: std::cell::RefCell<(Vec<Vec<Shot>>, std::collections::BTreeSet<usize>)> = std::cell::RefCell::default());

/// [`Worker::pass`] had an equal picture, whole and with every pipeline as it was asked for. `submit`: of the log. With the last one that was wanted the rounds follow, right here.
pub(super) fn equal(w: &mut Worker, t: &super::Taken, ui: &Pass, before: Option<&[u8]>, picture: &[u8], submit: u32) {
    if !on() { return }
    let (place, steps, have, complete) = {
        let mut r = run();
        if !matches!(r.phase, Phase::Gather(_)) { return }
        let place = r.place(&Step::of(&t.plan));
        let complete = r.complete(Instant::now());
        if complete { r.phase = Phase::Done }
        (place, r.steps.clone(), r.have.clone(), complete)
    };
    let (kept, pipes) = MINE.with_borrow_mut(|(kept, pipes)| {
        kept.resize_with(steps.len(), Vec::new);
        if let Some(k) = place {
            kept[k].push(Shot { ui: ui.clone(), before: before.map(<[u8]>::to_vec), picture: picture.to_vec() });
            pipes.extend(&t.pipes);
            let with = |least: usize| have.iter().filter(|&&n| n >= least).count();
            say!("picture: submit {submit} is kept for pass {k}; {} of {} passes have one, {} have two", with(1), steps.len(), with(2));
        }
        if complete { (std::mem::take(kept), std::mem::take(pipes)) } else { Default::default() }
    });
    if !complete { return }
    let (why, fault) = match timed(w, &steps, kept, &pipes) { Ok(why) => (why, false), Err(e) => e };
    say!("picture: over: {why}");
    w.ui.state().end(format!("the picture: {why}"), fault);
}

/// Lays everything out, looks at the pictures, and times the rounds as the screen stands still and moves.
fn timed(w: &mut Worker, steps: &[Step], kept: Vec<Vec<Shot>>, pipes: &std::collections::BTreeSet<usize>) -> Result<String, Ended> {
    let nothing = |e: String| (format!("SAYS NOTHING: {e}"), false);
    // A program that moved since would draw something else.
    for &i in pipes {
        let placed = w.ui.state().prints.get(i).copied().flatten();
        if w.used[i].is_none() || !placed.is_some_and(|p| w.pipes.print(&w.made[i]) == Some(p)) { return Err(nothing(format!("pipeline {i} is not where it was placed"))) }
    }
    let jobs = jobs(&w.kicker, &w.base, steps, kept).map_err(nothing)?;
    let (own, bytes) = (own(&jobs), jobs.iter().flat_map(|j| &j.shots).map(|(s, _, t)| s.picture.len() + t.iter().map(|t| t.bytes.len()).sum::<usize>()).sum::<usize>());
    say!("picture: {} jobs, their own passes {} % and draws {} %, {} with two frames, {} MB of pictures; free {:?} MB", jobs.len(), own.0, own.1, jobs.iter().filter(|j| j.shots.len() > 1).count(), bytes >> 20, free_mb());
    if own.0 < OWN || own.1 < OWN { return Err(nothing(format!("only {} % of the passes and {} % of the draws are the picture's own (at least {OWN})", own.0, own.1))) }
    if free_mb().is_some_and(|f| f < FREE.0 + (bytes >> 20) as u64) { return Err(nothing(format!("{:?} MB free, and {} are wanted besides the pictures", free_mb(), FREE.0))) }
    let b = Bench { base: &w.base, pipes: &w.pipes, reload: w.reload.as_ref() };
    let mut sets = vec![jobs];
    if std::env::var("SMELT_UI_PICTURE_RINGS").is_ok_and(|v| v == "1") {
        let (mut placed, mut why) = (vec![], BTreeMap::<String, usize>::new());
        for (k, j) in sets[0].iter().enumerate() {
            // One that cannot be made so stays with its copies, and is said.
            let made = in_place(j).and_then(|p| p.ok_or_else(|| "a pass without a buffer, or with an empty one".into())).and_then(|p| {
                for (n, (s, out, _)) in p.shots.iter().enumerate() {
                    if let Some(x) = &p.place { x.write(n) }
                    let m = uisession::make_anew(b.base, &p.kicker, b.pipes, &s.ui, b.reload, out)?;
                    uisession::done(m.job.snap);
                }
                Ok(p)
            });
            match made { Ok(p) => placed.push(p), Err(e) => { *why.entry(e).or_default() += 1; placed.push(self::jobs_again(&sets[0][k])) } }
        }
        let n = placed.iter().filter(|j| j.place.is_some()).count();
        say!("picture: bytes in place: {n} of {} jobs, {} KB; not {why:?}", placed.len(), placed.iter().filter_map(|j| j.place.as_ref()).flat_map(|p| &p.bytes[0]).map(|b| b.1.len()).sum::<usize>() >> 10);
        if n == 0 { return Err(nothing("no job reads its bytes in place".into())) }
        if large() { sets.clear() }
        sets.push(placed);
    }
    let all: usize = sets.iter().map(Vec::len).sum();
    for jobs in &sets { warm(&b, jobs).map_err(nothing)?; }
    w.kicker.exec.ui_room(all);
    for jobs in &sets { for n in 0..2 { round(&b, jobs, n, Way::Laid, true)?; } }
    say!("picture: laid out: {all} slots, all pictures of two rounds EQUAL to the ones that were Vulkan's; free {:?} MB", free_mb());
    let (still, moving) = rounds(&b, &sets, Instant::now() + LONG * sets.len() as u32, &quiet, &|| PASSES.load(Relaxed))?;
    // They still draw what they drew.
    for jobs in &sets { round(&b, jobs, 0, Way::Laid, true)?; }
    Ok(format!("DONE: {still} rounds with a still screen, {moving} with a moving one, and all pictures of a last one EQUAL; {} submits of the picture's", sets[0].len() * (still + moving + 3 * sets.len())))
}

/// The same job once more, with its copies.
fn jobs_again(j: &Laid) -> Laid {
    Laid { step: j.step.clone(), stands: j.stands, kicker: j.kicker.beside(j.kicker.desc.clone()), shots: j.shots.clone(), place: None }
}

/// The rounds that are timed: bursts while no pass of iOS's goes by, for the GPU's time, and single ones while they do, for our thread's. Each of `sets`, the same picture in another way, gets as many, turn
/// about. How many counted in all.
fn rounds(b: &Bench, sets: &[Vec<Laid>], until: Instant, quiet: &dyn Fn() -> Duration, passes: &dyn Fn() -> u64) -> Result<(usize, usize), Ended> {
    let (mut n, mut still, mut moving, mut last) = (0, vec![0; sets.len()], vec![0; sets.len()], None::<Instant>);
    let fewest = |v: &[usize]| (0..v.len()).min_by_key(|&i| v[i]).unwrap_or(0);
    let bytes = |j: &[Laid]| if j.iter().any(|j| j.place.is_some()) { " bytes=place" } else { "" };
    while Instant::now() < until && (still.iter().any(|s| *s < STILL) || moving.iter().any(|m| *m < MOVING)) {
        let (i, m) = (fewest(&still), fewest(&moving));
        if still[i] < STILL && quiet() >= QUIET {
            let before = passes();
            for k in 0..BURST {
                // The ways come evenly although some rounds are lost: the next is of the way that is due.
                let way = way(still[i]);
                let t = round(b, &sets[i], n, way, false)?;
                let alone = passes() == before;
                say!("{}{}", said(n, way, if alone { "still" } else { "disturbed" }, k, sets[i].len(), &t), bytes(&sets[i]));
                say!("{}{}", inside(n, &t), bytes(&sets[i]));
                n += 1;
                if !alone { break }
                still[i] += 1;
                if still[i] >= STILL { break }
            }
        } else if moving[m] < MOVING && quiet() < QUIET / 4 && last.is_none_or(|at| at.elapsed() > APART) {
            let t = round(b, &sets[m], n, Way::Row, false)?;
            say!("{}{}", said(n, Way::Row, "moving", 0, sets[m].len(), &t), bytes(&sets[m]));
            say!("{}{}", inside(n, &t), bytes(&sets[m]));
            (n, last) = (n + 1, Some(Instant::now()));
            moving[m] += 1;
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok((still.iter().sum(), moving.iter().sum()))
}

/// A round's line, for `picture.py`.
fn said(n: usize, way: Way, screen: &str, place: usize, jobs: usize, t: &Times) -> String {
    let c = |x: Option<u32>| x.map_or("?".into(), |x| x.to_string());
    format!("picture: round {n} way={way:?} screen={screen} place={place} jobs={jobs} kept={} proofs={} clock={}/{} all={} read-kept={} read-new={} made-kept={} made-new={} lay={} kick={} front={} gpu={}; {}", t.kept, t.proofs, c(t.clock[0]), c(t.clock[1]), t.all,
        t.read[0], t.read[1], t.made[0], t.made[1], t.lay, t.kick, t.front, t.gpu, t.line)
}

/// A line of its own, and no `=`: the reader of the rounds (`picture.py`, frozen) is not to take it for one.
fn inside(n: usize, t: &Times) -> String {
    format!("picture: inside {n}, us: {}", t.inside.iter().map(|(n, ns)| format!("{n} {}", ns / 1000)).collect::<Vec<_>>().join(", ")) + "; by job slot/brought/KB/there/us:"
        + &t.brought.iter().map(|b| format!(" {}/{}/{}/{}/{}", b[0], b[1], b[2] >> 10, b[3], b[4] / 1000)).collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixed, record, start_with};
    use super::*;
    use crate::uipass::tests::recorded;
    use crate::uisession::tests::kicker;
    use crate::uisession::Settings as Slots;

    fn step(shape: &str, size: (u32, u32), draws: usize) -> Step { Step { kind: Kind { shape: shape.into(), format: 80 }, size, draws, after: vec![] } }
    fn went(shape: &str, size: (u32, u32), draws: usize, target: (u64, u32), reads: &[u64]) -> Result<Seen, String> { Ok(Seen { step: step(shape, size, draws), reads: reads.to_vec(), target }) }

    /// A picture goes from one screen to the next, wherever the display's pass comes, and is taken when it came three times and no other more often. One with a pass that is not ours, one that is too long, one
    /// without the display's pass or with two, and what was under way at the start are not it; and two pictures between two of the display's passes are two.
    #[test]
    fn a_picture_is_taken_when_it_came_again() {
        let (now, mut turn) = (Instant::now(), 0u64);
        // `n` passes into the other screen, the first named `first`; the display's comes before pass `at` of them.
        let mut show = |r: &mut Run, n: usize, first: &str, at: &[usize], foreign: bool| {
            turn += 1;
            let to = 1000 + turn % 2;
            for k in 0..n {
                for _ in at.iter().filter(|a| **a == k) {
                    // Wanted only once the picture is taken, and that is at its successor's first pass.
                    let wanted = r.pass(went("display", (780, 1740), 1, (7, 0), &[]), None, true, now);
                    assert_eq!(wanted, r.phase != Phase::Look);
                }
                // The first draws the screen, so does the last.
                let on = k == 0 || k + 1 == n;
                let one = if foreign && k == 0 { Err("ui-depth: no".into()) } else { went(if k == 0 { first } else { "b" }, (780, 100), k, (if on { to } else { k as u64 }, 0), &[]) };
                r.pass(one, on.then_some(to), false, now);
            }
            r.phase == Phase::Look
        };
        let mut r = Run::default();
        assert!(show(&mut r, 9, "a", &[2], false));
        for (n, first, at, foreign) in [(9, "a", &[3][..], false), (9, "x", &[1], false), (9, "a", &[3], true), (40, "a", &[1], false), (9, "a", &[], false), (9, "a", &[2, 5], false), (9, "a", &[8], false)] { assert!(show(&mut r, n, first, at, foreign), "{n} {first}") }
        // The last one has not ended yet.
        assert_eq!((r.pictures, r.steps.len(), r.tally.values().sum::<u32>()), ((6, 1), 0, 2));
        assert!(show(&mut r, 9, "a", &[1], false), "its first pass ends the second");
        assert!(!show(&mut r, 9, "a", &[4], false));
        let kinds: Vec<&str> = r.steps.iter().map(|s| s.kind.shape.as_str()).collect();
        assert_eq!((kinds[0], kinds[8], kinds[9], kinds.len(), r.have.len()), ("a", "b", "display", 10, 10));
        // Large ones alone.
        let mut r = Run { least: LEAST.1, ..Run::default() };
        for _ in 0..8 { assert!(show(&mut r, 9, "a", &[1], false)) }
        for _ in 0..3 { assert!(show(&mut r, 20, "c", &[1], false)) }
        assert!(!show(&mut r, 20, "c", &[1], false) && r.steps.len() == 21);
        // One that comes as often as it must, but another comes more often.
        let mut r = Run::default();
        r.tally.insert(vec![], 9);
        for _ in 0..8 { assert!(show(&mut r, 9, "a", &[1], false)) }
    }

    /// A picture as large as a screen that a pass into a screen reads is a layer: what was cut at it is forgotten, and from then on it ends nothing.
    #[test]
    fn a_layer_is_no_screen() {
        let (mut r, now) = (Run::default(), Instant::now());
        for turn in 0..9u64 {
            let to = 1000 + turn % 2;
            let p = |k: usize, t: u64, reads: &[u64]| went("p", (780, 1740), k, (t, 0), reads);
            for (one, on) in [(p(0, to, &[]), Some(to)), (p(1, 50, &[]), Some(50)), (p(2, to, &[50]), Some(to)), (p(3, 9, &[]), None), (p(4, to, &[9]), Some(to))] { r.pass(one, on, false, now); }
            r.pass(went("display", (780, 1740), 1, (7, 0), &[]), None, true, now);
            if r.phase != Phase::Look { break }
        }
        assert_eq!((r.layers.iter().copied().collect::<Vec<_>>(), r.steps.len()), (vec![50], 6));
    }

    /// Whom a pass waits for: who drew what it reads, or where it draws, or read what it draws over. Another level of the same texture is another target, and a reader of the texture may read any level.
    #[test]
    fn iosses_order_says_who_waits() {
        let p = [went("screen", (780, 1740), 80, (1, 0), &[9]), went("blur", (512, 224), 1, (2, 0), &[1]), went("blur", (256, 112), 1, (2, 1), &[2]), went("alone", (64, 64), 1, (3, 0), &[9]),
            went("screen", (780, 1740), 2, (1, 0), &[2]), went("over", (64, 64), 1, (9, 0), &[])].map(|x| x.unwrap());
        assert_eq!(order(&p).into_iter().map(|s| s.after).collect::<Vec<_>>(), [vec![], vec![0], vec![1], vec![], vec![0, 1, 2], vec![0, 3]]);
    }

    /// Two of each are wanted, then one is enough, then whatever there is; a bar of a little other height or a list a little longer is the same pass, another function or half the size is not.
    #[test]
    fn what_is_wanted_and_for_how_long() {
        let now = Instant::now();
        let s = |sec: u64| now + Duration::from_secs(sec);
        let mut r = Run { phase: Phase::Gather(now), steps: vec![step("a", (390, 102), 135), step("b", (68, 72), 1)], have: vec![0, 0], ..Run::default() };
        let mut near = |r: &mut Run, shape: &str, size, draws, at| r.pass(went(shape, size, draws, (1, 0), &[]), None, false, at);
        assert!(near(&mut r, "a", (390, 98), 150, s(1)) && near(&mut r, "b", (68, 72), 3, s(1)));
        assert!(!near(&mut r, "a", (390, 50), 135, s(1)) && !near(&mut r, "a", (390, 102), 200, s(1)) && !near(&mut r, "c", (390, 102), 135, s(1)) && !near(&mut r, "b", (68, 72), 4, s(1)));
        for k in [0, 0] { assert_eq!(r.place(&step("a", (390, 102), 135)), Some(k)) }
        assert_eq!((r.place(&step("a", (390, 102), 135)), r.place(&step("x", (390, 102), 135))), (None, None));
        assert!(!near(&mut r, "a", (390, 102), 135, s(1)), "there are two");
        assert!(near(&mut r, "a", (390, 102), 135, s(121)), "late: anyone may set it off");
        assert!(!r.complete(s(50)) && r.complete(s(121)));
        assert_eq!(r.place(&step("b", (68, 72), 1)), Some(1));
        assert!(!r.complete(s(44)) && r.complete(s(46)));
        r.place(&step("b", (68, 72), 1));
        assert!(r.complete(s(1)));
        r.phase = Phase::Done;
        assert!(!near(&mut r, "a", (390, 102), 135, s(200)) && !r.complete(s(200)));
    }

    #[test]
    fn small_things() {
        assert_eq!(free_of("MemTotal: 1 kB\nMemAvailable:    2097152 kB\n"), Some(2048));
        assert_eq!(free_of("nothing"), None);
        assert_eq!([short(Some(699), 700), short(Some(700), 700), short(None, 700)], [Some(699), None, None]);
        // Each way twice in six, once in each half.
        let six: Vec<_> = (0..6).map(way).collect();
        for w in [Way::Row, Way::Laid, Way::Three] { assert!(six[..3].contains(&w) && six[3..].contains(&w)) }
        let t = Times { kept: 3, clock: [Some(396), None], gpu: 7, made: [1, 2], ..Times::default() };
        assert!(said(4, Way::Laid, "still", 1, 5, &t).starts_with("picture: round 4 way=Laid screen=still place=1 jobs=5 kept=3 proofs=0 clock=396/? all=0 read-kept=0 read-new=0 made-kept=1 made-new=2 lay=0 kick=0 front=0 gpu=7; "));
    }

    /// Recorded passes as the picture of a run, on a GPU that draws nothing, so that each target holds what it was filled with, or what the pass loads.
    fn passes(most: usize) -> Option<(std::path::PathBuf, IosBase, Pipes, Vec<Step>, Vec<Vec<Shot>>)> {
        let Some((dir, base, pipes, all)) = recorded() else { println!("SKIP: no pm4 or grabs"); return None };
        let mut few: Vec<Pass> = Vec::new();
        for (_, ui) in &all { if !ui.load && ui.format == BGRA8 && few.iter().all(|u| u.draws.len() != ui.draws.len()) { few.push(ui.clone()) } }
        few.truncate(most);
        assert!(few.len() == most, "{}", few.len());
        // Two of another size than the screen's: they get targets of their own.
        for (k, size) in [(1, (68, 72)), (2, (224, 112))] {
            (few[k].width, few[k].height) = size;
            few[k].draws.iter_mut().for_each(|d| d.scissor = Rect { x: 0, y: 0, w: 32, h: 32 });
        }
        let steps = few.iter().enumerate().map(|(k, u)| Step { after: if k == 0 { vec![] } else { vec![k - 1] }, ..step(&format!("p{k}"), (u.width, u.height), u.draws.len()) }).collect();
        let kept = few.into_iter().map(|ui| { let picture = vec![crate::iosgpu::UNWRITTEN; (4 * ui.width * ui.height) as usize]; vec![Shot { ui, before: None, picture }] }).collect();
        Some((dir, base, pipes, steps, kept))
    }

    /// All jobs of a picture go behind each other without the CPU waiting for any but the last, each told whom it comes after; in three groups the CPU waits twice; a job whose picture is another ends
    /// everything. The jobs come out of kept ones once their proofs are over. Small passes have targets of their own size.
    #[test]
    fn a_picture_goes_in_one_row_or_three() {
        const N: usize = 6;
        if !crate::uisession::tests::as_on_the_phone_with("uilive::picture::tests::a_picture_goes_in_one_row_or_three", &[("SMELT_UI_LOOK", "0")]) { return }
        let Some((dir, base, pipes, steps, kept)) = passes(N) else { return };
        let wrong = kept.clone();
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Slots { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        crate::uikeep::ON.set(true);
        let b = Bench { base: &base, pipes: &pipes, reload: None };
        let laid = jobs(&k, &base, &steps, kept).unwrap();
        assert_eq!(own(&laid), (100, 100));
        assert_eq!(laid.iter().map(|j| (j.kicker.desc.target.width, j.kicker.desc.target.height)).filter(|s| *s != TARGET).collect::<Vec<_>>(), [(68, 72), (224, 112)]);
        warm(&b, &laid).unwrap();
        k.exec.ui_room(N);
        round(&b, &laid, 0, Way::Laid, true).unwrap();
        // The log of one round: which kicks and which ends, in their order, and whom each kick waits for.
        let go = |way: Way| {
            let from = { let mut w = w.lock().unwrap(); w.log.clear(); w.kicks.len() };
            let t = round(&b, &laid, 0, way, false).unwrap();
            let mut w = w.lock().unwrap();
            let log: Vec<_> = w.log.iter().filter(|l| l.0 == "kick" || l.0 == "done").map(|l| (l.0, l.1 - from)).collect();
            let after: Vec<Vec<usize>> = w.kicks[from..].iter().map(|k| k.after.iter().map(|a| a.wrapping_sub(from)).collect()).collect();
            w.kicks.iter_mut().for_each(|k| k.memory.clear());
            (t, log, after)
        };
        for way in [Way::Row, Way::Laid] {
            let (t, log, after) = go(way);
            assert_eq!(log, (0..N).map(|k| ("kick", k)).chain((0..N).map(|k| ("done", k))).collect::<Vec<_>>(), "{way:?}");
            assert_eq!(after, (0..N).map(|k| k.checked_sub(1).into_iter().collect()).collect::<Vec<Vec<_>>>(), "{way:?}");
            assert_eq!((t.kept, t.proofs), (N, 0), "{way:?}: {t:?}");
            println!("KIND a picture, {way:?}: {}", said(0, way, "still", 0, N, &t));
            // What the slots have already is not brought again.
            assert!(t.brought.len() == N && t.brought.iter().all(|b| b[1] == 0 && b[2] == 0), "{}", inside(0, &t));
            println!("KIND {}", inside(0, &t));
        }
        let (_, log, after) = go(Way::Three);
        assert_eq!(log, (0..3).flat_map(|g| [("kick", 2 * g), ("kick", 2 * g + 1), ("done", 2 * g), ("done", 2 * g + 1)]).collect::<Vec<_>>());
        assert_eq!(after, [vec![], vec![0], vec![], vec![2], vec![], vec![4]], "what is over needs no waiting");
        // No slot is read back whole in or after a timed round, at its 4th, 8th and 16th job neither: between two groups it would be taken for the price of a cut.
        let read = || crate::uisession::tests::READ_BACK.with(|n| n.get());
        let before = read();
        (0..16).for_each(|_| { go(Way::Three); });
        assert_eq!(read(), before);
        // One byte of one picture.
        let mut wrong = wrong;
        wrong[4][0].picture[7] ^= 1;
        let (why, fault) = round(&b, &jobs(&k, &base, &steps, wrong).unwrap(), 0, Way::Laid, true).unwrap_err();
        assert!(fault && why.starts_with("DIFFERENT: job 4 ") && why.contains(": 1 of "), "{why}");
    }

    /// The same picture with its buffers in memory as iOS's lie in, and then once more with copies: every job is made, kept and laid, its block is mapped once, and it carries fewer bytes; the sets take turns.
    #[test]
    fn a_picture_reads_its_bytes_in_place() {
        const N: usize = 4;
        if !crate::uisession::tests::as_on_the_phone_with("uilive::picture::tests::a_picture_reads_its_bytes_in_place", &[("SMELT_UI_LOOK", "0")]) { return }
        let Some((dir, base, pipes, steps, kept)) = passes(N) else { return };
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Slots { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        crate::uikeep::ON.set(true);
        let b = Bench { base: &base, pipes: &pipes, reload: None };
        let copies = jobs(&k, &base, &steps, kept).unwrap();
        let placed: Vec<Laid> = copies.iter().map(|j| in_place(j).unwrap().unwrap()).collect();
        let sets = [copies, placed];
        for s in &sets { warm(&b, s).unwrap() }
        k.exec.ui_room(2 * N);
        for s in &sets { round(&b, s, 0, Way::Laid, true).unwrap(); }
        for (s, mine) in sets.iter().zip([false, true]) {
            let t = round(&b, s, 0, Way::Row, false).unwrap();
            assert_eq!((t.kept, t.proofs), (N, 0), "{mine}: {t:?}");
            assert!(t.brought.iter().all(|b| b[1] == 0), "{mine}: {}", inside(0, &t));
            // What the GPU finds at a draw's place is what the buffer holds.
            if mine {
                let w = w.lock().unwrap();
                for (j, kick) in s.iter().zip(&w.kicks[w.kicks.len() - N..]) {
                    let p = j.place.as_ref().unwrap();
                    for (at, b) in &p.bytes[0] { assert_eq!(crate::uisession::tests::at(&kick.memory, p.va + *at as u64, b.len()).as_deref(), Some(&b[..])) }
                }
            }
            w.lock().unwrap().kicks.iter_mut().for_each(|k| k.memory.clear());
        }
        let (still, moving) = rounds(&b, &sets, Instant::now() + Duration::from_secs(4), &|| QUIET, &|| 0).unwrap();
        assert!(still > BURST && moving == 0, "{still}");
    }

    /// What laying a picture's kept jobs costs, by its steps, each in the slot it had before: `SMELT_BENCH=seconds`, a release build. Silent otherwise. The GPU's memory is the Mac's own here: how much is
    /// looked at and written tells, not what the phone takes for it.
    #[test]
    fn a_picture_laid_over_and_over() {
        const N: usize = 6;
        let Some(secs) = std::env::var("SMELT_BENCH").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        if !crate::uisession::tests::as_on_the_phone_with("uilive::picture::tests::a_picture_laid_over_and_over", &[("SMELT_UI_LOOK", "0")]) { return }
        let Some((dir, base, pipes, steps, kept)) = passes(N) else { return };
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Slots { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        crate::uikeep::ON.set(true);
        let b = Bench { base: &base, pipes: &pipes, reload: None };
        let laid = jobs(&k, &base, &steps, kept).unwrap();
        warm(&b, &laid).unwrap();
        k.exec.ui_room(N);
        let (until, mut all) = (Instant::now() + Duration::from_secs(secs), BTreeMap::<&str, Vec<u64>>::new());
        while Instant::now() < until {
            let t = round(&b, &laid, 0, Way::Laid, false).unwrap();
            w.lock().unwrap().kicks.clear();
            if t.kept < N || t.proofs > 0 { continue }
            for (n, ns) in t.inside { all.entry(n).or_default().push(ns) }
            all.entry("LAY").or_default().push(1000 * t.lay);
            all.entry("MADE").or_default().push(1000 * t.made[0]);
        }
        println!("KIND BENCH {N} jobs of {:?} draws", steps.iter().map(|s| s.draws).collect::<Vec<_>>());
        for (n, mut v) in all { v.sort(); println!("KIND BENCH {n:14} median {:7.1} us a picture, {} rounds", v[v.len() / 2] as f64 / 1000.0, v.len()) }
    }

    /// Where a target of the pass's own size does not fit beside what every job has, it is the usual one; every size of Settings fits.
    #[test]
    fn no_target_lies_over_what_every_job_has() {
        let Some((dir, base, ..)) = passes(3) else { return };
        let (k, _) = kicker(&dir, &base);
        let own = |size: (u32, u32), format| own_target(&k.on(uipass::target_for(size.0, size.1), format).desc, size);
        use smelt_cmd::desc::Format::{Bgra8, Rgba16f};
        let (d, small) = own((136, 48), Bgra8);
        assert!(small && clashes(&d, &base));
        for size in [(512, 224), (256, 112), (128, 56), (64, 28), (32, 14), (16, 7), (104, 32), (52, 16), (26, 8), (68, 72), (34, 36), (17, 18), (8, 9), (178, 208), (126, 126), (164, 164)] { assert!(!clashes(&own(size, Bgra8).0, &base), "{size:?}") }
        for size in [(390, 102), (390, 48), (390, 614), (92, 20), (42, 46), (280, 12)] { assert!(!clashes(&own(size, Rgba16f).0, &base), "{size:?}") }
    }

    /// A step nobody drew gets the nearest of its format, and is not called the picture's own.
    #[test]
    fn a_pass_that_is_missing_is_stood_in_for() {
        let Some((dir, base, _, steps, mut kept)) = passes(4) else { return };
        let (k, _) = kicker(&dir, &base);
        let draws: usize = steps.iter().map(|s| s.draws).sum();
        kept[1].clear();
        let laid = jobs(&k, &base, &steps, kept).unwrap();
        assert!(laid[1].stands && laid[1].shots[0].0.ui.width == 224 && laid.iter().filter(|j| j.stands).count() == 1);
        assert_eq!(own(&laid), (75, 100 * (draws - steps[1].draws) / draws));
        let mut other = steps.clone();
        other[0].kind.format = RGBA16F;
        assert!(jobs(&k, &base, &other, vec![vec![]; 4]).err().unwrap().contains("nothing of its format"));
    }

    /// Bursts only while no pass goes by; a round into which one came does not count and ends its burst; while they do go by, single ones; and it ends when there are enough.
    #[test]
    fn rounds_are_told_apart_by_what_ios_does() {
        if !crate::uisession::tests::as_on_the_phone_with("uilive::picture::tests::rounds_are_told_apart_by_what_ios_does", &[("SMELT_UI_LOOK", "0")]) { return }
        let Some((dir, base, pipes, steps, kept)) = passes(3) else { return };
        let (k, w) = kicker(&dir, &base);
        crate::uikeep::ON.set(true);
        let b = Bench { base: &base, pipes: &pipes, reload: None };
        let laid = jobs(&k, &base, &steps, kept).unwrap();
        warm(&b, &laid).unwrap();
        k.exec.ui_room(3);
        let kicks = || w.lock().unwrap().kicks.len();
        // Never still, never moving: nothing.
        assert_eq!(rounds(&b, std::slice::from_ref(&laid), Instant::now() + Duration::from_millis(50), &|| QUIET / 2, &|| 0).unwrap(), (0, 0));
        assert_eq!(kicks(), 0);
        let (asked, from) = (std::cell::Cell::new(0u64), kicks());
        // Every fifth round is disturbed.
        let passes = || { asked.set(asked.get() + 1); asked.get() / 6 };
        let (still, moving) = rounds(&b, std::slice::from_ref(&laid), Instant::now() + Duration::from_secs(4), &|| QUIET, &passes).unwrap();
        // As many as the Mac makes in that time, each of three jobs, and one in six or so more that was disturbed.
        assert!(moving == 0 && (5..=STILL).contains(&still), "{still}");
        assert!((3 * still + 1..6 * still).contains(&(kicks() - from)), "the disturbed ones went, too, and do not count: {} kicks, {still} rounds", kicks() - from);
        let from = kicks();
        let (still, moving) = rounds(&b, std::slice::from_ref(&laid), Instant::now() + Duration::from_millis(1300), &|| Duration::ZERO, &|| 0).unwrap();
        assert!(still == 0 && (1..=3).contains(&moving) && kicks() - from == 3 * moving, "{still} {moving}");
    }

    /// The whole way of the library: a picture's passes go by, are drawn by copies, compared, kept, and timed; nothing of iOS's is asked for after that, and the run ends by itself. Without the switch
    /// nothing of it happens.
    #[test]
    fn from_the_first_pass_to_the_last_round() {
        let more = [("SMELT_UI_LOOK", "0"), ("SMELT_UI_KEEP", "1"), ("SMELT_UI_PICTURE", "1")];
        if !crate::uisession::tests::as_on_the_phone_with("uilive::picture::tests::from_the_first_pass_to_the_last_round", &more) { return }
        let (Some((dir, base, ..)), Some((p, found))) = (recorded(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (k, w) = kicker(&dir, &base);
        crate::uikeep::ON.set(true);
        let settings = Settings { most: 500, each: 200, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 0, half: false };
        let (mut exec, ui) = start_with(k, base, found, settings, Pipes::default(), None);
        ui.state().equal_clears = [1, 0];
        // Eighteen passes: the last shows. Each draws a texture of its own.
        let size = |n: u64| if n == 17 { (780, 1740) } else { (64 + 8 * n, 48) };
        // The first draws a screen, this one or the other in turn.
        let mut round = 0;
        let recs: Vec<PassRecord> = (0..18).map(|n| {
            let (w, h) = size(n);
            let mut r = record(&p, w, h, vec![crate::iosgpu::UNWRITTEN; (4 * w * h) as usize]);
            let t = r.textures.remove(&1).unwrap();
            r.colors[0].texture = 100 + n;
            r.textures.insert(100 + n, t);
            r
        }).collect();
        let until = Instant::now() + Duration::from_secs(60);
        let (mut seq, mut copied) = (0, 0);
        while ui.state().over.is_none() {
            assert!(Instant::now() < until, "{:?}", ui.state().counts);
            round += 1;
            for r in &recs {
                let mut r = r.clone();
                if round % 2 == 0 && let Some(t) = r.textures.remove(&100) { r.textures.insert(300, t); r.colors[0].texture = 300 }
                let r = &r;
                seq += 1;
                if !ui.after(seq, r) { continue }
                copied += 1;
                let t = r.textures.get(&r.colors[0].texture).unwrap();
                exec.try_pass(&PassView { record: Some(Arc::new(r.clone())), seq, width: t.width as u32, height: t.height as u32, format: t.pixel_format, bytes_per_pixel: 4 }).unwrap();
                while ui.state().turn != Turn::Idle && ui.state().over.is_none() { std::thread::sleep(Duration::from_millis(2)) }
            }
        }
        let s = ui.state();
        let why = s.over.clone().unwrap();
        println!("KIND the whole way: {why}; {copied} passes copied, {} submits by copies, {} kicks", s.counts.submitted, w.lock().unwrap().kicks.len());
        // How many rounds fit into the test's few seconds is the Mac's business; every job of each, of the two before and of the one behind went to the kernel, and nothing else.
        let still: usize = why.split("DONE: ").nth(1).and_then(|w| w.split(' ').next()?.parse().ok()).unwrap_or_else(|| panic!("{why}"));
        assert!(still > 0 && why.contains("rounds with a still screen, 0 with a moving one") && !s.fault, "{why}");
        assert_eq!((copied, w.lock().unwrap().kicks.len()), (36, 36 + 18 * (still + 3)), "{why}");
        // No turn was asked for in all that.
        assert_eq!((s.counts.different, s.turns.waits.len()), (0, 0));
        drop(s);
        assert!(recs.iter().all(|r| !ui.after(seq + 1, r)));
    }
}
