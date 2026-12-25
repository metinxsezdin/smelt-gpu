// ui_sizes: what does a job of ours cost the GPU by the size of its target? In a shadow run every pass goes into the corner of 780x1740, an 8x9 one too; into iOS's own image it has a target of its size.
//
//   ui_sizes [--dry] [--cut=JOBDIR | --spill | --plug=JOBDIR | --row=WAITS] PM4DIR JOBDIR...
//
// JOBDIR: recorded passes of iOS's that came out equal (`SMELT_UI_DUMP`), into BGRA8, with vulkan.bgra (the pass's own size) and, if it loads its target, before.bgra. Each is sent as recorded (FULL) and, if it
// is smaller than 780x1740, with the target cut to the pass (CUT, `uireplay::cut`): the same draws, the same programs, the same data.
// `--cut=` names a JOBDIR that is sent cut alone.
// `--spill`: another question. Each job as recorded (FULL) and with the memory behind a partial render (SPILL, `SMELT_UI_SPILL`), nothing cut, in one block of three rows: does it draw the same picture, and
// in the same time? 18 submits for each arm. Jobs of a shadow run, whose target is 780x1740 whatever the pass's size.
// `--plug=`: a third one: is the first job's start on a GPU with nothing to do in the distances? One JOBDIR, cut to its size: rows of six of it alone (PLAIN), and behind one long job (PLUGGED: this JOBDIR, a
// full-size pass, in a slot of its own), so that all six wait in the queue when the first of them can begin. Nine rounds of PLUGGED, the first not counted, and PLAIN in rounds 1, 5 and 9: 81 submits. A
// PLUGGED row counts only if the sixth kick call had returned 50 us before the plug's 3D ended, and the clock was 396 MHz before and after it. The figure is from the plug's end to the last, over six: ends
// come in bunches, so the first of the six may be stamped with the plug's.
//
// Rows of six jobs, laid into six address spaces first and then given to the kernel one behind the other, so the GPU has the next one while it draws. What is measured is the distance between the ends of the
// 3D of two in a row, by the kernel's times of their fences: what one more job costs. An arm's block is a row that is not counted (it makes the slots and wakes the GPU) and two that are. All arms once, then all
// arms once more in the other order. Every picture is compared with Vulkan's; the first that is not equal ends the program.
//
// Submits: 36 for each arm, no retry; the limits of 5 and 20 ms are the executor's, each job's time counts from the end of the one before. A hang: nothing is freed, exit 4.
// `--row=`: a fourth: what does a row of passes save if it is given to the kernel at once? The JOBDIRs in order, each cut to its size, a slot for each; WAITS says for each which one it waits for (`-,1,2,-`: by
// its place in the row, from 1). EACH: a job is given when the CPU has seen the end of the one before, and nothing else is done between them. TOGETHER: all one behind the other, and the GPU waits for the 3D
// of the one named. Nine rounds of both, EACH first in the odd ones, the first not counted. The figure: from the return of the first call to the latest end of a 3D, over the number of jobs.
//
// Exit: 0 measured (the bars are in the package's README.txt), 2 refused, nothing sent, 3 refused or kernel error, 4 hang, 5 a picture is wrong.

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;
use smelt_kmd::Transport;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::pvrexec::ExecError;
use smelt_platform::uipass::{BGRA8, TARGET};
use smelt_platform::uireplay;
use smelt_platform::uisession::{Beside, Ends, Job, Settings};
use smelt_platform::{HostRegion, PvrExecutor, uiclock};
use std::path::Path;
use std::sync::Arc;

const ROW: usize = 6;

type End<T> = Result<T, (i32, String)>;

/// One way to draw one pass, and what its counted rows gave: (block, distances in ns, the clock before and after).
/// `undrawn`: nobody clears or loads its target, so what no draw touched holds our mark where Vulkan has zeros.
struct Arm { name: String, undrawn: bool, size: (u32, u32), desc: Desc, snap: Snapshot, ta: Vec<u32>, theirs: Arc<Vec<u8>>, before: Option<Arc<Vec<u8>>>, rows: Vec<(usize, Vec<u64>, [Option<u32>; 2])> }

