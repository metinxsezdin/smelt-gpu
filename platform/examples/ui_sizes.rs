// ui_sizes: what does a job of ours cost the GPU by the size of its target? In a shadow run every pass goes into the corner of 780x1740, an 8x9 one too; into iOS's own image it has a target of its size.
//
//   ui_sizes [--dry] [--cut=JOBDIR | --spill | --plug=JOBDIR] PM4DIR JOBDIR...
//
// JOBDIR: recorded passes of iOS's that came out equal (`SMELT_UI_DUMP`), into BGRA8, with vulkan.bgra (the pass's own size) and, if it loads its target, before.bgra. Each is sent as recorded (FULL) and, if it
// is smaller than 780x1740, with the target cut to the pass (CUT, `uireplay::cut`): the same draws, the same programs, the same data.
// `--cut=` names a JOBDIR that is sent cut alone.
// `--spill`: another question. Each job as recorded (FULL) and with the memory behind a partial render (SPILL, `SMELT_UI_SPILL`), nothing cut, in one block of three rows: does it draw the same picture, and
// in the same time? 18 submits for each arm. Jobs of a shadow run, whose target is 780x1740 whatever the pass's size.
// `--plug=`: a third one: is the first job's start on a GPU with nothing to do in the distances? One JOBDIR, cut to its size: rows of six of it alone (PLAIN), and behind one long job (PLUGGED: this JOBDIR, a
// full-size pass, in a slot of its own), so that all six wait in the queue when the first of them can begin. Five rounds of both, PLAIN first in the odd ones: 65 submits. The first round is not counted.
//
// Rows of six jobs, laid into six address spaces first and then given to the kernel one behind the other, so the GPU has the next one while it draws. What is measured is the distance between the ends of the
// 3D of two in a row, by the kernel's times of their fences: what one more job costs. An arm's block is a row that is not counted (it makes the slots and wakes the GPU) and two that are. All arms once, then all
// arms once more in the other order. Every picture is compared with Vulkan's; the first that is not equal ends the program.
//
// Submits: 36 for each arm, no retry; the limits of 5 and 20 ms are the executor's, each job's time counts from the end of the one before. A hang: nothing is freed, exit 4.
// Exit: 0 measured (the bars are in the package's README.txt), 2 refused, nothing sent, 3 refused or kernel error, 4 hang, 5 a picture is wrong.

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;
use smelt_kmd::Transport;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::pvrexec::ExecError;
use smelt_platform::uipass::{BGRA8, TARGET};
use smelt_platform::uireplay;
use smelt_platform::uisession::{Beside, Job, Settings};
use smelt_platform::{HostRegion, PvrExecutor, uiclock};
use std::path::Path;
use std::sync::Arc;

const ROW: usize = 6;

type End<T> = Result<T, (i32, String)>;

/// One way to draw one pass, and what its counted rows gave: (block, distances in ns, the clock before and after).
struct Arm { name: String, size: (u32, u32), desc: Desc, snap: Snapshot, ta: Vec<u32>, theirs: Arc<Vec<u8>>, before: Option<Arc<Vec<u8>>>, rows: Vec<(usize, Vec<u64>, [Option<u32>; 2])> }

fn mid(v: &[u64]) -> (u64, u64, u64) {
    let mut v = v.to_vec();
    v.sort();
    if v.is_empty() { return (0, 0, 0) }
    (v[v.len() / 10], v[v.len() / 2], v[v.len() * 9 / 10])
}

