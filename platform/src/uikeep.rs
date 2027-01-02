//! Jobs kept for the next pass like the one they were made for (`SMELT_UI_KEEP=1`, off by default; `2`: `ways`; SHARED-TARGETS.md, "The kept job"). [`Shelf`] has them, `uisession::maker` asks it before it makes a
//! job anew and puts there what it made; [`crate::uipass::Kept`] writes the words that say something else.
//!
//! **Where it runs.** A kept job is the CPU's: it is written into whichever slot of the session is free, as any job is, and is never itself busy. The slot writes what differs from what it holds, and looks
//! only where the job before and this one say that they wrote (`uipool::Changes`). So a kept job brings the list of its making along, and a patch writes nowhere that is not in it: the marked words lie in
//! blocks the making wrote, and what the pass's buffers hold is compared whole in any case. A slot that has this very job of a few patches ago is told less still: where those patches changed a word
//! (`uipool::Since`), and nothing else is looked at.
//!
//! **What says that it is right.** What a patch checks is `Kept`'s rule: a word that is not marked is not written, the pass is made anew. Besides, the first [`PROOFS`] patches of every shape and those at
//! every power of two are held against the job made anew of the same pass, which goes through the whole check: word for word, commands, Desc. One that differs ends the keeping for good in this process, and
//! the job made anew is the one that is used.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;

use crate::uipass::{Checked, Job, Kept, Outside, Pipes, Ui};
use crate::uipool::{self, Changes};

/// The most jobs kept, and bytes in all. run1: 32 shapes catch 80.6 % of iOS's passes, 64 catch 83.9.
const MOST: usize = 32;
const BYTES: usize = 64 << 20;
/// Shapes seen once: only one that comes again is kept, for keeping costs a copy of the job.
const SEEN: usize = 64;
const PROOFS: u64 = 20;

#[cfg(not(test))]
pub fn on() -> bool {
    crate::ways::KEEP.on()
}
#[cfg(test)]
thread_local!(pub(crate) static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(test)]
pub fn on() -> bool { ON.get() }

// Others wait for this thread's job ([`quick`]); and whether the job made last was a kept one.
thread_local!(static QUICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
thread_local!(static SERVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// While it lives a kept job is taken only if this patch needs no proof, and none is kept: a proof makes the job anew as well, and to keep one costs a copy. Whoever says so makes the pass once more when nobody
/// waits ([`crate::uishared::row::land`]), and there both is done.
pub struct Quick(bool);
pub fn quick() -> Quick { Quick(QUICK.replace(true)) }
impl Drop for Quick {
    fn drop(&mut self) { QUICK.set(self.0) }
}
pub(crate) fn is_quick() -> bool { QUICK.get() }
/// Whether this thread's last job was a kept one, patched.
pub fn served() -> bool { SERVED.get() }
pub(crate) fn serves(kept: bool) { SERVED.set(kept) }

struct Item {
    shape: u64,
    /// What the job was asked for.
    asked: Desc,
    kept: Kept,
    desc: Desc,
    ta: Vec<u32>,
    checked: Checked,
    changes: Changes,
    bytes: usize,
    used: u64,
    patches: u64,
    /// Its memory is on its way: what tells it when it comes back ([`Shelf::back`]).
    lent: Option<u64>,
}

/// A finished and checked job (`uisession::Made`); its memory is in `job.snap`. Of a kept one nothing else of `job` is there.
pub struct Lent {
    pub desc: Desc,
    pub job: Job,
    pub checked: Checked,
    /// Its TA command, if not `build::ta(desc)`.
    pub ta: Vec<u32>,
}

#[derive(Default)]
pub struct Counts { pub patched: u64, pub proved: u64, pub kept: u64, pub not: BTreeMap<String, u64> }

#[derive(Default)]
pub struct Shelf {
    items: Vec<Item>,
    seen: Vec<u64>,
    now: u64,
    /// A patched job was not the one made anew.
    pub over: bool,
    pub counts: RefCell<Counts>,
}

/// Which buffers' memory a job is, by where its words lie: the same only while nobody freed or grew one.
fn place(s: &Snapshot) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    s.bufs.iter().for_each(|b| (b.va, b.words.as_ptr() as usize, b.words.len()).hash(&mut h));
    h.finish()
}

/// What two passes must have in common for one's job to be patched into the other's, as far as it is quickly told: `Kept::patch` looks at all of it.
fn shape(asked: &Desc, pipes: &Pipes, ui: &Ui, outside: &Outside) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    (asked.target.width, asked.target.height, asked.layout.image, ui.format, ui.load, ui.undefined, ui.depth.is_some(), outside.own_size, pipes.programs.stamp, crate::uipass::spill_on()).hash(&mut h);
    (ui.buffers.len(), ui.textures.len(), ui.samplers.len()).hash(&mut h);
    // Which buffers are read in place: with such ones and with copied ones it is another layout.
    outside.buffers.keys().for_each(|i| i.hash(&mut h));
    // Two planes have a second entry: a pass with one in another place is laid out otherwise.
    ui.textures.iter().for_each(|t| (t.format == crate::uipass::TWO_PLANES).hash(&mut h));
    ui.pipes.iter().for_each(|p| p.compiled.places.hash(&mut h));
    for (i, d) in ui.draws.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &ui.draws[i]);
        (d.pipe, d.topology, d.index.map(|i| i.1), before.is_none_or(|b| b.scissor != d.scissor), before.is_none_or(|b| b.viewport != d.viewport)).hash(&mut h);
    }
    h.finish()
}

