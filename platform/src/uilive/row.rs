//! Rows of passes in one turn (`SMELT_UI_ROW=1` with `SMELT_UI_CHAIN=1`, off by default; `uishared::row`, SHARED-TARGETS.md, "The whole row in one turn"). The first step, dry: passes that
//! each clear and draw into another level of one texture. iDroid says which passes are a row and asks once ([`Ui::row_asked`]); then our thread has all of them and their one turn
//! ([`Worker::row`]). Vulkan draws them whatever comes of it, and each picture of ours is compared with its level.
//! With `SMELT_UI_ROW_ANY=1` a row may be any passes next to each other whose pictures land, each picture in one buffer (SHARED-TARGETS.md, 18, step 2), those of undefined contents too; with `=2` also passes that
//! load (step 3), with `=3` also BGRA8 and RGBA16F in one row (step 5). None of them is asked for without `SMELT_UI_ROW_MOST_US`, the longest that one may hold Vulkan ([`Times`]). [`uirow`] says how such a row is drawn. iDroid gives them with `SMELT_SHARED_ROWS_TAKE` (cargo feature `pictures`); until it does, rows are the levels of one texture as before.
//! With `SMELT_UI_ROW_DONTCARE=1` one of them may leave its target's old contents undefined: it is drawn as a clear to zero, once an equal copy of just these draws had every pixel written.

use super::*;
use crate::uirow::{self, Asked, Read, Takes};
use crate::uishared::row::{Drawn, Landed, Pass, Place};
use crate::uishared::{Buffer, Maker, Prepared};
use offload::{RowRecord, RowSource, SharedTurn};

/// Turns with a row in a run, and the time between two.
const ROWS: (u32, Duration) = (40, Duration::from_millis(250));

/// The rows of this process.
#[derive(Debug, Default)]
pub(super) struct Rows {
    /// `SMELT_UI_ROW_DONTCARE=1`: a pass that neither loads nor clears may be in a row, by the rule of a landing (`Ui::lands`): once an equal copy of just these draws had every pixel written.
    pub dontcare: bool,
    /// `SMELT_UI_ROW_ANY`: rows of any pictures, and what they may hold. None: of the levels of one texture alone.
    pub any: Option<Takes>,
    /// `SMELT_UI_ROW_MOST_US`: how long such a row may hold Vulkan, by [`Times`]. None: nobody said it, and no such row goes. There is no default: the number is the user's.
    pub most_us: Option<u64>,
    pub times: Times,
    /// The [`outline`] of such a pass that kept a row back for want of that copy. Asked for the next time it comes: when a row is asked for, the ends of its passes are over.
    pub look: Option<String>,
    /// Those whose jobs were all sent.
    pub sent: u32,
    last: Option<Instant>,
    /// Compared with Vulkan's: all of whose pictures were equal and changed by our jobs; with one that says nothing; with one that is different.
    pub good: u32,
    pub nothing: u32,
    pub different: u32,
}

/// The steps of a job by copies that a pass of a row has too: made, laid, given to the kernel, and drawn. What it copies, looks at and compares a row does not do while Vulkan waits. Not in it, and only in what rows
/// took beyond it: the reading of the passes' buffers, which here is one with the wait for the copies. A new slot, 7 to 12 ms, is counted by itself ([`Times::there`]).
pub(super) const TAKES_TIME: [&str; 11] = ["samplers", "build", "finish", "check", "slot", "write", "bring", "after", "before-kick", "kick", "gpu"];
/// So many of the last jobs of a shape count, and so many of the last rows.
const JOBS: usize = 8;
const LAST: usize = 4;

/// How long the passes of this run took, for a row that has not gone yet. It errs to the long side: one pass is added to the other as if our thread and the GPU never worked side by side, and of each shape the
/// slowest of its last jobs counts.
#[derive(Debug, Default)]
pub(super) struct Times {
    /// By shape, the last jobs in microseconds.
    pub shapes: BTreeMap<String, std::collections::VecDeque<u64>>,
    /// What each of the last rows held Vulkan beyond that: the asking, the waking, the reading of its buffers.
    pub beyond: std::collections::VecDeque<u64>,
    /// How many slots there are for jobs into a buffer that is not theirs, as when our thread last looked, and the longest that making a slot took. A row with more passes makes the others while Vulkan waits.
    pub there: usize,
    pub slot: u64,
}

