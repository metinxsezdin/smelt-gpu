//! Rows of passes in one turn (`SMELT_UI_ROW=1` with `SMELT_UI_CHAIN=1`, off by default; `uishared::row`, SHARED-TARGETS.md, "The whole row in one turn"). The first step, dry: passes that
//! each clear and draw into another level of one texture. iDroid says which passes are a row and asks once ([`Ui::row_asked`]); then our thread has all of them and their one turn
//! ([`Worker::row`]). Vulkan draws them whatever comes of it, and each picture of ours is compared with its level.
//! With `SMELT_UI_ROW_ANY=1` a row may be any passes next to each other whose pictures land, each picture in one buffer (SHARED-TARGETS.md, 18, step 2), those of undefined contents too; with `=2` also passes that
//! load (step 3), with `=3` also BGRA8 and RGBA16F in one row (step 5), with `=4` also the screen (step 4), with `=5` also readers of several levels (step 6). None of them is asked for without `SMELT_UI_ROW_MOST_US`, the longest that one may hold Vulkan ([`Times`]). [`uirow`] says how such a row is drawn. iDroid gives them with `SMELT_SHARED_ROWS_TAKE` (cargo feature `pictures`); until it does, rows are the levels of one texture as before.
//! With `SMELT_UI_ROW_DONTCARE=1` one of them may leave its target's old contents undefined: it is drawn as a clear to zero, once an equal copy of just these draws had every pixel written.

use super::*;
use crate::uirow::{self, Asked, Read, Takes};
use crate::uishared::row::{Drawn, Landed, Pass, Place};
use crate::uishared::{Buffer, Maker};
use offload::{RowRecord, RowSource, SharedTurn};
use std::collections::VecDeque;

/// Turns with a row in a run, and the time between two.
const ROWS: (u32, Duration) = (40, Duration::from_millis(250));
/// No run has more, whatever `SMELT_UI_ROW_RUNS` says.
const ROWS_MOST: u32 = 120;

/// `SMELT_UI_ROW_RUNS`: how many turns with a row a run may have: [`ROWS`]' own number where it says nothing or no number, and never more than [`ROWS_MOST`].
pub(super) fn runs(v: Option<&str>) -> u32 { v.and_then(|v| v.trim().parse::<u32>().ok()).map_or(ROWS.0, |n| n.min(ROWS_MOST)) }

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
    /// The slots of the last row that found all of its own, or got them.
    pub room: Option<Ready>,
    /// As our thread saw it last: [`uisession::Session::room_changed`].
    pub changed: u32,
    /// In how many rows of each kind each pass had its bytes proved ([`BYTES_ROWS`]).
    pub(super) proved: BTreeMap<Vec<Wanted>, Vec<u32>>,
    /// How often slots were made for a row, and when last.
    rooms: (u32, Option<Instant>),
    /// The [`outline`] of such a pass that kept a row back for want of that copy. Asked for the next time it comes: when a row is asked for, the ends of its passes are over.
    pub look: Option<String>,
    /// [`runs`]. None: [`ROWS`]' own number.
    pub runs: Option<u32>,
    /// Those whose jobs were all sent.
    pub sent: u32,
    pub(super) last: Option<Instant>,
    /// Compared with Vulkan's: all of whose pictures were equal and changed by our jobs; with one that says nothing; with one that is different.
    pub good: u32,
    pub nothing: u32,
    pub different: u32,
    /// Drawn in Vulkan's stead (`SMELT_SHARED_ROWS=instead`): held against nothing, so none of the three above.
    pub instead: u32,
}

impl Rows {
    /// For the summary: not the times of every shape.
    pub fn line(&self) -> String {
        format!("sent {} of {} at most, good {}, says nothing {}, different {}, in Vulkan's stead and not compared {}; slots made for a row {} times, the last for {} jobs; at most {:?} us", self.sent, self.runs.unwrap_or(ROWS.0), self.good, self.nothing, self.different, self.instead, self.rooms.0,
            self.room.as_ref().map_or(0, |r| r.jobs.len()), self.most_us)
    }
}