impl Shelf {
    /// The job of `ui` out of a kept one, or None: make it anew. `anew` makes it, for a proof; `taken`: what a job must leave free. An error is `anew`'s, of a pass a patch took.
    pub fn job(&mut self, asked: &Desc, pipes: &Pipes, ui: &Ui, outside: &Outside, taken: &dyn Fn(&Desc) -> Vec<(u64, u64)>, anew: &mut dyn FnMut() -> Result<Lent, String>, done: &mut dyn FnMut(Snapshot)) -> Result<Option<Lent>, String> {
        if self.over { return Ok(None) }
        let shape = shape(asked, pipes, ui, outside);
        let Some(i) = self.items.iter().position(|t| t.shape == shape && t.asked == *asked && t.lent.is_none()) else { return Ok(None) };
        let proof = |n: u64| n <= PROOFS || n.is_power_of_two();
        if is_quick() && proof(self.items[i].patches + 1) { return Ok(None) }
        self.now += 1;
        let t = &mut self.items[i];
        uipool::data_us();
        if let Err(why) = t.kept.patch(pipes, ui, outside, true).and_then(|()| t.kept.apart(&t.desc, &taken(&t.desc))) {
            // Half of it may be written: it is of no more use.
            self.items.swap_remove(i);
            *self.counts.get_mut().not.entry(why.split(": ").take(2).collect::<Vec<_>>().join(": ")).or_default() += 1;
            return Ok(None);
        }
        // Said by itself: a proof makes the same job anew right after, so its line has both times for one pass at one moment.
        crate::uisession::lap("patched");
        crate::uisession::say("patched-data-us", uipool::data_us());
        t.patches += 1;
        t.used = self.now;
        if let Some(s) = &mut t.changes.since { s.patched(uipool::joined(t.kept.changed(), &t.kept.job.snap)) }
        if proof(t.patches) {
            let fresh = anew();
            let differs = match &fresh { Ok(f) => t.differs(f), Err(e) => Some(format!("made anew it is refused: {e}")) };
            if let Some(why) = differs {
                eprintln!("smelt-hybrid: ui: keep: OVER: patch {} of a kept job is not the job made anew: {why}: every job is made anew from now on", t.patches);
                self.items.clear();
                self.over = true;
                return fresh.map(Some);
            }
            if let Ok(f) = fresh { done(f.job.snap) }
            self.counts.get_mut().proved += 1;
        }
        self.counts.get_mut().patched += 1;
        let t = &mut self.items[i];
        let job = t.kept.lend();
        let at = place(&job.snap);
        t.lent = Some(at);
        uipool::lent(&job.snap, t.changes.clone());
        Ok(Some(Lent { desc: t.desc.clone(), job, checked: t.checked, ta: t.ta.clone() }))
    }

