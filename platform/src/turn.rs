//! Smelt's end of a turn with iOS's own pictures: after a pass Vulkan hands its shared pictures over and waits, Smelt uses them, and
//! says it is done (iDroid's `offload/turn.rs`, `SMELT_SHARED_TURN=1`; why it is so: SHARED-TARGETS.md, "The turn").
//!
//! - [`into`] draws the pass into iOS's own image ([`uishared::into`]). A job that ended after Vulkan had gone on ends Smelt's submits.
//! - [`beside`] draws it from iOS's own textures into memory of Smelt's, and compares with what Vulkan left in iOS's image. While Vulkan
//!   waits nothing can be written over, so a difference is ours. Nothing of iOS's is written.
//! - [`wanted`] says, before a turn is asked for, whether either could use it: a turn that is refused afterwards held Vulkan for nothing.
//! - [`install_probe`] (`SMELT_UI_TURN=end|never`) makes no job at all: it takes each turn and ends it, or never answers.
//!
//! iDroid's own type is behind the feature `turn`: the tree without its patch has none.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use reims_vgpu_vulkan::offload::PassRecord;

use crate::uilive::{No, Plan};
use crate::uipass::{Texture, Ui};
use crate::uishared::{self, End, Look, Maker, Picture, Pictures, Prepared, Turn, TurnEnd};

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
    /// Vulkan goes on; false: it had gone on before, for the limit.
    fn end(&self, end: TurnEnd) -> bool;
}

/// A [`Side`] as `uishared` takes it, which keeps whether our end came in time.
struct Held<'a> {
    side: &'a dyn Side,
    late: AtomicBool,
}

impl<'a> Held<'a> {
    fn new(side: &'a dyn Side) -> Held<'a> {
        Held { side, late: AtomicBool::new(false) }
    }
}

impl Turn for Held<'_> {
    fn vulkan_drew(&self) -> bool {
        self.side.vulkan_drew()
    }
    fn wait(&self, most: Duration) -> Result<(), String> {
        self.side.take(most)
    }
    fn done(&self, end: TurnEnd) {
        if !self.side.end(end) {
            self.late.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether a turn with `rec`'s pictures could be used, before it is asked for: every picture of the pass is in shared memory, and the
/// target is one we have words for. `writes`: for [`into`].
pub fn wanted(rec: &PassRecord, plan: &Plan, writes: bool) -> Result<(), No> {
    let pics = uishared::pictures(rec, plan)?;
    pics.target?;
    if let Some(i) = (0..plan.textures.len()).find(|i| !pics.textures.contains_key(i)) {
        return no("shared-copy", format!("texture {i} is not in shared memory"));
    }
    // Our job clears such a target to a colour of its own, which would stay wherever no draw comes.
    if writes && plan.undefined {
        return no("turn-undefined", "colour 0 is neither loaded nor cleared");
    }
    // By the time we may look, Vulkan has drawn over what the pass loaded.
    if !writes && plan.load {
        return no("turn-load", "what the pass loads is gone once Vulkan drew it");
    }
    Ok(())
}

/// The plan's textures without their texels, for a job that takes them from iOS's memory.
pub fn textures(rec: &PassRecord, plan: &Plan) -> Result<Vec<Texture>, No> {
    plan.textures.iter().map(|&(id, word, swizzle)| {
        let Some(t) = rec.textures.get(&id) else { return no("ui-texture", "not recorded") };
        let Some(p) = Picture::of(t)? else { return no("shared-copy", format!("texture {id} is not in shared memory")) };
        let bytes = Arc::new(vec![0; tight(&p).0 * p.height as usize]);
        Ok(Texture { format: p.format as u32, swizzle, width: p.width, height: p.height, word, bytes })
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

/// [`uishared::into`] in iDroid's turn. `ui`'s textures need no texels ([`textures`]).
pub fn into(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, equal: bool, side: &dyn Side) -> End {
    let held = Held::new(side);
    if let Err(why) = wanted(rec, plan, true) {
        held.done(TurnEnd::Untouched);
        return End::NotDrawn(why);
    }
    let end = uishared::into(m, rec, plan, ui, equal, Some(&held));
    match end {
        End::Drawn if held.late.load(Ordering::Relaxed) => End::Over("our job ended after Vulkan had gone on: iOS's image may hold both".into()),
        end => end,
    }
}

/// `ui` from iOS's textures in place into memory of ours while Vulkan waits, compared with what it left in iOS's image. `submit` as
/// [`uishared::beside`]'s.
pub fn beside(m: &Maker, rec: &Arc<PassRecord>, plan: &Plan, ui: &Ui, look: &Look<'_>, side: &dyn Side,
    submit: &mut dyn FnMut(&Prepared, &Pictures) -> Result<(), No>) -> End {
    /// Whatever happens: we never write here.
    struct Ends<'a>(&'a dyn Side);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.end(TurnEnd::Untouched);
        }
    }
    let _ends = Ends(side);
    let seen = (|| {
        wanted(rec, plan, false)?;
        if !side.vulkan_drew() {
            return no("turn-nothing", "Vulkan did not draw the pass: there is nothing to compare with");
        }
        let pics = uishared::pictures(rec, plan)?;
        side.take(COMES).map_err(|e| No("shared-fence".into(), e))?;
        let blind = || No("turn-look".into(), "the CPU cannot read iOS's memory".into());
        let theirs = texels(&pics.target?, look).ok_or_else(blind)?;
        let mut ui = ui.clone();
        for (i, p) in &pics.textures {
            let t = ui.textures.get_mut(*i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?;
            t.bytes = Arc::new(texels(p, look).ok_or_else(blind)?);
        }
        Ok((theirs, ui))
    })();
    match seen {
        Ok((theirs, ui)) => uishared::beside(m, rec, plan, &ui, &theirs, None, look, submit),
        Err(why) => End::NotDrawn(why),
    }
}

#[cfg(feature = "turn")]
mod idroid {
    use super::*;
    use reims_vgpu_vulkan::offload::{self, Mode, OffloadExecutor, PassView, Pixels, SharedTurn};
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
        fn end(&self, end: TurnEnd) -> bool {
            self.done(match end {
                TurnEnd::Drawn => offload::TurnEnd::Drawn,
                TurnEnd::Untouched => offload::TurnEnd::Untouched,
                TurnEnd::Broken => offload::TurnEnd::Broken,
            })
        }
    }

    /// `SMELT_UI_TURN=end|never`: turns without any job of ours.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Probe {
        /// Takes the pictures, looks at the target with the CPU, and ends the turn.
        End,
        /// Takes them and never answers: the limit's test.
        Never,
    }

    fn probe() -> Option<Probe> {
        match std::env::var("SMELT_UI_TURN").ok().as_deref().map(str::trim) {
            Some("end") => Some(Probe::End),
            Some("never") => Some(Probe::Never),
            _ => None,
        }
    }

    /// Whether this run makes turns alone, in shadow mode.
    pub fn probe_wanted(mode: Mode) -> bool {
        probe().is_some() && mode == Mode::Shadow
    }

    static LEFT: AtomicU32 = AtomicU32::new(0);

    fn asked(_: u64, rec: &PassRecord) -> bool {
        let t = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture));
        t.is_some_and(|t| matches!(Picture::of(t), Ok(Some(_)))) && LEFT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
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
        let ended = turn.done(offload::TurnEnd::Untouched);
        let what = match seen {
            Some((p, Some(b))) => {
                let lit = b.as_chunks::<4>().0.iter().filter(|x| **x != [0; 4]).count();
                format!("{}x{} format {} in rows of {}: the CPU sees {lit} of {} words not zero", p.width, p.height, p.format, p.row, b.len() / 4)
            }
            Some((p, None)) => format!("{}x{} format {}: the CPU cannot read it", p.width, p.height, p.format),
            None => "no picture".into(),
        };
        say!("pass {}: Vulkan came after {came:?}, looked for {:?}, in time: {ended}; {what}", turn.seq(), looked.elapsed());
    }