/// A row of the arm, behind `plug` if there is one: the ends of the 3Ds, in order, the plug's first.
fn row(exec: &PvrExecutor, plug: Option<&Arm>, a: &Arm, is_dry: bool) -> End<Vec<u64>> {
    let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("{}: {e:?}", a.name));
    let arms: Vec<&Arm> = plug.into_iter().chain(std::iter::repeat_n(a, ROW)).collect();
    let pitch = |a: &Arm| a.desc.target.row_pitch() as usize;
    let of = |a: &Arm| (4 * a.size.0 as usize, a.size.1 as usize);
    let lay = |a: &Arm| exec.ui_lay(&Job { desc: &a.desc, snap: &a.snap, fill: Some(0x5a), before: a.before.as_deref().map(|b| (&b[..], of(a).0, pitch(a))), after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
        beside: Beside { ta: &a.ta, ..Default::default() } });
    let t = arms.iter().map(|a| lay(a)).collect::<Result<Vec<u64>, _>>().map_err(ours)?;
    for &t in &t { exec.ui_kick(t, None).map_err(ours)? }
    let mut ends = Vec::new();
    for &t in &t {
        exec.ui_wait(t).map_err(ours)?;
        ends.push(match exec.ui_ends(t) { Some(e) => e, None if is_dry => Default::default(), None => return Err((3, "the kernel gave no times of our job".into())) });
    }
    // Whether the GPU had the next job while it drew one, or waited for our calls: from the first call on, each call's begin and return, and the ends of the TAs and 3Ds.
    let from = ends[0].kicked;
    let us = |f: fn(&smelt_platform::uisession::Ends) -> u64| ends.iter().map(|e| f(e).saturating_sub(from) / 1000).collect::<Vec<_>>();
    println!("times: {}: called {:?}, returned {:?}, TA {:?}, 3D {:?} us", a.name, us(|e| e.kicked), us(|e| e.returned), us(|e| e.ta), us(|e| e.d3));
    let ends: Vec<u64> = ends.iter().map(|e| e.d3).collect();
    for (i, (&t, a)) in t.iter().zip(&arms).enumerate() {
        let (pitch, (w, h)) = (pitch(a), of(a));
        let p = exec.ui_picture(t, pitch * h).map_err(ours)?;
        let bad = p.chunks(pitch).take(h).zip(a.theirs.chunks_exact(w)).flat_map(|(o, v)| o[..w].as_chunks::<4>().0.iter().zip(v.as_chunks::<4>().0)).filter(|(o, v)| o != v).count();
        if bad > 0 && !is_dry { return Err((5, format!("RESULT: {}: job {} of a row: {bad} of {} pixels are not Vulkan's", a.name, i + 1, w * h / 4))) }
        exec.ui_release(t);
    }
    Ok(ends)
}

