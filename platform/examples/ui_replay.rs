// ui_replay: sends one job that the UI path recorded (`SMELT_UI_DUMP`: tri.cmd and tri_va.bin, the job as it was submitted) once more, alone, the
// way `uilive` sent it. For a job that ended in a hang: does it hang without iOS and Vulkan beside it?
//
//   ui_replay [--dry] PM4DIR JOBDIR OUT
//
// A JOBDIR with a capture.txt is not ours but a capture of the vendor's driver (`capjob.py`): its memory, its TA and 3D commands and its GPU-only
// buffers as recorded, through our kick. Lines, hexadecimal: `target VA BYTES PITCH`, `tails VA BYTES`, `spill VA BYTES`, `gpu VA BYTES FLAGS`.
//
// PM4DIR: pm4's files, as `SMELT_HYBRID_PM4`. Only 780x1740 BGRA8 jobs. The target holds 0x5a before the pass, not the earlier picture: a pass that
// loads shows that where it draws nothing. OUT gets the target's rows. One submit, no retry. Run on the phone only with iOS shut down.
// Exit: 0 the fences came in time, 2 usage or a job that is not as recorded (nothing sent), 3 refused or kernel error, 4 hang (nothing is freed;
// the kernel cleans up at the end of the process).

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::hybrid::Step;
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::sync::FenceWait;
use smelt_platform::uipass::{ROOM, TARGET};
use std::path::Path;
use std::time::Duration;

fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    let region = {
        let p = Box::leak(vec![0u64; ROOM / 8 + 1024].into_boxed_slice()).as_mut_ptr() as usize;
        // SAFETY: leaked, so it lives as long as the process; ROOM bytes from the first page on lie in it.
        unsafe { smelt_platform::HostRegion::new((p.next_multiple_of(4096)) as *mut u8, ROOM, None) }
    };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false)) as Box<dyn smelt_kmd::Transport>);
    let mut exec = smelt_platform::PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(std::sync::Arc::new(exec), desc, Default::default(), base)
}

/// One submit of a capture of the vendor's.
fn capture(kicker: &ReplayKicker, job: &Snapshot, text: &str, out: &Path) -> Result<i32, (i32, String)> {
    let (mut desc, mut r, mut pitch) = (kicker.desc.clone(), smelt_platform::pvrexec::Replay::default(), 0);
    for l in text.lines().filter(|l| !l.is_empty()) {
        let mut w = l.split(' ');
        let what = w.next().unwrap_or_default();
        let n: Vec<u64> = w.map(|x| u64::from_str_radix(x.trim_start_matches("0x"), 16)).collect::<Result<_, _>>().map_err(|e| (2, format!("capture.txt: {l}: {e}")))?;
        match (what, &n[..]) {
            ("target", &[va, size, p]) => {
                (desc.layout.image, desc.layout.image_size, pitch) = (va, size, p);
                r.hidden.push((va, size, 0x8000_0033, "target"));
            }
            // As `SMELT_KICK=tails` takes them from a job of ours.
            ("tails", &[va, size]) => (desc.layout.extra, desc.layout.extra_size) = (va, size),
            ("spill", &[va, size]) => r.spill = Some((va, size)),
            ("gpu", &[va, size, flags]) => r.hidden.push((va, size, flags, "PMR sub-allocated")),
            _ => return Err((2, format!("capture.txt: {l}"))),
        }
    }
    r.ta = job.parts.get("TA").cloned().unwrap_or_default();
    if pitch == 0 || r.ta.len() != 44 { return Err((2, "capture.txt: no target, or no TA command".into())) }
    println!("capture: {} buffers, {} bytes, {} GPU-only; target {:#x}, rows of {pitch}", job.bufs.len(), job.bufs.iter().map(|b| 4 * b.words.len()).sum::<usize>(), r.hidden.len(), desc.layout.image);
    // What the pass did not touch must show: the captured picture under it is not wanted.
    kicker.exec.fill_target(0x5a).map_err(|e| (3, format!("{e:?}")))?;
    let filled = kicker.picture(desc.layout.image_size as usize).map_err(|e| (3, e))?;
    if filled.iter().any(|b| *b != 0x5a) { return Err((3, "the target was not filled: nothing sent".into())) }
    let end = kicker.exec.run_replay(&desc, job, &r, &[]);
    println!("RESULT {end:?}");
    let rows = kicker.picture(desc.layout.image_size as usize).map_err(|e| (3, format!("no picture: {e}")))?;
    let row = TARGET.0 as usize * 4;
    let pixels: Vec<u8> = rows.chunks(pitch as usize).take(TARGET.1 as usize).flat_map(|r| &r[..row.min(r.len())]).copied().collect();
    let left = pixels.as_chunks::<4>().0.iter().filter(|p| **p == [0x5a; 4]).count();
    println!("picture: rows of {row} bytes, {left} of {} pixels as before the pass", pixels.len() / 4);
    std::fs::write(out, pixels).map_err(|e| (3, e.to_string()))?;
    if end.is_err() { std::process::exit(4) }
    Ok(0)
}

