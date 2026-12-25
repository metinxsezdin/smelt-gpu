//! A row of passes in one turn (SHARED-TARGETS.md, "The whole row in one turn"; no run reaches it yet: iDroid does not give rows): Vulkan waits once, our jobs follow each other on the GPU, and Vulkan goes on.
//!
//! The first step, dry: each pass clears and draws into a landing buffer of its own; a later one reads an earlier one's buffer where Vulkan would have read its picture. Nothing of iOS's is
//! written, and the turn always ends "untouched", so Vulkan draws every pass. All or nothing: a pass that is refused, fails or is late ends the row, and none of its pictures is used.

use super::*;
use std::collections::BTreeSet;

/// One pass of a row.
pub struct Pass<'a> {
    pub rec: &'a Arc<PassRecord>,
    pub plan: &'a Plan,
    /// Where it lands, the number of that memory (`LateDmaBuf::id`), and the buffer's word that nobody draws or reads there.
    pub at: Buffer,
    pub id: u64,
    pub landing: &'a Landing,
    /// Of its textures, by index into `Plan::textures`: those the row drew itself, and which pass of the row it was.
    pub drawn: BTreeMap<usize, usize>,
    /// Of a pass that neither loads nor clears: an equal copy of just these draws had every pixel written. Then nobody can see what lay under them, and it is drawn as one that clears to zero.
    pub covered: bool,
}

