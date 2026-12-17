// coverage: how much of each built block is understood.
//
//   coverage [--size 32|64] [--dir DIR]
//
// Counts the non-zero words of each block of the baseline render (clear + one triangle): understood (measured /
// fit / guess), partial (a named field sharing its word with UNKNOWN_* bits), constant but unknown (UNKNOWN_*),
// or taken from the input (program offsets, undecoded context words). With --dir (a folder with tri.cmd), the geometry context words come from there; without it they are
// counted as input words, whatever their value.

use smelt_cmd::snap::Snapshot;
use smelt_cmd::{build, Coverage, Desc};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut size = 32;
    let mut dir = None;
    let mut i = 0;
    while i < args.len() {
        match (args[i].as_str(), args.get(i + 1)) {
            ("--size", Some(v)) => size = v.parse().unwrap_or(0),
            ("--dir", Some(v)) => dir = Some(v.clone()),
            _ => {
                eprintln!("usage: coverage [--size 32|64] [--dir DIR]");
                std::process::exit(2);
            }
        }
        i += 2;
    }
    let geom = match &dir {
        Some(d) => match Snapshot::load_tri(Path::new(d)) {
            Ok(s) => s.parts["ctxG"].clone(),
            Err(e) => {
                eprintln!("STOP: {e}");
                std::process::exit(1);
            }
        },
        None => vec![1; 62],
    };
    let b = match build(&Desc::baseline(size), &geom, 1) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("STOP: {e}");
            std::process::exit(1);
        }
    };
    println!("{size}x{size}, one triangle{}", if dir.is_none() { " (no --dir: geometry context words counted as input)" } else { "" });
    println!("{:44} {:>7} {:>10} {:>6} {:>5} {:>6} {:>7} {:>7} {:>5}", "block", "nonzero", "understood", "(meas", "fit", "guess)", "partial", "unknown", "input");
    let mut tot = Coverage::default();
    let mut blocks: Vec<&smelt_cmd::Block> = b.commands().into_iter().collect();
    blocks.extend(b.mem.iter().map(|p| &p.block));
    for blk in blocks {
        let c = blk.coverage();
        tot.add(&c);
        line(blk.name, &c);
    }
    println!("{:44} {:>7} {:>10}  (bits 4-7 of {} USC words, fit)", "USC size bits", "-", b.bits.len(), b.bits.len());
    line("TOTAL", &tot);
    if tot.untagged != 0 {
        println!("UNTAGGED words: {}", tot.untagged);
        std::process::exit(1);
    }
}

fn line(name: &str, c: &Coverage) {
    println!("{:44} {:>7} {:>10} {:>6} {:>5} {:>6} {:>7} {:>7} {:>5}", name, c.nonzero(), c.understood(), c.measured, c.fit, c.guess,
        c.partial, c.unknown, c.input);
}
