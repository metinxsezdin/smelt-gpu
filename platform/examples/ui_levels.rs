// ui_levels: does the GPU put a chain of levels into the texture unit's own order (`uilevels`), and what does it cost?
//
//   ui_levels [--dry] [--row=NAME,...] PM4DIR JOBSDIR OUTDIR NAME...
//
// JOBSDIR/NAME: a finished job (tri.cmd, tri_va.bin) and size.txt: `WIDTH HEIGHT placed|rows BYTES`. Each NAME goes alone, in the order given: one submit, no retry, its target filled with 0x5a first. OUTDIR/NAME.bin gets the
// target's first BYTES bytes: whether they are right is the reader's to say (pvr/sh/genlevelpic.py), not this program's. It ends at a picture that is all filling (a dropped job).
// --row: afterwards, for each NAME in it, three rows of six of its job, laid into six address spaces first and then given to the kernel one behind the other; the first row is not counted. What is said is the distance between
// the ends of two 3Ds. Every picture of a row must be the one the job drew alone.
//
// Exit: 0 every fence in time, 2 refused and nothing sent, 3 refused or kernel error, 4 hang (nothing is freed), 5 a dropped job, or another picture in a row.

use smelt_cmd::desc::Desc;
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::pvrexec::ExecError;
use smelt_platform::uipass::TARGET;
use smelt_platform::uisession::{Beside, Ends, Job, Settings};
use smelt_platform::{HostRegion, PvrExecutor, uiclock, uilevels};
use std::path::Path;
use std::sync::Arc;

const ROW: usize = 6;
const FILL: u8 = 0x5a;

type End<T> = Result<T, (i32, String)>;

struct One { name: String, desc: Desc, snap: Snapshot, ta: Vec<u32>, bytes: usize }

