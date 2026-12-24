// one_level: does the GPU give the only level there is when a shader asks for a further one? Makes the jobs for it on the Mac, and judges the pictures. Nothing is sent here: the jobs go through
// `ui_replay` (pvr/sh/run_replay.sh), each once, with iOS off.
//
//   one_level make JOBDIR OUTDIR WIDTH HEIGHT LEVELS LEVEL OFFSET ASKS
//   one_level read JOBDIR PICTURE WIDTH HEIGHT
//
// make: JOBDIR is a recorded pass of iOS's blur chain (`SMELT_UI_DUMP`) that came out equal: into level LEVEL + 1 of a BGRA8 texture of WIDTH x HEIGHT with LEVELS levels, which it reads at LEVEL;
//   OFFSET is where in its first buffer (pass.txt: Fragment, 1) the shader finds the level, in bytes. OUTDIR gets the same job with that level as a picture without levels, asked for as ASKS.
// read: PICTURE is what ui_replay wrote (780x1740); its corner of WIDTH x HEIGHT, the pass's size, against JOBDIR/vulkan.bgra, what Vulkan drew on the phone from the whole chain.
//
// Exit: 0 made, or EQUAL; 5 not equal, or nothing was drawn; 2 refused.

use smelt_cmd::snap::Snapshot;
use smelt_platform::uireplay::{Chain, ROW, one_level};
use std::path::Path;

fn number(s: &str) -> Result<u32, String> { s.parse().map_err(|_| format!("{s}: no number")) }

fn run() -> Result<i32, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    match args[..] {
        ["make", job, out, w, h, levels, level, offset, asks] => {
            let c = Chain { width: number(w)?, height: number(h)?, levels: number(levels)?, level: number(level)?, at: smelt_platform::uipass::DATA + number(offset)? as u64 };
            let s = one_level(&Snapshot::load_tri(Path::new(job))?, &c, number(asks)? as f32)?;
            s.save_tri(Path::new(out))?;
            println!("made {out}: level {level} of {w}x{h} alone, asked for as {asks}");
            Ok(0)
        }
        ["read", job, picture, w, h] => {
            let (w, h) = (number(w)? as usize, number(h)? as usize);
            let file = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
            let (theirs, ours) = (file(&Path::new(job).join("vulkan.bgra"))?, file(Path::new(picture))?);
            if theirs.len() != 4 * w * h || ours.len() < ROW * h { return Err(format!("{} and {} bytes", theirs.len(), ours.len())) }
            // The rows of the picture are the target's, whatever the pass's size.
            let pitch = ours.len() / smelt_platform::uipass::TARGET.1 as usize;
            let ours: Vec<u8> = ours.chunks_exact(pitch).take(h).flat_map(|r| &r[..4 * w]).copied().collect();
            let pairs = || theirs.as_chunks::<4>().0.iter().zip(ours.as_chunks::<4>().0);
            let (bad, still) = (pairs().filter(|(a, b)| a != b).count(), pairs().filter(|(_, b)| **b == [0x5a; 4]).count());
            let most = theirs.iter().zip(&ours).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            println!("{}: {bad} of {} pixels differ, by at most {most}; {still} as before the pass", if still == w * h { "DROPPED" } else if bad == 0 { "EQUAL" } else { "DIFFERENT" }, w * h);
            Ok(if bad == 0 { 0 } else { 5 })
        }
        _ => Err("one_level make JOBDIR OUTDIR WIDTH HEIGHT LEVELS LEVEL OFFSET ASKS, or one_level read JOBDIR PICTURE WIDTH HEIGHT".into()),
    }
}

fn main() {
    std::process::exit(run().unwrap_or_else(|e| { eprintln!("one_level: {e}"); 2 }));
}
