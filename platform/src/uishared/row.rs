//! A row of passes in one turn (SHARED-TARGETS.md, 14 and 18): Vulkan waits once, our jobs follow each other on the GPU, and Vulkan goes on.
//!
//! Dry: each picture of the row ([`uirow`]) is drawn into a landing buffer of its own, by all passes that draw it, one after the other; a pass that reads one reads the buffer where Vulkan would have read its
//! picture. Nothing of iOS's is written, and the turn always ends "untouched", so Vulkan draws every pass. All or nothing: a pass that is refused, fails or is late ends the row, and none of its pictures is used.

use super::*;
use crate::uirow::{Begin, Read, Row};

/// One pass of a row.
pub struct Pass<'a> {
    pub rec: &'a Arc<PassRecord>,
    pub plan: &'a Plan,
    /// Of a pass that neither loads nor clears: an equal copy of just these draws had every pixel written. Then nobody can see what lay under them, and it is drawn as one that clears to zero.
    pub covered: bool,
}

/// Where a picture of the row lands ([`crate::uirow::Buffer`]), the number of that memory (`LateDmaBuf::id`), and the buffer's word that nobody draws or reads there. `at.loaded`: it holds what the picture was
/// before the row, once Vulkan waits.
pub struct Place {
    pub at: Buffer,
    pub id: u64,
    pub landing: Landing,
}

/// A picture of the row as its buffer holds it behind the last pass that draws it.
#[derive(Debug, PartialEq)]
pub struct Drawn {
    pub ours: Vec<u8>,
    /// Of one that was there before the row: whether any of the words that were looked at ([`grid`]) is another now.
    pub changed: Option<bool>,
}

/// What [`land`] left.
#[derive(Debug, PartialEq)]
pub enum Landed {
    /// No picture of the row is of use, and what was sent is over.
    NotDrawn(No),
    /// Each picture, by [`Row::buffers`]. Nobody compared them yet.
    Drawn(Vec<Drawn>),
    /// Submitted, and no end of it: nothing more is submitted in this process.
    Over(String),
}

enum Stop {
    Refused(No),
    Fault(String),
}

impl From<No> for Stop {
    fn from(n: No) -> Stop { Stop::Refused(n) }
}

fn step(e: crate::pvrexec::ExecError) -> Stop {
    if e.unsent() { Stop::Refused(No("shared-job".into(), format!("{e:?}"))) } else { Stop::Fault(format!("{e:?}")) }
}

/// What can be said before Vulkan waits.
fn wanted(row: &Row, passes: &[Pass], places: &[Place]) -> Result<(), No> {
    if (row.steps.len(), row.buffers.len()) != (passes.len(), places.len()) { return no("row-order", format!("{} passes and {} buffers for a row of {} and {}", passes.len(), places.len(), row.steps.len(), row.buffers.len())) }
    for (k, (p, s)) in passes.iter().zip(&row.steps).enumerate() {
        if p.plan.undefined && !p.covered { return no("row-undefined", format!("pass {k} neither loads nor clears colour 0, and no equal copy shows every pixel written")) }
        if let Some((w, h)) = p.plan.part { return no("turn-part", format!("pass {k} renders {w}x{h} of its target")) }
        if row.buffers.get(s.buffer).is_none_or(|b| b.format != p.plan.format) { return no("row-format", format!("pass {k} draws into another format than its buffer has")) }
        if s.group > 0 || s.reads.values().any(|r| matches!(r, Read::Levels(_))) { return no("row-levels", format!("pass {k} may read several levels that the row drew")) }
        if p.plan.load != (s.begin != Begin::Clear) { return no("row-load", format!("pass {k}: its plan and the row's do not say the same of what it loads")) }
        // A load of RGBA16F was captured in rows as long as the width alone (SHARED-TARGETS.md, 17).
        let at = &places[s.buffer].at;
        if p.plan.load && p.plan.format == uipass::RGBA16F && at.bytes_per_row != 8 * uipass::TARGET.0 as u64 { return no("landing-row-load", format!("pass {k} loads RGBA16F in rows of {} bytes", at.bytes_per_row)) }
    }
    match row.buffers.iter().zip(places).position(|(b, p)| b.ahead != p.at.loaded) {
        Some(b) if places[b].at.loaded => no("landing-load", format!("buffer {b} holds something, and the first pass that draws it clears")),
        Some(b) => no("landing-load", format!("a pass loads what buffer {b} does not hold")),
        None => Ok(()),
    }
}

/// Where a picture that was there before the row is looked at, before and behind it: at most some 66 by 66 words. All of it would be read while Vulkan waits, and 5.4 MB take 6.6 ms (land5).
pub(crate) fn grid(at: &Buffer, (w, h): (u32, u32), bpp: u64) -> Vec<u64> {
    let axis = |n: u32| (0..n as u64).step_by((n as usize / 32).max(1)).chain([n as u64 - 1]).collect::<std::collections::BTreeSet<_>>();
    axis(h).into_iter().flat_map(|y| axis(w).into_iter().map(move |x| (x, y))).map(|(x, y)| y * at.bytes_per_row + x * bpp).collect()
}

/// The numbers of memories that stand for copies nobody made yet.
const STAND_IN: u64 = 1 << 60;