impl Times {
    /// A job by copies: what it took of [`TAKES_TIME`], and making its slot, if it had to.
    pub fn job(&mut self, shape: &str, us: u64, slot: u64) {
        self.slot = self.slot.max(slot);
        let v = self.shapes.entry(shape.into()).or_default();
        v.push_back(us);
        if v.len() > JOBS { v.pop_front(); }
    }

    /// The passes and the slots they lack. Err: the place of one whose shape has no time yet.
    fn passes<'a>(&self, shapes: impl Iterator<Item = &'a str>) -> Result<u64, usize> {
        let (mut n, mut all) = (0usize, 0u64);
        for s in shapes {
            all += self.shapes.get(s).and_then(|v| v.iter().max()).copied().ok_or(n)?;
            n += 1;
        }
        Ok(all + n.saturating_sub(self.there) as u64 * self.slot)
    }

    /// A row of such passes, with what the last rows took beyond theirs.
    pub fn row<'a>(&self, shapes: impl Iterator<Item = &'a str>) -> Result<u64, usize> { Ok(self.passes(shapes)? + self.beyond.iter().max().copied().unwrap_or(0)) }

    /// A row held Vulkan so long.
    pub fn held<'a>(&mut self, shapes: impl Iterator<Item = &'a str>, us: u64) {
        let Ok(sum) = self.passes(shapes) else { return };
        self.beyond.push_back(us.saturating_sub(sum));
        if self.beyond.len() > LAST { self.beyond.pop_front(); }
    }
}

/// A row in our thread's hands.
pub(super) struct Taken {
    passes: Vec<super::Taken>,
    row: uirow::Row,
    turn: Arc<SharedTurn>,
}

impl Taken {
    pub(super) fn name(&self) -> String { format!("row of {} passes from {}", self.passes.len(), self.passes.first().map_or(0, |p| p.seq)) }
}

/// Which textures of pass `k` are pictures of the row, and whose. Only a program that was read, and that takes one level of its own texture, may read one ([`uichain`]).
fn drawn(k: usize, p: &Plan, sources: &[RowSource]) -> Result<BTreeMap<usize, usize>, No> {
    let mut out = BTreeMap::new();
    for s in sources {
        for i in (0..p.textures.len()).filter(|&i| p.textures[i].0 == s.texture) {
            let Some(one) = p.one.filter(|o| o.texture == i) else { return no("row-reader", format!("pass {k} reads what the row drew, by a program of which nobody knows that it takes one level")) };
            let Some(&Some(of)) = s.levels.get(one.level as usize) else { return no("row-level", format!("pass {k} reads level {}, which no pass before it drew", one.level)) };
            out.insert(i, of);
        }
    }
    match p.one {
        Some(one) if !out.contains_key(&one.texture) => no("row-level", format!("pass {k} reads level {} of its texture, and iDroid names nobody who drew it", one.level)),
        _ => Ok(out),
    }
}

/// What a row of levels may hold: iDroid makes sure of the rest.
const LEVELS: Takes = Takes { loads: false, screen: true, formats: false, levels: false };

/// By pass, the last one before it that drew the same picture. iDroid says so with the change that the feature `pictures` stands for; before it, no row has a picture twice.
#[cfg(feature = "pictures")]
pub(super) fn befores(row: &RowRecord) -> Vec<Option<usize>> { row.passes.iter().map(|p| p.before).collect() }
#[cfg(not(feature = "pictures"))]
pub(super) fn befores(row: &RowRecord) -> Vec<Option<usize>> { vec![None; row.passes.len()] }

/// How [`uirow`] has the row drawn. That a pass of undefined contents was seen to write every pixel is asked elsewhere.
pub(super) fn planned(row: &RowRecord, before: &[Option<usize>], plans: &[Plan], takes: Takes) -> Result<uirow::Row, No> {
    let asked: Vec<_> = row.passes.iter().zip(plans).enumerate().map(|(k, (pass, p))| {
        let rec = &*pass.record;
        let shared = rec.colors.iter().find(|c| c.index == 0).and_then(|c| rec.textures.get(&c.texture)).is_some_and(|t| t.shared.is_some());
        let drawn = pass.drawn.iter().flat_map(|s| (0..p.textures.len()).filter(|&i| p.textures[i].0 == s.texture).map(|i| (i, s.levels.clone()))).collect();
        Asked { rec, plan: p, shared, before: before.get(k).copied().flatten(), drawn, covered: true }
    }).collect();
    uirow::row(&asked, takes)
}