fn run() -> Result<i32, (i32, String)> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    if is_dry { args.remove(0); }
    let [pm4, job, out] = &args[..] else { return Err((2, "ui_replay [--dry] PM4DIR JOBDIR OUT".into())) };
    let (pm4, u) = (Path::new(pm4), |e: String| (2, e));
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let recorded = Snapshot::load_tri(Path::new(job)).map_err(u)?;
    let mut kicker = if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u)?;
    if let Ok(text) = std::fs::read_to_string(Path::new(job).join("capture.txt")) { return capture(&kicker, &recorded, &text, Path::new(out)) }
    // The recorded job is finished already: finishing it again gives its Desc, and must change no word.
    let mut same = None;
    for load in [true, false] {
        match kicker.finish(&recorded, load) {
            Ok((desc, s)) if s.bufs == recorded.bufs && s.parts == recorded.parts => { same = Some((desc, load)); break }
            Ok((_, s)) => {
                let n = |b: &smelt_cmd::snap::Buf, c: &smelt_cmd::snap::Buf| b.words.iter().zip(&c.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| b.va + 4 * i as u64).collect::<Vec<_>>();
                let d: Vec<u64> = s.bufs.iter().zip(&recorded.bufs).flat_map(|(b, c)| n(b, c)).collect();
                println!("finish(load {load}) changes {} words, first {:x?}; parts the same: {}", d.len(), d.iter().take(6).collect::<Vec<_>>(), s.parts == recorded.parts);
            }
            Err(Step::Refuse(e) | Step::Fault(e)) => println!("finish(load {load}): {e}"),
        }
    }
    let Some((desc, load)) = same else { return Err((2, "the job is not one this kicker finished: nothing sent".into())) };
    println!("job: {} buffers, {} bytes, as recorded (load {load}); target {:#x}, vertex {:#x}, readback {:#x}, state record {:#x}", recorded.bufs.len(),
        recorded.bufs.iter().map(|b| 4 * b.words.len()).sum::<usize>(), desc.layout.image, desc.layout.vertex, desc.layout.readback, desc.layout.state_record);
    let kicked = match kicker.kick_finished(&desc, &recorded, None) {
        Ok(k) => k,
        Err(Step::Refuse(e) | Step::Fault(e)) => return Err((3, e)),
    };
    let end = kicked.fence.wait(Duration::ZERO);
    println!("RESULT fence {end:?}");
    let rows = kicker.picture(desc.target.row_pitch() as usize * TARGET.1 as usize).map_err(|e| (3, format!("no picture: {e}")))?;
    let left = rows.as_chunks::<4>().0.iter().filter(|p| **p == [0x5a; 4]).count();
    println!("picture: rows of {} bytes, {left} of {} pixels as before the pass", desc.target.row_pitch(), rows.len() / 4);
    std::fs::write(out, rows).map_err(|e| (3, e.to_string()))?;
    if end != FenceWait::Signalled {
        // As `uilive` after a hang: nothing is freed by us.
        std::process::exit(4);
    }
    Ok(0)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("ui_replay: {e}"); c });
    std::process::exit(code);
}
