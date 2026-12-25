//! Rows of passes in one turn (`SMELT_UI_ROW=1` with `SMELT_UI_CHAIN=1`, off by default; `uishared::row`, SHARED-TARGETS.md, "The whole row in one turn"). The first step, dry: passes that
//! each clear and draw into another level of one texture. iDroid says which passes are a row and asks once ([`Ui::row_asked`]); then our thread has all of them and their one turn
//! ([`Worker::row`]). Vulkan draws them whatever comes of it, and each picture of ours is compared with its level.
//! With `SMELT_UI_ROW_DONTCARE=1` one of them may leave its target's old contents undefined: it is drawn as a clear to zero, once an equal copy of just these draws had every pixel written.

use super::*;
use crate::uishared::row::{Landed, Pass};
use crate::uishared::{Buffer, Maker, Prepared};
use offload::{RowRecord, RowSource, SharedTurn};

/// Turns with a row in a run, and the time between two.
const ROWS: (u32, Duration) = (40, Duration::from_millis(250));

/// The rows of this process.
#[derive(Debug, Default)]
pub(super) struct Rows {
    /// `SMELT_UI_ROW_DONTCARE=1`: a pass that neither loads nor clears may be in a row, by the rule of a landing (`Ui::lands`): once an equal copy of just these draws had every pixel written.
    pub dontcare: bool,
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

/// A row in our thread's hands.
pub(super) struct Taken {
    /// Each pass, and which of its textures (by index into `Plan::textures`) an earlier one of the row drew.
    passes: Vec<(super::Taken, BTreeMap<usize, usize>)>,
    turn: Arc<SharedTurn>,
}

impl Taken {
    pub(super) fn name(&self) -> String { format!("row of {} passes from {}", self.passes.len(), self.passes.first().map_or(0, |p| p.0.seq)) }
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

impl Ui {
    /// Whether we take the whole row, on the guest's thread. `Ok(false)`: not now.
    fn row_wanted(&self, s: &mut State, row: &RowRecord, plans: &[Plan]) -> Result<bool, No> {
        let (r, n) = (&s.rows, row.passes.len());
        if s.over.is_some() || r.different > 0 || s.landings.different > 0 || r.sent >= ROWS.0 || r.last.is_some_and(|at| at.elapsed() < ROWS.1) || s.counts.submitted + n as u32 > self.settings.most { return Ok(false) }
        if n > uisession::slots() { return no("row-slots", format!("{n} passes, and SMELT_UI_SLOTS lets {} jobs go at once", uisession::slots())) }
        for (k, (pass, p)) in row.passes.iter().zip(plans).enumerate() {
            let thin = p.draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points));
            if p.depth.is_some() || p.astc || p.ten || thin || p.draws.is_empty() { return no("row-pass", format!("pass {k} is of a kind that has no turn yet: {}", p.shape)) }
            if (p.format, uipass::target_for(p.width, p.height)) != (plans[0].format, uipass::target_for(plans[0].width, plans[0].height)) { return no("row-format", format!("pass {k} wants another target of ours than the first")) }
            if p.load || p.undefined && !r.dontcare { return no(if p.load { "row-load" } else { "row-undefined" }, format!("pass {k} does not clear colour 0")) }
            crate::turn::wanted_landing_but(&pass.record, p, &drawn(k, p, &pass.drawn)?)?;
            if !s.proved_by_copies(p) {
                s.unproved("by copies");
                return Ok(false);
            }
            if p.undefined {
                let o = outline(p);
                match s.whole.get(&o).copied().unwrap_or_default() {
                    (true, _) => {}
                    (false, tries) if tries >= WHOLE_TRIES => return no("row-undefined", format!("pass {k} neither loads nor clears colour 0, and its draws leave pixels out")),
                    _ => {
                        s.rows.look = Some(o);
                        s.unproved("every pixel written");
                        return Ok(false);
                    }
                }
            }
        }
        Ok(n > 1 && s.turn == Turn::Idle && !s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))))
    }

    /// [`offload::set_rows`]' first: a row has ended, and nothing of it is signalled yet.
    pub(super) fn row_asked(&self, row: &RowRecord) -> bool {
        let plans = row.passes.iter().map(|p| plan(&p.record, self.sampled)).collect::<Result<Vec<_>, _>>();
        let mut s = self.state();
        match plans.and_then(|p| self.row_wanted(&mut s, row, &p)) {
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
        let taken = {
            let mut s = self.state();
            if !row.passes.last().is_some_and(|p| matches!(s.turn, Turn::Row(n, _) if n == p.seq)) { return }
            s.turn = Turn::Taken;
            row.passes.into_iter().enumerate().map(|(k, p)| {
                let plan = plan(&p.record, self.sampled)?;
                let (pipes, drawn) = (made_of(&s, &plan)?, drawn(k, &plan, &p.drawn)?);
                Ok((super::Taken { seq: p.seq, record: p.record, plan, pipes, buffers: Ok(vec![]) }, drawn))
            }).collect::<Result<Vec<_>, No>>()
        };
        let sent = taken.and_then(|passes| if self.send(Message::Row(Box::new(Taken { passes, turn }))) { Ok(()) } else { no("ui-worker", "its thread ended") });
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
        for (k, (p, _)) in t.passes.iter().enumerate() {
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
        let samplers = t.passes.iter().map(|(p, _)| p.plan.samplers.iter().map(|(s, f)| sampler(words, s, *f)).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, No>>()?;
        let first = &t.passes[0].0.plan;
        let format = uipass::target_format(first.format).ok_or_else(|| No(format!("ui-target-format:{}", first.format), "no such target".into()))?;
        let kicker = self.kicker.on(uipass::target_for(first.width, first.height), format);
        let m = Maker { kicker: &kicker, base: &self.base, pipes: &self.pipes, reload: self.reload.as_ref(), rings: false };
        let landings = t.passes.iter().map(|(p, _)| {
            let Some(l) = &p.record.landing else { return no("landing-none", format!("pass {} has no buffer", p.seq)) };
            let at = Buffer { fd: l.memory.fd, offset: l.memory.offset, size: l.memory.size, bytes_per_row: l.bytes_per_row, rows: l.rows, loaded: l.loaded };
            // Of this pass alone, as in a single landing.
            let Some(landing) = uisession::LandingBuffer::made(at.fd, Arc::clone(&l.keep)).next() else { return no("landing-held", "a buffer is another job's") };
            Ok((at, l.memory.id, landing))
        }).collect::<Result<Vec<_>, No>>()?;
        // Asked again: a copy since then may have shown a pixel left out.
        let covered: Vec<bool> = { let s = ui.state(); t.passes.iter().map(|(p, _)| p.plan.undefined && s.whole.get(&outline(&p.plan)).is_some_and(|w| w.0)).collect() };
        let passes: Vec<Pass> = t.passes.iter().zip(&landings).zip(&covered).map(|(((p, drawn), (at, id, landing)), &covered)| Pass { rec: &p.record, plan: &p.plan, at: *at, id: *id, landing, drawn: drawn.clone(), covered }).collect();
        // In the turn: the commit has brought the buffers up to date, and only now the level a draw names is what the GPU will read.
        let mut describe = |k: usize| {
            let (p, drawn) = &t.passes[k];
            let (rec, p) = (&p.record, &p.plan);
            let buffers = crate::turn::buffers(rec, p, false)?;
            if let Some(one) = p.one { uichain::check(one, &p.draws, |i| fragment(&p.pipelines[i]), &buffers)? }
            Ok(uipass::Ui { depth: None, width: p.width, height: p.height, format: p.format, load: false, undefined: p.undefined, clear: p.clear, pipes: t.passes[k].0.pipes.iter().map(|&i| made[i].clone()).collect(),
                draws: p.draws.clone(), buffers, textures: crate::turn::textures_but(rec, p, drawn)?, samplers: samplers[k].clone() })
        };
        // Counted here and said later: a line of the log takes 0.16 ms on the phone, and Vulkan waits.
        let (mut went, mut last) = (0, 0);
        let mut count = |k: usize, _: &Prepared| {
            let mut s = ui.state();
            if s.over.is_some() || s.counts.submitted >= ui.settings.most { return no("shared-over", "no submit left") }
            *s.shapes.entry(t.passes[k].0.plan.shape.clone()).or_default() += 1;
            s.counts.submitted += 1;
            (went, last) = (went + 1, s.counts.submitted);
            Ok(())
        };
        let end = crate::turn::land_row(&m, &passes, &mut describe, &*t.turn, self.cpu, &mut count);
        let (steps, waited) = crate::turn::steps();
        drop(passes);
        drop(landings);
        let what = format!("submits {} to {last}: ROW of {n} passes, {} to {}", last + 1 - went.min(last), t.passes[0].0.seq, t.passes[n - 1].0.seq);
        if went > 0 {
            for (k, (p, d)) in t.passes.iter().enumerate().take(went as usize) {
                let q = &p.plan;
                say!("row: pass {} {}x{} level {} {}: {} draws, {} triangles{}", p.seq, q.width, q.height, q.level, q.shape, q.draws.len(), uipass::triangles(&q.draws), d.values().next().map_or(String::new(), |of| format!(", {k} reads {of}")));
            }
            say!("{what}: turn: {steps}");
            ui.state().turns.waits.entry("row").or_default().push(waited);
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
        let said = t.passes.iter().zip(&ours).map(|((p, _), ours)| self.beside_vulkans(p, ours, until)).collect::<Result<Vec<_>, No>>()?;
        let mut s = ui.state();
        for ((p, _), x) in t.passes.iter().zip(&said) {
            match x {
                Said::Equal(colours) => { s.counts.equal += 1; say!("{what}: pass {} level {}: EQUAL, {colours} colours{}", p.seq, p.plan.level, if p.plan.undefined { " (DontCare, drawn as a clear)" } else { "" }) }
                Said::Nothing(why) => { s.counts.equal += 1; say!("{what}: pass {} level {}: EQUAL and says nothing: {why}", p.seq, p.plan.level) }
                Said::Different(d) => {
                    s.counts.different += 1;
                    s.bar(&p.plan.shape, &p.pipes);
                    say!("{what}: pass {} level {}: DIFFERENT, {d}; no row any more", p.seq, p.plan.level);
                }
            }
        }
        let of = if said.iter().any(|x| matches!(x, Said::Different(_))) { &mut s.rows.different } else if said.iter().any(|x| matches!(x, Said::Nothing(_))) { &mut s.rows.nothing } else { &mut s.rows.good };
        *of += 1;
        Ok(())
    }

    /// One picture beside its level of Vulkan's, which is there once Vulkan drew the whole row.
    fn beside_vulkans(&self, t: &super::Taken, ours: &[u8], until: Instant) -> Result<Said, No> {
        let (p, pixel) = (&t.plan, bytes_of(t.plan.format));
        let Some(l) = t.record.after.as_ref() else { return no("ui-copy", "colour 0 after the row: none asked for") };
        let t0 = t.record.colors.iter().find(|c| c.index == 0).and_then(|c| t.record.textures.get(&c.texture)).ok_or_else(|| No("ui-copy".into(), "colour 0 is not recorded".into()))?;
        let (w, h) = (t0.width as u32, t0.height as u32);
        let all = self.levels(l, (w, h, t0.mipmap_level_count as u32, pixel as u32), until)?;
        let theirs = uimips::level_rows(&all, w, h, p.level, pixel as u32).ok_or_else(|| No("ui-copy".into(), "no such level in the copy".into()))?;
        let d = if p.format == RGBA16F { difference_half(theirs, ours, p.width) } else { difference(theirs, ours, p.width) };
        let same = ours.iter().all(|&b| b == crate::iosgpu::UNWRITTEN);
        let (colours, _) = content(theirs, pixel as usize);
        Ok(match () {
            _ if same && d.pixels > 0 => Said::Different(format!("DROPPED: the fence came, and the buffer is as it was; Vulkan's is another in {} pixels", d.pixels)),
            _ if d.pixels > 0 => Said::Different(format!("{d:?}")),
            _ if same => Said::Nothing("the buffer is as it was"),
            _ if colours < 2 => Said::Nothing("one colour"),
            _ => Said::Equal(colours as usize),
        })
    }
}
