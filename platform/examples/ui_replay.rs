// ui_replay: sends a job that the UI path recorded (`SMELT_UI_DUMP`: tri.cmd and tri_va.bin, the job as it was submitted) once more, alone, the
// way `uilive` sent it. For a job that ended in a hang: does it hang without iOS and Vulkan beside it? With --compare: does it draw Vulkan's picture?
// With --chain: a whole frame without Vulkan, the composite and then the display's pass that samples it.
//
//   ui_replay [--dry] [--compare] [--draws A..B] [--chain DISPLAYDIR OUT2] PM4DIR JOBDIR OUT
//
// A JOBDIR with a capture.txt is not ours but a capture of the vendor's driver (`capjob.py`): its memory, its TA and 3D commands and its GPU-only
// buffers as recorded, through our kick, alone: with --compare, --draws or --chain it is refused. Lines, hexadecimal: `target VA BYTES PITCH`, `tails VA BYTES`, `spill VA BYTES`, `gpu VA BYTES FLAGS`.
//
// PM4DIR: pm4's files, as `SMELT_HYBRID_PM4`. Only 780x1740 BGRA8 jobs. OUT gets the target's rows. Run on the phone only with iOS shut down.
//
// Alone: the target holds 0x5a before the pass, not the earlier picture: a pass that loads shows that where it draws nothing. One submit, no retry.
// --compare: a pass that loads gets the earlier picture, JOBDIR/before.bgra, and the result is compared with JOBDIR/vulkan.bgra. One submit, no retry.
//   The fence of a job the GPU dropped comes in time too, so the earlier picture tells: DROPPED where ours is that one everywhere, SAYS NOTHING where
//   Vulkan's is.
// --draws A..B: draws A to B - 1 alone, with the earlier picture as for --compare. To halve a job that is dropped until it draws. What is said is how many
//   pixels it changed: Vulkan's picture has all the draws. One submit, no retry.
// --chain: --compare, and only if that is EQUAL a second submit: the display's recorded pass (RGBA8) in DISPLAYDIR, with the first job's target mapped
//   where its own picture was. A composite of which Vulkan changed no pixel is refused. Both jobs in this process, the second after the first one's fence. OUT2 gets its rows. Two submits, no retry. What is
//   known of RGBA8 and of the display's filter: `smelt_platform::uireplay`. Everything that can be refused is refused before the first submit.
// --dry: no GPU. The comparison takes JOBDIR/smelt.bgra, what the phone drew when the job was recorded, for the result; the display's is not judged.
//
// Exit: 0 the fences came in time (and the pictures are right, where they were compared), 2 usage or a job that is not as recorded or refused (nothing
// sent), 3 refused or kernel error, 4 hang (nothing is freed; the kernel cleans up at the end of the process), 5 the fences came in time but a picture is
// wrong or shows nothing, or --draws changed no pixel.

use smelt_cmd::desc::{Desc, Format, Target, Tiling};
use smelt_cmd::snap::Snapshot;
use smelt_platform::hybrid::{Kicked, Step};
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::sync::FenceWait;
use smelt_platform::uipass::{BGRA8, ROOM, TARGET};
use smelt_platform::uireplay::{self, BYTES, PAGES, ROW};
use std::path::Path;
use std::time::Duration;

const USAGE: &str = "ui_replay [--dry] [--compare] [--draws A..B] [--chain DISPLAYDIR OUT2] PM4DIR JOBDIR OUT";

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

/// JOBDIR/`name`: a whole 780x1740 picture.
fn picture(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let b = std::fs::read(dir.join(name)).map_err(|e| format!("refused: compare-picture: {name}: {e}"))?;
    if b.len() != BYTES { return Err(format!("refused: compare-picture: {name} has {} bytes, a 780x1740 picture {BYTES}", b.len())) }
    Ok(b)
}

fn sent(r: Result<Kicked, Step>) -> Result<FenceWait, (i32, String)> {
    match r {
        Ok(k) => Ok(k.fence.wait(Duration::ZERO)),
        Err(Step::Refuse(e) | Step::Fault(e)) => Err((3, e)),
    }
}

