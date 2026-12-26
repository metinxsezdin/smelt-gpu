// ui_two: two questions a whole row of iOS's passes rests on, asked with recorded jobs (`smelt_platform::uitwo`). Run on the phone only with iOS shut down, its screen dark, and on the user's word.
//
//   ui_two split [--dry] PM4DIR JOBDIR DROPPEDDIR OUT     may a pass load from one buffer and store in another? Three submits at most, each looked at before the next:
//                                                         JOBDIR as today; the same loading from a second buffer; DROPPEDDIR, a job the GPU always dropped, in that form too
//   ui_two wait  [--dry] PM4DIR JOBDIR DISPLAYDIR OUT     does a job wait for two others? Nine submits: JOBDIR twice and then DISPLAYDIR, which samples the first one's target, three times
//
// PM4DIR, JOBDIR, DISPLAYDIR: as ui_replay --chain takes them (JOBDIR loads). DROPPEDDIR: its table of scissors ends too early, and is sent as it is. OUT: pictures go to OUT-<name>.raw.
// No retry. The first late or bad fence is the end. All that can be refused is refused before the first submit. --dry: no GPU, nothing is judged.
//
// Exit: 0 right, 2 usage or refused (nothing sent), 3 refused by the kernel, 4 a hang or a late fence (nothing is freed), 5 wrong, 6 says nothing.

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uifence::{self, Link, Shown};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay::{self, BYTES};
use smelt_platform::uitwo::{self, Judged};
use smelt_platform::{ExecError, kickopts};
use std::path::Path;

const USAGE: &str = "ui_two split|wait [--dry] PM4DIR JOBDIR DROPPEDDIR|DISPLAYDIR OUT";
type End = Result<i32, (i32, String)>;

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

/// Of a job that was sent: a hang ends the process, for nothing of it may be freed.
fn sent<T>(r: Result<T, ExecError>) -> Result<T, (i32, String)> {
    r.map_err(|e| {
        println!("RESULT FAIL {e:?}");
        if matches!(e, ExecError::Hang { .. } | ExecError::Hung) { std::process::exit(4) }
        (3, format!("{e:?}"))
    })
}

fn save(out: &str, name: &str, bytes: &[u8]) -> Result<(), (i32, String)> { std::fs::write(format!("{out}-{name}.raw"), bytes).map_err(|e| (3, format!("{out}-{name}.raw: {e}"))) }

/// A recorded job of a pass that loads, with the table of its scissors as it must be, and its Desc.
fn loads(kicker: &mut ReplayKicker, recorded: &Snapshot, what: &str) -> Result<(Desc, Snapshot), (i32, String)> {
    let mut s = recorded.clone();
    let [_, end] = kickopts::table(&mut s).map_err(|e| (2, e))?;
    let k = uireplay::known(kicker, &s, BGRA8, &mut |l| println!("{l}")).filter(|k| k.load).ok_or_else(|| (2, format!("refused: two-job: {what} is no job of this kicker's that loads its target")))?;
    println!("{what}: its table of scissors ends at {end:#x}{}", if s.parts == recorded.parts { ", as recorded" } else { "; recorded with another end" });
    Ok((k.desc, s))
}

fn split(is_dry: bool, kicker: &mut ReplayKicker, job: &Path, dropped: &Path, out: &str) -> End {
    let u = |e: String| (2, e);
    let (desc, whole) = loads(kicker, &Snapshot::load_tri(job).map_err(u)?, "the job")?;
    let two = uitwo::load_from(&desc, &whole, uitwo::FROM).map_err(u)?;
    let recorded = Snapshot::load_tri(dropped).map_err(u)?;
    let (right, _) = loads(kicker, &recorded, "the dropped job")?;
    let short = uitwo::as_recorded(&right, &recorded).map_err(u)?;
    let gone = uitwo::load_from(&short, &recorded, uitwo::FROM).map_err(u)?;
    let before = uitwo::noise();
    println!("submits: 3 at most{}", if is_dry { ", none of them real" } else { "" });
    let names = ["today", "split", "dropped"];
    let (mut today, mut code, mut failed) = (Vec::new(), 0, Ok(()));
    let r = uitwo::split(&kicker.exec, (&desc, &whole), (&desc, &two), (&short, &gone), &before, &mut |n, left| {
        if n == 0 { today = left.picture.clone() }
        if let Err(e) = save(out, names[n], &left.picture) { failed = Err(e); return false }
        let (line, judged) = uitwo::judge(n, &before, &today, &left);
        let us = left.ends.map_or("no times".into(), |e| format!("ended {} us after the kick", e.d3.saturating_sub(e.returned) / 1000));
        println!("RESULT {} {}: {line}; {us}", names[n], if is_dry { "DRY" } else { match judged { Judged::Right => "PASS", Judged::Wrong => "FAIL", Judged::Nothing => "NOTHING" } });
        if is_dry { return true }
        code = match judged { Judged::Right => 0, Judged::Wrong => 5, Judged::Nothing => 6 };
        code == 0
    });
    sent(r)?;
    failed.map(|_| code)
}