impl State {
    /// Whether pass `k`, of undefined contents, may be drawn as a clear: an equal copy of just these draws had every pixel written. If none did yet, the next such pass is copied.
    fn row_covers(&mut self, k: usize, p: &Plan) -> Result<bool, No> {
        let o = outline(p);
        match self.whole.get(&o).copied().unwrap_or_default() {
            (true, _) => Ok(true),
            (false, tries) if tries >= WHOLE_TRIES => no("row-undefined", format!("pass {k} neither loads nor clears colour 0, and its draws leave pixels out")),
            _ => {
                self.rows.look = Some(o);
                self.unproved("every pixel written");
                Ok(false)
            }
        }
    }
}

impl Ui {
    /// [`row_wanted`](Self::row_wanted) for a row of any pictures.
    fn row_of_any(&self, s: &mut State, row: &RowRecord, before: &[Option<usize>], plans: &[Plan], takes: Takes) -> Result<bool, No> {
        let n = row.passes.len();
        let Some(most) = s.rows.most_us else { return no("row-long", "nobody said how long a row may hold Vulkan (SMELT_UI_ROW_MOST_US)") };
        if n > uisession::slots() { return no("row-slots", format!("{n} passes, and SMELT_UI_SLOTS lets {} jobs go at once", uisession::slots())) }
        let drawing = planned(row, before, plans, takes)?;
        for (k, ((pass, p), step)) in row.passes.iter().zip(plans).zip(&drawing.steps).enumerate() {
            crate::turn::wanted_sources_but(&pass.record, p, &step.reads.keys().map(|&i| (i, 0)).collect())?;
            if !s.proved_by_copies(p) {
                s.unproved("by copies");
                return Ok(false);
            }
            if p.undefined && !s.row_covers(k, p)? { return Ok(false) }
        }
        match s.rows.times.row(plans.iter().map(|p| p.shape.as_str())) {
            Ok(us) if us > most => return no("row-long", format!("{n} passes would hold Vulkan for {us} us by this run's times, at most {most}")),
            Ok(_) => {}
            Err(_) => {
                s.unproved("a time of its shape");
                return Ok(false);
            }
        }
        Ok(s.turn == Turn::Idle && !s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))))
    }

    /// Whether we take the whole row, on the guest's thread. `Ok(false)`: not now.
    fn row_wanted(&self, s: &mut State, row: &RowRecord, before: &[Option<usize>], plans: &[Plan]) -> Result<bool, No> {
        let (r, n) = (&s.rows, row.passes.len());
        if s.over.is_some() || r.different > 0 || s.landings.different > 0 || r.sent >= ROWS.0 || r.last.is_some_and(|at| at.elapsed() < ROWS.1) || s.counts.submitted + n as u32 > self.settings.most { return Ok(false) }
        let dontcare = r.dontcare;
        if let Some(takes) = r.any { return self.row_of_any(s, row, before, plans, takes) }
        if n > uisession::slots() { return no("row-slots", format!("{n} passes, and SMELT_UI_SLOTS lets {} jobs go at once", uisession::slots())) }
        for (k, (pass, p)) in row.passes.iter().zip(plans).enumerate() {
            let thin = p.draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points));
            if p.depth.is_some() || p.astc || p.ten || thin || p.draws.is_empty() { return no("row-pass", format!("pass {k} is of a kind that has no turn yet: {}", p.shape)) }
            if (p.format, uipass::target_for(p.width, p.height)) != (plans[0].format, uipass::target_for(plans[0].width, plans[0].height)) { return no("row-format", format!("pass {k} wants another target of ours than the first")) }
            if p.load || p.undefined && !dontcare { return no(if p.load { "row-load" } else { "row-undefined" }, format!("pass {k} does not clear colour 0")) }
            crate::turn::wanted_landing_but(&pass.record, p, &drawn(k, p, &pass.drawn)?)?;
            if !s.proved_by_copies(p) {
                s.unproved("by copies");
                return Ok(false);
            }
            if p.undefined && !s.row_covers(k, p)? { return Ok(false) }
        }
        Ok(n > 1 && s.turn == Turn::Idle && !s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))))
    }

    /// [`offload::set_rows`]' first: a row has ended, and nothing of it is signalled yet.
    pub(super) fn row_asked(&self, row: &RowRecord) -> bool { self.row_asked_as(row, &befores(row)) }

    /// `before`: [`befores`].
    pub(super) fn row_asked_as(&self, row: &RowRecord, before: &[Option<usize>]) -> bool {
        let plans = row.passes.iter().map(|p| plan(&p.record, self.sampled)).collect::<Result<Vec<_>, _>>();
        let mut s = self.state();
        match plans.and_then(|p| self.row_wanted(&mut s, row, before, &p)) {
            Ok(false) => false,
            Ok(true) => {
                let Some(last) = row.passes.last() else { return false };
                s.rows.last = Some(Instant::now());
                (s.turn, s.vulkan_waits) = (Turn::Row(last.seq, Instant::now()), true);
                true
            }
            Err(why) => {
                s.refuse(why);
                false
            }
        }
    }

    /// Its second: the row has its turn, which has the number of its last pass. A turn that is dropped here lets Vulkan go on.
    pub(super) fn row_given(&self, row: RowRecord, turn: Arc<SharedTurn>) {
        let before = befores(&row);
        self.row_given_as(row, &before, turn);
    }

    /// `before`: [`befores`].
    pub(super) fn row_given_as(&self, row: RowRecord, before: &[Option<usize>], turn: Arc<SharedTurn>) {
        let taken = {
            let mut s = self.state();
            if !row.passes.last().is_some_and(|p| matches!(s.turn, Turn::Row(n, _) if n == p.seq)) { return }
            s.turn = Turn::Taken;
            let takes = s.rows.any.unwrap_or(LEVELS);
            row.passes.iter().map(|p| plan(&p.record, self.sampled)).collect::<Result<Vec<_>, No>>().and_then(|plans| {
                let drawing = planned(&row, before, &plans, takes)?;
                let passes = row.passes.into_iter().zip(plans).map(|(p, plan)| Ok(super::Taken { seq: p.seq, record: p.record, pipes: made_of(&s, &plan)?, plan, buffers: Ok(vec![]) })).collect::<Result<Vec<_>, No>>()?;
                Ok((passes, drawing))
            })
        };
        let sent = taken.and_then(|(passes, row)| if self.send(Message::Row(Box::new(Taken { passes, row, turn }))) { Ok(()) } else { no("ui-worker", "its thread ended") });
        if let Err(why) = sent {
            let mut s = self.state();
            (s.turn, s.vulkan_waits) = (Turn::Idle, false);
            s.refuse(why);
        }
    }
}