/// `n` of the job one behind the other: their ends and what they drew.
fn go(exec: &PvrExecutor, a: &One, n: usize, is_dry: bool) -> End<(Vec<Ends>, Vec<Vec<u8>>)> {
    let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("{}: {e:?}", a.name));
    let lay = || exec.ui_lay(&Job { desc: &a.desc, snap: &a.snap, fill: Some(FILL), before: None, after: &[], anew: false, changes: None, source: None, onto: None, unordered: false, beside: Beside { ta: &a.ta, ..Default::default() } });
    let t = (0..n).map(|_| lay()).collect::<Result<Vec<u64>, _>>().map_err(ours)?;
    for &t in &t { exec.ui_kick(t, None).map_err(ours)? }
    let mut ends = Vec::new();
    for &t in &t {
        exec.ui_wait(t).map_err(ours)?;
        ends.push(match exec.ui_ends(t) { Some(e) => e, None if is_dry => Default::default(), None => return Err((3, "the kernel gave no times of our job".into())) });
    }
    let from = ends[0].kicked;
    let us = |f: fn(&Ends) -> u64| ends.iter().map(|e| f(e).saturating_sub(from) / 1000).collect::<Vec<_>>();
    println!("times: {}: called {:?}, returned {:?}, TA {:?}, 3D {:?} us", a.name, us(|e| e.kicked), us(|e| e.returned), us(|e| e.ta), us(|e| e.d3));
    let p = t.iter().map(|&t| { let p = exec.ui_picture(t, a.bytes).map_err(ours); exec.ui_release(t); p }).collect::<End<Vec<_>>>()?;
    Ok((ends, p))
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let (mut is_dry, mut rows, mut paths) = (false, vec![], vec![]);
    for a in std::env::args().skip(1) {
        if a == "--dry" { is_dry = true } else if let Some(r) = a.strip_prefix("--row=") { rows = r.split(',').map(String::from).collect() } else if a.starts_with("--") { return Err(u(format!("{a}?"))) } else { paths.push(a) }
    }
    let [pm4, jobs, out, names @ ..] = &paths[..] else { return Err(u("ui_levels [--dry] [--row=NAME,...] PM4DIR JOBSDIR OUTDIR NAME...".into())) };
    if names.is_empty() || rows.iter().any(|r| !names.contains(r)) { return Err(u("no job, or a row of one that does not go alone first".into())) }
    let mut base = IosBase::load_pm4(Path::new(pm4)).map_err(u)?;
    base.size = TARGET;
    let kicker = if is_dry { dry(Path::new(pm4), &base) } else { ReplayKicker::for_pm4(Path::new(pm4), &base) }.map_err(u)?;
    // All of them are read and refused, if they are, before anything goes.
    let all = names.iter().map(|name| {
        let (dir, no) = (Path::new(jobs).join(name), |e: String| u(format!("{name}: {e}")));
        let snap = Snapshot::load_tri(&dir).map_err(no)?;
        let told = std::fs::read_to_string(dir.join("size.txt")).map_err(|e| no(e.to_string()))?;
        let f: Vec<&str> = told.split_whitespace().collect();
        let n = |i: usize| f.get(i).and_then(|f| f.parse::<u32>().ok()).ok_or_else(|| no(format!("size.txt: {told}")));
        let plain = match f.get(2) { Some(&"placed") => false, Some(&"rows") => true, _ => return Err(no(format!("size.txt: {told}"))) };
        let (desc, ta) = uilevels::known(&kicker, &snap, (n(0)?, n(1)?), plain).map_err(no)?;
        let bytes = n(3)? as usize;
        if bytes == 0 || bytes as u64 > desc.layout.image_size { return Err(no(format!("{bytes} bytes of {:#x}", desc.layout.image_size))) }
        println!("job {name}: {}x{}, {}, {:#x} bytes, {bytes} looked at", desc.target.width, desc.target.height, f[2], desc.layout.image_size);
        Ok(One { name: name.clone(), desc, snap, ta, bytes })
    }).collect::<End<Vec<_>>>()?;
    let exec = &kicker.exec;
    exec.ui_with(Settings { slots: ROW, tails: true, look: false, append: false, timelines: false, fences: false });
    let (mut sent, mut drew) = (0, vec![]);
    for a in &all {
        let (ends, mut p) = go(exec, a, 1, is_dry)?;
        sent += 1;
        let p = p.remove(0);
        let left = p.as_chunks::<4>().0.iter().filter(|p| **p == [FILL; 4]).count();
        println!("ALONE {}: {} us from the TA's end to the 3D's, {left} of {} pixels as before", a.name, ends[0].d3.saturating_sub(ends[0].ta) / 1000, a.bytes / 4);
        std::fs::write(Path::new(out).join(format!("{}.bin", a.name)), &p).map_err(|e| (3, e.to_string()))?;
        if left == a.bytes / 4 && !is_dry { return Err((5, format!("RESULT: {}: DROPPED: nothing was drawn", a.name))) }
        drew.push(p);
    }
    for r in &rows {
        let (a, alone) = all.iter().zip(&drew).find(|x| &x.0.name == r).unwrap();
        let mut d = vec![];
        for round in 0..3 {
            let before = uiclock::now();
            let (ends, p) = go(exec, a, ROW, is_dry)?;
            sent += ROW;
            if let Some(i) = p.iter().position(|p| p != alone) { return Err((5, format!("RESULT: {r}: job {} of a row drew another picture", i + 1))) }
            let one: Vec<u64> = ends.windows(2).map(|w| w[1].d3.saturating_sub(w[0].d3) / 1000).collect();
            println!("row: {r} {}: ends {one:?} us apart, clock {before:?} to {:?} MHz", if round == 0 { "not counted" } else { "counted" }, uiclock::now());
            if round > 0 { d.extend(one) }
        }
        d.sort();
        println!("ARM {r}: {} us a job at the median ({} to {})", d[d.len() / 2], d[0], d[d.len() - 1]);
    }
    println!("RESULT: {sent} submits, every fence in time");
    Ok(0)
}

/// A kicker with no GPU behind it.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    use smelt_cmd::desc::{Format, Target, Tiling};
    let len = smelt_platform::uipass::ROOM;
    let p = Box::leak(vec![0u64; len / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
    // SAFETY: leaked, so it lives as long as the process; `len` bytes from the first page on lie in it.
    let region = unsafe { HostRegion::new(p.next_multiple_of(4096) as *mut u8, len, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(Arc::new(exec), desc, Default::default(), base)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { println!("ui_levels: {e}"); c });
    // Nothing is freed after a hang; and after none it need not be.
    std::process::exit(code);
}
