//! Smelt's end of a turn with iOS's own pictures: after a pass, or before it in Vulkan's stead, Vulkan hands its shared pictures over and
//! waits, Smelt uses them, and says it is done (iDroid's `offload/turn.rs`, `SMELT_SHARED_TURN=1|instead`; why it is so: SHARED-TARGETS.md,
//! "The turn").
//!
//! - [`into`] draws the pass into iOS's own image ([`uishared::into`]). A job that ended after Vulkan had gone on ends Smelt's submits.
//!   In a turn in Vulkan's stead Vulkan leaves its pass out after our "drawn", and draws it after anything else.
//! - [`beside`] draws it from iOS's own textures into memory of Smelt's, and compares with what Vulkan left in iOS's image. While Vulkan
//!   waits nothing can be written over, so a difference is ours. Nothing of iOS's is written.
//!
//! What the pass's buffers hold is read in the turn: the runtime brings its copies of iOS's pages up to date at the commit alone, and
//! Vulkan comes to the turn only after it (`uilive`'s `take` waits for the command buffer's end instead, which would never come here).
//!
//! - [`wanted`] says, before a turn is asked for, whether either could use it: a turn that is refused afterwards held Vulkan for nothing.
//! - [`install_probe`] (`SMELT_UI_TURN=end|marks|never`) makes no job at all: it takes each turn and ends it, or never answers. In a turn before a
//!   pass, `marks` also has the CPU put the marks of [`uishared::into`] into iOS's image and look for them; Vulkan's part then covers them.
//!
//! iDroid's own type is behind the feature `turn`: the tree without its patch has none.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use reims_vgpu_vulkan::offload::{Late, PassRecord};

use crate::uilive::{No, Plan};
use crate::uipass::{Texture, Ui};
use crate::uishared::{self, Cpu, End, Look, Maker, Picture, Pictures, Prepared, Turn, TurnEnd};

/// The most triangles of a pass that may go into iOS's own image, dry or not. Larger ones were equal beside Vulkan (`uipass::TRIANGLES_MOST`); in iOS's image none
/// was seen yet, and a job that breaks off there is seen on the screen.
const INTO_TRIANGLES: u64 = 1000;

/// `SMELT_UI_INTO_TRIANGLES`: [`INTO_TRIANGLES`], or up to `uipass::TRIANGLES_MOST` for the run that shows one (`SMELT_UI_TURN=dry` first). Anything else is the usual.
fn into_triangles(v: Option<&str>) -> u64 {
    v.and_then(|v| v.trim().parse().ok()).filter(|n| (1..=crate::uipass::TRIANGLES_MOST).contains(n)).unwrap_or(INTO_TRIANGLES)
}

/// The longest wait for Vulkan to come to the turn: its command buffer may not be committed yet.
const COMES: Duration = Duration::from_millis(100);

fn no<T>(class: &str, detail: impl Into<String>) -> Result<T, No> {
    Err(No(class.into(), detail.into()))
}

/// iDroid's end of a turn (`offload::SharedTurn`).
pub trait Side {
    /// Whether Vulkan was given any draw of the pass.
    fn vulkan_drew(&self) -> bool;
    /// Waits for Vulkan and takes the pictures. An error: they are not ours.
    fn take(&self, most: Duration) -> Result<(), String>;
    /// Waits at most so long for the commit of the pass's command buffer: whether the bytes of the buffers it reads are final then. None: nobody tells us, or not in time.
    fn committed(&self, _: Duration) -> Option<bool> {
        None
    }
    /// Whether they are ours still, for long enough to begin a job.
    fn holds(&self) -> Result<(), String>;
    /// Vulkan goes on; false: it had gone on before, for the limit.
    fn end(&self, end: TurnEnd) -> bool;
}

/// A [`Side`] that has the pictures, as `uishared` takes it; it keeps whether our end came in time.
struct Held<'a> {
    side: &'a dyn Side,
    late: AtomicBool,
    since: std::cell::Cell<std::time::Instant>,
    /// Vulkan has come to the turn, and the pictures are ours. Not so while a job is made at the commit ([`early`]).
    taken: std::cell::Cell<bool>,
    /// When it was first asked, right before our first submit. What the hook says it held Vulkan, less the time from here to the end, is what Vulkan waited before we sent anything, whenever it came.
    asked: std::cell::Cell<Option<std::time::Instant>>,
}

impl<'a> Held<'a> {
    fn new(side: &'a dyn Side, taken: bool) -> Held<'a> {
        Held { side, late: AtomicBool::new(false), since: std::cell::Cell::new(std::time::Instant::now()), taken: std::cell::Cell::new(taken), asked: std::cell::Cell::new(None) }
    }
}

/// `SMELT_UI_EARLY=1` (off by default; `2`: `ways`): a job into iOS's own image is made when its command buffer was committed, not when Vulkan has come to the turn, so Vulkan does not wait for the making.
/// SHARED-TARGETS.md, "The making off the one thread, and at the commit".
#[cfg(not(test))]
fn early_wanted() -> bool { crate::ways::EARLY.on() }
#[cfg(test)]
thread_local!(pub(crate) static EARLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(test)]
fn early_wanted() -> bool { EARLY.get() }

// This thread's jobs are not made at the commit any more ([`no_more_early`]).
thread_local!(static EARLY_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// For the rest of the process, whose jobs into iOS's images are all this thread's: a picture that was made ahead was another than one read in place, and nobody knows which of the two read wrong bytes.
pub fn no_more_early() { EARLY_OFF.set(true) }
/// How many jobs were not made at the commit for it.
#[cfg(test)]
pub(crate) static EARLY_STOPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether everything the making looks at is there before Vulkan comes: every picture lies in shared memory. A copy that the turn brings is known only then, where it lies as well as what it holds.
fn all_there(rec: &PassRecord, plan: &Plan) -> bool {
    plan.textures.iter().all(|t| rec.textures.get(&t.0).is_some_and(|t| matches!(Picture::of(t), Ok(Some(_)))))
}

/// Whether every buffer of the pass is known to share no byte with a shared picture. A pass drawn into such a picture counts as writing no buffer, so iDroid's word at the commit, that the
/// bytes are final, does not cover a buffer over the same pages. iDroid says of each buffer whether it is one (`RecBuffer::over_a_surface`, `$PVRSP/landing/diff-d`): only one that is surely
/// none counts, not one of which it is not known. With any other the ways that read a buffer early or in place are refused by this name: `buffer-maybe-picture`. The pass itself is made as ever.
pub fn apart(rec: &PassRecord, plan: &Plan) -> bool {
    let all = plan.buffers.iter().all(|id| rec.buffers.get(id).is_some_and(known_apart));
    if !all { crate::uisession::say("buffer-maybe-picture", 1) }
    all
}
#[cfg(all(not(test), feature = "commit"))]
fn known_apart(b: &reims_vgpu_vulkan::offload::RecBuffer) -> bool { b.over_a_surface() == Some(false) }
#[cfg(all(not(test), not(feature = "commit")))]
fn known_apart(_: &reims_vgpu_vulkan::offload::RecBuffer) -> bool { false }
#[cfg(test)]
thread_local!(pub(crate) static APART: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(test)]
fn known_apart(_: &reims_vgpu_vulkan::offload::RecBuffer) -> bool { APART.get() || all_ahead() }
/// A process of the tests in which every row is laid ahead as far as it can be: iDroid's word on the buffers is that they are apart, and nobody sees Vulkan come before that.
#[cfg(test)]
pub(crate) fn all_ahead() -> bool { std::env::var("SMELT_TEST_ALL_AHEAD").is_ok_and(|v| v == "1") }

impl Turn for Held<'_> {
    fn vulkan_drew(&self) -> bool {
        self.side.vulkan_drew()
    }
    /// The pictures are ours already. Asked before the submit, last right before the kick: is there time for it?
    fn wait(&self, _: Duration) -> Result<(), String> {
        if !self.taken.get() {
            // The job is made; now for the pictures.
            self.side.take(COMES)?;
            self.taken.set(true);
            self.since.set(std::time::Instant::now());
            lap("comes");
        }
        if self.asked.get().is_none() { self.asked.set(Some(std::time::Instant::now())) }
        crate::uisession::say("asked-after-us", self.since.get().elapsed().as_micros() as u64);
        self.side.holds()
    }
    fn done(&self, end: TurnEnd) {
        if let Some(at) = self.asked.get() { crate::uisession::say("asked-to-end-us", at.elapsed().as_micros() as u64) }
        if !self.side.end(end) {
            self.late.store(true, Ordering::Relaxed);
        }
    }
}

/// What a turn is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// [`beside`], after the pass.
    Compare,
    /// [`into`], after the pass: over Vulkan's picture.
    Over,
    /// [`into`], before the pass, which Vulkan then leaves out.
    Instead,
}