/// What a picture of ours says beside Vulkan's.
enum Said {
    Equal(usize),
    /// Equal, but the job changed nothing, or there is nothing to see.
    Nothing(&'static str),
    Different(String),
}

impl Worker {
    /// Draws the row in its turn, lets Vulkan go on, and compares.
    pub(super) fn row(&mut self, t: &Taken) -> Result<(), No> {
        let (ui, n) = (Arc::clone(&self.ui), t.passes.len());
        if let Some(why) = ui.state().over.clone() { return no("ui-over", why) }
        for (k, p) in t.passes.iter().enumerate() {
            for (j, &i) in p.pipes.iter().enumerate() {
                let Some(at) = &mut self.used[i] else { return no("ui-room", "one of its pipelines made room for others since") };
                *at = Instant::now();
                let Some(placed) = ui.state().prints.get(i).copied().flatten() else { return no("turn-unproved", format!("pipeline {j} of pass {k} is not where it was placed")) };
                if !self.still_placed(i, placed) {
                    ui.state().end(format!("row {}: the programs of pipeline {j} of pass {k} are not as they were placed", p.seq), true);
                    return no("turn-changed", "a placed program changed");
                }
            }
        }
        let (words, made) = (self.words, &self.made);
        let samplers = t.passes.iter().map(|p| p.plan.samplers.iter().map(|(s, f)| sampler(words, s, *f)).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, No>>()?;
        let first = &t.passes[0].plan;
        let format = uipass::target_format(first.format).ok_or_else(|| No(format!("ui-target-format:{}", first.format), "no such target".into()))?;
        let kicker = self.kicker.on(uipass::target_for(first.width, first.height), format);
        let m = Maker { kicker: &kicker, base: &self.base, pipes: &self.pipes, reload: self.reload.as_ref(), rings: false };
        let places = t.row.buffers.iter().map(|b| {
            let of = |k: usize| { let p = &t.passes[k]; p.record.landing.as_ref().ok_or_else(|| No("landing-none".into(), format!("pass {} has no buffer", p.seq))) };
            let l = of(b.passes[0])?;
            // One buffer for a picture, whoever draws it.
            for &k in &b.passes[1..] { if of(k)?.memory != l.memory { return no("row-landing", format!("pass {} draws the picture of pass {}, and into another buffer", t.passes[k].seq, t.passes[b.passes[0]].seq)) } }
            let at = Buffer { fd: l.memory.fd, offset: l.memory.offset, size: l.memory.size, bytes_per_row: l.bytes_per_row, rows: l.rows, loaded: l.loaded };
            // Of this pass alone, as in a single landing.
            let Some(landing) = uisession::LandingBuffer::made(at.fd, Arc::clone(&l.keep)).next() else { return no("landing-held", "a buffer is another job's") };
            Ok(Place { at, id: l.memory.id, landing })
        }).collect::<Result<Vec<_>, No>>()?;
        // Asked again: a copy since then may have shown a pixel left out.
        let covered: Vec<bool> = { let s = ui.state(); t.passes.iter().map(|p| p.plan.undefined && s.whole.get(&outline(&p.plan)).is_some_and(|w| w.0)).collect() };
        let passes: Vec<Pass> = t.passes.iter().zip(&covered).map(|(p, &covered)| Pass { rec: &p.record, plan: &p.plan, covered }).collect();
        let drawn: Vec<BTreeMap<usize, usize>> = t.row.steps.iter().map(|s| s.reads.iter().filter_map(|(&i, r)| if let Read::Picture(b) = r { Some((i, *b)) } else { None }).collect()).collect();
        // In the turn: the commit has brought the buffers up to date, and only now the level a draw names is what the GPU will read.
        let mut describe = |k: usize| {
            let (rec, p) = (&t.passes[k].record, &t.passes[k].plan);
            let buffers = crate::turn::buffers(rec, p, false)?;
            if let Some(one) = p.one { uichain::check(one, &p.draws, |i| fragment(&p.pipelines[i]), &buffers)? }
            Ok(uipass::Ui { depth: None, width: p.width, height: p.height, format: p.format, load: p.load, undefined: p.undefined, clear: p.clear, pipes: t.passes[k].pipes.iter().map(|&i| made[i].clone()).collect(),
                draws: p.draws.clone(), buffers, textures: crate::turn::textures_but(rec, p, &drawn[k])?, samplers: samplers[k].clone() })
        };
        // Counted here and said later: a line of the log takes 0.16 ms on the phone, and Vulkan waits.
        let (mut went, mut last) = (0, 0);
        let mut count = |k: usize, _: &Prepared| {
            let mut s = ui.state();
            if s.over.is_some() || s.counts.submitted >= ui.settings.most { return no("shared-over", "no submit left") }
            *s.shapes.entry(t.passes[k].plan.shape.clone()).or_default() += 1;
            s.counts.submitted += 1;
            (went, last) = (went + 1, s.counts.submitted);
            Ok(())
        };
        let end = crate::turn::land_row(&m, &t.row, &passes, &places, &mut describe, &*t.turn, self.cpu, &mut count);
        let (steps, waited) = crate::turn::steps();
        drop(passes);
        drop(places);
        let what = format!("submits {} to {last}: ROW of {n} passes, {} to {}", last + 1 - went.min(last), t.passes[0].seq, t.passes[n - 1].seq);
        if went > 0 {
            for (k, (p, s)) in t.passes.iter().zip(&t.row.steps).enumerate().take(went as usize) {
                let q = &p.plan;
                // Who drew a buffer last before this pass.
                let last = |b: usize| t.row.buffers[b].passes.iter().rfind(|j| **j < k);
                let reads: String = drawn[k].values().filter_map(|&b| last(b)).map(|of| format!(", {k} reads {of}")).collect();
                let on = match s.begin { uirow::Begin::Clear => String::new(), uirow::Begin::Ahead => ", loads what was copied ahead".into(), uirow::Begin::On => format!(", goes on after {}", last(s.buffer).map_or(0, |j| *j)) };
                say!("row: pass {} {}x{} level {} {}: {} draws, {} triangles{reads}{on}", p.seq, q.width, q.height, q.level, q.shape, q.draws.len(), uipass::triangles(&q.draws));
            }
            say!("{what}: turn: {steps}");
            let mut s = ui.state();
            s.turns.waits.entry("row").or_default().push(waited);
            // One that broke off says nothing of a whole one.
            if went as usize == n { s.rows.times.held(t.passes.iter().map(|p| p.plan.shape.as_str()), waited) }
            s.rows.times.there = self.kicker.exec.ui_slots_for_others();
        }
        let ours = match end {
            Landed::NotDrawn(why) => {
                say!("{what}: NOT DRAWN, all of it is Vulkan's: {}: {}", why.0, why.1);
                return Err(why);
            }
            Landed::Over(why) => {
                ui.state().end(format!("{what}: {why}"), true);
                return Ok(());
            }
            Landed::Drawn(ours) => ours,
        };
        ui.state().rows.sent += 1;
        let until = Instant::now() + COPY_FOR;
        // Each picture once, as it is after the last pass that draws it.
        let lasts: Vec<_> = t.row.buffers.iter().map(|b| &t.passes[*b.passes.last().expect("a buffer has a pass")]).collect();
        let said = lasts.iter().zip(&ours).map(|(p, ours)| self.beside_vulkans(p, ours, until)).collect::<Result<Vec<_>, No>>()?;
        let mut s = ui.state();
        for ((p, x), b) in lasts.iter().zip(&said).zip(&t.row.buffers) {
            let by = if b.passes.len() > 1 { format!(", drawn by {} passes", b.passes.len()) } else { String::new() };
            match x {
                Said::Equal(colours) => { s.counts.equal += 1; say!("{what}: pass {} level {}: EQUAL, {colours} colours{}{by}", p.seq, p.plan.level, if p.plan.undefined { " (DontCare, drawn as a clear)" } else { "" }) }
                Said::Nothing(why) => { s.counts.equal += 1; say!("{what}: pass {} level {}: EQUAL and says nothing: {why}", p.seq, p.plan.level) }
                Said::Different(d) => {
                    s.counts.different += 1;
                    // Which of the picture's passes is wrong nobody knows.
                    for &k in &b.passes { s.bar(&t.passes[k].plan.shape, &t.passes[k].pipes) }
                    say!("{what}: pass {} level {}: DIFFERENT, {d}; no row any more{by}", p.seq, p.plan.level);
                }
            }
        }
        let of = if said.iter().any(|x| matches!(x, Said::Different(_))) { &mut s.rows.different } else if said.iter().any(|x| matches!(x, Said::Nothing(_))) { &mut s.rows.nothing } else { &mut s.rows.good };
        *of += 1;
        Ok(())
    }

    /// One picture beside its level of Vulkan's, which is there once Vulkan drew the whole row.
    fn beside_vulkans(&self, t: &super::Taken, Drawn { ours, changed }: &Drawn, until: Instant) -> Result<Said, No> {
        let (p, pixel) = (&t.plan, bytes_of(t.plan.format));
        let theirs = &self.theirs(t, until)?[..];
        let d = if p.format == RGBA16F { difference_half(theirs, ours, p.width) } else { difference(theirs, ours, p.width) };
        let same = ours.iter().all(|&b| b == crate::iosgpu::UNWRITTEN);
        let (colours, _) = content(theirs, pixel as usize);
        Ok(match () {
            _ if same && d.pixels > 0 => Said::Different(format!("DROPPED: the fence came, and the buffer is as it was; Vulkan's is another in {} pixels", d.pixels)),
            _ if d.pixels > 0 && *changed == Some(false) => Said::Different(format!("DROPPED, or nothing drawn: our picture is what was there before the row wherever that was looked at; {d:?}")),
            _ if d.pixels > 0 => Said::Different(format!("{d:?}")),
            _ if same || *changed == Some(false) => Said::Nothing("the buffer is as it was"),
            _ if colours < 2 => Said::Nothing("one colour"),
            _ => Said::Equal(colours as usize),
        })
    }
}