/// The steps of a job by copies that a pass of a row has too once it is made: laid, given to the kernel, and drawn. What it copies, looks at and compares a row does not do while Vulkan waits. Its making is
/// not here: that is measured of the row itself ([`Ready::making`]). Nor, and only in what rows took beyond it, the placing of levels for a pass that reads several; a new slot is never made then ([`Room`]).
pub(super) const TAKES_TIME: [&str; 7] = ["slot", "write", "bring", "after", "before-kick", "kick", "gpu"];
/// Those of them that are another thing where the job had to make its slot: one is closed for it, and all of its memory is written.
const OF_A_NEW_SLOT: [&str; 2] = ["slot", "write"];

/// What the job by copies on this thread took of [`TAKES_TIME`], as a row would have it.
pub(super) fn took() -> u64 {
    let all = uisession::took(&TAKES_TIME);
    if uisession::took(&["new-slot"]) > 0 { all - uisession::took(&OF_A_NEW_SLOT) } else { all }
}

/// So many of the last jobs of a shape count, and so many of the last rows; of so many kinds of rows it is kept how long they held Vulkan.
const JOBS: usize = 8;
const LAST: usize = 4;
const KINDS: usize = 32;

/// How long a row may be expected to hold Vulkan ([`Times::forecast`]).
#[derive(Debug, Default)]
pub(super) struct Times {
    /// By shape, what [`TAKES_TIME`] took of the last jobs, in microseconds.
    pub shapes: BTreeMap<String, VecDeque<u64>>,
    /// What each of the last rows held Vulkan beyond the sum: the asking, the waking, the placing of levels.
    pub beyond: VecDeque<u64>,
    /// How long the last rows of each kind held Vulkan.
    pub went: BTreeMap<Vec<Wanted>, VecDeque<u64>>,
}

fn last_of(v: &mut VecDeque<u64>, us: u64, most: usize) {
    v.push_back(us);
    if v.len() > most { v.pop_front(); }
}

impl Times {
    /// A job by copies: what it took of [`TAKES_TIME`].
    pub fn job(&mut self, shape: &str, us: u64) { last_of(self.shapes.entry(shape.into()).or_default(), us, JOBS) }

    /// For each pass the slowest of its shape's last jobs, one after the other as if our thread and the GPU never worked side by side. Err: the place of a pass whose shape has no time yet.
    fn rest(&self, jobs: &[Wanted]) -> Result<u64, usize> { jobs.iter().enumerate().map(|(k, j)| self.shapes.get(&j.0).and_then(|v| v.iter().max()).copied().ok_or(k)).sum() }

    /// Of a kind that went before: the longest of its last four. Else the making of all its jobs (`making`, measured), [`rest`](Self::rest), and the most that one of the last rows took beyond those. And why, in words.
    pub fn forecast(&self, jobs: &[Wanted], making: Option<u64>) -> Result<(u64, String), usize> {
        let rest = self.rest(jobs)?;
        if let Some(us) = self.went.get(jobs).and_then(|v| v.iter().max()) { return Ok((*us, "the longest of the last of its kind".into())) }
        let beyond = self.beyond.iter().max().copied().unwrap_or(0);
        Ok((making.unwrap_or(0) + rest + beyond, format!("making {}, its passes by themselves {rest}, beyond that {beyond}", making.map_or("not known".into(), |m| m.to_string()))))
    }

    /// A row held Vulkan so long.
    pub fn held(&mut self, jobs: &[Wanted], making: Option<u64>, us: u64) {
        if let Ok(rest) = self.rest(jobs) { last_of(&mut self.beyond, us.saturating_sub(rest + making.unwrap_or(0)), LAST) }
        if self.went.len() >= KINDS && !self.went.contains_key(jobs) { self.went.clear() }
        last_of(self.went.entry(jobs.to_vec()).or_default(), us, LAST);
    }
}