/// Whether a turn with `rec`'s pictures could be used, before it is asked for: every picture of the pass is in shared memory, or, where
/// `copies` says that the turn brings one (`SMELT_SHARED_SOURCES=1`), a source we can take a copy of; and the target is one we have words
/// for. A turn in Vulkan's stead brings only copies that were kept: iDroid gives it if it has every one.
pub fn wanted(rec: &PassRecord, plan: &Plan, what: Use, copies: bool) -> Result<(), No> {
    // Nobody has shown yet that what we store again outside its part cannot meet another writer; and our clear would reach there.
    if let Some((w, h)) = plan.part {
        return no("turn-part", format!("renders {w}x{h} of its target"));
    }
    // [`into`] asks this too, right before it draws.
    if what != Use::Compare {
        static MOST: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let most = *MOST.get_or_init(|| into_triangles(std::env::var("SMELT_UI_INTO_TRIANGLES").ok().as_deref()));
        let n = crate::uipass::triangles(&plan.draws);
        if n > most {
            return no("turn-triangles", format!("{n} triangles (at most {most} in iOS's image)"));
        }
    }
    let pics = uishared::pictures(rec, plan)?;
    pics.target?;
    for i in (0..plan.textures.len()).filter(|i| !pics.textures.contains_key(i)) {
        let Some(t) = rec.textures.get(&plan.textures[i].0) else { return no("ui-texture", "not recorded") };
        if !(copies || t.late.is_some()) {
            return no("shared-copy", format!("texture {i} is not in shared memory"));
        }
        let (f, w, h) = (t.pixel_format as u32, t.width as u32, t.height as u32);
        if crate::uipass::texel_bytes(f).is_none() {
            return no("ui-texture-format", format!("{f}"));
        }
        if plan.levels[i] > 1 && let Some(why) = crate::uimips::refusal(f, w, h, plan.levels[i]) {
            return no("ui-mipmaps", why);
        }
    }
    // Our job clears such a target to a colour of its own, which would stay wherever no draw comes.
    if what != Use::Compare && plan.undefined {
        return no("turn-undefined", "colour 0 is neither loaded nor cleared");
    }
    // By the time we may look, Vulkan has drawn over what the pass loaded. To compare, a copy made before the pass will do.
    if plan.load && (what == Use::Over || what == Use::Compare && rec.before.is_none()) {
        return no("turn-load", "what the pass loads is gone once Vulkan drew it");
    }
    Ok(())
}

/// [`wanted`] for a pass with a landing buffer: no picture of iOS's is written, so what matters is the sources and what the buffer holds.
#[cfg(feature = "landing")]
pub fn wanted_landing(rec: &PassRecord, plan: &Plan) -> Result<(), No> {
    wanted_landing_but(rec, plan, &Default::default())
}

/// The same of a pass in a row, some of whose textures the row draws itself ([`uishared::row`]).
#[cfg(feature = "landing")]
pub fn wanted_landing_but(rec: &PassRecord, plan: &Plan, drawn: &std::collections::BTreeMap<usize, usize>) -> Result<(), No> {
    // Neither loaded nor cleared: `uishared::land` clears it.
    if plan.part.is_none() && plan.load && !rec.landing.as_ref().is_some_and(|l| l.loaded) {
        return no("landing-load", "the pass loads, and nothing of it is in the buffer");
    }
    wanted_sources_but(rec, plan, drawn)
}

/// The same but for what a pass loads: in a row the buffer has it by the time the pass is drawn.
#[cfg(feature = "landing")]
pub fn wanted_sources_but(rec: &PassRecord, plan: &Plan, drawn: &std::collections::BTreeMap<usize, usize>) -> Result<(), No> {
    if let Some((w, h)) = plan.part {
        return no("turn-part", format!("renders {w}x{h} of its target"));
    }
    let pics = uishared::pictures_but(rec, plan, drawn)?;
    // In a turn before the pass a copy counts only if it was kept: iDroid gives the turn if it has every one.
    match (0..plan.textures.len()).find(|i| !pics.textures.contains_key(i) && !rec.textures.contains_key(&plan.textures[*i].0)) {
        Some(i) => no("ui-texture", format!("texture {i} is not recorded")),
        None => Ok(()),
    }
}

/// The bytes of the plan's buffers now: in a turn, after the commit that brought them up to date.
/// `there`: without those that stay where they are ([`rings`]).
pub fn buffers(rec: &PassRecord, plan: &Plan, there: bool) -> Result<Vec<Arc<Vec<u8>>>, No> {
    let there = if there { rings(rec, plan) } else { Default::default() };
    let none = Arc::new(Vec::new());
    plan.buffers.iter().enumerate().map(|(i, id)| match rec.buffers.get(id).filter(|_| !there.contains_key(&i)).and_then(|b| b.bytes().filter(|x| x.len() as u64 == b.len)) {
        _ if there.contains_key(&i) => Ok(Arc::clone(&none)),
        Some(b) => Ok(Arc::new(b)),
        None => no("ui-buffer", "the CPU cannot read it"),
    }).collect()
}

/// Which of the plan's buffers the GPU can read where iOS wrote them, by their index: those of which iDroid says where they lie, in a block with room behind them.
pub fn rings(rec: &PassRecord, plan: &Plan) -> std::collections::BTreeMap<usize, crate::uirings::Ring> {
    plan.buffers.iter().enumerate().filter_map(|(i, id)| Some((i, ring(rec.buffers.get(id)?)?))).collect()
}

/// iDroid tells it with the change that the feature `rings` stands for.
#[cfg(feature = "rings")]
fn ring(b: &reims_vgpu_vulkan::offload::RecBuffer) -> Option<crate::uirings::Ring> {
    let p = b.pages()?;
    // SAFETY: iDroid's word (`offload::RecPages`): the block's mapping stays as long as `keep`.
    let block = unsafe { crate::pvrexec::HostRegion::of_block(p.address as *mut u8, usize::try_from(p.length).ok()?, p.block, p.keep.clone()) };
    let ring = crate::uirings::Ring::new(Arc::new(block), p.offset, b.len);
    // Copied as before, and said: most often there is no page behind it in its block ([`crate::uirings::Ring::new`]).
    if ring.is_none() { crate::uisession::say("buffer-no-room-behind", 1) }
    ring
}
#[cfg(not(feature = "rings"))]
fn ring(_: &reims_vgpu_vulkan::offload::RecBuffer) -> Option<crate::uirings::Ring> { None }

/// The plan's textures, in a turn: those in shared memory without their texels, for a job that takes them from there, the others with those of
/// the copy the turn brought.
pub fn textures(rec: &PassRecord, plan: &Plan) -> Result<Vec<Texture>, No> {
    textures_but(rec, plan, &Default::default())
}

/// The same, but nothing of those that an earlier pass of its row drew: `uishared::row` says what they are.
pub fn textures_but(rec: &PassRecord, plan: &Plan, drawn: &std::collections::BTreeMap<usize, usize>) -> Result<Vec<Texture>, No> { textures_as(rec, plan, drawn, false) }