    /// A job was made anew: one like it that was seen before is kept from now on. `job.snap` must be the job made last on this thread, or it is not kept: nobody would know what it wrote.
    pub fn learn(&mut self, asked: &Desc, pipes: &Pipes, ui: &Ui, outside: &Outside, made: &Lent) {
        if self.over { return }
        let shape = shape(asked, pipes, ui, outside);
        if self.items.iter().any(|t| t.shape == shape && t.asked == *asked) { return }
        let Some(i) = self.seen.iter().position(|&s| s == shape) else {
            if self.seen.len() >= SEEN { self.seen.remove(0); }
            self.seen.push(shape);
            return;
        };
        let Some(mut changes) = uipool::changes(&made.job.snap) else { *self.counts.get_mut().not.entry("nobody knows what it wrote".into()).or_default() += 1; return };
        changes.wrote = uipool::joined(changes.wrote, &made.job.snap);
        static JOBS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        changes.since = Some(uipool::Since { job: JOBS.fetch_add(1, std::sync::atomic::Ordering::Relaxed), ..Default::default() });
        // On the side: the memory of the job made last stays the next one's.
        let j = &made.job;
        let copy = Job { snap: uipool::copied(|| uipool::copy(&j.snap)), pass: j.pass.clone(), built: j.built.clone(), ours: j.ours.clone(), fixed: j.fixed.clone(), colour0: j.colour0, buffers: j.buffers.clone(), textures: j.textures.clone() };
        let kept = match uipool::copied(|| Kept::new(copy, pipes, ui, outside)) {
            Ok(k) => k,
            Err(why) => { *self.counts.get_mut().not.entry(why).or_default() += 1; self.seen.remove(i); return }
        };
        self.now += 1;
        let bytes = kept.job.snap.bufs.iter().map(|b| 4 * b.words.len()).sum();
        while self.items.len() >= MOST || !self.items.is_empty() && self.items.iter().map(|t| t.bytes).sum::<usize>() + bytes > BYTES {
            let Some(oldest) = (0..self.items.len()).min_by_key(|&i| self.items[i].used) else { break };
            self.items.swap_remove(oldest);
        }
        self.seen.remove(i);
        self.items.push(Item { shape, asked: asked.clone(), kept, desc: made.desc.clone(), ta: made.ta.clone(), checked: made.checked, changes, bytes, used: self.now, patches: 0, lent: None });
        self.counts.get_mut().kept += 1;
    }

    /// The memory of a job that is done with, if it is a kept one's: else it is given back.
    pub fn back(&mut self, s: Snapshot) -> Option<Snapshot> {
        if self.items.iter().all(|t| t.lent.is_none()) { return Some(s) }
        let at = place(&s);
        let Some(t) = self.items.iter_mut().find(|t| t.lent == Some(at)) else { return Some(s) };
        uipool::returned(&s);
        t.kept.job.snap = s;
        t.lent = None;
        None
    }

    /// How it went so far, for the log.
    pub fn line(&self) -> String {
        let c = self.counts.borrow();
        format!("{} jobs patched, {} of them held against one made anew; {} kept so far, {} now, {} KiB; not patched {:?}{}", c.patched, c.proved, c.kept, self.items.len(),
            self.items.iter().map(|t| t.bytes).sum::<usize>() >> 10, c.not, if self.over { "; OVER" } else { "" })
    }
}