/// In so many rows of each kind each pass that was made ahead is held byte for byte (by pass, for Vulkan may come while only the first are made): what was read at the commit against what the buffers hold when the row goes. As the first turns of a shape in place (`super::against`). The
/// comparison with Vulkan's picture says less: not of a picture that a later pass draws over, nor of one colour.
pub(super) const BYTES_ROWS: u32 = 20;

/// How often slots are made for a row in this process, and the time between two.
const ROOMS: (u32, Duration) = (40, Duration::from_millis(if cfg!(test) { 20 } else { 2000 }));

/// MB that must be free before the first slot of a row is made, and before each; under the second our slots for rows go back. As `picture` has them.
const FREE: (u64, u64) = (1200, 700);

/// MB that Android says are to be had. None: it does not say.
fn free_mb() -> Option<u64> {
    #[cfg(test)]
    if let Some(f) = &*super::tests::FREE_MB.lock().unwrap_or_else(|p| p.into_inner()) { return Some(f()) }
    std::fs::read_to_string("/proc/meminfo").ok()?.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.split_whitespace().next()?.parse::<u64>().ok().map(|kb| kb / 1024)
}

/// What of a pass's job says whether a slot takes it: its shape and pipelines, its size and format, and whether it loads.
pub(super) type Wanted = (String, Vec<usize>, (u32, u32), u64, bool);
/// And of its buffer: the memory's bytes, those of a row, and the rows.
type Lies = (u64, u64, u32);

/// The jobs of a row whose slots were all there at once.
#[derive(Debug)]
pub(super) struct Ready {
    jobs: Vec<Wanted>,
    lies: Vec<Lies>,
    /// [`Rows::changed`] then.
    changed: u32,
    /// The number of each job's slot, by pass.
    slots: Vec<u32>,
    /// How long our thread took to make all its jobs, one after the other, for their slots: once, so as cold as a row's first time. In microseconds.
    pub making: u64,
}

impl Rows {
    /// For each pass of a row of this kind, whether its bytes are still proved if it is made ahead.
    pub fn proves(&self, kind: &[Wanted]) -> Vec<bool> { self.proved.get(kind).map_or_else(|| vec![true; kind.len()], |n| n.iter().map(|n| *n < BYTES_ROWS).collect()) }

    /// Those of these passes were, and they were the same.
    pub fn was_proved(&mut self, kind: &[Wanted], passes: &[usize]) {
        if self.proved.len() >= KINDS && !self.proved.contains_key(kind) { self.proved.clear() }
        let n = self.proved.entry(kind.to_vec()).or_insert_with(|| vec![0; kind.len()]);
        for &k in passes { n[k] += 1 }
    }

    /// The slots of these jobs, if they were the last that were all there and still are.
    pub fn ready(&self, jobs: &[Wanted]) -> Option<&Ready> { self.room.as_ref().filter(|r| r.changed == self.changed && r.jobs == jobs) }
}

fn jobs_of(s: &State, plans: &[Plan]) -> Result<Vec<Wanted>, No> { plans.iter().map(|p| Ok((p.shape.clone(), made_of(s, p)?, (p.width, p.height), p.format, p.load))).collect() }

/// Known only once the row has its turn: iDroid makes the buffers for a row that was asked for.
fn lies_of(row: &RowRecord) -> Result<Vec<Lies>, No> {
    row.passes.iter().map(|r| r.record.landing.as_ref().map(|l| (l.memory.size, l.bytes_per_row, l.rows)).ok_or_else(|| No("landing-none".into(), format!("pass {} has no buffer", r.seq)))).collect()
}