    /// Installs it in place of every other executor. `SMELT_UI_TURN_MAX` (20): turns in this run.
    pub fn install_probe() {
        let Some(probe) = probe() else { return };
        let most = std::env::var("SMELT_UI_TURN_MAX").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(20);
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
        say!("probe: {probe:?}, {most} turns at most, no job of ours");
        offload::set_turns(asked);
        offload::install(Box::new(Exec(to)));
    }
}
#[cfg(feature = "turn")]
pub use idroid::{install_probe, probe_wanted, Probe};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uishared::tests::{case, kicker, Seen};
    use crate::uishared::Sources;
    use std::cell::{Cell, RefCell};

    /// iDroid's end, saying into the fake kernel's log what it is asked.
    struct Fake {
        drew: bool,
        comes: Result<(), String>,
        in_time: bool,
        seen: Seen,
        ends: RefCell<Vec<TurnEnd>>,
        taken: Cell<bool>,
    }

    impl Side for Fake {
        fn vulkan_drew(&self) -> bool {
            self.drew
        }
        fn take(&self, _: Duration) -> Result<(), String> {
            self.seen.lock().unwrap().order.push("take".into());
            self.taken.set(self.comes.is_ok());
            self.comes.clone()
        }
        fn end(&self, end: TurnEnd) -> bool {
            self.seen.lock().unwrap().order.push(format!("end {end:?}"));
            self.ends.borrow_mut().push(end);
            self.in_time
        }
    }

    fn side(seen: &Seen) -> Fake {
        Fake { drew: true, comes: Ok(()), in_time: true, seen: seen.clone(), ends: Default::default(), taken: Default::default() }
    }

    fn class(e: End) -> String {
        match e { End::NotDrawn(n) => n.0, e => format!("{e:?}") }
    }

    /// Into iOS's image in its turn, from textures whose texels nobody read; and late, which ends our submits.
    #[test]
    fn the_guests_image_is_drawn_into_between_take_and_end() {
        let Some(c) = case(780, 1740, 800) else { return };
        let (rec, plan, mut ui) = c.made();
        ui.textures = textures(&rec, &plan).unwrap();
        assert!(ui.textures.iter().all(|t| t.bytes.iter().all(|&b| b == 0)));
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let s = side(&seen);
        assert_eq!(into(&c.maker(&k), &rec, &plan, &ui, true, &s), End::Drawn);
        assert_eq!(std::mem::take(&mut seen.lock().unwrap().order), ["take", "import 30", "import 40", "kick", "end Drawn"]);
        let s = Fake { in_time: false, ..side(&seen) };
        assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, &s), End::Over(w) if w.contains("gone on")));
        // Vulkan never comes: nothing is imported or submitted, and the turn ends once.
        seen.lock().unwrap().order.clear();
        let s = Fake { comes: Err("the turn has not come".into()), ..side(&seen) };
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &ui, true, &s)), "shared-fence");
        assert_eq!(seen.lock().unwrap().order, ["take", "end Untouched"]);
        // A hang: Broken, and nothing after it.
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), true);
        let s = side(&seen);
        assert!(matches!(into(&c.maker(&k), &rec, &plan, &ui, true, &s), End::Over(_)));
        assert_eq!(*s.ends.borrow(), [TurnEnd::Broken]);
    }

    /// What neither can use is said before a turn is asked for, and by a turn given all the same without waiting for it.
    #[test]
    fn a_turn_nobody_can_use_is_not_asked_for() {
        let Some(mut c) = case(100, 36, 128) else { return };
        let (rec, mut plan, ui) = c.made();
        assert_eq!((wanted(&rec, &plan, true), wanted(&rec, &plan, false)), (Ok(()), Ok(())));
        plan.undefined = true;
        assert_eq!(wanted(&rec, &plan, true).unwrap_err().0, "turn-undefined");
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let s = side(&seen);
        assert_eq!(class(into(&c.maker(&k), &rec, &plan, &ui, true, &s)), "turn-undefined");
        assert_eq!((s.taken.get(), s.ends.borrow().as_slice()), (false, &[TurnEnd::Untouched][..]));
        c.load();
        let (rec, plan, _) = c.made();
        assert_eq!((wanted(&rec, &plan, true), wanted(&rec, &plan, false).unwrap_err().0.as_str()), (Ok(()), "turn-load"));
        c.rec.textures.get_mut(&3).unwrap().shared = None;
        let (rec, plan, _) = c.made();
        assert_eq!(wanted(&rec, &plan, true).unwrap_err().0, "shared-copy");
        assert_eq!(textures(&rec, &plan).unwrap_err().0, "shared-copy");
    }

    /// Beside, under the turn: iOS's target is read and never mapped for the GPU, and Vulkan waits until the pictures are compared.
    #[test]
    fn a_pass_is_compared_with_what_vulkan_left_while_it_waits() {
        let Some(c) = case(100, 36, 128) else { return };
        let (rec, plan, mut ui) = c.made();
        ui.textures = textures(&rec, &plan).unwrap();
        let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
        // The fake kernel draws nothing: our picture is what the target was filled with.
        let looks = RefCell::new(vec![]);
        let look = |fd: i32, size: u64| {
            looks.borrow_mut().push(fd);
            assert!(!seen.lock().unwrap().order.iter().any(|x| x.starts_with("end")), "looked at after the turn");
            Some(vec![if fd == 30 { 0x5a } else { 7 }; size as usize])
        };
        let s = side(&seen);
        let mut asked = 0;
        let end = beside(&c.maker(&k), &rec, &plan, &ui, &look, &s, &mut |_, _| { asked += 1; Ok(()) });
        assert!(matches!(end, End::Compared(d, Sources::Same) if d.pixels == 0), "{end:?}");
        assert_eq!((asked, looks.borrow()[0]), (1, 30));
        assert_eq!(seen.lock().unwrap().order, ["take", "import 40", "kick", "end Untouched"]);
        // Nothing of Vulkan's to compare with, or nothing the CPU sees: no submit.
        for (s, blind, want) in [(Fake { drew: false, ..side(&seen) }, false, "turn-nothing"), (side(&seen), true, "turn-look")] {
            let end = beside(&c.maker(&k), &rec, &plan, &ui, &|fd, n| if blind { None } else { look(fd, n) }, &s, &mut |_, _| panic!());
            assert_eq!(class(end), want);
            assert_eq!(*s.ends.borrow(), [TurnEnd::Untouched]);
        }
        assert_eq!(seen.lock().unwrap().kicks.len(), 1);
    }
}