/// What [`land`] left.
#[derive(Debug, PartialEq)]
pub enum Landed {
    /// No picture of the row is of use, and what was sent is over.
    NotDrawn(No),
    /// Each pass's picture, as its buffer holds it. Nobody compared them yet.
    Drawn(Vec<Vec<u8>>),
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
fn wanted(passes: &[Pass]) -> Result<(), No> {
    for (k, p) in passes.iter().enumerate() {
        if p.plan.load || p.at.loaded { return no("row-load", format!("pass {k} loads its picture")) }
        if p.plan.undefined && !p.covered { return no("row-undefined", format!("pass {k} neither loads nor clears colour 0, and no equal copy shows every pixel written")) }
        if let Some((w, h)) = p.plan.part { return no("turn-part", format!("pass {k} renders {w}x{h} of its target")) }
        if p.plan.format != passes[0].plan.format { return no("row-format", format!("pass {k} draws into another format than the first")) }
        if let Some((i, of)) = p.drawn.iter().find(|d| *d.1 >= k || *d.0 >= p.plan.textures.len()) { return no("row-order", format!("pass {k} reads as its texture {i} what pass {of} draws")) }
    }
    Ok(())
}

/// Draws the row while Vulkan waits. `make(k)` describes pass `k`; it is asked when the pictures are ours, in order, and what it says of a texture the row drew does not count. `submit(k, ..)`
/// right before job `k` goes. `m`'s kicker is of the passes' format.
pub fn land(m: &Maker, passes: &[Pass], make: &mut dyn FnMut(usize) -> Result<Ui, No>, turn: &dyn Turn, cpu: &dyn Cpu, submit: &mut dyn FnMut(usize, &Prepared) -> Result<(), No>) -> Landed {
    let mut held = Held(turn, TurnEnd::Untouched);
    let exec = Arc::clone(&m.kicker.exec);
    let (mut sent, mut size, mut waited) = (Vec::new(), Vec::new(), None);
    let made = (|| -> Result<(), Stop> {
        wanted(passes)?;
        // Before Vulkan waits: the buffers are nobody else's.
        if !passes.iter().all(|p| cpu.fill(p.at.fd, p.at.size, crate::iosgpu::UNWRITTEN)) { return Err(No("landing-look".into(), "the CPU cannot write a buffer".into()).into()) }
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        for (k, p) in passes.iter().enumerate() {
            let kicker = m.kicker.beside(p.at.target(&m.kicker.desc, (p.plan.width, p.plan.height))?);
            let m = &Maker { kicker: &kicker, base: m.base, pipes: m.pipes, reload: m.reload, rings: false };
            let mut pics = pictures_but(p.rec, p.plan, &p.drawn)?;
            let mut ui = make(k)?;
            // As a landing by itself (`uishared::land`): what the draws cover to the last pixel, over a clear to zero.
            if p.plan.undefined { (ui.undefined, ui.clear) = (false, [0; 2]) }
            if ui.pipes.iter().any(|p| p.vert.is_some()) { return Err(No("shared-vert".into(), "a vertex program of ours draws beside Vulkan's picture only".into()).into()) }
            for (&i, &of) in &p.drawn {
                let (from, t) = (&passes[of], ui.textures.get_mut(i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?);
                let bpp = uipass::texel_bytes(from.plan.format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", from.plan.format)))? as u64;
                // One picture in rows, whichever level of iOS's it stands for: asked for a further level, the GPU gives the only one there is (lodpic2 [phone]).
                (t.format, t.width, t.height, t.levels, t.bytes) = (from.plan.format as u32, from.plan.width, from.plan.height, 1, Arc::default());
                pics.textures.insert(i, Picture { id: COPIES | from.id, fd: from.at.fd, size: from.at.size, row: (from.at.bytes_per_row / bpp) as u32, width: t.width, height: t.height, format: from.plan.format, offset: 0 });
            }
            if let Some(i) = (0..p.plan.textures.len()).find(|i| !pics.textures.contains_key(i) && p.rec.textures[&p.plan.textures[*i].0].late.is_none()) {
                return Err(No("shared-copy".into(), format!("texture {i} of pass {k} is not in shared memory")).into());
            }
            let job = prepare(m, &ui, &Pictures { target: no("shared-none", "it lands"), ..pics }, p.rec)?;
            if job.desc.layout.image_size != p.at.size {
                return Err(No("landing-length".into(), format!("job {k} was laid for a target of {:#x} bytes, the buffer has {:#x}", job.desc.layout.image_size, p.at.size)).into());
            }
            // The jobs wait for each other on the GPU. All other jobs of this session go on as its settings say.
            let was = exec.ui_fences(true);
            waited.get_or_insert(was);
            if exec.ui_slots() < passes.len() { return Err(No("row-slots".into(), format!("{} passes, and {} jobs at once", passes.len(), exec.ui_slots())).into()) }
            submit(k, &job)?;
            let after: Vec<u64> = p.drawn.values().map(|&of| sent[of]).collect::<BTreeSet<_>>().into_iter().collect();
            let beside = crate::uisession::Beside { ta: &job.ta, textures: &job.textures, texels: &job.texels, landing: Some(p.landing), ..Default::default() };
            let t = exec.ui_lay(&crate::uisession::Job { desc: &job.desc, snap: &job.snap, fill: None, before: None, after: &after, anew: false, changes: crate::uipool::changes(&job.snap), source: None, onto: None,
                unordered: false, beside }).map_err(step)?;
            exec.ui_kick(t, Some(&|| turn.wait(Duration::ZERO))).map_err(step)?;
            sent.push(t);
            size.push(((job.desc.target.bytes_per_pixel() * ui.width as u64) as usize, ui.height));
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
    let ours: Option<Vec<_>> = passes.iter().zip(&size).map(|(p, &(row, h))| cpu.look(p.at.fd, p.at.size).map(|b| p.at.rows(&b, row, h))).collect();
    lap("look");
    ours.map_or_else(|| Landed::Over("the CPU cannot read a landing buffer".into()), Landed::Drawn)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Fake, Hands, case, kicker};
    use super::*;
    use crate::uisession::LandingBuffer;

    /// Three passes, each reading the picture of the one before: Vulkan is waited for once, every job goes without waiting for the one before on the CPU, and the kernel is told whom it comes
    /// after; Vulkan goes on once, untouched, behind the last, and only then the pictures are read. One that is refused, or a job that never ends, ends the row.
    #[test]
    fn a_row_is_one_turn_and_the_gpu_keeps_its_order() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_is_one_turn_and_the_gpu_keeps_its_order") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let (first, plan, ui) = c.made();
        let source = first.textures[&3].shared.unwrap();
        // iOS's texture of the later ones: its levels are in nobody's shared memory, and no copy of them comes.
        let t = c.rec.textures.get_mut(&3).unwrap();
        (t.shared, t.late, t.pixel_format) = (None, None, BGRA8);
        let later = Arc::new(c.rec.clone());
        let i = plan.textures.iter().position(|t| t.0 == 3).unwrap();
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        let fds = [70, 71, 72, 73];
        let sizes: Vec<_> = [(source.fd, source.size)].into_iter().chain(fds.map(|f| (f, size))).collect();
        let at = |fd: i32| Buffer { fd, offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false };
        // `n` passes; `drawn(k)`: whose picture pass k reads; `stops`: the job that is not to go.
        let go = |n: usize, drawn: &dyn Fn(usize) -> Option<usize>, stops: usize, hangs: bool, spoil: &dyn Fn(&mut Plan)| {
            let (k, seen) = kicker(&c.dir, &c.base, &sizes, hangs);
            seen.lock().unwrap().open = Some(Default::default());
            let mut buffers: Vec<_> = fds.iter().map(|&f| LandingBuffer::made(f, Arc::new(()))).collect();
            let landings: Vec<_> = buffers.iter_mut().map(|b| b.next().unwrap()).collect();
            let mut spoiled = plan.clone();
            spoil(&mut spoiled);
            let passes: Vec<_> = (0..n).map(|k| Pass { rec: if k == 0 { &first } else { &later }, plan: if k == 1 { &spoiled } else { &plan }, at: at(fds[k]), id: 200 + k as u64, landing: &landings[k],
                drawn: drawn(k).map(|of| (i, of)).into_iter().collect(), covered: false }).collect();
            let turn = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let cpu = Hands { seen: Some(seen.clone()), looks: vec![1, 2, 3].into(), ..Hands::default() };
            let end = land(&c.maker(&k), &passes, &mut |_| Ok(ui.clone()), &turn, &cpu, &mut |k, _| if k == stops { no("told", "to stop") } else { Ok(()) });
            drop(passes);
            drop(landings);
            let free = buffers.iter_mut().filter_map(|b| b.next()).count();
            let mut log = seen.lock().unwrap();
            (end, std::mem::take(&mut log.order).join(" "), log.behind.clone(), log.imported.clone(), turn.ends.take(), free)
        };
        let before = |k: usize| k.checked_sub(1);
        let (end, order, behind, imported, ends, free) = go(3, &before, 9, false, &|_| ());
        assert!(end == Landed::Drawn((1..4).map(|b| vec![b; 100 * 4 * 36]).collect()), "{:?}", if let Landed::Drawn(_) = end { "other pictures".into() } else { format!("{end:?}") });
        assert_eq!(order, format!("fill fill fill wait import {} import 70 wait kick import 70 import 71 wait kick import 71 import 72 wait kick done Untouched look look look", source.fd));
        assert_eq!((behind, ends, free), (vec![false, true, true], vec![TurnEnd::Untouched], 4), "the first waits for nobody, each other one for the one before");
        // Each buffer is the target of one job and the texture of the next, whole, at two addresses.
        for fd in [70, 71] {
            let v: Vec<_> = imported.iter().filter(|x| x.0 == fd).collect();
            assert!(v.len() == 2 && v[0].1 == RELOCATED_TARGET_VA && v[1].1 != v[0].1 && v.iter().all(|x| x.2 == size), "{v:x?}");
        }
        println!("KIND a row of three: {order}");
        // Refused before the second goes: the first is waited for, and Vulkan draws the whole row.
        let (end, order, behind, _, ends, free) = go(3, &before, 1, false, &|_| ());
        assert_eq!((end, behind, ends, free), (Landed::NotDrawn(No("told".into(), "to stop".into())), vec![false], vec![TurnEnd::Untouched], 4));
        assert!(order.ends_with("kick done Untouched"), "{order}");
        // No end: Broken, and its buffers are given to nobody. How many went by then does not matter.
        let (end, _, _, _, ends, free) = go(3, &before, 9, true, &|_| ());
        assert!(matches!(end, Landed::Over(_)) && ends == [TurnEnd::Broken] && free < 4, "{end:?}, {free} free");
        // By name, before Vulkan is asked.
        let class = |x: (Landed, String, Vec<bool>, Vec<(i32, u64, u64)>, Vec<TurnEnd>, usize)| { assert!(!x.1.contains("wait") && x.4 == [TurnEnd::Untouched], "{}", x.1); match x.0 { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") } };
        assert_eq!(class(go(3, &before, 9, false, &|p| p.load = true)), "row-load");
        assert_eq!(class(go(3, &before, 9, false, &|p| p.undefined = true)), "row-undefined");
        assert_eq!(class(go(3, &before, 9, false, &|p| p.format = uipass::RGBA16F)), "row-format");
        assert_eq!(class(go(3, &|k| Some(k), 9, false, &|_| ())), "row-order");
        // More passes than jobs at once: said before any job goes.
        let (end, order, ..) = go(4, &before, 9, false, &|_| ());
        assert!(matches!(&end, Landed::NotDrawn(n) if n.0 == "row-slots") && !order.contains("kick"), "{end:?} {order}");
    }

    /// A pass that neither loads nor clears goes in a row where its draws were seen to cover every pixel, at any place of it, and every job is word for word that of a row whose pass clears to zero.
    /// Where they were not, the row is refused by name before Vulkan is asked.
    #[test]
    fn a_row_draws_undefined_contents_as_a_clear() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_draws_undefined_contents_as_a_clear") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        let fds = [70, 71, 72];
        // Of `load` 0 the pass at `at`, the others clear.
        let mut go = |load: u64, at: usize, covered: bool| {
            let mut made = |load: u64| { c.rec.colors[0].load = load; c.made() };
            let (clear, this) = (made(2), made(load));
            assert_eq!((this.1.undefined, this.1.load, this.1.clear), (load == 0, false, [0; 2]));
            let source = clear.0.textures[&3].shared.unwrap();
            let sizes: Vec<_> = [(source.fd, source.size)].into_iter().chain(fds.map(|f| (f, size))).collect();
            let (k, seen) = kicker(&c.dir, &c.base, &sizes, false);
            seen.lock().unwrap().open = Some(Default::default());
            let mut buffers: Vec<_> = fds.iter().map(|&f| LandingBuffer::made(f, Arc::new(()))).collect();
            let landings: Vec<_> = buffers.iter_mut().map(|b| b.next().unwrap()).collect();
            let of = |k: usize| if k == at { &this } else { &clear };
            let i = clear.1.textures.iter().position(|t| t.0 == 3).unwrap();
            let passes: Vec<_> = (0..3).map(|k| Pass { rec: &of(k).0, plan: &of(k).1, at: Buffer { fd: fds[k], offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false }, id: 200 + k as u64,
                landing: &landings[k], drawn: k.checked_sub(1).map(|of| (i, of)).into_iter().collect(), covered: covered && k == at }).collect();
            let turn = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let mut jobs = Vec::new();
            let end = land(&c.maker(&k), &passes, &mut |k| Ok(of(k).2.clone()), &turn, &Hands { seen: Some(seen.clone()), looks: vec![1, 2, 3].into(), ..Hands::default() },
                &mut |_, p| { jobs.push((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
            assert_eq!(turn.ends.take(), [TurnEnd::Untouched]);
            let order = seen.lock().unwrap().order.join(" ");
            (end, jobs, order)
        };
        for at in 0..3 {
            let (end, want, order) = go(2, at, false);
            assert!(matches!(end, Landed::Drawn(_)) && want.len() == 3, "{order}");
            let (end, jobs, order) = go(0, at, true);
            assert!(matches!(end, Landed::Drawn(_)), "{at}: {end:?}");
            assert!(jobs == want, "{at}: not the jobs of a row that clears");
            println!("KIND a row whose pass {at} has undefined contents: the jobs of a clear; {order}");
            let (end, jobs, order) = go(0, at, false);
            assert!(matches!(&end, Landed::NotDrawn(n) if n.0 == "row-undefined") && jobs.is_empty() && !order.contains("wait") && !order.contains("kick"), "{at}: {end:?} {order}");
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
            let pass = Pass { rec: &rec, plan: &plan, at: Buffer { fd: 70, offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false }, id: 200, landing: &landing, drawn: BTreeMap::new(), covered: false };
            let turn = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let mut make = |_: usize| Ok(Ui { textures: crate::turn::textures_but(&rec, &plan, &BTreeMap::new())?, ..ui.clone() });
            let end = land(&c.maker(&k), &[pass], &mut make, &Comes(&turn, late, comes), &Hands { seen: Some(seen.clone()), looks: vec![1].into(), ..Hands::default() }, &mut |_, _| Ok(()));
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