fn about(name: &str, s: &Snapshot, d: &Desc, load: bool) {
    println!("{name}: {} buffers, {} bytes, as recorded (load {load}); target {:#x}, vertex {:#x}, readback {:#x}, state record {:#x}", s.bufs.len(),
        s.bufs.iter().map(|b| 4 * b.words.len()).sum::<usize>(), d.layout.image, d.layout.vertex, d.layout.readback, d.layout.state_record);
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
    let u = |e: String| (2, e);
    let (mut is_dry, mut compare, mut chain, mut keep, mut paths) = (false, false, None, None, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dry" => is_dry = true,
            "--compare" => compare = true,
            "--draws" => {
                let r = args.next().and_then(|r| { let (a, b) = r.split_once("..")?; Some(a.parse::<usize>().ok()?..b.parse::<usize>().ok()?) });
                keep = Some(r.ok_or_else(|| u(USAGE.into()))?);
            }
            "--chain" => match (args.next(), args.next()) {
                (Some(d), Some(o)) => (compare, chain) = (true, Some((d, o))),
                _ => return Err(u(USAGE.into())),
            },
            x if x.starts_with("--") => return Err(u(format!("{x}? {USAGE}"))),
            _ => paths.push(a),
        }
    }
    let [pm4, job, out] = &paths[..] else { return Err(u(USAGE.into())) };
    let (pm4, job) = (Path::new(pm4), Path::new(job));
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let recorded = Snapshot::load_tri(job).map_err(u)?;
    let make = || if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u);
    let mut kicker = make()?;
    if let Ok(text) = std::fs::read_to_string(job.join("capture.txt")) {
        if compare || keep.is_some() { return Err(u("refused: a capture of the vendor's goes alone".into())) }
        return capture(&kicker, &recorded, &text, Path::new(out));
    }
    let mut say = |l: String| println!("{l}");
    // A recording from before 2026-12-23 may have the table of its scissors too short: it is submitted with the right one.
    let mut recorded = recorded;
    let was = recorded.parts["3D"].clone();
    let [_, end] = smelt_platform::kickopts::table(&mut recorded).map_err(u)?;
    if recorded.parts["3D"] != was { println!("the table of its scissors was too short, and ends at {end:#x} now") }
    let recorded = recorded;
    // The recorded job is finished already: finishing it again gives its Desc, and must change no word.
    let known = uireplay::known(&mut kicker, &recorded, BGRA8, &mut say).ok_or_else(|| u("the job is not one this kicker finished: nothing sent".into()))?;
    let (desc, load) = (known.desc, known.load);
    about("job", &recorded, &desc, load);
    let theirs = if compare { Some(picture(job, "vulkan.bgra").map_err(u)?) } else { None };
    let before = if (compare || keep.is_some()) && load { Some(picture(job, "before.bgra").map_err(u)?) } else { None };
    if let (Some(t), Some(b)) = (&theirs, &before) {
        let n = uireplay::apart(t, b);
        println!("vulkan.bgra differs from before.bgra in {n} of {} pixels{}", BYTES / 4, if n == 0 { ": this pass can show nothing" } else { "" });
        if n == 0 && chain.is_some() { return Err(u("refused: chain-nothing: Vulkan's pass changed no pixel, so nothing would show that ours drew".into())) }
    }
    let recorded = match &keep {
        None => recorded,
        Some(_) if chain.is_some() => return Err(u("refused: chain-draws: a part of the composite is not the frame".into())),
        Some(k) => {
            let (part, n) = uireplay::only(&recorded, k.clone()).map_err(u)?;
            // The whole target's words are the recording's: it must still be a job of this kicker's.
            uireplay::known(&mut kicker, &part, BGRA8, &mut say).filter(|p| p.load == load).ok_or_else(|| u("refused: replay-draws: not a job this kicker finishes".into()))?;
            println!("draws {}..{} of {n}; all of them, made again, give the recorded job word for word", k.start, k.end);
            part
        }
    };
    let mut second = None;
    if let (Some((dir, out)), Some(theirs)) = (&chain, &theirs) {
        // A grey frame would leave open which channel of RGBA8 is first.
        if !uireplay::shown(theirs, &uireplay::exchanged(theirs)).1 {
            return Err(u("refused: chain-grey: vulkan.bgra has no colour that tells red from blue".into()));
        }
        let shown = Snapshot::load_tri(Path::new(dir)).map_err(u)?;
        let mut kicker = make()?;
        let s = uireplay::second(&mut kicker, &shown, &mut say).map_err(u)?;
        about("display's job", &s.job, &s.desc, false);
        println!("chain: the display samples the first job's target, at {:#x} in its own addresses; its recorded picture ({PAGES:#x} bytes) is taken out", s.va);
        second = Some((kicker, s, out));
    }

    println!("submit 1 of {}", 1 + second.is_some() as u32);
    let end = sent(kicker.kick_finished(&desc, &recorded, before.as_deref().map(|b| (b, ROW))))?;
    println!("RESULT fence {end:?}");
    if is_dry && compare && keep.is_none() {
        let b = picture(job, "smelt.bgra").map_err(u)?;
        kicker.exec.write_target(&b, ROW, desc.target.row_pitch() as usize).map_err(|e| (3, format!("{e:?}")))?;
        println!("dry: smelt.bgra stands in for the picture");
    }
    let n = desc.target.row_pitch() as usize * TARGET.1 as usize;
    let rows = match kicker.exec.late_picture(n) {
        Some(b) => { println!("LATE: over the limit of 5 ms, but the fence came by itself: the picture is read all the same"); b }
        None => kicker.picture(n).map_err(|e| (3, format!("no picture: {e}")))?,
    };
    let left = rows.as_chunks::<4>().0.iter().filter(|p| **p == [0x5a; 4]).count();
    println!("picture: rows of {} bytes, {left} of {} pixels as before the pass", desc.target.row_pitch(), rows.len() / 4);
    std::fs::write(out, &rows).map_err(|e| (3, e.to_string()))?;
    if end != FenceWait::Signalled {
        if let (Some(t), None) = (&theirs, &keep) { println!("COMPARE with vulkan.bgra: {}", uireplay::verdict(t, before.as_deref(), &rows).0) }
        // As `uilive` after a hang: nothing is freed by us.
        std::process::exit(4);
    }
    if let Some(k) = keep {
        // Vulkan's picture has all the draws: a part is judged by what it changed alone.
        let n = match &before { Some(b) => uireplay::apart(b, &rows), None => rows.len() / 4 - left };
        println!("DRAWS {}..{}: {n} of {} pixels changed{}", k.start, k.end, rows.len() / 4, if n == 0 { ": DROPPED, or these draws change nothing" } else { "" });
        if let Some(t) = &theirs { println!("against vulkan.bgra, which has every draw: {}", uireplay::compared(t, &rows).0) }
        return Ok(if n == 0 && !is_dry { 5 } else { 0 });
    }
    let Some(theirs) = theirs else { return Ok(0) };
    let (line, equal) = uireplay::verdict(&theirs, before.as_deref(), &rows);
    println!("COMPARE with vulkan.bgra: {line}");
    if !equal {
        if second.is_some() { println!("chain: the display's job is not sent") }
        return Ok(5);
    }
    let Some((mut display, s, out)) = second else { return Ok(0) };

    println!("submit 2 of 2");
    let target = kicker.exec.target_view(PAGES).map_err(|e| (3, format!("{e:?}")))?;
    let end = sent(uireplay::show(&mut display, &s, target))?;
    println!("RESULT fence {end:?}");
    let shown = display.picture(BYTES).map_err(|e| (3, format!("no picture: {e}")))?;
    let left = shown.as_chunks::<4>().0.iter().filter(|p| **p == [0x5a; 4]).count();
    println!("display's picture: RGBA8, rows of {ROW} bytes, {left} of {} pixels as before the pass", shown.len() / 4);
    std::fs::write(out, &shown).map_err(|e| (3, e.to_string()))?;
    if end != FenceWait::Signalled {
        std::process::exit(4);
    }
    if is_dry {
        println!("dry: the display's picture is not judged");
        return Ok(0);
    }
    if left == shown.len() / 4 { println!("DISPLAY: DROPPED: no pixel written") }
    let (line, right) = uireplay::shown(&rows, &shown);
    println!("DISPLAY against the picture it sampled: {line}");
    // The first job's target was only read.
    let still = kicker.picture(BYTES).is_ok_and(|b| b == rows);
    println!("the first job's picture after the second: {}", if still { "unchanged" } else { "CHANGED" });
    Ok(if right && still { 0 } else { 5 })
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { eprintln!("ui_replay: {e}"); c });
    std::process::exit(code);
}