/// Pass `k`'s job, into its buffer and out of the others of the row. `at`: where a buffer lies, and its number. `blank`: to be laid out and not sent: past the kept jobs, and where a copy is not there yet something
/// stands for its memory.
fn job<'p>(m: &Maker, row: &Row, p: &Pass, k: usize, at: &dyn Fn(usize) -> (&'p Buffer, u64), mut ui: Ui, blank: bool) -> Result<Prepared, No> {
    let s = &row.steps[k];
    let place = at(s.buffer).0;
    let format = uipass::target_format(p.plan.format).ok_or_else(|| No(format!("ui-target-format:{}", p.plan.format), "no such target".into()))?;
    let full = (format != m.kicker.desc.target.format).then(|| m.kicker.on(uipass::TARGET, format));
    let full = full.as_ref().unwrap_or(m.kicker);
    let kicker = full.beside(place.target(&full.desc, (p.plan.width, p.plan.height))?);
    let m = &Maker { kicker: &kicker, base: m.base, pipes: m.pipes, reload: m.reload, rings: false };
    let drawn: BTreeMap<usize, usize> = s.reads.iter().filter_map(|(&i, r)| if let Read::Picture(b) = r { Some((i, *b)) } else { None }).collect();
    let mut pics = pictures_but(p.rec, p.plan, &drawn)?;
    // As a landing by itself (`uishared::land`): what the draws cover to the last pixel, over a clear to zero.
    if p.plan.undefined { (ui.undefined, ui.clear) = (false, [0; 2]) }
    if ui.load != p.plan.load { return no("row-load", format!("pass {k} is described as another than it was planned")) }
    if ui.pipes.iter().any(|p| p.vert.is_some()) { return no("shared-vert", "a vertex program of ours draws beside Vulkan's picture only") }
    for (&i, &b) in &drawn {
        let (from, (there, id), t) = (&row.buffers[b], at(b), ui.textures.get_mut(i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?);
        let bpp = uipass::texel_bytes(from.format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", from.format)))? as u64;
        // One picture in rows, whichever level of iOS's it stands for: asked for a further level, the GPU gives the only one there is (lodpic2 [phone]).
        (t.format, t.width, t.height, t.levels, t.bytes) = (from.format as u32, from.size.0, from.size.1, 1, Arc::default());
        pics.textures.insert(i, Picture { id: COPIES | id, fd: there.fd, size: there.size, row: (there.bytes_per_row / bpp) as u32, width: t.width, height: t.height, format: from.format, offset: 0 });
    }
    if blank {
        for (i, t) in ui.textures.iter().enumerate().filter(|(_, t)| t.levels <= 1 && t.bytes.is_empty()) {
            let bpp = uipass::texel_bytes(t.format).ok_or_else(|| No("ui-texture-format".into(), format!("{}", t.format)))? as u64;
            pics.textures.entry(i).or_insert(Picture { id: STAND_IN | (k as u64) << 16 | i as u64, fd: -1, size: (t.width as u64 * bpp * t.height as u64).next_multiple_of(0x1_0000), row: t.width, width: t.width, height: t.height, format: t.format as u64, offset: 0 });
        }
    }
    if let Some(i) = (0..p.plan.textures.len()).find(|i| !pics.textures.contains_key(i) && p.rec.textures[&p.plan.textures[*i].0].late.is_none()) {
        return no("shared-copy", format!("texture {i} of pass {k} is not in shared memory"));
    }
    let job = super::prepare_as(m, &ui, &Pictures { target: no("shared-none", "it lands"), ..pics }, p.rec, blank)?;
    if job.desc.layout.image_size != place.size {
        return no("landing-length", format!("job {k} was laid for a target of {:#x} bytes, the buffer has {:#x}", job.desc.layout.image_size, place.size));
    }
    Ok(job)
}

/// What a job wants of its slot, and nothing of iDroid's.
pub struct Wants {
    pub desc: smelt_cmd::desc::Desc,
    pub snap: smelt_cmd::snap::Snapshot,
    /// Where its pictures and texels will lie: address and bytes.
    pub clear: Vec<(u64, u64)>,
}

/// The row's jobs as [`land`] will make them, of which nothing is sent: for their slots ([`crate::uisession::Session::make_room`]). `places`: each buffer and its number.
pub fn wants(m: &Maker, row: &Row, passes: &[Pass], places: &[(Buffer, u64)], make: &mut dyn FnMut(usize) -> Result<Ui, No>) -> Result<Vec<Wants>, No> {
    passes.iter().enumerate().map(|(k, p)| {
        let job = job(m, row, p, k, &|b| (&places[b].0, places[b].1), make(k)?, true)?;
        let clear = job.textures.iter().map(|t| (t.0, t.1.len() as u64)).chain(job.texels.iter().map(|t| (t.va, (t.bytes.len() as u64).next_multiple_of(0x1000)))).collect();
        Ok(Wants { desc: job.desc, snap: job.snap, clear })
    }).collect()
}

/// Draws the row while Vulkan waits. `make(k)` describes pass `k`; it is asked when the pictures are ours, in order, and what it says of a texture the row drew does not count. `submit(k, ..)`
/// right before job `k` goes. `m`'s kicker is of the full target; a pass into another format than it has gets one of its own.
#[allow(clippy::too_many_arguments)]
pub fn land(m: &Maker, row: &Row, passes: &[Pass], places: &[Place], make: &mut dyn FnMut(usize) -> Result<Ui, No>, turn: &dyn Turn, cpu: &dyn Cpu, submit: &mut dyn FnMut(usize, &Prepared) -> Result<(), No>) -> Landed {
    let mut held = Held(turn, TurnEnd::Untouched);
    let exec = Arc::clone(&m.kicker.exec);
    let bytes = |f: u64| uipass::texel_bytes(f as u32).map(u64::from).ok_or_else(|| No(format!("ui-target-format:{f}"), "no such target".into()));
    let (mut sent, mut waited, mut before) = (Vec::new(), None, BTreeMap::new());
    let made = (|| -> Result<(), Stop> {
        wanted(row, passes, places)?;
        // Before Vulkan waits: the buffers are nobody else's. What one is to hold ahead comes with the turn.
        if !places.iter().filter(|p| !p.at.loaded).all(|p| cpu.fill(p.at.fd, p.at.size, crate::iosgpu::UNWRITTEN)) { return Err(No("landing-look".into(), "the CPU cannot write a buffer".into()).into()) }
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        for (b, (of, p)) in row.buffers.iter().zip(places).enumerate().filter(|x| x.1.1.at.loaded) {
            let at = grid(&p.at, of.size, bytes(of.format)?);
            before.insert(b, (cpu.words(p.at.fd, p.at.size, &at).ok_or_else(|| No("landing-look".into(), "the CPU cannot read a buffer".into()))?, at));
        }
        for (k, (p, s)) in passes.iter().zip(&row.steps).enumerate() {
            let place = &places[s.buffer];
            let at = |b: usize| (&places[b].at, places[b].id);
            let job = job(m, row, p, k, &at, make(k)?, false)?;
            // The jobs wait for each other on the GPU. All other jobs of this session go on as its settings say.
            let was = exec.ui_fences(true);
            waited.get_or_insert(was);
            if exec.ui_others_at_once() < passes.len() { return Err(No("row-slots".into(), format!("{} passes, and {} jobs at once", passes.len(), exec.ui_others_at_once())).into()) }
            submit(k, &job)?;
            let after: Vec<u64> = s.after.iter().map(|&j| sent[j]).collect();
            // The buffer's first job, or one that goes on in what the last left there.
            let on = row.buffers[s.buffer].passes.iter().rfind(|j| **j < k).map(|&j| place.landing.on(sent[j]));
            let beside = crate::uisession::Beside { ta: &job.ta, textures: &job.textures, texels: &job.texels, landing: Some(on.as_ref().unwrap_or(&place.landing)), ..Default::default() };
            let t = exec.ui_lay(&crate::uisession::Job { desc: &job.desc, snap: &job.snap, fill: None, before: None, after: &after, anew: false, changes: crate::uipool::changes(&job.snap), source: None, onto: None,
                unordered: false, beside }).map_err(step)?;
            exec.ui_kick(t, Some(&|| turn.wait(Duration::ZERO))).map_err(step)?;
            sent.push(t);
            crate::uisession::done(job.snap);
            lap("kicked");
        }
        Ok(())
    })();
    // What went is waited for, whatever became of the rest: it reads what Vulkan gets back.
    let over = match (&made, sent.last()) { (Err(Stop::Fault(_)), _) | (_, None) => Ok(()), (_, Some(&t)) => exec.ui_wait(t).map(drop).map_err(|e| Stop::Fault(format!("{e:?}"))) };
    lap("job");
    let end = over.and(made);
    if matches!(end, Err(Stop::Fault(_))) {
        held.1 = TurnEnd::Broken;
        exec.poison_keep();
        passes.iter().for_each(|p| std::mem::forget(Arc::clone(p.rec)));
    }
    drop(held);
    lap("ends");
    crate::uisession::mark_end();
    match end {
        Err(Stop::Fault(why)) => return Landed::Over(why),
        end => {
            sent.iter().for_each(|&t| exec.ui_release(t));
            if let Some(was) = waited { exec.ui_fences(was); }
            exec.ui_look_due();
            if let Err(Stop::Refused(why)) = end { return Landed::NotDrawn(why) }
        }
    }
    let ours: Option<Vec<_>> = row.buffers.iter().zip(places).enumerate().map(|(b, (of, p))| {
        let all = cpu.look(p.at.fd, p.at.size)?;
        let changed = before.get(&b).map(|(was, at)| at.iter().zip(was).any(|(&at, was)| all.get(at as usize..at as usize + 4) != Some(&was[..])));
        Some(Drawn { ours: p.at.rows(&all, bytes(of.format).ok()? as usize * of.size.0 as usize, of.size.1), changed })
    }).collect();
    lap("look");
    ours.map_or_else(|| Landed::Over("the CPU cannot read a landing buffer".into()), Landed::Drawn)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Case, Fake, Hands, Seen, case, kicker};
    use super::*;
    use crate::uirow::{self, Asked, Takes};
    use crate::uisession::LandingBuffer;

    /// Memory of iOS's: the target of every pass here lies in it, as the screen does.
    const TARGET_FD: i32 = 30;
    const FDS: [i32; 4] = [70, 71, 72, 73];
    const FULL: (u64, u64) = (780 * 4, (780 * 4 * 1740u64).next_multiple_of(0x10000));

    /// A pass, whose picture it goes on in, and whose it reads.
    #[derive(Clone)]
    struct Say { rec: Arc<PassRecord>, plan: Plan, ui: Ui, before: Option<usize>, reads: Option<usize>, covered: bool }

    impl Say {
        /// Metal's `load`.
        fn of(c: &mut Case, load: u64) -> Say {
            c.rec.colors[0].load = load;
            let (rec, plan, ui) = c.made();
            Say { rec, plan, ui, before: None, reads: None, covered: false }
        }
        /// The same into RGBA16F.
        fn half(c: &mut Case, load: u64) -> Say {
            let was = c.rec.clone();
            c.rec.textures.get_mut(&1).unwrap().pixel_format = uipass::RGBA16F;
            c.rec.pipelines.values_mut().for_each(|p| Arc::make_mut(p).colors[0].1 = uipass::RGBA16F);
            let mut s = Say::of(c, load);
            s.ui.format = uipass::RGBA16F;
            c.rec = was;
            s
        }
        /// It samples the 100x36 picture that pass `j` leaves, where it sampled something from outside: iOS's texture is in nobody's shared memory, and no copy of it comes.
        fn reads(self, j: usize) -> Say { self.reads_as(j, BGRA8) }
        fn reads_as(mut self, j: usize, format: u64) -> Say {
            let t = Arc::make_mut(&mut self.rec).textures.get_mut(&3).unwrap();
            (t.shared, t.late, t.pixel_format, t.width, t.height) = (None, None, format, 100, 36);
            self.reads = Some(j);
            self
        }
        fn on(self, j: usize) -> Say { Say { before: Some(j), ..self } }
        fn at(&self) -> usize { self.plan.textures.iter().position(|t| t.0 == 3).unwrap() }
    }

    fn planned(says: &[Say]) -> Result<Row, No> {
        uirow::row(&says.iter().map(|s| Asked { rec: &s.rec, plan: &s.plan, shared: false, before: s.before, drawn: s.reads.map(|j| (s.at(), vec![Some(j)])).into_iter().collect(), covered: true }).collect::<Vec<_>>(),
            Takes { screen: false, formats: true, levels: false, loads: true })
    }

    /// The CPU, that may touch the landing buffers and nothing else.
    struct Ours(Hands);
    impl Cpu for Ours {
        fn look(&self, fd: i32, n: u64) -> Option<Vec<u8>> { assert!(FDS.contains(&fd)); self.0.look(fd, n) }
        fn mark(&self, fd: i32, _: u64, _: &[u64]) -> bool { panic!("marks in {fd}") }
        fn fill(&self, fd: i32, n: u64, b: u8) -> bool { assert!(FDS.contains(&fd)); self.0.fill(fd, n, b) }
        fn words(&self, fd: i32, n: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> { assert!(FDS.contains(&fd) && at.iter().all(|a| a + 4 <= n)); self.0.words(fd, n, at) }
    }

    /// How a row goes: rows of the full target's or of the pass's own, what the CPU finds at each look, the job that is not to go, and whether any fence comes.
    #[derive(Clone)]
    struct How { shape: (u64, u64), looks: Vec<u8>, stops: usize, hangs: bool }
    const WELL: How = How { shape: FULL, looks: Vec::new(), stops: 9, hangs: false };

    type Words = (Vec<smelt_cmd::snap::Buf>, std::collections::HashMap<&'static str, Vec<u32>>, Vec<u32>);
    #[derive(Debug)]
    struct Got { end: Landed, order: String, behind: Vec<bool>, merged: u32, imported: Vec<(i32, u64, u64)>, ends: Vec<TurnEnd>, free: usize, jobs: Vec<Words> }

    fn fake(seen: &Seen) -> Fake { Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() } }

    fn go_in(c: &Case, says: &[Say], row: &Row, how: How, turn: &dyn Fn(Seen) -> Box<dyn Turn>) -> Got {
        let source = c.rec.textures[&3].shared.unwrap();
        // iOS's own target is there to be mapped, if anybody asked for it.
        let full = how.shape.0 == FULL.0;
        // Bytes of a row and in all: those of RGBA16F are twice as many in full rows, and in rows of the pass's own by its width.
        let shape = |format: u64| match (full, format) { (_, BGRA8) => how.shape, (true, _) => (780 * 8, (780 * 8 * 1740u64).next_multiple_of(0x10000)), _ => ((100u64 * 8).next_multiple_of(128), 0x10000) };
        let sizes: Vec<_> = [(source.fd, source.size), (TARGET_FD, 0x40_0000)].into_iter().chain(FDS.iter().enumerate().map(|(i, f)| (*f, row.buffers.get(i).map_or(how.shape.1, |b| shape(b.format).1)))).collect();
        let (k, seen) = kicker(&c.dir, &c.base, &sizes, how.hangs);
        seen.lock().unwrap().open = Some(Default::default());
        let mut buffers: Vec<_> = FDS.iter().map(|&f| LandingBuffer::made(f, Arc::new(()))).collect();
        let places: Vec<_> = row.buffers.iter().zip(&mut buffers).zip(FDS).map(|((b, l), fd)| Place {
            at: Buffer { fd, offset: 0, size: shape(b.format).1, bytes_per_row: shape(b.format).0, rows: if full { 1740 } else { b.size.1 }, loaded: b.ahead }, id: 200 + fd as u64, landing: l.next().unwrap() }).collect();
        let passes: Vec<_> = says.iter().map(|s| Pass { rec: &s.rec, plan: &s.plan, covered: s.covered }).collect();
        let mut jobs = Vec::new();
        let end = {
            let turn = turn(seen.clone());
            land(&c.maker(&k), row, &passes, &places, &mut |k| Ok(says[k].ui.clone()), &*turn, &Ours(Hands { seen: Some(seen.clone()), looks: how.looks.into(), ..Hands::default() }), &mut |k, p| {
                if k == how.stops { return no("told", "to stop") }
                jobs.push((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone()));
                Ok(())
            })
        };
        drop(places);
        let free = buffers.iter_mut().filter_map(|b| b.next()).count();
        let mut log = seen.lock().unwrap();
        let order = std::mem::take(&mut log.order);
        let ends = order.iter().filter_map(|o| match o.as_str() { "done Untouched" => Some(TurnEnd::Untouched), "done Broken" => Some(TurnEnd::Broken), "done Drawn" => Some(TurnEnd::Drawn), _ => None }).collect();
        Got { end, order: order.join(" "), behind: log.behind.clone(), merged: log.merged, imported: log.imported.clone(), ends, free, jobs }
    }

    fn go(c: &Case, says: &[Say], how: How) -> Got { go_in(c, says, &planned(says).unwrap_or_else(|n| panic!("{}: {}", n.0, n.1)), how, &|seen| Box::new(fake(&seen))) }

    fn picture(b: u8, changed: Option<bool>) -> Drawn { Drawn { ours: vec![b; 100 * 4 * 36], changed } }
    fn told(end: &Landed) -> String { if let Landed::Drawn(d) = end { format!("{:?}", d.iter().map(|d| (d.ours.len(), d.ours[0], d.changed)).collect::<Vec<_>>()) } else { format!("{end:?}") } }

    /// Three passes, each reading the picture of the one before: Vulkan is waited for once, every job goes without waiting for the one before on the CPU, and the kernel is told whom it comes
    /// after; Vulkan goes on once, untouched, behind the last, and only then the pictures are read. One that is refused, or a job that never ends, ends the row.
    #[test]
    fn a_row_is_one_turn_and_the_gpu_keeps_its_order() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_is_one_turn_and_the_gpu_keeps_its_order") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let one = Say::of(&mut c, 2);
        let source = one.rec.textures[&3].shared.unwrap();
        let chain = |n: usize| (0..n).map(|k| if k == 0 { one.clone() } else { one.clone().reads(k - 1) }).collect::<Vec<_>>();
        let looks = How { looks: vec![1, 2, 3], ..WELL };
        let g = go(&c, &chain(3), looks.clone());
        assert!(g.end == Landed::Drawn((1..4).map(|b| picture(b, None)).collect()), "{}", told(&g.end));
        assert_eq!(g.order, format!("fill fill fill wait import {} import 70 wait kick import 70 import 71 wait kick import 71 import 72 wait kick done Untouched look look look", source.fd));
        assert_eq!((g.behind, g.ends, g.free), (vec![false, true, true], vec![TurnEnd::Untouched], 4), "the first waits for nobody, each other one for the one before");
        // Each buffer is the target of one job and the texture of the next, whole, at two addresses.
        for fd in [70, 71] {
            let v: Vec<_> = g.imported.iter().filter(|x| x.0 == fd).collect();
            assert!(v.len() == 2 && v[0].1 == RELOCATED_TARGET_VA && v[1].1 != v[0].1 && v.iter().all(|x| x.2 == FULL.1), "{v:x?}");
        }
        println!("KIND a row of three: {}", g.order);
        // By name, before Vulkan is asked.
        let class = |spoil: &dyn Fn(&mut Vec<Say>)| {
            let row = planned(&chain(3)).unwrap();
            let mut says = chain(3);
            spoil(&mut says);
            let g = go_in(&c, &says, &row, looks.clone(), &|seen| Box::new(fake(&seen)));
            assert!(!g.order.contains("wait") && g.ends == [TurnEnd::Untouched], "{}", g.order);
            match g.end { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") }
        };
        assert_eq!(class(&|s| s[1].plan.load = true), "row-load");
        assert_eq!(class(&|s| s[1].plan.undefined = true), "row-undefined");
        assert_eq!(class(&|s| s[1].plan.format = uipass::RGBA16F), "row-format");
        assert_eq!(class(&|s| s[1].plan.part = Some((8, 8))), "turn-part");
        assert_eq!(class(&|s| { s.pop(); }), "row-order");
        assert_eq!(planned(&[one.clone(), one.clone().reads(1)]).unwrap_err().0, "row-order");
        // More passes than jobs at once: said before any job goes.
        let g = go(&c, &chain(4), looks);
        assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == "row-slots") && !g.order.contains("kick"), "{:?} {}", g.end, g.order);
    }

    /// The screen loaded, a pass that reads it, the screen loaded on. One buffer for the screen, which holds before the first job what the screen held: the third job goes on in it, behind the first, which drew
    /// there, and the second, which reads it. Its job is, word for word, the first one's, and that is the one of a landing by itself. In full rows and in rows of the pass's own.
    #[test]
    fn a_pass_that_loads_goes_on_in_the_picture_s_buffer() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_pass_that_loads_goes_on_in_the_picture_s_buffer") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        for shape in [FULL, (512, 0x10000)] {
            let says = [loads.clone(), clears.clone().reads(0), loads.clone().on(0)];
            let g = go(&c, &says, How { shape, looks: vec![7, 1, 2], ..WELL });
            // Two pictures of three passes, the first with what was there before the row.
            assert!(g.end == Landed::Drawn(vec![picture(1, Some(true)), picture(2, None)]), "{}", told(&g.end));
            let source = says[0].rec.textures[&3].shared.unwrap().fd;
            // What the buffer is to hold ahead comes with the turn: it is not filled, and looked at only then.
            assert_eq!(g.order, format!("fill wait words import {source} import 70 wait kick import 70 import 71 wait kick import {source} import 70 wait kick done Untouched look look"));
            assert_eq!((g.behind, g.merged, g.ends, g.free), (vec![false, true, true], 1, vec![TurnEnd::Untouched], 4), "the third waits for both");
            assert!(g.jobs[0] == g.jobs[2] && g.jobs[0] != g.jobs[1], "going on is another job than beginning");
            println!("KIND a row that loads, rows of {}: {}", shape.0, g.order);
            // The landing of the same pass by itself.
            let (k, seen) = kicker(&c.dir, &c.base, &[(source, says[0].rec.textures[&3].shared.unwrap().size), (70, shape.1)], false);
            let (mut buffer, mut job) = (LandingBuffer::made(70, Arc::new(())), None);
            let at = Buffer { fd: 70, offset: 0, size: shape.1, bytes_per_row: shape.0, rows: if shape == FULL { 1740 } else { 36 }, loaded: true };
            let landing = buffer.next().unwrap();
            let end = super::super::land(&c.maker(&k), &loads.rec, &loads.plan, &mut || Ok(loads.ui.clone()), &at, &landing, &fake(&seen), &Hands::default(), &mut |p| { job = Some((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
            assert!(matches!(end, super::super::Landed::Drawn { .. }) && job.as_ref() == Some(&g.jobs[0]), "not the job of a landing by itself: {}", matches!(end, super::super::Landed::Drawn { .. }));
            // Nothing changed wherever it was looked at.
            let g = go(&c, &says, How { shape, looks: vec![1, 1, 2], ..WELL });
            assert!(g.end == Landed::Drawn(vec![picture(1, Some(false)), picture(2, None)]), "{}", told(&g.end));
        }
        // The first clears: then the buffer is ours from the beginning, and the pass that loads finds what our own job left.
        let says = [clears.clone(), clears.clone().reads(0), loads.clone().on(0)];
        let g = go(&c, &says, How { looks: vec![1, 2], ..WELL });
        assert!(g.end == Landed::Drawn(vec![picture(1, None), picture(2, None)]) && g.order.starts_with("fill fill wait import"), "{} {}", told(&g.end), g.order);
        // The buffer does not hold what the row says of it.
        let mut row = planned(&[loads.clone(), clears.clone().reads(0)]).unwrap();
        row.buffers[0].ahead = false;
        let with = |row: &Row, says: &[Say], shape| match go_in(&c, says, row, How { shape, ..WELL }, &|seen| Box::new(fake(&seen))) { Got { end: Landed::NotDrawn(n), order, .. } if !order.contains("wait") => n.0, g => format!("{} {}", told(&g.end), g.order) };
        assert_eq!(with(&row, &[clears.clone(), clears.clone().reads(0)], FULL), "row-load");
        // RGBA16F was captured loading in rows as long as its width alone.
        let mut half = [loads.clone(), clears.clone()];
        half.iter_mut().for_each(|s| { s.plan.format = uipass::RGBA16F; Arc::make_mut(&mut s.rec).textures.get_mut(&1).unwrap().pixel_format = uipass::RGBA16F });
        let row = planned(&half).unwrap();
        assert_eq!(with(&row, &half, (896, 0x10000)), "landing-row-load");
    }

    /// BGRA8, RGBA16F that reads it, and the first drawn on, which reads the RGBA16F: each pass has a target of its own format, and its job is, word for word, the one of a landing by itself. In full rows and
    /// in rows of the pass's own. The step is off without its word.
    #[test]
    fn a_row_holds_both_formats() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_holds_both_formats") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads, half) = (Say::of(&mut c, 2), Say::of(&mut c, 1), Say::half(&mut c, 2));
        assert_eq!((half.plan.format, clears.plan.format), (uipass::RGBA16F, BGRA8));
        let says = [clears.clone(), half.clone().reads(0), loads.on(0).reads_as(1, uipass::RGBA16F)];
        let off = uirow::row(&says.iter().map(|s| Asked { rec: &s.rec, plan: &s.plan, shared: false, before: s.before, drawn: s.reads.map(|j| (s.at(), vec![Some(j)])).into_iter().collect(), covered: true }).collect::<Vec<_>>(),
            Takes { formats: false, ..Takes::ALL });
        assert_eq!(off.unwrap_err().0, "row-format");
        for shape in [FULL, (512, 0x10000)] {
            let g = go(&c, &says, How { shape, looks: vec![1, 2], ..WELL });
            assert!(g.end == Landed::Drawn(vec![picture(1, None), Drawn { ours: vec![2; 100 * 8 * 36], changed: None }]), "{}", told(&g.end));
            let source = clears.rec.textures[&3].shared.unwrap();
            assert_eq!(g.order, format!("fill fill wait import {} import 70 wait kick import 70 import 71 wait kick import 71 import 70 wait kick done Untouched look look", source.fd));
            assert_eq!((g.behind, g.ends, g.free), (vec![false, true, true], vec![TurnEnd::Untouched], 4));
            // The memory of both is mapped whole, each by its own length.
            let long = if shape == FULL { 0xa6_0000 } else { 0x1_0000 };
            assert!(g.imported.iter().filter(|x| x.0 == 71).all(|x| x.2 == long) && g.imported.iter().filter(|x| x.0 == 70).all(|x| x.2 == shape.1), "{:x?}", g.imported);
            println!("KIND a row of both formats, rows of {}: {}", shape.0, g.order);
            // The same RGBA16F pass behind another of its format, and first of a row: the format of the row's first pass is nothing to it.
            let first = [half.clone(), clears.clone()];
            let h = go(&c, &first, How { shape, looks: vec![2, 1], ..WELL });
            let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (70, long)], false);
            let k = k.on(uipass::TARGET, uipass::target_format(uipass::RGBA16F).unwrap());
            let (mut buffer, mut job) = (LandingBuffer::made(70, Arc::new(())), None);
            let at = Buffer { fd: 70, offset: 0, size: long, bytes_per_row: if shape == FULL { 6240 } else { 896 }, rows: if shape == FULL { 1740 } else { 36 }, loaded: false };
            let landing = buffer.next().unwrap();
            let end = super::super::land(&c.maker(&k), &half.rec, &half.plan, &mut || Ok(half.ui.clone()), &at, &landing, &fake(&seen), &Hands::default(), &mut |p| { job = Some((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
            assert!(matches!(end, super::super::Landed::Drawn { .. }) && job.as_ref() == Some(&h.jobs[0]), "not the job of a landing by itself");
            let b = go(&c, &[clears.clone(), clears.clone()], How { shape, looks: vec![1, 2], ..WELL });
            assert!(h.jobs[1] == b.jobs[1] && g.jobs[0] == b.jobs[0], "a pass into BGRA8 is another beside RGBA16F");
        }
    }

    /// Leaves after so many asks: Vulkan has its pictures back.
    struct Leaves(Fake, std::cell::Cell<u32>);
    impl Turn for Leaves {
        fn vulkan_drew(&self) -> bool { false }
        fn wait(&self, most: Duration) -> Result<(), String> {
            let _ = self.0.wait(most);
            self.1.set(self.1.get().saturating_sub(1));
            if self.1.get() == 0 { Err("the turn is over".into()) } else { Ok(()) }
        }
        fn done(&self, end: TurnEnd) { self.0.done(end) }
    }

    /// SHARED-TARGETS.md, 18, "If our half fails in the middle": whatever fails, and whenever, the turn ends once and never as drawn, behind the last of our jobs that went; the CPU touches our buffers alone, and
    /// iOS's memory, though every pass's target lies in it, is mapped for no job. So the row is Vulkan's as it was. After a job without an end nothing goes any more, and its buffers are given to nobody.
    #[test]
    fn whatever_fails_in_a_row_leaves_it_to_vulkan() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::whatever_fails_in_a_row_leaves_it_to_vulkan") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        assert_eq!(clears.rec.textures[&1].shared.unwrap().fd, TARGET_FD);
        let half = Say::half(&mut c, 2);
        // Of one format, and of both.
        for says in [[loads.clone(), clears.reads(0), loads.clone().on(0)], [loads.clone(), half.reads(0), loads.on(0).reads_as(1, uipass::RGBA16F)]] {
        let both = says[1].plan.format != BGRA8;
        let row = planned(&says).unwrap();
        let well = || How { looks: vec![7, 1, 2], ..WELL };
        type Turns<'a> = &'a dyn Fn(Seen) -> Box<dyn Turn>;
        let usual: Turns = &|seen| Box::new(fake(&seen));
        let leaves: Turns = &|seen| Box::new(Leaves(fake(&seen), 3.into()));
        let never: Turns = &|seen| Box::new(Fake { gives: Err("nobody came".into()), ..fake(&seen) });
        for (what, how, turn, class, kicks) in [("Vulkan never comes", well(), never, "shared-fence", 0), ("refused before the first kick", How { stops: 0, ..well() }, usual, "told", 0), ("a later job is refused", How { stops: 2, ..well() }, usual, "told", 2),
            ("the turn is no longer ours", well(), leaves, "shared-job", 1), ("no fence", How { hangs: true, ..well() }, usual, "over", 1)] {
            let g = go_in(&c, &says, &row, how, turn);
            let got = match &g.end { Landed::NotDrawn(n) => n.0.as_str(), Landed::Over(_) => "over", Landed::Drawn(_) => "drawn" };
            assert_eq!(got, class, "{what}: {:?}", g.end);
            let n = g.order.matches("kick").count();
            assert!(if class == "over" { n >= kicks } else { n == kicks }, "{what}: {}", g.order);
            assert_eq!(g.ends, [if class == "over" { TurnEnd::Broken } else { TurnEnd::Untouched }], "{what}");
            assert!(g.order.rfind("kick").is_none_or(|k| k < g.order.find("done").unwrap()), "{what}: {}", g.order);
            assert!(!g.imported.iter().any(|x| x.0 == TARGET_FD) && !g.order.contains("look"), "{what}: iOS's own picture, or one of a row that is not whole: {}", g.order);
            assert_eq!(g.free == 4, class != "over", "{what}: {} free", g.free);
            println!("KIND a row{}, {what}: {}", if both { " of both formats" } else { "" }, g.order);
        }
        }
    }

    /// A pass that neither loads nor clears goes in a row where its draws were seen to cover every pixel, at any place of it, and every job is word for word that of a row whose pass clears to zero.
    /// Where they were not, the row is refused by name before Vulkan is asked.
    #[test]
    fn a_row_draws_undefined_contents_as_a_clear() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_draws_undefined_contents_as_a_clear") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, undefined) = (Say::of(&mut c, 2), Say::of(&mut c, 0));
        assert_eq!((undefined.plan.undefined, undefined.plan.load, undefined.plan.clear), (true, false, [0; 2]));
        let row = |this: &Say, at: usize| (0..3).map(|k| { let s = if k == at { this.clone() } else { clears.clone() }; if k > 0 { s.reads(k - 1) } else { s } }).collect::<Vec<_>>();
        let how = || How { looks: vec![1, 2, 3], ..WELL };
        for at in 0..3 {
            let want = go(&c, &row(&clears, at), how());
            assert!(matches!(want.end, Landed::Drawn(_)) && want.jobs.len() == 3, "{}", want.order);
            let g = go(&c, &row(&Say { covered: true, ..undefined.clone() }, at), how());
            assert!(matches!(g.end, Landed::Drawn(_)), "{at}: {:?}", g.end);
            assert!(g.jobs == want.jobs, "{at}: not the jobs of a row that clears");
            println!("KIND a row whose pass {at} has undefined contents: the jobs of a clear; {}", g.order);
            let g = go(&c, &row(&undefined, at), how());
            assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == "row-undefined") && g.jobs.is_empty() && !g.order.contains("wait") && !g.order.contains("kick"), "{at}: {:?} {}", g.end, g.order);
        }
    }

    /// What the first pass reads from outside is copied in the row's own turn: until Vulkan came the copy is recorded and no more, so where it lies may be asked only then. The job maps the copy's
    /// memory and its texels go through nobody's hands; one that never came ends the row before any job.
    #[cfg(feature = "turn")]
    #[test]
    fn a_row_takes_a_source_that_is_copied_in_its_turn() {
        use reims_vgpu_vulkan::offload::{Late, LateBytes};
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_takes_a_source_that_is_copied_in_its_turn") { return }
        /// The copy is there once Vulkan came, not before; or it failed by then.
        struct Comes<'a>(&'a Fake, Late, bool);
        impl Turn for Comes<'_> {
            fn vulkan_drew(&self) -> bool { false }
            fn wait(&self, most: Duration) -> Result<(), String> {
                if !self.0.seen.lock().unwrap().order.contains(&"wait".to_string()) { if self.2 { self.1.ready() } else { self.1.fail("the copy is lost") } }
                self.0.wait(most)
            }
            fn done(&self, end: TurnEnd) { self.0.done(end) }
        }
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let (_, plan, ui) = c.made();
        const COPY_FD: i32 = 60;
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        for comes in [true, false] {
            let bytes = Arc::new(vec![7u8; 40 * 20 * 8]);
            let late = Late::default();
            // In the second page of its memory.
            late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), 40 * 8, bytes.clone()).with_dmabuf(Some(LateDmaBuf { id: 9, fd: COPY_FD, offset: 0x1000, size: 0x4000 })));
            let mut rec = c.rec.clone();
            let t = rec.textures.get_mut(&3).unwrap();
            (t.shared, t.late) = (None, Some(late.clone()));
            let rec = Arc::new(rec);
            let (k, seen) = kicker(&c.dir, &c.base, &[(COPY_FD, 0x4000), (70, size)], false);
            let mut buffer = LandingBuffer::made(70, Arc::new(()));
            let landing = buffer.next().unwrap();
            let place = Place { at: Buffer { fd: 70, offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false }, id: 200, landing };
            let row = Row { buffers: vec![uirow::Buffer { size: (100, 36), format: BGRA8, ahead: false, passes: vec![0] }], steps: vec![uirow::Step { buffer: 0, begin: Begin::Clear, reads: BTreeMap::new(), after: vec![], group: 0 }] };
            let turn = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let mut make = |_: usize| Ok(Ui { textures: crate::turn::textures_but(&rec, &plan, &BTreeMap::new())?, ..ui.clone() });
            let end = land(&c.maker(&k), &row, &[Pass { rec: &rec, plan: &plan, covered: false }], &[place], &mut make, &Comes(&turn, late, comes), &Hands { seen: Some(seen.clone()), looks: vec![1].into(), ..Hands::default() }, &mut |_, _| Ok(()));
            let order = seen.lock().unwrap().order.join(" ");
            println!("KIND a row's copied source, comes {comes}: {order}");
            if comes {
                assert!(matches!(end, Landed::Drawn(_)), "{end:?}");
                assert_eq!(order, format!("fill wait import {COPY_FD} import 70 wait kick done Untouched look"));
            } else {
                assert!(matches!(&end, Landed::NotDrawn(n) if n.0 == "ui-copy") && !order.contains("kick"), "{end:?}: {order}");
            }
        }
    }
}