/// A row that lacked nothing but slots: its jobs are made, nothing is sent, and each that finds no slot gets one. So none is made while Vulkan waits ([`uisession::Session::make_none`]).
/// The first row of its kind had its turn for this alone, to tell how its buffers lie, and let Vulkan go on at once ([`Ui::row_given_as`]).
pub(super) struct Room {
    passes: Vec<super::Taken>,
    row: uirow::Row,
    jobs: Vec<Wanted>,
    lies: Vec<Lies>,
}

impl Room {
    pub(super) fn name(&self) -> String { format!("slots for a row of {} passes from {}", self.passes.len(), self.passes.first().map_or(0, |p| p.seq)) }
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
        if n > uisession::ROOM_MOST { return no("row-slots", format!("{n} passes, and at most {} jobs go at once", uisession::ROOM_MOST)) }
        let drawing = planned(row, before, plans, takes)?;
        for (k, ((pass, p), step)) in row.passes.iter().zip(plans).zip(&drawing.steps).enumerate() {
            crate::turn::wanted_sources_but(&pass.record, p, &step.reads.keys().map(|&i| (i, 0)).collect())?;
            if !s.proved_by_copies(p) {
                s.unproved("by copies");
                return Ok(false);
            }
            if p.undefined && !s.row_covers(k, p)? { return Ok(false) }
            // The limits of every job of ours, here and not only as it is made: Vulkan waits by then.
            let (n, most) = (uipass::triangles(&p.draws), self.settings.triangles.1);
            if n > most { return no("row-limit", format!("pass {k} has {n} triangles (at most {most})")) }
            if let Some((class, why)) = uipass::over(&p.draws, uipass::scissors_most(uipass::target_for(p.width, p.height), p.format)) { return no("row-limit", format!("pass {k}: {class}: {why}")) }
        }
        // Of one whose slots are not there the making is not known. If it is over the number without that, no slot is made for it.
        let jobs = jobs_of(s, plans)?;
        match s.rows.times.forecast(&jobs, s.rows.ready(&jobs).map(|r| r.making)) {
            Ok((us, why)) if us > most => return no("row-long", format!("{n} passes would hold Vulkan for {us} us ({why}), at most {most}")),
            Ok(_) => {}
            Err(_) => {
                s.unproved("a time of its shape");
                return Ok(false);
            }
        }
        if s.turn != Turn::Idle || s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))) { return Ok(false) }
        // Last, for they are made for a row that lacks nothing else. One whose slots are not there is asked for now and then all the same: its turn tells how its buffers lie, and ends there.
        if s.rows.ready(&jobs).is_some() { return Ok(true) }
        let (many, last) = s.rows.rooms;
        if many < ROOMS.0 && last.is_none_or(|at| at.elapsed() >= ROOMS.1) { return Ok(true) }
        s.unproved("slots for its jobs");
        Ok(false)
    }

    /// Has our thread make the slots that this row lacks. No turn is given until it has, for Vulkan would wait behind that.
    fn ask_room(&self, s: &mut State, row: &RowRecord, plans: &[Plan], drawing: uirow::Row) -> Result<(), No> {
        s.rows.rooms = (s.rows.rooms.0 + 1, Some(Instant::now()));
        let (jobs, lies) = (jobs_of(s, plans)?, lies_of(row)?);
        let passes = row.passes.iter().zip(plans).map(|(p, plan)| Ok(super::Taken { seq: p.seq, record: Arc::clone(&p.record), pipes: made_of(s, plan)?, plan: plan.clone(), buffers: Ok(vec![]) })).collect::<Result<Vec<_>, No>>()?;
        if !self.send(Message::Room(Box::new(Room { passes, row: drawing, jobs, lies }))) { return no("ui-worker", "its thread ended") }
        (s.turn, s.vulkan_waits) = (Turn::Taken, false);
        Ok(())
    }

    /// Whether we take the whole row, on the guest's thread. `Ok(false)`: not now.
    fn row_wanted(&self, s: &mut State, row: &RowRecord, before: &[Option<usize>], plans: &[Plan]) -> Result<bool, No> {
        let (r, n) = (&s.rows, row.passes.len());
        if s.over.is_some() || r.different > 0 || s.landings.different > 0 || r.sent >= r.runs.unwrap_or(ROWS.0) || r.last.is_some_and(|at| at.elapsed() < ROWS.1) || s.counts.submitted + n as u32 > self.settings.most { return Ok(false) }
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
            // The slots for a row of any pictures were made before, or this one's turn ends here.
            if s.rows.any.is_some() && !row.passes.iter().map(|p| plan(&p.record, self.sampled)).collect::<Result<Vec<_>, No>>().and_then(|p| jobs_of(&s, &p)).is_ok_and(|j| s.rows.ready(&j).is_some_and(|r| lies_of(&row).is_ok_and(|l| l == r.lies))) {
                // Vulkan goes on; it waited as long as it takes to say so.
                drop(turn);
                s.unproved("slots for its jobs");
                s.rows.last = None;
                let asked = row.passes.iter().map(|p| plan(&p.record, self.sampled)).collect::<Result<Vec<_>, No>>().and_then(|plans| { let d = planned(&row, before, &plans, takes)?; self.ask_room(&mut s, &row, &plans, d) });
                if let Err(why) = asked {
                    (s.turn, s.vulkan_waits) = (Turn::Idle, false);
                    s.refuse(why);
                }
                return;
            }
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

/// Which textures of a pass the row drew, and into which buffer: of several levels the first of them.
fn drawn_by(s: &uirow::Step) -> BTreeMap<usize, usize> { s.reads.iter().filter_map(|(&i, r)| Some((i, match r { Read::Picture(b) => *b, Read::Levels(all) => all.iter().flatten().copied().next()? }))).collect() }

/// The pass as its job is made of it. `blank`: to be laid out and not drawn, so what is not there yet does not matter.
fn describe(t: &super::Taken, made: &[uipass::Pipe], drawn: &BTreeMap<usize, usize>, samplers: Vec<Sampler>, blank: bool) -> Result<uipass::Ui, No> {
    let (rec, p) = (&t.record, &t.plan);
    let buffers = crate::turn::buffers(rec, p, false)?;
    if let Some(one) = p.one.filter(|_| !blank) { uichain::check(one, &p.draws, |i| fragment(&p.pipelines[i]), &buffers)? }
    Ok(uipass::Ui { depth: None, width: p.width, height: p.height, format: p.format, load: p.load, undefined: p.undefined, clear: p.clear, pipes: t.pipes.iter().map(|&i| made[i].clone()).collect(),
        draws: p.draws.clone(), buffers, textures: crate::turn::textures_as(rec, p, drawn, blank)?, samplers })
}

/// What a picture of ours says beside Vulkan's.
enum Said {
    Equal(usize),
    /// Equal, but the job changed nothing, or there is nothing to see.
    Nothing(&'static str),
    Different(String),
}

impl Worker {
    /// The slots a row lacks, one after the other, as long as memory allows it. Nobody waits.
    pub(super) fn room(&mut self, t: Room) -> Result<(), No> {
        let (n, exec, began) = (t.passes.len(), Arc::clone(&self.kicker.exec), Instant::now());
        let Room { passes: taken, row, jobs, lies } = t;
        let short = |least: u64| free_mb().filter(|f| *f < least);
        let free = free_mb();
        if let Some(f) = free.filter(|f| *f < FREE.0) { return no("row-memory", format!("{f} MB free, and {} are wanted before slots for a row are made", FREE.0)) }
        let making;
        let wants = {
            for (j, i) in taken.iter().flat_map(|p| p.pipes.iter().enumerate()) {
                let Some(at) = &mut self.used[*i] else { return no("ui-room", format!("pipeline {j} made room for others since")) };
                *at = Instant::now();
            }
            let samplers = taken.iter().map(|p| p.plan.samplers.iter().map(|(s, f)| sampler(self.words, s, *f)).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, No>>()?;
            let format = uipass::target_format(taken[0].plan.format).ok_or_else(|| No(format!("ui-target-format:{}", taken[0].plan.format), "no such target".into()))?;
            let kicker = self.kicker.on(uipass::target_for(taken[0].plan.width, taken[0].plan.height), format);
            let m = Maker { kicker: &kicker, base: &self.base, pipes: &self.pipes, reload: self.reload.as_ref(), rings: false };
            let places = row.buffers.iter().map(|b| {
                let l = taken[b.passes[0]].record.landing.as_ref().ok_or_else(|| No("landing-none".into(), "a pass has no buffer".into()))?;
                Ok((Buffer { fd: l.memory.fd, offset: l.memory.offset, size: l.memory.size, bytes_per_row: l.bytes_per_row, rows: l.rows, loaded: l.loaded }, l.memory.id))
            }).collect::<Result<Vec<_>, No>>()?;
            let passes: Vec<Pass> = taken.iter().map(|p| Pass { rec: &p.record, plan: &p.plan, covered: p.plan.undefined }).collect();
            let made = &self.made;
            // What its buffers hold by now is as good as anything: only how the job lies in memory counts.
            let from = Instant::now();
            let w = crate::uishared::row::wants(&m, &row, &passes, &places, crate::turn::row_levels(), &mut |k| describe(&taken[k], made, &drawn_by(&row.steps[k]), samplers[k].clone(), true))?;
            making = from.elapsed().as_micros() as u64;
            w
        };
        // iDroid gets its buffers back before the slow part.
        drop(taken);
        exec.ui_room_for(n);
        let mut may = || match short(FREE.1) { Some(f) => Err(format!("refused: row-memory: {f} MB free, and {} are kept", FREE.1)), None => Ok(()) };
        let mut trial = uisession::Trial { may: &mut may, clear: vec![], taken: vec![], made: 0 };
        for w in &wants {
            trial.clear.clone_from(&w.clear);
            if let Err(e) = exec.ui_make_room((&w.desc, &w.snap), &mut trial) {
                if !e.unsent() { self.ui.state().end(format!("slots for a row: {e:?}"), true) }
                return no("row-room", format!("{} of {n} jobs have a slot, {} of them made now: {e:?}", trial.taken.len(), trial.made));
            }
        }
        let changed = exec.ui_room_changed();
        say!("row: slots for {n} jobs, {} of them made now, in {} us, {making} of it for the jobs, and nobody waited; free {free:?} MB before, {:?} after", trial.made, began.elapsed().as_micros(), free_mb());
        let mut s = self.ui.state();
        (s.rows.changed, s.rows.room) = (changed, Some(Ready { jobs, lies, changed, slots: trial.taken, making }));
        Ok(())
    }

    /// After each thing our thread did: whether the slots for a row are still those, and memory for them.
    pub(super) fn room_kept(&mut self) {
        if self.ui.state().rows.any.is_none() { return }
        let exec = &self.kicker.exec;
        let have = self.ui.state().rows.room.is_some();
        if have && let Some(f) = free_mb().filter(|f| *f < FREE.1) {
            match exec.ui_give_back_room() {
                Ok(n) => say!("row: {f} MB free: {n} slots for rows go back"),
                Err(e) => self.ui.state().end(format!("slots for rows: {e:?}"), true),
            }
        }
        let changed = exec.ui_room_changed();
        self.ui.state().rows.changed = changed;
    }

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
        let drawn: Vec<BTreeMap<usize, usize>> = t.row.steps.iter().map(drawn_by).collect();
        // In the turn: the commit has brought the buffers up to date, and only now the level a draw names is what the GPU will read.
        let mut describe = |k: usize| describe(&t.passes[k], made, &drawn[k], samplers[k].clone(), false);
        // Counted here and said later: a line of the log takes 0.16 ms on the phone, and Vulkan waits.
        let (mut went, mut last) = (0, 0);
        let mut count = |k: usize| {
            let mut s = ui.state();
            if s.over.is_some() || s.counts.submitted >= ui.settings.most { return no("shared-over", "no submit left") }
            *s.shapes.entry(t.passes[k].plan.shape.clone()).or_default() += 1;
            s.counts.submitted += 1;
            (went, last) = (went + 1, s.counts.submitted);
            Ok(())
        };
        // Rows of any pictures had their slots made before ([`Room`]); if one is gone since, the row is Vulkan's.
        let was = ui.state().rows.any.is_some().then(|| self.kicker.exec.ui_make_none(true));
        let slots = { let s = ui.state(); s.rows.room.as_ref().filter(|r| s.rows.any.is_some() && r.slots.len() == n).map(|r| r.slots.clone()).unwrap_or_default() };
        let kind: Vec<Wanted> = t.passes.iter().map(|p| (p.plan.shape.clone(), p.pipes.clone(), (p.plan.width, p.plan.height), p.plan.format, p.plan.load)).collect();
        let proves = ui.state().rows.proves(&kind);
        let mut same = Vec::new();
        let end = crate::turn::land_row(&m, &t.row, &passes, &places, &mut describe, &slots, &|k| proves[k], &mut same, &*t.turn, self.cpu, &mut count);
        if !same.is_empty() && !matches!(end, Landed::NotDrawn(_)) { ui.state().rows.was_proved(&kind, &same) }
        if let Some(was) = was { self.kicker.exec.ui_make_none(was); }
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
                let on = if k > 0 && s.group > t.row.steps[k - 1].group { format!("{on}, and begins group {}: the CPU placed the levels it reads", s.group) } else { on };
                say!("row: pass {} {}x{} level {} {}: {} draws, {} triangles{reads}{on}", p.seq, q.width, q.height, q.level, q.shape, q.draws.len(), uipass::triangles(&q.draws));
            }
            let groups = t.row.steps.last().map_or(0, |s| s.group + 1);
            // As it was asked for: before what this one took counts.
            let (jobs, making, forecast) = {
                let s = ui.state();
                let jobs = kind;
                let making = s.rows.room.as_ref().filter(|r| r.jobs == jobs).map(|r| r.making);
                let f = s.rows.times.forecast(&jobs, making);
                (jobs, making, f)
            };
            say!("{what}: {} pictures, {groups} groups; held Vulkan {waited} us, forecast {}: turn: {steps}", t.row.buffers.len(), forecast.map_or("none".into(), |(us, why)| format!("{us} us ({why})")));
            let mut s = ui.state();
            s.turns.waits.entry("row").or_default().push(waited);
            // One that broke off says nothing of a whole one.
            if went as usize == n { s.rows.times.held(&jobs, making, waited) }
        }
        let ours = match end {
            Landed::NotDrawn(why) => {
                if why.0 == crate::uishared::row::BYTES_CHANGED { say!("{what}: MADE AHEAD OF OTHER BYTES: iDroid's word that they are final was wrong; no row is laid ahead any more: {}", why.1) }
                say!("{what}: NOT DRAWN, all of it is Vulkan's: {}: {}", why.0, why.1);
                // One picture's passes at least did not draw: none of the row's kinds goes in Vulkan's stead again.
                if why.0 == crate::uishared::row::NOTHING_DRAWN { let mut s = ui.state(); for p in &t.passes { s.bar(&p.plan.shape, &p.pipes) } }
                return Err(why);
            }
            Landed::Over(why) => {
                ui.state().end(format!("{what}: {why}"), true);
                return Ok(());
            }
            Landed::Drawn(ours) => ours,
        };
        ui.state().rows.sent += 1;
        if crate::uishared::row::rows_instead() {
            // Nobody compared it: Vulkan did not draw it.
            ui.state().rows.instead += 1;
            return Ok(());
        }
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