/// `blank`: of a pass that is not drawn, only laid out ([`crate::uishared::row::wants`]). Nobody asked for its copies: one of one level has no texels here, and a stand-in for its memory there; one of several has zeros.
pub fn textures_as(rec: &PassRecord, plan: &Plan, drawn: &std::collections::BTreeMap<usize, usize>, blank: bool) -> Result<Vec<Texture>, No> {
    plan.textures.iter().zip(&plan.levels).enumerate().map(|(i, (&(id, word, swizzle), &levels))| {
        let Some(t) = rec.textures.get(&id) else { return no("ui-texture", "not recorded") };
        if drawn.contains_key(&i) { return Ok(Texture { format: t.pixel_format as u32, swizzle, width: 0, height: 0, word, levels: 1, bytes: Arc::default() }) }
        let Some(p) = Picture::of(t)? else {
            let (format, width, height) = (t.pixel_format as u32, t.width as u32, t.height as u32);
            if blank && levels <= 1 { return Ok(Texture { format, swizzle, width, height, word, levels, bytes: Arc::default() }) }
            let Some(late) = &t.late else { return no("shared-copy", format!("texture {id} is not in shared memory")) };
            let Some(bpp) = crate::uipass::texel_bytes(format) else { return no("ui-texture-format", format!("{format}")) };
            if Picture::of_copy(t, levels).is_some() {
                // Mapped, not read (`uishared::pictures`).
                return Ok(Texture { format, swizzle, width, height, word, levels, bytes: Arc::default() });
            }
            if uishared::is_placed(t, levels) {
                return Ok(Texture { format, swizzle, width, height, word, levels, bytes: Arc::default() });
            }
            let bytes = match levels > 1 {
                _ if blank => Ok(vec![0; (0..levels.max(1)).map(|l| (crate::uimips::extent(width, l) * crate::uimips::extent(height, l) * bpp) as usize).sum()]),
                true => crate::uilive::wait_levels(late, (width, height, levels, bpp), std::time::Instant::now()),
                false => rows_of(late, (width * bpp) as usize, height as usize),
            };
            let bytes = Arc::new(bytes.map_err(|e| No("ui-copy".into(), format!("texture {id}: {e}")))?);
            return Ok(Texture { format, swizzle, width, height, word, levels, bytes });
        };
        // Mapped, not read. Nothing stands in for its texels: a picture of the full size is 5.4 MB, and an allocator that gives a block again fills it with zeros first. A job that were to take them from
        // its own memory after all is refused for their number (`uipass::image`).
        Ok(Texture { format: p.format as u32, swizzle, width: p.width, height: p.height, word, levels: 1, bytes: Arc::default() })
    }).collect()
}

/// The bytes of a picture's texels in a row, and of the row.
fn tight(p: &Picture) -> (usize, usize) {
    let bpp = if p.format == 115 { 8 } else { 4 };
    (p.width as usize * bpp, p.row as usize * bpp)
}

/// `p`'s texels as the CPU sees them now, rows without gaps.
fn texels(p: &Picture, look: &Look<'_>) -> Option<Vec<u8>> {
    let (w, row) = tight(p);
    let all = look(p.fd, p.size)?;
    let rows: Vec<&[u8]> = all.chunks(row).take(p.height as usize).filter_map(|r| r.get(..w)).collect();
    (rows.len() == p.height as usize).then(|| rows.concat())
}

/// The first `rows` rows of a copy that is there, without gaps.
fn rows_of(late: &Late, row: usize, rows: usize) -> Result<Vec<u8>, String> {
    let b = late.wait(Duration::ZERO)?;
    if rows == 0 || b.bytes_per_row < row || b.len < b.bytes_per_row * (rows - 1) + row {
        return Err(format!("{} bytes, rows of {}, for {rows} rows of {row}", b.len, b.bytes_per_row));
    }
    // SAFETY: `len` bytes from `address`, valid and not written while `b` lives (`LateBytes`).
    let all = unsafe { std::slice::from_raw_parts(b.address as *const u8, b.len) };
    if b.bytes_per_row == row {
        return Ok(all[..row * rows].to_vec());
    }
    Ok((0..rows).map(|y| &all[y * b.bytes_per_row..][..row]).collect::<Vec<_>>().concat())
}

/// Makes the pass's description, once Vulkan came to the turn ([`buffers`], [`textures`]).
pub type Make<'a> = dyn FnMut() -> Result<Ui, No> + 'a;

thread_local! {
    static STEPS: std::cell::RefCell<(Option<std::time::Instant>, Vec<(&'static str, u64)>)> = const { std::cell::RefCell::new((None, vec![])) };
}

/// A turn of this thread's begins.
fn begin() {
    STEPS.set((Some(std::time::Instant::now()), vec![]));
    crate::uisession::begin();
    crate::cpu::place_as("smelt-ui", crate::ways::CPU.on());
}

/// The step `name` of this thread's turn ends here.
pub(crate) fn lap(name: &'static str) {
    STEPS.with_borrow_mut(|(last, steps)| {
        let now = std::time::Instant::now();
        // Outside a turn there is nobody to tell.
        if let Some(before) = last {
            steps.push((name, (now - *before).as_micros() as u64));
            *before = now;
            crate::uisession::from_here();
        }
    });
}

/// What `f` does is one step of this thread's turn, whatever steps it has itself.
pub(crate) fn as_one<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    let was = STEPS.take();
    let r = crate::uisession::apart(f);
    STEPS.set(was);
    lap(name);
    r
}

/// Whether that step of this thread's turn is over.
fn lapped(name: &str) -> bool {
    STEPS.with_borrow(|(_, steps)| steps.iter().any(|s| s.0 == name))
}

/// The step in which the bytes that a row was made of ahead are held against those in the buffers, while Vulkan waits: for a test, and no part of what a row holds.
pub(crate) const BYTES_PROVED: &str = "bytes-proved";

/// The steps of this thread's last turn in microseconds, for the log, and how long Vulkan waited: from the end of `comes` to that of `ends`.
pub fn steps() -> (String, u64) {
    let (_, steps) = STEPS.take();
    let at = |name| steps.iter().position(|s| s.0 == name);
    // What only a proof took of it is said by itself.
    let proof: u64 = steps.iter().filter(|s| s.0 == BYTES_PROVED).map(|s| s.1).sum();
    let held: u64 = match (at("comes"), at("ends")) { (Some(a), Some(b)) if a < b => steps[a + 1..=b].iter().map(|s| s.1).sum::<u64>() - proof, _ => 0 };
    let beside = if proof > 0 { format!(", and {proof} more for the proof of the bytes") } else { String::new() };
    let line = format!("steps us: {}; Vulkan waited {held}{beside};{}", steps.iter().map(|(n, us)| format!("{n}={us}")).collect::<Vec<_>>().join(" "), crate::uisession::said());
    (line, held)
}

/// Ends the turn as untouched, whatever happens: for what never writes there, or not yet.
struct Ends<'a>(Option<&'a dyn Side>);
impl Drop for Ends<'_> {
    fn drop(&mut self) {
        if let Some(side) = self.0 {
            side.end(TurnEnd::Untouched);
            lap("ends");
        }
    }
}

/// [`uishared::into_against`] in iDroid's turn, after the pass or in Vulkan's stead. `make`'s textures need no texels ([`textures`]); it writes the log
/// and may refuse, too, as may `submit`.
#[allow(clippy::too_many_arguments)]
pub fn into_against(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, make: &mut Make<'_>, equal: bool, side: &dyn Side, cpu: &dyn Cpu, dry: bool,
    submit: &mut dyn FnMut(&Prepared) -> Result<(), No>, copies: Option<uishared::Copies<'_>>) -> End {
    begin();
    let mut ends = Ends(Some(side));
    let what = if side.vulkan_drew() { Use::Over } else { Use::Instead };
    let ahead = std::cell::Cell::new(false);
    let made = wanted(rec, plan, what, false).and_then(|()| {
        // Not beside a picture Vulkan drew: there is no commit to wait for any more.
        if early_wanted() && what == Use::Instead {
            // Why not, if not, by name.
            let not = if EARLY_OFF.get() { Some("early-off") } else if !all_there(rec, plan) { Some("early-pictures") } else if !apart(rec, plan) { Some("early-maybe-picture") } else {
                let word = side.committed(COMES);
                lap("committed");
                match word { Some(true) => None, Some(false) => Some("early-not-final"), None => Some("early-no-word") }
            };
            if let Some(why) = not { crate::uisession::say(why, 1) }
            #[cfg(test)]
            if not == Some("early-off") { EARLY_STOPS.fetch_add(1, Ordering::Relaxed); }
            ahead.set(not.is_none());
        }
        if ahead.get() {
            crate::uisession::say("made-ahead", 1);
            return Ok(());
        }
        side.take(COMES).map_err(|e| No("shared-fence".into(), e))?;
        lap("comes");
        Ok(())
    }).and_then(|()| { crate::uisession::mark(); make() });
    lap("copies");
    let ui = match made {
        Ok(ui) => ui,
        Err(why) => return End::NotDrawn(why),
    };
    // From here on `uishared` ends it.
    ends.0 = None;
    let held = Held::new(side, !ahead.get());
    let end = uishared::into_against(m, rec, plan, &ui, equal, Some(&held), cpu, dry, submit, copies);
    lap(if lapped("ends") { "tidy" } else { "ends" });
    match end {
        End::Drawn | End::Dry(..) | End::Against(..) if held.late.load(Ordering::Relaxed) => End::Over("our job ended after Vulkan had gone on: iOS's image may hold both".into()),
        End::Against(d, loaded, bytes) => End::Against(d, loaded, uishared::Bytes { ahead: ahead.get(), ..bytes }),
        end => end,
    }
}