fn mid(v: &[u64]) -> (u64, u64, u64) {
    let mut v = v.to_vec();
    v.sort();
    if v.is_empty() { return (0, 0, 0) }
    (v[v.len() / 10], v[v.len() / 2], v[v.len() * 9 / 10])
}

/// A row of the arm, behind `plug` if there is one: the ends of the 3Ds, in order, the plug's first.
fn row(exec: &PvrExecutor, plug: Option<&Arm>, a: &Arm, is_dry: bool) -> End<Vec<Ends>> {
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
    let us = |f: fn(&Ends) -> u64| ends.iter().map(|e| f(e).saturating_sub(from) / 1000).collect::<Vec<_>>();
    println!("times: {}: called {:?}, returned {:?}, TA {:?}, 3D {:?} us", a.name, us(|e| e.kicked), us(|e| e.returned), us(|e| e.ta), us(|e| e.d3));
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
    let (mut six_from_plug, mut five, mut plain, mut sent) = (vec![], vec![], vec![], 0);
    for round in 1..=9 {
        let both: &[bool] = match round { 1 | 9 => &[false, true], 5 => &[true, false], _ => &[true] };
        for &with in both {
            let before = uiclock::now();
            let ends = row(exec, with.then_some(long), a, is_dry)?;
            let clock = [before, uiclock::now()];
            sent += ends.len();
            let six = &ends[ends.len() - ROW..];
            let us = |from: u64, over: u64| six[ROW - 1].d3.saturating_sub(from) / 1000 / over;
            let (of_five, of_six) = (us(six[0].d3, ROW as u64 - 1), us(ends[0].d3, ROW as u64));
            // Not counted, and why.
            let not = if round == 1 { Some("the first round") } else if clock != [Some(396); 2] { Some("another clock") }
                else if with && six[ROW - 1].returned + 50_000 > ends[0].d3 { Some("the plug had ended, or nearly, when the sixth call returned") } else { None };
            println!("row: {} {} round {round}{}: {}last less first {of_five} us a job, clock {clock:?} MHz", a.name, if with { "PLUGGED" } else { "PLAIN" }, not.map(|n| format!(", NOT COUNTED ({n})")).unwrap_or_default(),
                if with { format!("from the plug's end {of_six} us a job; ") } else { String::new() });
            if not.is_some() { continue }
            if with { six_from_plug.push(of_six); five.push(of_five) } else { plain.push(of_five) }
        }
    }
    let line = |v: &[u64]| { let m = mid(v); format!("{} us a job at the median ({} to {}; {} rows)", m.1, m.0, m.2, v.len()) };
    println!("ARM {} PLUGGED, from the plug's end over six: {}", a.name, line(&six_from_plug));
    println!("ARM {} PLUGGED, last end less first over five: {}", a.name, line(&five));
    println!("ARM {} PLAIN, last end less first over five: {}", a.name, line(&plain));
    println!("RESULT: {sent} submits, every picture as Vulkan's");
    Ok(0)
}

/// Waits for the end of a job's 3D by its fence alone: the session is told later, and looks at nothing before.
fn ended(exec: &PvrExecutor, t: u64) -> Result<(), String> {
    #[repr(C)]
    struct PollFd { fd: i32, events: i16, revents: i16 }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, timeout: i32) -> i32;
        fn close(fd: i32) -> i32;
    }
    let mut p = PollFd { fd: exec.ui_fence(t).map_err(|e| format!("{e:?}"))?, events: 1, revents: 0 };
    // SAFETY: one descriptor of ours, closed here and nowhere else. Longer than the executor's own limits: whether they were kept is for it to say.
    let r = unsafe { let r = poll(&mut p, 1, 100); close(p.fd); r };
    if r == 1 { Ok(()) } else { Err(format!("job {t} did not end in 100 ms")) }
}