/// `--plug`: rows of `a` alone and behind `long`.
fn plugged(exec: &PvrExecutor, long: &Arm, a: &Arm, is_dry: bool) -> End<i32> {
    exec.ui_with(Settings { slots: ROW + 1, tails: true, look: false, append: false, timelines: false, fences: false });
    // The last end less the first, over the distances between the six; behind the plug also from its own end on.
    let (mut each, mut behind, mut sent) = ([vec![], vec![]], vec![], 0);
    for round in 1..=5 {
        for with in if round % 2 == 1 { [false, true] } else { [true, false] } {
            let before = uiclock::now();
            let ends = row(exec, with.then_some(long), a, is_dry)?;
            sent += ends.len();
            let six = &ends[ends.len() - ROW..];
            let us = six[ROW - 1].saturating_sub(six[0]) / 1000 / (ROW as u64 - 1);
            println!("row: {} {} round {round}{}: {us} us a job, clock {before:?} to {:?} MHz", a.name, if with { "PLUGGED" } else { "PLAIN" }, if round == 1 { ", not counted" } else { "" }, uiclock::now());
            if round == 1 { continue }
            each[with as usize].push(us);
            if with { behind.push(six[ROW - 1].saturating_sub(ends[0]) / 1000 / ROW as u64) }
        }
    }
    let [plain, plug] = each.map(|v| mid(&v));
    println!("ARM {} PLAIN {} us a job at the median ({} to {}); PLUGGED {} ({} to {}), from the plug's end on {}", a.name, plain.1, plain.0, plain.2, plug.1, plug.0, plug.2, mid(&behind).1);
    println!("RESULT: {sent} submits, every picture as Vulkan's");
    Ok(0)
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    let usage = || u("ui_sizes [--dry] [--cut=JOBDIR | --spill | --plug=JOBDIR] PM4DIR JOBDIR...".into());
    let rest = &args[is_dry as usize..];
    let alone = rest.first().and_then(|a| a.strip_prefix("--cut="));
    let spill = rest.first().is_some_and(|a| a == "--spill");
    let plug = rest.first().and_then(|a| a.strip_prefix("--plug="));
    let [pm4, jobs @ ..] = &rest[(alone.is_some() || spill || plug.is_some()) as usize..] else { return Err(usage()) };
    if jobs.is_empty() || alone.is_some_and(|a| jobs.iter().all(|j| j != a)) || plug.is_some() && jobs.len() != 1 { return Err(usage()) }
    let mut base = IosBase::load_pm4(Path::new(pm4)).map_err(u)?;
    base.size = TARGET;
    let mut kicker = if is_dry { dry(Path::new(pm4), &base) } else { ReplayKicker::for_pm4(Path::new(pm4), &base) }.map_err(u)?;
    let mut arms = Vec::new();
    for job in jobs {
        let dir = Path::new(job);
        let no = |e: String| u(format!("{job}: {e}"));
        let mut s = Snapshot::load_tri(dir).map_err(no)?;
        smelt_platform::kickopts::table(&mut s).map_err(no)?;
        let k = uireplay::known(&mut kicker, &s, BGRA8, &mut |l| println!("{l}")).ok_or_else(|| no("not a job this kicker finished".into()))?;
        // pass.txt: `pass N WxH functions ...`.
        let told = std::fs::read_to_string(dir.join("pass.txt")).map_err(|e| no(e.to_string()))?;
        let size = told.split(' ').nth(2).and_then(|s| { let (w, h) = s.split_once('x')?; Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)) }).ok_or_else(|| no("pass.txt says no size".into()))?;
        let bytes = 4 * size.0 as usize * size.1 as usize;
        let read = |n: &str| std::fs::read(dir.join(n)).map_err(|e| no(format!("{n}: {e}"))).and_then(|b| if b.len() == bytes { Ok(Arc::new(b)) } else { Err(no(format!("{n}: {} bytes, not {bytes}", b.len()))) });
        let theirs = read("vulkan.bgra")?;
        let before = if k.load { Some(read("before.bgra")?) } else { None };
        // A dropped job leaves the fill, or what was there: that must not look right.
        let still = match &before { Some(b) => uireplay::apart(&theirs, b), None => theirs.as_chunks::<4>().0.iter().filter(|p| **p != [0x5a; 4]).count() };
        if still == 0 { return Err(no("refused: a job that draws nothing would look the same".into())) }
        let name = |how: &str| format!("{}x{} {how}", size.0, size.1);
        if spill {
            let to = (k.desc.target.width, k.desc.target.height);
            let mut with = s.clone();
            smelt_platform::kickopts::spill(to.0, to.1).and_then(|m| m.lay(&mut with)).map_err(no)?;
            arms.push(Arm { name: name(&format!("SPILL {}", arms.len() / 2 + 1)), size, desc: k.desc.clone(), snap: with, ta: vec![], theirs: theirs.clone(), before: before.clone(), rows: vec![] });
            arms.push(Arm { name: name(&format!("FULL {}", arms.len() / 2 + 1)), size, desc: k.desc, snap: s, ta: vec![], theirs, before, rows: vec![] });
            println!("job {job}: {}x{}, load {}", size.0, size.1, k.load);
            continue;
        }
        if size != TARGET {
            let (desc, snap, ta) = uireplay::cut(&base, &kicker, &s, &k, size).map_err(no)?;
            arms.push(Arm { name: name("CUT"), size, desc, snap, ta, theirs: theirs.clone(), before: before.clone(), rows: vec![] });
        }
        println!("job {job}: {}x{}, load {}, target {} bytes{}", size.0, size.1, k.load, k.desc.layout.image_size, arms.last().filter(|_| size != TARGET).map(|a| format!(", cut {}", a.desc.layout.image_size)).unwrap_or_default());
        if (alone == Some(job.as_str()) || plug.is_some()) && size != TARGET { continue }
        arms.push(Arm { name: name("FULL"), size, desc: k.desc, snap: s, ta: vec![], theirs, before, rows: vec![] });
    }
    if let Some(dir) = plug {
        let no = |e: String| u(format!("{dir}: {e}"));
        let mut s = Snapshot::load_tri(Path::new(dir)).map_err(no)?;
        smelt_platform::kickopts::table(&mut s).map_err(no)?;
        let k = uireplay::known(&mut kicker, &s, BGRA8, &mut |l| println!("{l}")).ok_or_else(|| no("not a job this kicker finished".into()))?;
        let read = |n: &str| std::fs::read(Path::new(dir).join(n)).map_err(|e| no(format!("{n}: {e}"))).and_then(|b| if b.len() == 4 * (TARGET.0 * TARGET.1) as usize { Ok(Arc::new(b)) } else { Err(no(format!("{n}: {} bytes", b.len()))) });
        if !k.load || arms.len() != 1 || arms[0].size == TARGET { return Err(no("refused: the plug is a pass that loads the full size, and the other job a smaller one".into())) }
        let (theirs, before) = (read("vulkan.bgra")?, read("before.bgra")?);
        if uireplay::apart(&theirs, &before) == 0 { return Err(no("refused: a job that draws nothing would look the same".into())) }
        let long = Arm { name: "PLUG".into(), size: TARGET, desc: k.desc, snap: s, ta: vec![], theirs, before: Some(before), rows: vec![] };
        return plugged(&kicker.exec, &long, &arms[0], is_dry);
    }
    let exec = &kicker.exec;
    exec.ui_with(Settings { slots: ROW, tails: true, look: false, append: false, timelines: false, fences: false });
    let n = arms.len();
    let mut sent = 0;
    for (block, i) in (0..n).map(|i| (0, i)).chain((0..n).rev().map(|i| (1, i))).filter(|b| !spill || b.0 == 0) {
        for counted in [false, true, true] {
            let before = uiclock::now();
            let ends = row(exec, None, &arms[i], is_dry)?;
            sent += ROW;
            let d: Vec<u64> = ends.windows(2).map(|w| w[1].saturating_sub(w[0])).collect();
            println!("row: {} block {block}{}: ends {:?} us apart, clock {before:?} to {:?} MHz", arms[i].name, if counted { "" } else { ", not counted" }, d.iter().map(|x| x / 1000).collect::<Vec<_>>(), uiclock::now());
            if counted { let c = [before, uiclock::now()]; arms[i].rows.push((block, d, c)) }
        }
    }
    for a in &arms {
        let of = |b: Option<usize>| a.rows.iter().filter(|r| b.is_none_or(|b| r.0 == b)).flat_map(|r| r.1.iter().map(|x| x / 1000)).collect::<Vec<_>>();
        let (lo, m, hi) = mid(&of(None));
        println!("ARM {:16} {m} us a job at the median ({lo} to {hi}); by block {} and {}", a.name, mid(&of(Some(0))).1, mid(&of(Some(1))).1);
    }
    println!("RESULT: {sent} submits, every picture as Vulkan's");
    Ok(0)
}

/// A kicker with no GPU behind it.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    use smelt_cmd::desc::{Format, Target, Tiling};
    let len = smelt_platform::uipass::ROOM;
    let p = Box::leak(vec![0u64; len / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; `len` bytes from the first page on lie in it.
    let region = unsafe { HostRegion::new(p.next_multiple_of(4096) as *mut u8, len, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn Transport>);
    let mut exec = PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(Arc::new(exec), desc, Default::default(), base)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { println!("ui_sizes: {e}"); c });
    // Nothing is freed after a hang; and after none it need not be.
    std::process::exit(code);
}
