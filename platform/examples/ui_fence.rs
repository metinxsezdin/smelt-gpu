// ui_fence: does the GPU wait for another job's fence? A recorded composite, then the display's recorded pass that samples its target, then that pass again on the
// display's own picture, and so on: each job reads what the one before it drew (`smelt_platform::uifence`). Run on the phone only with iOS shut down.
//
//   ui_fence [--dry] [--links N] [--control] PM4DIR JOBDIR DISPLAYDIR OUTDIR
//
// PM4DIR, JOBDIR, DISPLAYDIR: as ui_replay --chain takes them. N: jobs in the chain, 2 (the default) to 10.
// Sent: the chain with the CPU waiting between the jobs; then, only if its first picture is Vulkan's (JOBDIR/vulkan.bgra), all at once with fences; with --control first
// once more all at once without any, to show that the times tell the two apart. Each on connections of its own. No retry, and the first
// late or bad fence is the end. All at once means: the first six are sent once before, one by one, to have their slots made. So 3 N submits, 5 N with --control (up to 6 jobs).
// Everything that can be refused is refused before the first submit. OUTDIR gets every picture of the chain with fences, and with the CPU waiting.
// --dry: no GPU: what would be sent.
//
// Exit: 0 the GPU waited, 2 usage or refused (nothing sent), 3 refused or kernel error, 4 hang (nothing is freed), 5 it did not wait, or a picture is wrong, 6 says nothing: the
// jobs did not overlap (a slow kick call is enough), harmless, once more.

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::uifence::{self, Link, Ran, Shown, Wait};
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay::{self, BYTES};
use smelt_platform::ExecError;
use std::path::Path;

const USAGE: &str = "ui_fence [--dry] [--links N] [--control] PM4DIR JOBDIR DISPLAYDIR OUTDIR";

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
    let b = std::fs::read(dir.join(name)).map_err(|e| format!("refused: fence-picture: {name}: {e}"))?;
    if b.len() == BYTES { Ok(b) } else { Err(format!("refused: fence-picture: {name} has {} bytes, a 780x1740 picture {BYTES}", b.len())) }
}

fn run() -> Result<i32, (i32, String)> {
    let u = |e: String| (2, e);
    let (mut is_dry, mut control, mut links, mut paths) = (false, false, 2usize, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dry" => is_dry = true,
            "--control" => control = true,
            "--links" => links = args.next().and_then(|n| n.parse().ok()).filter(|n| (2..=uifence::LINKS).contains(n)).ok_or_else(|| u(USAGE.into()))?,
            x if x.starts_with("--") => return Err(u(format!("{x}? {USAGE}"))),
            _ => paths.push(a),
        }
    }
    let [pm4, job, display, out] = &paths[..] else { return Err(u(USAGE.into())) };
    let (pm4, job, out) = (Path::new(pm4), Path::new(job), Path::new(out));
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let make = || if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u);
    let mut say = |l: String| println!("{l}");
    let first = Snapshot::load_tri(job).map_err(u)?;
    let known = uireplay::known(&mut make()?, &first, BGRA8, &mut say).ok_or_else(|| u("refused: fence-job: not a job this kicker finished".into()))?;
    let theirs = picture(job, "vulkan.bgra").map_err(u)?;
    let before = if known.load { Some(picture(job, "before.bgra").map_err(u)?) } else { None };
    if before.as_ref().is_some_and(|b| *b == theirs) {
        return Err(u("refused: fence-nothing: Vulkan's pass changed no pixel, so an earlier picture would look like a drawn one".into()));
    }
    let shown = uireplay::second(&mut make()?, &Snapshot::load_tri(Path::new(display)).map_err(u)?, &mut say).map_err(u)?;
    let mut chain = vec![Link { desc: &known.desc, job: &first, source: None, before: before.as_deref(), into: None }];
    chain.extend((1..links).map(|_| Link { desc: &shown.desc, job: &shown.job, source: Some(shown.va), before: None, into: None }));
    std::fs::create_dir_all(out).map_err(|e| u(e.to_string()))?;

    let ways: &[Wait] = if control { &[Wait::Cpu, Wait::None, Wait::Gpu] } else { &[Wait::Cpu, Wait::Gpu] };
    println!("{links} jobs, {} times: {} submits{}", ways.len(), ways.iter().map(|w| uifence::submits(links, *w)).sum::<usize>(), if is_dry { ", none of them real" } else { "" });
    let mut ran: Vec<(Wait, Ran)> = Vec::new();
    for &wait in ways {
        println!("-- waiting: {wait:?}");
        // A kicker a way, kept: a session's memory stays until the process ends.
        let exec = std::mem::ManuallyDrop::new(make()?.exec);
        let r = match uifence::run(&exec, &chain, wait) {
            Ok(r) => r,
            Err(e @ ExecError::Hang { .. }) => {
                eprintln!("ui_fence: {wait:?}: {e:?}");
                std::process::exit(4);
            }
            Err(e) => return Err((3, format!("{wait:?}: {e:?}"))),
        };
        uifence::times(&r).into_iter().for_each(|l| println!("{l}"));
        if wait != Wait::None {
            for (i, p) in r.pictures.iter().enumerate() {
                std::fs::write(out.join(format!("{}-{}.raw", if wait == Wait::Cpu { "cpu" } else { "gpu" }, i + 1)), p).map_err(|e| (3, e.to_string()))?;
            }
        }
        if wait == Wait::Cpu && !is_dry {
            let (line, equal) = uireplay::verdict(&theirs, before.as_deref(), &r.pictures[0]);
            println!("job 1 against vulkan.bgra: {line}");
            // The others: right as in m0a, or at least drawn and of what they read.
            for (i, p) in r.pictures.windows(2).enumerate() { println!("job {} against what it read: {}", i + 2, uireplay::shown(&p[0], &p[1]).0) }
            if !equal { return Ok(5) }
        }
        ran.push((wait, r));
    }
    if is_dry {
        println!("dry: nothing is judged");
        return Ok(0);
    }
    let of = |w: Wait| ran.iter().find(|r| r.0 == w).map(|r| &r.1);
    let (Some(cpu), Some(gpu)) = (of(Wait::Cpu), of(Wait::Gpu)) else { return Ok(5) };
    let (lines, shown) = uifence::verdict(cpu, gpu, of(Wait::None));
    lines.into_iter().for_each(|l| println!("{l}"));
    let (line, code) = match shown {
        Shown::Waits => ("WAITS: the GPU waits for a fence", 0),
        Shown::DoesNotWait => ("DOES NOT WAIT", 5),
        Shown::WrongPicture => ("WRONG PICTURE with fences", 5),
        Shown::Nothing => ("SAYS NOTHING: the jobs did not overlap", 6),
    };
    println!("RESULT: {line}");
    Ok(code)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("ui_fence: {e}"); c });
    std::process::exit(code);
}