/// `--row`.
fn in_a_row(exec: &PvrExecutor, arms: &[Arm], waits: &[Option<usize>], is_dry: bool) -> End<i32> {
    // The GPU waits where a job names another (`fences`).
    exec.ui_with(Settings { slots: arms.len(), tails: true, look: false, append: false, timelines: false, fences: true });
    let n = arms.len();
    let ours = |i: usize, e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("job {}, {}: {e:?}", i + 1, arms[i].name));
    let (mut each, mut all, mut sent) = (vec![], vec![], 0);
    for round in 1..=9 {
        for together in if round % 2 == 1 { [false, true] } else { [true, false] } {
            let mut t: Vec<u64> = Vec::new();
            for (i, a) in arms.iter().enumerate() {
                let after: Vec<u64> = waits[i].filter(|_| together).map(|w| t[w]).into_iter().collect();
                let row = 4 * a.size.0 as usize;
                let job = Job { desc: &a.desc, snap: &a.snap, fill: Some(0x5a), before: a.before.as_deref().map(|b| (&b[..], row, a.desc.target.row_pitch() as usize)), after: &after, anew: false, changes: None, source: None,
                    onto: None, unordered: false, beside: Beside { ta: &a.ta, ..Default::default() } };
                t.push(exec.ui_lay(&job).map_err(|e| ours(i, e))?);
            }
            let clock = uiclock::now();
            for (i, &x) in t.iter().enumerate() {
                exec.ui_kick(x, None).map_err(|e| ours(i, e))?;
                // A job that does not end is the executor's to judge, below.
                if !together && !is_dry && let Err(why) = ended(exec, x) { println!("{why}"); break }
            }
            let mut ends = Vec::new();
            for (i, &x) in t.iter().enumerate() {
                exec.ui_wait(x).map_err(|e| ours(i, e))?;
                ends.push(match exec.ui_ends(x) { Some(e) => e, None if is_dry => Ends::default(), None => return Err((3, "the kernel gave no times of our job".into())) });
            }
            let clock = [clock, uiclock::now()];
            sent += n;
            let from = ends[0].kicked;
            let us = |f: fn(&Ends) -> u64| ends.iter().map(|e| f(e).saturating_sub(from) / 1000).collect::<Vec<_>>();
            let arm = if together { "TOGETHER" } else { "EACH" };
            println!("times: {arm}: called {:?}, returned {:?}, TA {:?}, 3D {:?} us, waits {:?}", us(|e| e.kicked), us(|e| e.returned), us(|e| e.ta), us(|e| e.d3), ends.iter().map(|e| e.waits).collect::<Vec<_>>());
            for (i, (&x, a)) in t.iter().zip(arms).enumerate() {
                let (pitch, w, h) = (a.desc.target.row_pitch() as usize, 4 * a.size.0 as usize, a.size.1 as usize);
                let p = exec.ui_picture(x, pitch * h).map_err(|e| ours(i, e))?;
                let mut p: Vec<u8> = p.chunks(pitch).take(h).flat_map(|r| &r[..w]).copied().collect();
                if a.undrawn { smelt_platform::uipass::unmark(&a.theirs, &mut p, 4); }
                let bad = uireplay::apart(&p, &a.theirs);
                if bad > 0 && !is_dry { return Err((5, format!("RESULT: {arm} round {round}: job {}, {}: {bad} of {} pixels are not Vulkan's", i + 1, a.name, w * h / 4))) }
                exec.ui_release(x);
            }
            let last = ends.iter().map(|e| e.d3).max().unwrap_or(0);
            let figure = last.saturating_sub(ends[0].returned) / 1000 / n as u64;
            let not = if round == 1 { Some("the first round") } else if clock != [Some(396); 2] { Some("another clock") }
                else if together && (2..n).any(|i| ends[i].returned > ends[i - 2].d3) { Some("the queue ran dry: a call returned after the job two places ahead had ended") } else { None };
            println!("row: {arm} round {round}{}: {figure} us a job, clock {clock:?} MHz", not.map(|n| format!(", NOT COUNTED ({n})")).unwrap_or_default());
            if not.is_none() { if together { &mut all } else { &mut each }.push(figure) }
        }
    }
    for (arm, v) in [("EACH", &each), ("TOGETHER", &all)] {
        let m = mid(v);
        println!("ARM {arm} {} us a job at the median ({} to {}; {} rows)", m.1, m.0, m.2, v.len());
    }
    println!("RESULT: {sent} submits, every picture as Vulkan's");
    Ok(0)
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    let usage = || u("ui_sizes [--dry] [--cut=JOBDIR | --spill | --plug=JOBDIR | --row=WAITS] PM4DIR JOBDIR...".into());
    let rest = &args[is_dry as usize..];
    let alone = rest.first().and_then(|a| a.strip_prefix("--cut="));
    let spill = rest.first().is_some_and(|a| a == "--spill");
    let plug = rest.first().and_then(|a| a.strip_prefix("--plug="));
    let waits = rest.first().and_then(|a| a.strip_prefix("--row="));
    let [pm4, jobs @ ..] = &rest[(alone.is_some() || spill || plug.is_some() || waits.is_some()) as usize..] else { return Err(usage()) };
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
        let undrawn = told.lines().next().is_some_and(|l| l.split(' ').any(|w| w == "dontcare"));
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
            arms.push(Arm { undrawn, name: name(&format!("SPILL {}", arms.len() / 2 + 1)), size, desc: k.desc.clone(), snap: with, ta: vec![], theirs: theirs.clone(), before: before.clone(), rows: vec![] });
            arms.push(Arm { undrawn, name: name(&format!("FULL {}", arms.len() / 2 + 1)), size, desc: k.desc, snap: s, ta: vec![], theirs, before, rows: vec![] });
            println!("job {job}: {}x{}, load {}", size.0, size.1, k.load);
            continue;
        }
        if size != TARGET {
            let (desc, snap, ta) = uireplay::cut(&base, &kicker, &s, &k, size).map_err(no)?;
            arms.push(Arm { undrawn, name: name("CUT"), size, desc, snap, ta, theirs: theirs.clone(), before: before.clone(), rows: vec![] });
        }
        println!("job {job}: {}x{}, load {}, target {} bytes{}", size.0, size.1, k.load, k.desc.layout.image_size, arms.last().filter(|_| size != TARGET).map(|a| format!(", cut {}", a.desc.layout.image_size)).unwrap_or_default());
        if (alone == Some(job.as_str()) || plug.is_some() || waits.is_some()) && size != TARGET { continue }
        arms.push(Arm { undrawn, name: name("FULL"), size, desc: k.desc, snap: s, ta: vec![], theirs, before, rows: vec![] });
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
        let long = Arm { undrawn: false, name: "PLUG".into(), size: TARGET, desc: k.desc, snap: s, ta: vec![], theirs, before: Some(before), rows: vec![] };
        return plugged(&kicker.exec, &long, &arms[0], is_dry);
    }
    if let Some(waits) = waits {
        let waits = waits.split(',').enumerate().map(|(i, w)| match w { "-" => Some(None), w => w.parse::<usize>().ok().filter(|w| (1..=i).contains(w)).map(|w| Some(w - 1)) }).collect::<Option<Vec<_>>>().ok_or_else(usage)?;
        if waits.len() != arms.len() || arms.len() < 3 { return Err(u(format!("{} jobs and {} waits", arms.len(), waits.len()))) }
        return in_a_row(&kicker.exec, &arms, &waits, is_dry);
    }
    let exec = &kicker.exec;
    exec.ui_with(Settings { slots: ROW, tails: true, look: false, append: false, timelines: false, fences: false });
    let n = arms.len();
    let mut sent = 0;
    for (block, i) in (0..n).map(|i| (0, i)).chain((0..n).rev().map(|i| (1, i))).filter(|b| !spill || b.0 == 0) {
        for counted in [false, true, true] {
            let before = uiclock::now();
            let ends: Vec<u64> = row(exec, None, &arms[i], is_dry)?.iter().map(|e| e.d3).collect();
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