fn wait(is_dry: bool, kicker: &mut ReplayKicker, job: &Path, display: &Path, out: &str) -> End {
    let u = |e: String| (2, e);
    let (desc, composite) = loads(kicker, &Snapshot::load_tri(job).map_err(u)?, "the job")?;
    let picture = |name: &str| std::fs::read(job.join(name)).ok().filter(|b| b.len() == BYTES).ok_or_else(|| u(format!("refused: two-picture: {name}")));
    let (before, theirs) = (picture("before.bgra")?, picture("vulkan.bgra")?);
    if before == theirs { return Err(u("refused: two-nothing: Vulkan's pass changed no pixel".into())) }
    let shown = uireplay::second(kicker, &Snapshot::load_tri(display).map_err(u)?, &mut |l| println!("{l}")).map_err(u)?;
    println!("submits: 9{}", if is_dry { ", none of them real" } else { "" });
    let rounds = sent(uitwo::wait(&kicker.exec, &Link { desc: &desc, job: &composite, source: None, before: Some(&before) }, &Link { desc: &shown.desc, job: &shown.job, source: Some(shown.va), before: None }))?;
    for (name, r) in ["alone", "one", "both"].iter().zip(&rounds) { uifence::times(r).into_iter().for_each(|l| println!("{name}: {l}")) }
    for (i, p) in rounds[2].pictures.iter().enumerate() { save(out, &format!("both{}", i + 1), p)? }
    save(out, "alone3", &rounds[0].pictures[2])?;
    if is_dry { println!("RESULT DRY: nothing is judged"); return Ok(0) }
    let (line, equal) = uireplay::verdict(&theirs, Some(&before), &rounds[0].pictures[0]);
    println!("job 1 against vulkan.bgra: {line}");
    println!("job 3 against what it read: {}", uireplay::shown(&rounds[0].pictures[0], &rounds[0].pictures[2]).0);
    let (lines, shown) = uitwo::verdict(&rounds);
    lines.into_iter().for_each(|l| println!("{l}"));
    let (line, code) = match shown {
        _ if !equal => ("FAIL: the first job alone does not draw Vulkan's picture", 5),
        Shown::Waits => ("PASS: the GPU waits for both", 0),
        Shown::DoesNotWait => ("FAIL: it does not wait for both", 5),
        Shown::WrongPicture => ("FAIL: a wrong picture", 5),
        Shown::Nothing => ("NOTHING: the jobs did not overlap", 6),
    };
    println!("RESULT {line}");
    Ok(code)
}

fn run() -> End {
    let (is_dry, args) = { let a: Vec<String> = std::env::args().skip(1).collect(); (a.iter().any(|x| x == "--dry"), a.into_iter().filter(|x| x != "--dry").collect::<Vec<_>>()) };
    let [what, pm4, job, other, out] = &args[..] else { return Err((2, USAGE.into())) };
    let pm4 = Path::new(pm4);
    let mut base = IosBase::load_pm4(pm4).map_err(|e| (2, e))?;
    base.size = TARGET;
    // Kept: a session's memory stays until the process ends.
    let mut kicker = std::mem::ManuallyDrop::new(if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(|e| (2, e))?);
    match what.as_str() {
        "split" => split(is_dry, &mut kicker, Path::new(job), Path::new(other), out),
        "wait" => wait(is_dry, &mut kicker, Path::new(job), Path::new(other), out),
        _ => Err((2, USAGE.into())),
    }
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { println!("FAIL ui_two: {e}"); c });
    std::process::exit(code);
}