/// [`into_against`] without copies.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn into(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, make: &mut Make<'_>, equal: bool, side: &dyn Side, cpu: &dyn Cpu, dry: bool, submit: &mut dyn FnMut(&Prepared) -> Result<(), No>) -> End {
    into_against(m, rec, plan, make, equal, side, cpu, dry, submit, None)
}

/// The turn of a landing: Vulkan is waited for when the pass is first ready for it, not before the buffer is filled.
struct Fresh<'a> {
    held: Held<'a>,
    came: AtomicBool,
}

impl Turn for Fresh<'_> {
    fn vulkan_drew(&self) -> bool {
        self.held.vulkan_drew()
    }
    fn wait(&self, most: Duration) -> Result<(), String> {
        if self.came.swap(true, Ordering::Relaxed) { return self.held.wait(most) }
        self.held.side.take(COMES)?;
        lap("comes");
        crate::uisession::mark();
        Ok(())
    }
    fn came(&self) -> bool {
        if self.came.load(Ordering::Relaxed) { return true }
        #[cfg(test)]
        if all_ahead() { return false }
        // Its shortest look: with no time at all iDroid does not ask the GPU.
        if self.held.side.take(Duration::from_micros(20)).is_err() { return false }
        self.came.store(true, Ordering::Relaxed);
        lap("comes");
        crate::uisession::mark();
        true
    }
    /// Vulkan is not kept waiting for a word that nobody says: once it is there, there is none.
    fn committed(&self, most: Duration) -> Option<bool> {
        const STEP: Duration = Duration::from_millis(2);
        let until = std::time::Instant::now() + most;
        loop {
            let asked = std::time::Instant::now();
            if let Some(word) = self.held.side.committed(STEP) { return Some(word) }
            // One that says no at once has no such word.
            if asked.elapsed() < STEP / 2 || self.came() || std::time::Instant::now() >= until { return None }
        }
    }
    fn done(&self, end: TurnEnd) {
        self.held.done(end)
    }
}

/// [`uishared::land`] in iDroid's turn before a pass whose target is Vulkan's alone.
#[allow(clippy::too_many_arguments)]
pub fn land(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, make: &mut Make<'_>, at: &uishared::Buffer, landing: &crate::uisession::Landing, side: &dyn Side, cpu: &dyn Cpu,
    submit: &mut dyn FnMut(&Prepared) -> Result<(), No>) -> uishared::Landed {
    begin();
    let t = Fresh { held: Held::new(side, true), came: AtomicBool::new(false) };
    match uishared::land(m, rec, plan, make, at, landing, &t, cpu, submit) {
        // What it read may be Vulkan's next picture already.
        uishared::Landed::Drawn { .. } if t.held.late.load(Ordering::Relaxed) => uishared::Landed::NotDrawn(No("landing-late".into(), "our job ended after Vulkan had gone on: its picture says nothing".into())),
        end => end,
    }
}

