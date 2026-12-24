// ui_sizes: what does a job of ours cost the GPU by the size of its target? In a shadow run every pass goes into the corner of 780x1740, an 8x9 one too; into iOS's own image it has a target of its size.
//
//   ui_sizes [--dry] [--cut=JOBDIR | --spill] PM4DIR JOBDIR...
//
// JOBDIR: recorded passes of iOS's that came out equal (`SMELT_UI_DUMP`), into BGRA8, with vulkan.bgra (the pass's own size) and, if it loads its target, before.bgra. Each is sent as recorded (FULL) and, if it
// is smaller than 780x1740, with the target cut to the pass (CUT, `uireplay::cut`): the same draws, the same programs, the same data.
// `--cut=` names a JOBDIR that is sent cut alone.
// `--spill`: another question. Each job as recorded (FULL) and with the memory behind a partial render (SPILL, `SMELT_UI_SPILL`), nothing cut, in one block of three rows: does it draw the same picture, and
// in the same time? 18 submits for each arm. Jobs of a shadow run, whose target is 780x1740 whatever the pass's size.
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

/// A row of the arm: the ends of the 3Ds, in order.
fn row(exec: &PvrExecutor, a: &Arm, is_dry: bool) -> End<Vec<u64>> {
    let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("{}: {e:?}", a.name));
    let pitch = a.desc.target.row_pitch() as usize;
    let (w, h) = (4 * a.size.0 as usize, a.size.1 as usize);
    let job = Job { desc: &a.desc, snap: &a.snap, fill: Some(0x5a), before: a.before.as_deref().map(|b| (&b[..], w, pitch)), after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
        beside: Beside { ta: &a.ta, ..Default::default() } };
    let t = (0..ROW).map(|_| exec.ui_lay(&job)).collect::<Result<Vec<u64>, _>>().map_err(ours)?;
    for &t in &t { exec.ui_kick(t, None).map_err(ours)? }
    let mut ends = Vec::new();
    for &t in &t {
        exec.ui_wait(t).map_err(ours)?;
        ends.push(match exec.ui_ends(t) { Some(e) => e.d3, None if is_dry => 0, None => return Err((3, "the kernel gave no times of our job".into())) });
    }
    for (i, &t) in t.iter().enumerate() {
        let p = exec.ui_picture(t, pitch * h).map_err(ours)?;
        let bad = p.chunks(pitch).take(h).zip(a.theirs.chunks_exact(w)).flat_map(|(o, v)| o[..w].as_chunks::<4>().0.iter().zip(v.as_chunks::<4>().0)).filter(|(o, v)| o != v).count();
        if bad > 0 && !is_dry { return Err((5, format!("RESULT: {}: job {} of a row: {bad} of {} pixels are not Vulkan's", a.name, i + 1, w * h / 4))) }
        exec.ui_release(t);
    }
    Ok(ends)
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    let usage = || u("ui_sizes [--dry] [--cut=JOBDIR | --spill] PM4DIR JOBDIR...".into());
    let rest = &args[is_dry as usize..];
    let alone = rest.first().and_then(|a| a.strip_prefix("--cut="));
    let spill = rest.first().is_some_and(|a| a == "--spill");
    let [pm4, jobs @ ..] = &rest[(alone.is_some() || spill) as usize..] else { return Err(usage()) };
    if jobs.is_empty() || alone.is_some_and(|a| jobs.iter().all(|j| j != a)) { return Err(usage()) }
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
        if alone == Some(job.as_str()) && size != TARGET { continue }
        arms.push(Arm { name: name("FULL"), size, desc: k.desc, snap: s, ta: vec![], theirs, before, rows: vec![] });
    }
    let exec = &kicker.exec;
    exec.ui_with(Settings { slots: ROW, tails: true, look: false, append: false, timelines: false, fences: false });
    let n = arms.len();
    let mut sent = 0;
    for (block, i) in (0..n).map(|i| (0, i)).chain((0..n).rev().map(|i| (1, i))).filter(|b| !spill || b.0 == 0) {
        for counted in [false, true, true] {
            let before = uiclock::now();
            let ends = row(exec, &arms[i], is_dry)?;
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
