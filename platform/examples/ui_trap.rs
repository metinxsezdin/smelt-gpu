// ui_trap: does the GPU hold back the 3D of a job of ours alone (`uisession::Beside::pixels`, the kick's hCheckFence3D), so that its TA runs while the pass it reads is still drawn? iOS off, nothing of Vulkan's.
//
//   ui_trap [--dry] PM4DIR LONGDIR JOBDIR DISPLAYDIR
//
// The GPU draws one 3D after the other in any case, so a pair of jobs comes out right without any fence and shows nothing. Hence a trap, three jobs in three address spaces:
//   X  LONGDIR, a recorded pass with some 1.3 ms of 3D;
//   S  the source, JOBDIR: a recorded pass that loads. Its TA waits for X by the fence we have, so its 3D comes long after X's;
//   R  the reader, DISPLAYDIR: the display's recorded pass, which samples S's target (`uireplay::second`). Given right behind S: its TA runs beside X, and its 3D can go as soon as X's is over.
// Before each trial S's target holds what S loads. So R shows S's picture (NEW), what was there before (OLD), or neither. Three kinds of trial, turned about, three times each:
//   CPU   R is given when the CPU has seen S's end          must be NEW
//   NONE  R waits for nothing                               OLD: the trap works
//   F3D   R's 3D waits for S, and its TA for nothing        the question
// 27 submits, no retry; the limits of 5 and 20 ms are the executor's. The picture alone decides; the kernel's times are printed beside it.
// Exit: 0 it holds, 2 refused (nothing sent), 3 refused or kernel error, 4 hang, 5 it does not hold, or a picture is neither, 6 the trap is none: says nothing.

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::ExecError;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay::{self, BYTES, PAGES, ROW};
use smelt_platform::uisession::{Beside, Ends, Job, Settings, Source};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Cpu, None, F3d }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows { New, Old, Neither }

type End<T> = Result<T, (i32, String)>;

fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    let p = Box::leak(vec![0u64; ROOM / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; ROOM bytes from the first page on lie in it.
    let region = unsafe { smelt_platform::HostRegion::new((p.next_multiple_of(4096)) as *mut u8, ROOM, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = smelt_platform::PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(std::sync::Arc::new(exec), desc, Default::default(), base)
}

fn picture(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let b = std::fs::read(dir.join(name)).map_err(|e| format!("refused: trap-picture: {name}: {e}"))?;
    if b.len() == BYTES { Ok(b) } else { Err(format!("refused: trap-picture: {name} has {} bytes, a 780x1740 picture {BYTES}", b.len())) }
}

/// Whether a recorded pass's vertices read no picture, by what was written down with it: their place in the draws is `(Vertex, n)` among the textures.
fn pixels_alone(dir: &Path) -> Result<(), String> {
    let told = std::fs::read_to_string(dir.join("pass.txt")).map_err(|e| format!("refused: kick-3d-fence-vertex-reads: pass.txt: {e}"))?;
    let (_, draws) = told.split_once("\ndraws ").ok_or("refused: kick-3d-fence-vertex-reads: pass.txt has no draws")?;
    let mut read = 0;
    for part in draws.split("textures: {").skip(1) {
        let of = &part[..part.find("samplers").unwrap_or(part.len())];
        if of.contains("Vertex") { return Err("refused: kick-3d-fence-vertex-reads: a vertex stage of the reader has a picture".into()) }
        read += of.matches("Fragment").count();
    }
    if read == 0 { Err("refused: kick-3d-fence-vertex-reads: no pixel stage of the reader is told to have a picture".into()) } else { Ok(()) }
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    let [pm4, long, job, display] = &args[is_dry as usize..] else { return Err(u("ui_trap [--dry] PM4DIR LONGDIR JOBDIR DISPLAYDIR".into())) };
    let [pm4, long, job, display] = [pm4, long, job, display].map(Path::new);
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let make = || if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u);
    let mut say = |l: String| println!("{l}");
    let mut load = |dir: &Path, what: &str| -> End<(Desc, Snapshot, Vec<u8>, Vec<u8>)> {
        let s = Snapshot::load_tri(dir).map_err(u)?;
        let k = uireplay::known(&mut make()?, &s, BGRA8, &mut say).ok_or_else(|| u(format!("refused: trap-job: {what} is not a job this kicker finished")))?;
        if !k.load { return Err(u(format!("refused: trap-job: {what} does not load its target"))) }
        let (theirs, before) = (picture(dir, "vulkan.bgra").map_err(u)?, picture(dir, "before.bgra").map_err(u)?);
        if theirs == before { return Err(u(format!("refused: trap-job: {what} changes no pixel"))) }
        Ok((k.desc, s, theirs, before))
    };
    let (xd, xs, x_theirs, x_before) = load(long, "the long job")?;
    let (sd, ss, new, old) = load(job, "the source")?;
    pixels_alone(display).map_err(u)?;
    let shown = uireplay::second(&mut make()?, &Snapshot::load_tri(display).map_err(u)?, &mut |l| println!("{l}")).map_err(u)?;
    // The two pictures must not be right for one another, or NEW and OLD could not be told apart.
    println!("the source changes {} of {} pixels", uireplay::apart(&new, &old), BYTES / 4);
    let right = |of: &[u8], p: &[u8]| uireplay::shown(of, p).0.starts_with("RIGHT");
    let shows = |p: &[u8]| match (right(&new, p), right(&old, p)) { (true, false) => Shows::New, (false, true) => Shows::Old, _ => Shows::Neither };

    let kicker = std::mem::ManuallyDrop::new(make()?);
    let exec = &kicker.exec;
    let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("{e:?}"));
    exec.ui_with(Settings { slots: 3, tails: true, look: false, append: false, timelines: false, fences: true });
    exec.ui_let_pixels_wait().map_err(ours)?;
    let (mut seen, mut sent): (Vec<(Kind, Shows)>, usize) = (Vec::new(), 0);
    let mut trial = |kind: Kind| -> End<Shows> {
        let pitch = |d: &Desc| d.target.row_pitch() as usize;
        let base = |desc, snap| Job { desc, snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside::default() };
        let x = exec.ui_lay(&Job { before: Some((&x_before, ROW, pitch(&xd))), ..base(&xd, &xs) }).map_err(ours)?;
        let s = exec.ui_lay(&Job { before: Some((&old, ROW, pitch(&sd))), after: &[x], ..base(&sd, &ss) }).map_err(ours)?;
        let after = [s];
        let r = exec.ui_lay(&Job { after: if kind == Kind::None { &[] } else { &after }, source: Some(Source { va: shown.va, len: PAGES, job: s }), unordered: kind == Kind::None,
            beside: Beside { pixels: kind == Kind::F3d, ..Beside::default() }, ..base(&shown.desc, &shown.job) }).map_err(ours)?;
        exec.ui_kick(x, None).map_err(ours)?;
        exec.ui_kick(s, None).map_err(ours)?;
        if kind == Kind::Cpu { exec.ui_wait(s).map_err(ours)?; }
        exec.ui_kick(r, None).map_err(ours)?;
        for t in [x, s, r] { exec.ui_wait(t).map_err(ours)?; }
        sent += 3;
        let e = [x, s, r].map(|t| exec.ui_ends(t).unwrap_or_default());
        let us = |f: fn(&Ends) -> u64| e.each_ref().map(|e| f(e).saturating_sub(e.kicked.min(f(e))) / 1000);
        let from = e[0].kicked;
        let at = |f: fn(&Ends) -> u64| e.each_ref().map(|e| f(e).saturating_sub(from) / 1000);
        println!("times: {kind:?}: X, S, R called {:?}, returned {:?}, TA {:?}, 3D {:?} us, waits {:?}, 3D after its own call {:?}", at(|e| e.kicked), at(|e| e.returned), at(|e| e.ta), at(|e| e.d3), e.each_ref().map(|e| e.waits), us(|e| e.d3));
        let [px, ps, pr] = [x, s, r].map(|t| exec.ui_picture(t, BYTES));
        let (px, ps, pr) = (px.map_err(ours)?, ps.map_err(ours)?, pr.map_err(ours)?);
        for t in [x, s, r] { exec.ui_release(t) }
        if is_dry { return Ok(Shows::Neither) }
        for (p, want, what) in [(&px, &x_theirs, "X"), (&ps, &new, "S")] {
            let bad = uireplay::apart(p, want);
            if bad > 0 { return Err((5, format!("RESULT: {kind:?}: {bad} pixels of {what} are not Vulkan's"))) }
        }
        let shows = shows(&pr);
        println!("trial: {kind:?}: R shows {shows:?}; against the new picture: {}", uireplay::shown(&new, &pr).0);
        // Nothing orders S and R there: a half-drawn S says only that the two were drawn at once.
        if shows == Shows::Neither && kind == Kind::None { return Err((6, "RESULT: SAYS NOTHING: NONE overlapped: R shows S half drawn; nothing more is sent".into())) }
        if shows == Shows::Neither || kind == Kind::Cpu && shows != Shows::New { return Err((5, format!("RESULT: {kind:?} shows {shows:?}: nothing more is sent"))) }
        Ok(shows)
    };
    let all = [Kind::Cpu, Kind::None, Kind::F3d];
    for round in 0..3 {
        for i in 0..3 {
            let kind = all[(round + i) % 3];
            let s = trial(kind)?;
            seen.push((kind, s));
            if kind == Kind::F3d && s == Shows::Old && !is_dry { break }
        }
        if seen.iter().any(|x| *x == (Kind::F3d, Shows::Old)) { break }
    }
    println!("{sent} submits{}", if is_dry { ", none of them real" } else { "" });
    if is_dry { return Ok(0) }
    let n = |k, s| seen.iter().filter(|x| **x == (k, s)).count();
    let (line, code) = if n(Kind::F3d, Shows::Old) > 0 { ("DOES NOT HOLD: the 3D did not wait", 5) }
        else if n(Kind::None, Shows::Old) < 2 { ("SAYS NOTHING: without a wait the reader saw the new picture too", 6) }
        else { ("HOLDS: the 3D waits alone", 0) };
    println!("RESULT: {line}; CPU new {}, NONE old {} new {}, F3D new {} old {}", n(Kind::Cpu, Shows::New), n(Kind::None, Shows::Old), n(Kind::None, Shows::New), n(Kind::F3d, Shows::New), n(Kind::F3d, Shows::Old));
    Ok(code)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { println!("ui_trap: {e}"); c });
    // Nothing is freed after a hang; and after none it need not be.
    std::process::exit(code);
}