// No row of this thread's is laid ahead any more.
thread_local!(static ROW_AHEAD_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// How rows' jobs get the levels that a pass reads together: one way for all rows of a process, for their slots were tried so.
pub fn row_levels() -> uishared::row::Levels { if crate::ways::ROW_AHEAD.ever() || uishared::row::gpu_levels_on() { uishared::row::Levels::Beside } else { uishared::row::Levels::Inside } }

/// [`uishared::row::land`] in iDroid's one turn for the whole row. `slots`: those its jobs were tried with. With `SMELT_UI_ROW_AHEAD=1` (off by default; `2`: `ways`) what can be is made before Vulkan comes
/// ([`uishared::row::Ahead`]). `proves`: whether the bytes that pass `k` was made of ahead are held against those there when the row goes; `same` gets the passes that had the same. Once some were others no row is laid ahead any more.
#[allow(clippy::too_many_arguments)]
pub fn land_row(m: &Maker, row: &crate::uirow::Row, passes: &[uishared::row::Pass], places: &[uishared::row::Place], make: &mut dyn FnMut(usize) -> Result<Ui, No>, slots: &[u32], proves: &dyn Fn(usize) -> bool, same: &mut Vec<usize>, side: &dyn Side, cpu: &dyn Cpu,
    submit: &mut dyn FnMut(usize) -> Result<(), No>) -> uishared::row::Landed {
    begin();
    let t = Fresh { held: Held::new(side, true), came: AtomicBool::new(false) };
    let may = |k: usize| apart(passes[k].rec, passes[k].plan);
    let now = |k: usize| buffers(passes[k].rec, passes[k].plan, false);
    let ahead = uishared::row::Ahead { may: &may, slots, proves, now: &now, same: Default::default() };
    let on = crate::ways::ROW_AHEAD.on();
    if on && ROW_AHEAD_OFF.get() { crate::uisession::say("row-ahead-off", 1) }
    let end = uishared::row::land(m, row, passes, places, make, row_levels(), Some(&ahead).filter(|_| on && !ROW_AHEAD_OFF.get() && !EARLY_OFF.get()), &t, cpu, submit);
    *same = ahead.same.take();
    if matches!(&end, uishared::row::Landed::NotDrawn(n) if n.0 == uishared::row::BYTES_CHANGED) { ROW_AHEAD_OFF.set(true) }
    match end {
        uishared::row::Landed::Drawn(_) if t.held.late.load(Ordering::Relaxed) => uishared::row::Landed::NotDrawn(No("landing-late".into(), "our jobs ended after Vulkan had gone on".into())),
        end => end,
    }
}

/// `make`'s pass from iOS's textures in place into memory of ours while Vulkan waits, compared with what it left in iOS's image. `submit` as
/// [`uishared::beside`]'s.
pub fn beside(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, make: &mut Make<'_>, look: &Look<'_>, side: &dyn Side,
    submit: &mut dyn FnMut(&Prepared, &Pictures) -> Result<(), No>) -> End {
    begin();
    let mut ends = Some(Ends(Some(side)));
    let seen = (|| {
        wanted(rec, plan, Use::Compare, false)?;
        if !side.vulkan_drew() {
            return no("turn-nothing", "Vulkan did not draw the pass: there is nothing to compare with");
        }
        let pics = uishared::pictures(rec, plan)?;
        side.take(COMES).map_err(|e| No("shared-fence".into(), e))?;
        lap("comes");
        crate::uisession::mark();
        let blind = || No("turn-look".into(), "the CPU cannot read iOS's memory".into());
        let theirs = texels(&pics.target?, look).ok_or_else(blind)?;
        // Equal to a picture of one colour shows nothing of ours, and an equal turn opens the way into iOS's image.
        if theirs.chunks_exact(4).all(|p| p == &theirs[..4]) {
            return no("turn-blank", "Vulkan's picture has one colour");
        }
        lap("theirs");
        let mut ui = make()?;
        for (i, p) in pics.textures.iter().filter(|x| !x.1.is_copy()) {
            let t = ui.textures.get_mut(*i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?;
            t.bytes = Arc::new(texels(p, look).ok_or_else(blind)?);
        }
        let before = match (plan.load, &rec.before) {
            (true, Some(l)) => Some(rows_of(l, 4 * ui.width as usize, ui.height as usize).map_err(|e| No("ui-copy".into(), e))?),
            _ => None,
        };
        side.holds().map_err(|e| No("shared-fence".into(), e))?;
        lap("copies");
        Ok((theirs, ui, before))
    })();
    match seen {
        Ok((theirs, ui, before)) => {
            let end = uishared::beside(m, rec, plan, &ui, &theirs, before.as_deref(), look, submit, Some(&|| side.holds()), &mut || { drop(ends.take()); crate::uisession::mark_end() });
            lap("compare");
            end
        }
        Err(why) => End::NotDrawn(why),
    }
}

#[cfg(feature = "turn")]
mod idroid {
    use super::*;
    use reims_vgpu_vulkan::offload::{self, Asked, Mode, OffloadExecutor, PassView, Pixels, SharedTurn, TurnKind};
    use std::sync::OnceLock;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Instant;

    macro_rules! say { ($($t:tt)*) => { eprintln!("smelt-hybrid: turn: {}", format_args!($($t)*)) } }

    impl Side for SharedTurn {
        fn vulkan_drew(&self) -> bool {
            SharedTurn::vulkan_drew(self)
        }
        fn take(&self, most: Duration) -> Result<(), String> {
            self.wait(most)
        }
        fn holds(&self) -> Result<(), String> {
            SharedTurn::holds(self)
        }
        #[cfg(feature = "commit")]
        fn committed(&self, most: Duration) -> Option<bool> {
            commits::wait(self.seq(), most)
        }
        fn end(&self, end: TurnEnd) -> bool {
            self.done(match end {
                TurnEnd::Drawn => offload::TurnEnd::Drawn,
                TurnEnd::Untouched => offload::TurnEnd::Untouched,
                TurnEnd::Broken => offload::TurnEnd::Broken,
            })
        }
    }

    /// What iDroid said of the commits (`offload::set_committed`), for the thread that makes the jobs.
    #[cfg(feature = "commit")]
    pub mod commits {
        use super::*;
        use std::collections::BTreeMap;
        use std::sync::{Condvar, Mutex};

        static SAID: Mutex<BTreeMap<u64, bool>> = Mutex::new(BTreeMap::new());
        static NEW: Condvar = Condvar::new();
        /// So many are remembered; a turn is over long before.
        const MOST: usize = 256;

        /// Asks for the word; to be called once, before the first turn.
        pub fn hear() {
            offload::set_committed(told);
        }

        /// The commits told of, final and not: whether the ways that need the word are used at all shows in the log alone.
        static COUNT: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

        /// On iDroid's thread, whose turns wait for it: it only writes down what was said.
        pub(crate) fn told(passes: &[u64], bytes_final: bool) {
            COUNT[usize::from(bytes_final)].fetch_add(1, Ordering::Relaxed);
            let [not, last] = [&COUNT[0], &COUNT[1]].map(|n| n.load(Ordering::Relaxed));
            // Seldom: at the first, the second, the fourth and so on.
            if (not + last).is_power_of_two() { say!("{} commits with turns: the buffers' bytes final at {last}, not at {not}", not + last) }
            let mut said = SAID.lock().unwrap_or_else(|p| p.into_inner());
            said.extend(passes.iter().map(|p| (*p, bytes_final)));
            while said.len() > MOST { said.pop_first(); }
            drop(said);
            NEW.notify_all();
        }

        /// Asked again, it says the same.
        pub fn wait(pass: u64, most: Duration) -> Option<bool> {
            let said = SAID.lock().unwrap_or_else(|p| p.into_inner());
            let (said, _) = NEW.wait_timeout_while(said, most, |s| !s.contains_key(&pass)).unwrap_or_else(|p| p.into_inner());
            said.get(&pass).copied()
        }
    }

    /// Whether a turn after a pass brings copies of what is not shared.
    pub fn copies() -> bool {
        offload::turns().is_some_and(|t| t.sources())
    }

    /// `SMELT_UI_TURN=end|marks|never`: turns without any job of ours.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Probe {
        /// Takes the pictures, looks at the target with the CPU, and ends the turn.
        End,
        /// As `End`, and before a pass it puts marks into the target and looks for them. Nothing else of the probes writes.
        Marks,
        /// Takes them and never answers: the limit's test.
        Never,
    }

    fn probe() -> Option<Probe> {
        match std::env::var("SMELT_UI_TURN").ok().as_deref().map(str::trim) {
            Some("end") => Some(Probe::End),
            Some("marks") => Some(Probe::Marks),
            Some("never") => Some(Probe::Never),
            _ => None,
        }
    }

    /// Whether this run makes turns alone, in shadow mode.
    pub fn probe_wanted(mode: Mode) -> bool {
        probe().is_some() && mode == Mode::Shadow
    }

    static LEFT: AtomicU32 = AtomicU32::new(0);
    /// Passes to let go by first.
    static SKIP: AtomicU32 = AtomicU32::new(0);

    fn take_one(n: &AtomicU32) -> bool {
        n.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
    }

    /// With `SMELT_SHARED_TURN=instead`, turns before the passes: Vulkan's then go behind them, as after any answer but "drawn".
    fn asked(_: u64, rec: &PassRecord, aside: bool) -> Asked {
        static INSTEAD: OnceLock<bool> = OnceLock::new();
        let instead = *INSTEAD.get_or_init(|| std::env::var("SMELT_SHARED_TURN").is_ok_and(|v| v.trim() == "instead"));
        let t = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture));
        let ours = t.is_some_and(|t| matches!(Picture::of(t), Ok(Some(_)))) && aside >= instead
            && !take_one(&SKIP) && take_one(&LEFT);
        ours.then_some(if instead { TurnKind::Instead } else { TurnKind::After })
    }

    /// Hands each pass with a turn to a thread of its own and answers "not mine" at once.
    struct Exec(Sender<Arc<PassRecord>>);

    impl OffloadExecutor for Exec {
        fn try_pass(&mut self, pass: &PassView) -> Result<Option<Pixels>, String> {
            if let Some(rec) = pass.record.as_ref().filter(|r| r.turn.is_some()) {
                let _ = self.0.send(Arc::clone(rec));
            }
            Ok(None)
        }
    }

    fn one(probe: Probe, rec: Arc<PassRecord>) {
        let Some(turn) = rec.turn.clone() else { return };
        let began = Instant::now();
        if let Err(why) = turn.wait(COMES) {
            say!("pass {}: not taken: {why}", turn.seq());
            turn.done(offload::TurnEnd::Untouched);
            return;
        }
        let came = began.elapsed();
        if probe == Probe::Never {
            say!("pass {}: taken after {came:?}, and kept for good", turn.seq());
            std::mem::forget((turn, rec));
            return;
        }
        let t = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture));
        let p = t.and_then(|t| Picture::of(t).ok().flatten());
        let looked = Instant::now();
        let seen = p.map(|p| (p, texels(&p, &uishared::look)));
        // Before a pass what the CPU puts there is gone again behind the turn: the pass clears all of it (one that does not is never set aside), or
        // iDroid puts back what it loads. Whether it stays while nobody draws, and is seen, is what [`uishared::into`] counts on.
        let covered = rec.colors.iter().any(|c| c.index == 0 && (c.load == 1 || c.load == 2)) && rec.level == 0;
        let marks = p.filter(|p| probe == Probe::Marks && turn.kind() == TurnKind::Instead && covered && p.format == 80 && turn.holds().is_ok()).map(|p| {
            let (cpu, at) = (uishared::Phone, uishared::marks(&p));
            let left = || cpu.words(p.fd, p.size, &at).map(|w| w.iter().filter(|w| **w == uishared::MARK).count());
            let before = left();
            let began = Instant::now();
            let put = cpu.mark(p.fd, p.size, &at);
            let (put_us, once) = (began.elapsed().as_micros(), left());
            let look_us = began.elapsed().as_micros() - put_us;
            std::thread::sleep(Duration::from_millis(3));
            format!("; marks: {before:?} from an earlier turn, {} put: {put} in {put_us} us, there at once: {once:?} in {look_us} us, after 3 ms: {:?}", at.len(), left())
        }).unwrap_or_default();
        let ended = turn.done(offload::TurnEnd::Untouched);
        let what = match seen {
            Some((p, Some(b))) => {
                let lit = b.as_chunks::<4>().0.iter().filter(|x| **x != [0; 4]).count();
                format!("{}x{} format {} in rows of {}: the CPU sees {lit} of {} words not zero", p.width, p.height, p.format, p.row, b.len() / 4)
            }
            Some((p, None)) => format!("{}x{} format {}: the CPU cannot read it", p.width, p.height, p.format),
            None => "no picture".into(),
        };
        say!("pass {}: {:?}, Vulkan came after {came:?}, looked for {:?}, in time: {ended}; {what}{marks}", turn.seq(), turn.kind(), looked.elapsed());
    }

    /// Installs it in place of every other executor. `SMELT_UI_TURN_MAX` (20): turns in this run, `SMELT_UI_TURN_FROM` (0): passes that could have one
    /// let go by before the first (the boot's are blank).
    pub fn install_probe() {
        let Some(probe) = probe() else { return };
        let n = |k: &str, usual| std::env::var(k).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(usual);
        let (most, first) = (n("SMELT_UI_TURN_MAX", 20), n("SMELT_UI_TURN_FROM", 0));
        let (to, from): (_, Receiver<Arc<PassRecord>>) = channel();
        let run = move || from.into_iter().for_each(|rec| one(probe, rec));
        if let Err(e) = std::thread::Builder::new().name("smelt-turns".into()).spawn(run) {
            return say!("probe off: no thread ({e})");
        }
        static ONCE: OnceLock<()> = OnceLock::new();
        if ONCE.set(()).is_err() {
            return say!("probe off: installed twice");
        }
        LEFT.store(most, Ordering::Relaxed);
        SKIP.store(first, Ordering::Relaxed);
        say!("probe: {probe:?}, {most} turns at most after {first} passes, no job of ours");
        offload::set_turns(asked);
        offload::install(Box::new(Exec(to)));
    }
}
#[cfg(feature = "commit")]
pub use idroid::commits;
#[cfg(feature = "turn")]
pub use idroid::{copies, install_probe, probe_wanted, Probe};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uishared::tests::{case, kicker, Seen, CPU};
    use crate::uishared::Sources;
    use std::cell::{Cell, RefCell};

    /// iDroid's end, saying into the fake kernel's log what it is asked.
    struct Fake {
        drew: bool,
        comes: Result<(), String>,
        in_time: bool,
        time: Result<(), String>,
        seen: Seen,
        ends: RefCell<Vec<TurnEnd>>,
        taken: Cell<bool>,
        last: Option<bool>,
    }

    impl Side for Fake {
        fn committed(&self, _: Duration) -> Option<bool> {
            self.seen.lock().unwrap().order.push("commit".into());
            self.last
        }
        fn vulkan_drew(&self) -> bool {
            self.drew
        }
        fn take(&self, _: Duration) -> Result<(), String> {
            self.seen.lock().unwrap().order.push("take".into());
            self.taken.set(self.comes.is_ok());
            self.comes.clone()
        }
        fn holds(&self) -> Result<(), String> {
            self.seen.lock().unwrap().order.push("still ours".into());
            self.time.clone()
        }
        fn end(&self, end: TurnEnd) -> bool {
            self.seen.lock().unwrap().order.push(format!("end {end:?}"));
            self.ends.borrow_mut().push(end);
            self.in_time
        }
    }

    fn side(seen: &Seen) -> Fake {
        Fake { drew: true, comes: Ok(()), in_time: true, time: Ok(()), seen: seen.clone(), ends: Default::default(), taken: Default::default(), last: None }
    }

    fn class(e: End) -> String {
        match e { End::NotDrawn(n) => n.0, e => format!("{e:?}") }
    }

    /// Into iOS's image in its turn, from textures whose texels nobody read; what the pass reads is read in the turn, and whether there is time
    /// is asked last. Late, it ends our submits.
    #[test]
    fn the_guests_image_is_drawn_into_between_take_and_end() {
        let Some(c) = case(780, 1740, 800) else { return };
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let make = |seen: &Seen| {
            seen.lock().unwrap().order.push("read".into());
            let ui = Ui { textures: textures(&rec, &plan)?, buffers: buffers(&rec, &plan, false)?, ..ui.clone() };
            assert!(ui.textures.iter().all(|t| t.bytes.is_empty()));
            Ok(ui)
        };
        let s = side(&seen);
        assert_eq!(into(&c.maker(&k), &rec, &plan, &mut || make(&seen), true, &s, &CPU, false, &mut |_| Ok(())), End::Drawn);
        // A session brings the sources first, then the target.
        let (one, two) = if crate::uisession::on() { ("import 40", "import 30") } else { ("import 30", "import 40") };
        assert_eq!(std::mem::take(&mut seen.lock().unwrap().order), ["take", "read", "still ours", one, two, "still ours", "kick", "end Drawn"]);
        let s = Fake { in_time: false, ..side(&seen) };
        assert!(matches!(into(&c.maker(&k), &rec, &plan, &mut || make(&seen), true, &s, &CPU, false, &mut |_| Ok(())), End::Over(w) if w.contains("gone on")));
        // Vulkan never comes, and the time runs out as the job is built: nothing is imported or submitted, and the turn ends once.
        for (s, want) in [(Fake { comes: Err("the turn has not come".into()), ..side(&seen) }, vec!["take", "end Untouched"]),
            (Fake { time: Err("too little of the turn is left".into()), ..side(&seen) }, vec!["take", "read", "still ours", "end Untouched"])] {
            seen.lock().unwrap().order.clear();
            assert_eq!(class(into(&c.maker(&k), &rec, &plan, &mut || make(&seen), true, &s, &CPU, false, &mut |_| Ok(()))), "shared-fence");
            assert_eq!(seen.lock().unwrap().order, want);
        }
        // A shape not yet equal, and a pass that cannot be described: the same.
        seen.lock().unwrap().order.clear();
        let s = side(&seen);
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &mut || make(&seen), false, &s, &CPU, false, &mut |_| Ok(()))), "shared-unproved");
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &mut || no("ui-buffer", ""), true, &s, &CPU, false, &mut |_| Ok(()))), "ui-buffer");
        assert_eq!(*s.ends.borrow(), [TurnEnd::Untouched; 2]);
        // A hang: Broken, and nothing after it.
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), true);
        let s = side(&seen);
        assert!(matches!(into(&c.maker(&k), &rec, &plan, &mut || make(&seen), true, &s, &CPU, false, &mut |_| Ok(())), End::Over(_)));
        assert_eq!(*s.ends.borrow(), [TurnEnd::Broken]);
    }

    /// `SMELT_UI_EARLY`: made at the commit, before Vulkan comes, where the bytes are final then and every picture lies in shared memory; and the pictures are taken before anything is imported or looked at.
    #[test]
    fn a_job_is_made_at_the_commit() {
        let Some(c) = case(780, 1740, 800) else { return };
        let (rec, plan, ui) = c.made();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let make = || {
            seen.lock().unwrap().order.push("read".into());
            Ok(Ui { textures: textures(&rec, &plan)?, buffers: buffers(&rec, &plan, false)?, ..ui.clone() })
        };
        EARLY.set(true);
        APART.set(true);
        let go = |s: &Fake| {
            seen.lock().unwrap().order.clear();
            let end = into(&c.maker(&k), &rec, &plan, &mut || make(), true, s, &CPU, false, &mut |_| Ok(()));
            // As in the log, for who reads it.
            println!("LINE turn: {}", steps().0);
            (end, std::mem::take(&mut seen.lock().unwrap().order))
        };
        let new = |last| Fake { drew: false, last, ..side(&seen) };
        // A session keeps a source mapped, so only the first job imports it; the target every time. Nothing is imported before the pictures were asked for once.
        let starts = |order: &[String], first: &[&str]| {
            assert!(order.iter().position(|o| o.starts_with("import")) > order.iter().position(|o| o == "still ours") && order.contains(&"kick".to_string()), "{order:?}");
            let order: Vec<&str> = order.iter().map(|o| &**o).filter(|o| !o.starts_with("import")).collect();
            let want: Vec<&str> = first.iter().chain(&["still ours", "still ours"]).copied().collect();
            assert_eq!(order[..want.len()], want, "{order:?}")
        };
        let (end, order) = go(&new(Some(true)));
        assert_eq!(end, End::Drawn);
        starts(&order, &["commit", "read", "take"]);
        // Not final, or nobody says so: when Vulkan has come, as ever.
        for last in [Some(false), None] {
            let (end, order) = go(&new(last));
            assert_eq!(end, End::Drawn);
            starts(&order, &["commit", "take", "read"]);
        }
        // A buffer that may lie over a shared picture's pages: as if there were no switch, whatever was said at the commit.
        APART.set(false);
        starts(&go(&new(Some(true))).1, &["take", "read"]);
        assert!(!apart(&rec, &plan));
        APART.set(true);
        // Over Vulkan's picture, and without the switch, nobody asks for the commit.
        starts(&go(&Fake { last: Some(true), ..side(&seen) }).1, &["take", "read"]);
        EARLY.set(false);
        starts(&go(&new(Some(true))).1, &["take", "read"]);
        EARLY.set(true);
        // Made, but Vulkan never comes: nothing is imported or sent, and the turn ends once.
        let s = Fake { comes: Err("the turn has not come".into()), ..new(Some(true)) };
        let (end, order) = go(&s);
        assert_eq!((class(end), order), ("shared-fence".to_string(), ["commit", "read", "take", "end Untouched"].map(String::from).to_vec()));
        assert_eq!(*s.ends.borrow(), [TurnEnd::Untouched]);
        // A picture that comes as a copy is known only at the turn.
        let mut bare = (*rec).clone();
        bare.textures.get_mut(&3).unwrap().shared = None;
        assert!(all_there(&rec, &plan) && !all_there(&bare, &plan));
        EARLY.set(false);
    }

    /// What the proof of a row's bytes takes is said by itself, and is no part of what the row held Vulkan.
    #[test]
    fn a_proof_is_no_part_of_the_hold() {
        begin();
        lap("comes");
        std::thread::sleep(Duration::from_millis(5));
        lap(BYTES_PROVED);
        std::thread::sleep(Duration::from_millis(2));
        lap("ends");
        let (line, held) = steps();
        let proof: u64 = line.split("waited ").nth(1).and_then(|l| l.split(", and ").nth(1)?.split(' ').next()?.parse().ok()).unwrap_or_else(|| panic!("{line}"));
        assert!(proof >= 5000 && held >= 2000 && line.contains(&format!("Vulkan waited {held}, and {proof} more for the proof of the bytes")), "{line}");
        let all: u64 = line.split("steps us: ").nth(1).unwrap().split(';').next().unwrap().split(' ').filter(|s| !s.starts_with("comes")).map(|s| s.split('=').nth(1).unwrap().parse::<u64>().unwrap()).sum();
        assert_eq!(held + proof, all, "{line}");
    }

    /// A row waits for the word at the commit no longer than Vulkan takes to come: then there is none, and the pictures are ours already.
    #[test]
    fn vulkan_does_not_wait_for_a_word_that_nobody_says() {
        /// Vulkan comes at the ask numbered `.0`, if ever, and the word at the one numbered `.1`.
        struct Slow(Cell<u32>, Cell<u32>, Cell<u32>);
        impl Side for Slow {
            fn vulkan_drew(&self) -> bool { false }
            fn committed(&self, most: Duration) -> Option<bool> {
                self.1.set(self.1.get().saturating_sub(1));
                if self.1.get() == 0 { return Some(true) }
                std::thread::sleep(most);
                None
            }
            fn take(&self, _: Duration) -> Result<(), String> {
                self.0.set(self.0.get().saturating_sub(1));
                if self.0.get() > 0 { return Err("not yet".into()) }
                self.2.set(self.2.get() + 1);
                Ok(())
            }
            fn holds(&self) -> Result<(), String> { Ok(()) }
            fn end(&self, _: TurnEnd) -> bool { true }
        }
        // Where something ends the wait the limit is far off, for a Mac that is busy sleeps longer than it is told.
        let (long, far) = (Duration::from_millis(60), Duration::from_secs(20));
        for (comes, word, want, taken, long) in [(3, 99999, None, 1, far), (99999, 4, Some(true), 0, far), (99999, 99999, None, 0, long)] {
            let waits = long < far;
            let side = Slow(comes.into(), word.into(), 0.into());
            let t = Fresh { held: Held::new(&side, true), came: AtomicBool::new(false) };
            let began = std::time::Instant::now();
            assert_eq!((t.committed(long), side.2.get()), (want, taken), "{comes} {word}");
            assert_eq!(began.elapsed() >= long, waits, "{:?}", began.elapsed());
            // It is taken once.
            if taken == 1 { assert!(t.came() && t.wait(long).is_ok() && side.2.get() == 1) }
        }
    }

    /// Into a landing buffer: only a job that ended while the turn was ours has a picture to compare. Late, it is not looked at, and the next one may be sent; a hang is Broken, and nothing is
    /// sent after it.
    #[test]
    fn a_landing_that_ends_late_is_not_compared() {
        use crate::uishared::{Buffer, Landed};
        if !crate::uisession::tests::as_on_the_phone("turn::tests::a_landing_that_ends_late_is_not_compared") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let (rec, plan, ui) = c.made();
        let source = c.rec.textures[&3].shared.unwrap();
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        let at = Buffer { fd: 70, offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false };
        for (in_time, hangs, want, end) in [(true, false, "drawn", TurnEnd::Untouched), (false, false, "landing-late", TurnEnd::Untouched), (true, true, "over", TurnEnd::Broken)] {
            let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (70, size)], hangs);
            let mut buffer = crate::uisession::LandingBuffer::made(70, Arc::new(()));
            let landing = buffer.next().unwrap();
            let s = Fake { drew: false, in_time, ..side(&seen) };
            let got = match land(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), &at, &landing, &s, &CPU, &mut |_| Ok(())) { Landed::Drawn { .. } => "drawn".into(), Landed::NotDrawn(n) => n.0, Landed::Over(_) => "over".to_string() };
            assert_eq!((got.as_str(), s.ends.borrow().as_slice()), (want, &[end][..]));
            drop(landing);
            assert_eq!(buffer.next().is_some(), !hangs, "a job that hangs keeps the buffer");
            println!("KIND a landing's end, in time {in_time}, hangs {hangs}: {got}");
        }
    }

    /// What neither can use is said before a turn is asked for, and by a turn given all the same without waiting for it.
    #[test]
    fn a_turn_nobody_can_use_is_not_asked_for() {
        let Some(mut c) = case(100, 36, 128) else { return };
        let all = |rec: &PassRecord, plan: &Plan| [Use::Compare, Use::Over, Use::Instead].map(|u| wanted(rec, plan, u, false).map_err(|n| n.0).err().unwrap_or_default());
        let (rec, mut plan, ui) = c.made();
        assert_eq!(all(&rec, &plan), ["", "", ""]);
        plan.undefined = true;
        assert_eq!(all(&rec, &plan), ["", "turn-undefined", "turn-undefined"]);
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let s = side(&seen);
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), true, &s, &CPU, false, &mut |_| Ok(()))), "turn-undefined");
        assert_eq!((s.taken.get(), s.ends.borrow().as_slice()), (false, &[TurnEnd::Untouched][..]));
        // A pass that loads: only in Vulkan's stead, or compared with a copy of what it loaded.
        c.load();
        let (rec, plan, ui) = c.made();
        assert_eq!(all(&rec, &plan), ["turn-load", "turn-load", ""]);
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), true, &side(&seen), &CPU, false, &mut |_| Ok(()))), "turn-load");
        assert_eq!(into(&c.maker(&k), &rec, &plan, &mut || Ok(ui.clone()), true, &Fake { drew: false, ..side(&seen) }, &CPU, false, &mut |_| Ok(())), End::Drawn);
        c.rec.before = c.rec.after.clone();
        let (rec, plan, _) = c.made();
        assert_eq!(all(&rec, &plan), ["", "turn-load", ""]);
        let mut bare = (*rec).clone();
        let t = bare.textures.get_mut(&3).unwrap();
        (t.shared, t.late) = (None, None);
        let rec = Arc::new(bare);
        assert_eq!(all(&rec, &plan), ["shared-copy"; 3]);
        assert_eq!(textures(&rec, &plan).unwrap_err().0, "shared-copy");
        // A copy of it to come will do, but not of what we have no words for.
        let with = |rec: &PassRecord, plan: &Plan, u| wanted(rec, plan, u, true).map_err(|n| n.0);
        assert_eq!([Use::Compare, Use::Instead].map(|u| with(&rec, &plan, u).err().unwrap_or_default()), ["", ""]);
        // Over 1000 triangles: beside Vulkan's picture, not in iOS's.
        let mut large = plan.clone();
        let one = crate::uipass::triangles(&large.draws[..1]);
        large.draws.truncate(1);
        for (n, over, into) in [(1000 / one, "turn-load", ""), (1000 / one + 1, "turn-triangles", "turn-triangles")] {
            large.draws[0].instances = n as u32;
            assert_eq!([Use::Compare, Use::Over, Use::Instead].map(|u| with(&rec, &large, u).err().unwrap_or_default()), ["", over, into], "{n} times {one}");
        }
        for (v, n) in [(None, 1000), (Some("3300"), 3300), (Some(" 4000 "), 4000), (Some("4001"), 1000), (Some("0"), 1000), (Some("many"), 1000)] {
            assert_eq!(into_triangles(v), n, "{v:?}");
        }
        let mut other = plan.clone();
        other.levels[0] = 9;
        assert_eq!(with(&rec, &other, Use::Compare).unwrap_err(), "ui-mipmaps");
        let mut other = (*rec).clone();
        other.textures.get_mut(&3).unwrap().pixel_format = 204;
        assert_eq!(with(&other, &plan, Use::Compare).unwrap_err(), "ui-texture-format");
    }

    /// A source that is not in shared memory comes as a copy, ready with the turn: compared beside, and over Vulkan's picture. One that failed
    /// refuses the pass, and Vulkan goes on.
    #[test]
    fn a_source_that_is_not_shared_comes_as_a_copy() {
        let Some(c) = case(100, 36, 128) else { return };
        let ((rec, plan, ui), sizes) = (c.made(), c.sizes());
        let mut rec = (*rec).clone();
        let t = rec.textures.get_mut(&3).unwrap();
        t.shared = None;
        let (w, h) = (t.width as usize, t.height as usize);
        let row = w * crate::uipass::texel_bytes(t.pixel_format as u32).unwrap() as usize;
        let bytes: Arc<Vec<u8>> = Arc::new((0..row * h).map(|i| (i * 7) as u8).collect());
        let late = Late::default();
        t.late = Some(late.clone());
        let rec = Arc::new(rec);
        let (k, seen) = kicker(&c.dir, &c.base, &sizes, false);
        let look = |fd: i32, n: u64| { assert_eq!(fd, 30, "only the target"); let mut b = vec![0x5a; n as usize]; b[20] = 0x5b; Some(b) };
        let mut make = || Ok(Ui { textures: textures(&rec, &plan)?, ..ui.clone() });
        // Recorded and not ready: only an end of the turn's makes it so.
        late.recorded(reims_vgpu_vulkan::offload::LateBytes::new(bytes.as_ptr() as usize, bytes.len(), row, bytes.clone()));
        assert_eq!(class(beside(&c.maker(&k), &rec, &plan, &mut make, &look, &side(&seen), &mut |_, _| panic!())), "ui-copy");
        late.ready();
        assert_eq!(textures(&rec, &plan).unwrap()[0].bytes, bytes);
        seen.lock().unwrap().order.clear();
        let end = beside(&c.maker(&k), &rec, &plan, &mut make, &look, &side(&seen), &mut |_, _| Ok(()));
        assert!(matches!(end, End::Compared(d, Sources::Same, _) if d.pixels == 1), "{end:?}");
        assert_eq!(seen.lock().unwrap().order, ["take", "still ours", "still ours", "kick", "end Untouched"], "nothing is imported");
        assert_eq!(into(&c.maker(&k), &rec, &plan, &mut make, true, &side(&seen), &CPU, false, &mut |_| Ok(())), End::Drawn);
        // In Vulkan's stead, too: then it was kept.
        assert_eq!(into(&c.maker(&k), &rec, &plan, &mut make, true, &Fake { drew: false, ..side(&seen) }, &CPU, false, &mut |_| Ok(())), End::Drawn);
        // In memory we can map it is not read: the memory is mapped once, whole, however many copies lie in it, and the job names the page.
        let dmabuf = |offset, size| reims_vgpu_vulkan::offload::LateDmaBuf { id: 101, fd: 50, offset, size };
        let kept = |offset, size| {
            let late = Late::default();
            late.recorded(reims_vgpu_vulkan::offload::LateBytes::new(bytes.as_ptr() as usize, bytes.len(), row, bytes.clone()).with_dmabuf(Some(dmabuf(offset, size))));
            late.ready();
            let mut rec = (*rec).clone();
            rec.textures.get_mut(&3).unwrap().late = Some(late);
            Arc::new(rec)
        };
        let (k, seen) = kicker(&c.dir, &c.base, &[sizes.clone(), vec![(50, 0x40_0000)]].concat(), false);
        let rec = kept(0x3000, 0x40_0000);
        assert!(textures(&rec, &plan).unwrap()[0].bytes.is_empty());
        let mut make = || Ok(Ui { textures: textures(&rec, &plan)?, ..ui.clone() });
        let end = beside(&c.maker(&k), &rec, &plan, &mut make, &look, &side(&seen), &mut |_, pics| { assert_eq!(pics.textures[&0].offset, 0x3000); Ok(()) });
        assert!(matches!(end, End::Compared(d, Sources::Same, _) if d.pixels == 1), "{end:?}");
        assert_eq!(seen.lock().unwrap().order, ["take", "still ours", "import 50", "still ours", "kick", "end Untouched"]);
        assert_eq!(seen.lock().unwrap().imported.last().unwrap().2, 0x40_0000);
        // A kept copy that iDroid found stale as the turn's commands went: no job, and Vulkan draws.
        let stale = Late::default();
        stale.recorded(reims_vgpu_vulkan::offload::LateBytes::new(bytes.as_ptr() as usize, bytes.len(), row, bytes.clone()).with_dmabuf(Some(dmabuf(0, 0x40_0000))));
        stale.fail("the source changed");
        let mut bad = (*rec).clone();
        bad.textures.get_mut(&3).unwrap().late = Some(stale);
        let bad = Arc::new(bad);
        let s = Fake { drew: false, ..side(&seen) };
        let kicks = seen.lock().unwrap().kicks.len();
        let end = into(&c.maker(&k), &bad, &plan, &mut || Ok(Ui { textures: textures(&bad, &plan)?, ..ui.clone() }), true, &s, &CPU, false, &mut |_| panic!());
        assert_eq!(class(end), "ui-copy");
        assert_eq!((seen.lock().unwrap().kicks.len(), s.ends.borrow().as_slice()), (kicks, &[TurnEnd::Untouched][..]));
        // Not where a page of an address would be missing, or the memory ends: then it is read.
        for (offset, size) in [(0x800, 0x40_0000), (0x3f_f000, 0x40_0000), (0, 0x3f_ffff)] {
            assert_eq!(textures(&kept(offset, size), &plan).unwrap()[0].bytes, bytes, "{offset:#x} {size:#x}");
        }
    }

    /// Beside, under the turn: iOS's target is read and never mapped for the GPU, and Vulkan waits until the pictures are compared. A pass that
    /// loads starts from the copy made before it.
    #[test]
    fn a_pass_is_compared_with_what_vulkan_left_while_it_waits() {
        for load in [false, true] {
            let Some(mut c) = case(100, 36, 128) else { return };
            if load {
                c.load();
                c.rec.before = c.rec.after.clone();
            }
            let (rec, plan, ui) = c.made();
            let mut make = || Ok(Ui { textures: textures(&rec, &plan)?, ..ui.clone() });
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            // The fake kernel draws nothing: our picture is what the target was filled with.
            let looks = RefCell::new(vec![]);
            let look = |fd: i32, size: u64| {
                looks.borrow_mut().push(fd);
                assert!(!seen.lock().unwrap().order.iter().any(|x| x.starts_with("end")), "looked at after the turn");
                let mut b = vec![if fd == 30 { 0x5a } else { 7 }; size as usize];
                if fd == 30 { b[4 * 5] = 0x5b }
                Some(b)
            };
            let s = side(&seen);
            let mut asked = 0;
            let end = beside(&c.maker(&k), &rec, &plan, &mut make, &look, &s, &mut |_, _| { asked += 1; Ok(()) });
            assert!(matches!(end, End::Compared(d, Sources::Same, _) if (d.pixels, d.first) == (1, Some((5, 0)))), "{end:?}");
            assert_eq!((asked, looks.borrow()[0]), (1, 30));
            assert_eq!(seen.lock().unwrap().order, ["take", "still ours", "import 40", "still ours", "kick", "end Untouched"]);
            // Nothing of Vulkan's to compare with, nothing the CPU sees, or one colour alone: no submit.
            let blank = |_: i32, n: u64| Some(vec![0x5a; n as usize]);
            for (s, look, want) in [(Fake { drew: false, ..side(&seen) }, &look as &Look<'_>, "turn-nothing"), (side(&seen), &|_, _| None, "turn-look"), (side(&seen), &blank, "turn-blank")] {
                let end = beside(&c.maker(&k), &rec, &plan, &mut make, look, &s, &mut |_, _| panic!());
                assert_eq!(class(end), want);
                assert_eq!(*s.ends.borrow(), [TurnEnd::Untouched]);
            }
            assert_eq!(seen.lock().unwrap().kicks.len(), 1);
        }
    }
}