impl Item {
    /// Where the kept job is not `f`, made anew of the same pass.
    fn differs(&self, f: &Lent) -> Option<String> {
        let (a, b) = (&self.kept.job, &f.job);
        if a.snap.bufs.len() != b.snap.bufs.len() || a.snap.bufs.iter().zip(&b.snap.bufs).any(|(x, y)| (x.va, x.flags, x.words.len()) != (y.va, y.flags, y.words.len())) { return Some("other buffers".into()) }
        if let Some((x, y)) = a.snap.bufs.iter().zip(&b.snap.bufs).find(|(x, y)| x.words != y.words) {
            let i = x.words.iter().zip(&y.words).position(|(x, y)| x != y).unwrap_or(0);
            return Some(format!("{:#x} is {:08x}, made anew {:08x}", x.va + 4 * i as u64, x.words[i], y.words[i]));
        }
        if a.snap.parts != b.snap.parts || self.ta != f.ta { return Some("the commands".into()) }
        if self.desc != f.desc || self.checked.draws != f.checked.draws { return Some("the Desc".into()) }
        (a.fixed != b.fixed || a.colour0 != b.colour0).then(|| "the pass's own words".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uipass::keep::tests::{Dice, like, outside, roomy};
    use crate::uisession::tests::{at, kicker};
    use crate::uisession::{Beside, Settings, TestMaker};

    /// All of `passes` on their way at once: each in a slot of its own, as a row's are.
    fn all_at_once(k: &crate::iosgpu::ReplayKicker, maker: &mut TestMaker, base: &crate::iosgpu::IosBase, pipes: &Pipes, passes: &[&Ui]) {
        let sent: Vec<u64> = passes.iter().map(|ui| {
            let m = maker.make(base, k, pipes, ui, None, &outside(ui, 0x80_4000_0000)).unwrap();
            let t = k.exec.ui_send(&crate::uisession::Job { desc: &m.desc, snap: &m.job.snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: uipool::changes(&m.job.snap), source: None, onto: None,
                unordered: false, beside: Beside { ta: &m.ta, ..Beside::default() } }).unwrap();
            maker.done(m.job.snap);
            t
        }).collect();
        for t in sent { k.exec.ui_wait(t).unwrap(); k.exec.ui_release(t) }
    }

    /// Passes in the order a screen has them, each again and again with other places, bytes, textures, counts, scissors and viewports, some of them out of kept jobs and some not, through the same two
    /// slots: at every kick the GPU's memory is that of the job made anew of the same pass, in every word, and a kept job passes the whole check. The slots go by what the jobs say that they wrote, to the end.
    #[test]
    fn kept_jobs_go_through_the_slots_as_those_made_anew() { through(2) }

    /// The same with a slot for every pass: a job comes back to where it was, a few patches later, and only what those changed is looked at.
    #[test]
    fn kept_jobs_come_back_to_their_slots_as_those_made_anew() { through(8) }

    fn through(slots: usize) {
        let Some((dir, base, mut pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        ON.set(true);
        crate::uisession::SINCE.set(0);
        let (k, w) = kicker(&dir, &base);
        // One with a texture of two planes, as iOS's largest have, of as many draws as no other.
        let mut planes = passes.iter().map(|p| &p.1).filter(|u| u.format == crate::uipass::BGRA8 && crate::uipass::tests::sampled(u).is_some()).max_by_key(|u| u.draws.len()).unwrap().clone();
        let ti = crate::uipass::tests::sampled(&planes).unwrap();
        crate::uipass::tests::for_two_planes(&mut pipes, &mut planes, ti);
        planes.textures[ti] = crate::uipass::tests::two_planes(planes.textures[ti].word, 300, 211, 5);
        k.exec.ui_with(Settings { slots, tails: true, look: false, append: false, timelines: false, fences: false });
        let (mut maker, mut other) = (TestMaker::new(&base), TestMaker::new(&base));
        k.exec.ui_rest(maker.rest.clone());
        // Six passes of another number of draws each; the last comes twice alone.
        let mut few: Vec<&Ui> = vec![&planes];
        for ui in passes.iter().map(|p| &p.1).filter(|u| (u.load, u.format) == (planes.load, planes.format)) { if few.iter().all(|u| u.draws.len() != ui.draws.len() && (u.load, u.format) == (ui.load, ui.format)) && ui.format == crate::uipass::BGRA8 { few.push(ui) } }
        few.truncate(6);
        assert!(few.len() > 2);
        if slots > 2 { all_at_once(&k, &mut maker, &base, &pipes, &few) }
        let (mut dice, mut n) = (Dice(0x1234_5678_9abc_def1), 0);
        for round in 0..40u64 {
            for (i, ui) in few.iter().enumerate() {
                if i + 1 == few.len() && round > 1 { continue }
                let l = like(ui, dice.of(512), &mut dice);
                let o = outside(&l, 0x80_4000_0000 + (dice.of(16) << 16));
                // As with `=2` (`ways`): this job with the switch and that one without, in one slot and one maker.
                ON.set(dice.of(6) != 0);
                uipool::FAST.set(Some(dice.of(2) == 0));
                let what = format!("round {round}, pass {i}");
                let m = match maker.make(&base, &k, &pipes, &l, None, &o) { Ok(m) => m, Err(e) => { assert!(uipool::copied(|| other.anew(&base, &k, &pipes, &l, None, &o)).is_err(), "{what}: {e}"); continue } };
                let f = uipool::copied(|| other.anew(&base, &k, &pipes, &l, None, &o)).unwrap();
                assert!(m.job.snap.parts == f.job.snap.parts && m.desc == f.desc && m.ta == f.ta, "{what}: commands");
                let taken: Vec<_> = crate::pvrexec::reserved(&m.desc).into_iter().chain(maker.rest.iter().map(|b| (b.va, 4 * b.words.len() as u64))).collect();
                crate::uipass::check_beside(maker.base(), &m.job.snap, &f.job, &l, &pipes, &m.desc, &taken, &o).unwrap_or_else(|e| panic!("{what}: {e}"));
                assert!(uipool::changes(&m.job.snap).is_some(), "{what}: nobody knows what it wrote");
                // Patched, and not sent: the slot is one patch more behind.
                if slots > 2 && dice.of(4) == 0 { maker.done(m.job.snap); continue }
                k.exec.run_ui_beside(&m.desc, &m.job.snap, Some(0x5a), None, Beside { ta: &m.ta, ..Beside::default() }).unwrap();
                {
                    let w = w.lock().unwrap();
                    let kick = w.kicks.last().unwrap();
                    for b in &f.job.snap.bufs {
                        let there = at(&kick.memory, b.va, 4 * b.words.len()).unwrap_or_else(|| panic!("{what}: {:#x} is not mapped", b.va));
                        if let Some(i) = b.words.iter().flat_map(|w| w.to_le_bytes()).zip(&there).position(|(a, b)| a != *b) { panic!("{what}: {:#x} is not in the slot as it is in the job made anew", b.va + i as u64) }
                    }
                }
                // It is done and looked at; every kick of the run would fill the memory.
                w.lock().unwrap().kicks.iter_mut().for_each(|k| k.memory.clear());
                maker.done(m.job.snap);
                n += 1;
            }
        }
        let c = maker.shelf.counts.borrow();
        println!("KEEP {n} jobs through {slots} slots; {}", maker.shelf.line());
        assert!(!maker.shelf.over && c.patched > 100 && c.patched > c.proved, "{}", maker.shelf.line());
        let (trusted, most) = k.exec.ui_trusted();
        assert!(trusted && most > if slots > 2 { 16 } else { 40 }, "{most} jobs in a slot: a job was not where it said");
        let short = crate::uisession::SINCE.take();
        println!("KEEP {short} of them laid by what the last patches changed");
        assert!(slots == 2 || short > 50, "{short}");
        ON.set(false);
        uipool::FAST.set(None);
    }

    /// With several slots a kept job goes back into the one that had it last, in whatever order the passes come; so a row's jobs are not written into each other's memory every time.
    #[test]
    fn a_kept_job_goes_where_it_was_last() {
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        ON.set(true);
        let (k, _w) = kicker(&dir, &base);
        k.exec.ui_with(Settings { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        let mut maker = TestMaker::new(&base);
        k.exec.ui_rest(maker.rest.clone());
        let a = &passes.iter().find(|p| p.1.format == crate::uipass::BGRA8 && p.1.draws.len() > 1).unwrap().1;
        let b = &passes.iter().find(|p| (p.1.format, p.1.load) == (a.format, a.load) && p.1.draws.len() != a.draws.len()).unwrap().1;
        let o = [a, b].map(|ui| outside(ui, 0x80_4000_0000));
        for _ in 0..3 { for (ui, o) in [a, b].iter().zip(&o) { let m = maker.make(&base, &k, &pipes, ui, None, o).unwrap(); maker.done(m.job.snap); } }
        assert_eq!(maker.shelf.items.len(), 2);
        let mut said = String::new();
        // The job of pass `i`: its number, and the slot it is in.
        let mut send = |i: usize| {
            crate::uisession::begin();
            let m = maker.make(&base, &k, &pipes, [a, b][i], None, &o[i]).unwrap();
            let t = k.exec.ui_send(&crate::uisession::Job { desc: &m.desc, snap: &m.job.snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: uipool::changes(&m.job.snap), source: None, onto: None,
                unordered: false, beside: Beside { ta: &m.ta, ..Beside::default() } }).unwrap();
            maker.done(m.job.snap);
            // Behind the steps' times, of which one is called slot too.
            let line = crate::uisession::said();
            println!("LINE turn: steps us: buffers=0; Vulkan waited 0;{line}");
            let line = line.split_once(';').unwrap().1.to_string();
            let of = |name: &str| line.split_once(name).and_then(|x| x.1.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or_else(|| panic!("{line}"));
            said += &format!(" pass {i} slot {} wrote {};", of(" slot="), of(" wrote-bytes="));
            (t, of(" slot="))
        };
        // Both at once: two slots.
        let first = [send(0), send(1)];
        assert_ne!(first[0].1, first[1].1);
        for (t, _) in first { k.exec.ui_wait(t).unwrap(); k.exec.ui_release(t) }
        for i in [1, 0, 0, 1, 0, 1, 1] {
            let (t, slot) = send(i);
            assert_eq!(slot, first[i].1, "pass {i}");
            k.exec.ui_wait(t).unwrap();
            k.exec.ui_release(t);
        }
        println!("KEEP where:{said}");
        ON.set(false);
    }

    /// `SMELT_BENCH`, seconds: kept jobs in turn through slots of their own, laid by what the last patches changed and by what they say they wrote.
    #[cfg(feature = "timing")]
    #[test]
    fn kept_jobs_laid_over_and_over() {
        let Some(secs) = std::env::var("SMELT_BENCH").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        ON.set(true);
        uipool::FAST.set(Some(true));
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Settings { slots: 4, tails: true, look: false, append: false, timelines: false, fences: false });
        let (mut maker, mut dice) = (TestMaker::new(&base), Dice(7));
        k.exec.ui_rest(maker.rest.clone());
        // Two recorded passes that are each other's like, as iOS drew them; where there is none, `like`'s with everything in other places and other bytes, which is more than iOS changes.
        let real = std::env::var("SMELT_BENCH_LIKE").is_err();
        let mut two: Vec<[Ui; 2]> = vec![];
        for (a, (_, ui)) in passes.iter().enumerate() {
            if ui.draws.len() < 4 || two.len() == 4 || two.first().is_some_and(|t| (t[0].load, t[0].format) != (ui.load, ui.format)) || two.iter().any(|t| t[0].draws.len() == ui.draws.len()) { continue }
            let o = outside(ui, 0x80_4000_0000);
            let other = if real {
                passes[a + 1..].iter().map(|p| &p.1).find(|u| u.draws.len() == ui.draws.len() && crate::uipass::build_beside(&base, &pipes, ui, None, &o).and_then(|j| Kept::new(j, &pipes, ui, &o)).and_then(|mut k| k.patch(&pipes, u, &outside(u, 0x80_4000_0000), true)).is_ok()).cloned()
            } else { Some(like(ui, 124, &mut dice)) };
            if let Some(u) = other { two.push([ui.clone(), u]) }
        }
        assert!(!two.is_empty());
        for t in &two {
            let (all, other) = t[0].buffers.iter().zip(&t[1].buffers).fold((0, 0), |(n, d), (a, b)| (n + a.len(), d + a.chunks(256).zip(b.chunks(256)).filter(|(a, b)| a != b).count() * 256));
            println!("BENCH a pass of {} draws: {all} bytes of buffers, {other} in pieces that differ", t[0].draws.len());
        }
        let few: Vec<&Ui> = two.iter().map(|t| &t[0]).collect();
        all_at_once(&k, &mut maker, &base, &pipes, &few);
        let (until, mut laps, mut n) = (std::time::Instant::now() + std::time::Duration::from_secs(secs), BTreeMap::<(bool, &str), Vec<u64>>::new(), 0usize);
        while std::time::Instant::now() < until {
            n += 1;
            for t in &two {
                let ui = Ui { buffers: t[n % 2].buffers.iter().map(|b| std::sync::Arc::new(b.to_vec())).collect(), ..t[n % 2].clone() };
                let o = outside(&ui, 0x80_4000_0000);
                crate::uisession::begin();
                let m = maker.make(&base, &k, &pipes, &ui, None, &o).unwrap();
                // Sixteen rounds the one way and sixteen the other.
                let short = n / 16 % 2 == 0;
                let mut changes = uipool::changes(&m.job.snap);
                if !short { changes.as_mut().unwrap().since = None }
                let t = k.exec.ui_send(&crate::uisession::Job { desc: &m.desc, snap: &m.job.snap, fill: None, before: None, after: &[], anew: false, changes, source: None, onto: None, unordered: false, beside: Beside { ta: &m.ta, ..Beside::default() } }).unwrap();
                maker.done(m.job.snap);
                if n > 64 && n % 16 > 1 { for (name, ns) in crate::uisession::inside().0 { laps.entry((short, name)).or_default().push(ns) } }
                k.exec.ui_wait(t).unwrap();
                k.exec.ui_release(t);
                w.lock().unwrap().kicks.clear();
            }
        }
        println!("BENCH {} passes of {:?} draws", two.len(), few.iter().map(|u| u.draws.len()).collect::<Vec<_>>());
        for ((short, name), mut v) in laps { v.sort(); println!("BENCH {} {name:14} median {:7.1} us, 90 % {:7.1}, {} times", if short { "short" } else { "as it was" }, v[v.len() / 2] as f64 / 1000.0, v[v.len() * 9 / 10] as f64 / 1000.0, v.len()) }
        ON.set(false);
        uipool::FAST.set(None);
    }

    /// A kept job in which a word is wrong that no patch writes: the first patch finds it, the job made anew is the one that is used, and nothing is kept any more.
    #[test]
    fn a_kept_job_that_is_wrong_ends_the_keeping() {
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        ON.set(true);
        let (k, _) = kicker(&dir, &base);
        let (mut maker, mut other) = (TestMaker::new(&base), TestMaker::new(&base));
        let ui = &passes.iter().find(|p| p.1.draws.len() > 8 && p.1.format == crate::uipass::BGRA8).unwrap().1;
        let o = outside(ui, 0x80_4000_0000);
        // Seen, kept, patched.
        for want in [(0, 0), (1, 0), (1, 1)] {
            let m = maker.make(&base, &k, &pipes, ui, None, &o).unwrap();
            let c = maker.shelf.counts.borrow();
            assert_eq!((c.kept, c.patched), want);
            drop(c);
            maker.done(m.job.snap);
        }
        // One whose memory does not come back is not patched, nor is its list taken for another's.
        let gone = maker.make(&base, &k, &pipes, ui, None, &o).unwrap();
        let list = uipool::changes(&gone.job.snap).unwrap();
        let m = maker.make(&base, &k, &pipes, ui, None, &o).unwrap();
        assert_eq!(maker.shelf.counts.borrow().patched, 2);
        assert_eq!(uipool::changes(&m.job.snap).unwrap().stamp, list.stamp);
        maker.done(m.job.snap);
        maker.done(gone.job.snap);
        let t = &mut maker.shelf.items[0].kept.job;
        let term = t.built.term;
        let (i, at) = t.snap.find(term + 4, 1).unwrap();
        t.snap.bufs[i].words[at] ^= 1;
        let m = maker.make(&base, &k, &pipes, ui, None, &o).unwrap();
        let f = uipool::copied(|| other.anew(&base, &k, &pipes, ui, None, &o)).unwrap();
        assert!(maker.shelf.over && m.job.snap.bufs == f.job.snap.bufs && maker.shelf.items.is_empty());
        maker.done(m.job.snap);
        let m = maker.make(&base, &k, &pipes, ui, None, &o).unwrap();
        assert!(m.job.snap.bufs == f.job.snap.bufs && maker.shelf.counts.borrow().patched == 2);
        ON.set(false);
    }
}
