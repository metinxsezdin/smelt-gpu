//! Targets of TARGET-NOTES.md section 6 against the 16 vendor runs (cap2/size s01..s16): the whole input as `draw`
//! prepares it from rawtri's 32x32 data (relocation to the target's layout, then every built block) compared word
//! for word with the vendor's commands and buffers. Needs $SMELT_CMD_DATA = folder with `sz32/` and `cap2/size/`
//! (vendor data, never in the repository); skipped otherwise. TA +0xa0 (the run's sync address) is never compared.
//!
//! Score as in TARGET-NOTES 6.4: "changed" = words whose vendor value differs from the 32x32 baseline (the real
//! test; the rest are copied words). Fit runs: the rules were read from them (r02 r07 s01 s02 s04 s05 s07 s08).
//! Held out: s03, s06, s12, scored with `fit_only` (the table entries and the constant learned from s03, s06, s13
//! removed), then with the full rules. s13 is partly fitted (the linear stride and pitch rules come from it).
//! s09 (host-visible), s14 (linear, va dump), s15 (64x64, va dump, all 31 buffers), s16 (repeat of s08): checks.
//! s10 and s11 (optimal without FBC) are not modelled (`Tiling` has no such case).

use smelt_cmd::snap::Snapshot;
use smelt_cmd::{build, Desc, Format, Layout, Target, Tiling};
use std::path::{Path, PathBuf};

fn data() -> Option<PathBuf> {
    let d = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from)?;
    (d.join("sz32/tri.cmd").is_file() && d.join("cap2/size/s01.log").is_file()).then_some(d)
}

/// The input as `draw` prepares it (the FBC record of a linear target is left in place; the vendor has none and
/// it is not compared).
fn prepare(sz32: &Snapshot, d: &Desc) -> Snapshot {
    let mut s = sz32.clone();
    s.relocate(&Layout::vendor(&Target::new(32, 32)), &d.layout);
    let geom = sz32.parts["ctxG"].clone();
    s.apply(&build(d, &geom, 0).expect("build")).expect("apply");
    s
}

#[derive(Default, Debug)]
struct Score {
    right: usize,
    total: usize,
    changed_right: usize,
    changed: usize,
    bufs: usize,
    wrong: Vec<String>,
}

fn score(got: &Snapshot, base: &Snapshot, truth: &Snapshot) -> Score {
    let mut s = Score::default();
    let mut one = |what: String, g: &[u32], b: &[u32], t: &[u32], skip: Option<usize>| {
        for (i, ((x, y), z)) in g.iter().zip(b).zip(t).enumerate() {
            if Some(i) == skip {
                continue;
            }
            s.total += 1;
            s.right += (x == z) as usize;
            if y != z {
                s.changed += 1;
                s.changed_right += (x == z) as usize;
            }
            if x != z {
                s.wrong.push(format!("{what} +{:#x} got {x:08x} want {z:08x}", 4 * i));
            }
        }
    };
    for (name, w) in &truth.parts {
        if let (Some(g), Some(b)) = (got.parts.get(name), base.parts.get(name)) {
            one(name.to_string(), g, b, w, (*name == "TA").then_some(0xa0 / 4));
        }
    }
    for (k, g) in got.bufs.iter().enumerate() {
        if let Some(t) = truth.bufs.iter().find(|t| t.va == g.va && t.words.len() == g.words.len()) {
            s.bufs += 1;
            one(format!("{:#x}", g.va), &g.words, &base.bufs[k].words, &t.words, None);
        }
    }
    s
}

fn target(w: u32, h: u32, linear: bool, bgra: bool) -> Target {
    Target { width: w, height: h, tiling: if linear { Tiling::Linear } else { Tiling::Optimal }, format: if bgra { Format::Bgra8 } else { Format::Rgba8 } }
}

fn truth(dir: &Path, run: &str) -> Snapshot {
    let va = dir.join(format!("{run}.va"));
    if va.is_file() { Snapshot::load_va(&va).expect("va") } else { Snapshot::load_capture(dir, run).unwrap_or_else(|e| panic!("{run}: {e}")) }
}

#[test]
fn targets_against_the_16_runs() {
    let Some(d) = data() else {
        eprintln!("SKIP: set SMELT_CMD_DATA to the folder with sz32/ and cap2/size/ (vendor data, not in the repo)");
        return;
    };
    let sz32 = Snapshot::load_tri(&d.join("sz32")).expect("sz32");
    let cap = d.join("cap2/size");
    let runs: [(&str, &str, Target); 14] = [
        ("s01", "fit", target(64, 32, false, false)),
        ("s02", "fit", target(32, 64, false, false)),
        ("s04", "fit", target(48, 48, false, false)),
        ("s05", "fit", target(100, 36, false, false)),
        ("s07", "fit", target(32, 32, false, true)),
        ("s08", "fit", target(32, 32, true, false)),
        ("s13", "partly fit", target(100, 36, true, false)),
        ("s09", "check", target(32, 32, true, false)),
        ("s14", "check", target(32, 32, true, false)),
        ("s15", "check", target(64, 64, false, false)),
        ("s16", "check", target(32, 32, true, false)),
        ("s03", "held out", target(128, 128, false, false)),
        ("s06", "held out", target(256, 256, false, false)),
        ("s12", "held out", target(32, 32, true, true)),
    ];
    let mut bad = Vec::new();
    let (mut hc, mut hcr) = (0, 0);
    for (run, kind, t) in runs {
        let tr = truth(&cap, run);
        if kind == "held out" {
            let mut dd = Desc::new(t);
            dd.fit_only = true;
            dd.force = true;
            let s = score(&prepare(&sz32, &dd), &sz32, &tr);
            println!("HELD-OUT {run} {}x{} {:?} {:?} fit-only rules: changed words {} / {}, all {} / {} in {} buffers + commands",
                t.width, t.height, t.tiling, t.format, s.changed_right, s.changed, s.right, s.total, s.bufs);
            for w in &s.wrong {
                println!("  held-out wrong {run}: {w}");
            }
            hc += s.changed;
            hcr += s.changed_right;
        }
        let s = score(&prepare(&sz32, &Desc::new(t)), &sz32, &tr);
        println!("{kind:10} {run} {}x{} {:?} {:?}: changed words {} / {}, all {} / {} in {} buffers{}",
            t.width, t.height, t.tiling, t.format, s.changed_right, s.changed, s.right, s.total, s.bufs,
            if tr.parts.is_empty() { " (va dump: no commands)" } else { " + commands" });
        assert!(s.bufs > 20, "{run}: only {} buffers matched", s.bufs);
        bad.extend(s.wrong.iter().map(|w| format!("{run}: {w}")));
    }
    println!("HELD-OUT s03 + s06 + s12 with fit-only rules: {hcr} / {hc} changed words");
    for b in &bad {
        println!("WRONG {b}");
    }
    assert!(bad.is_empty(), "{} wrong words with the full rules", bad.len());
}

/// Linear targets of cap12 and cap16 (TARGET-NOTES 7, 8): the rules in `smelt_cmd::size` against all 24 captures
/// word for word. Needs $SMELT_CMD_DATA with `sz32/`, `cap12/out/` and `cap16/out/`; skipped otherwise.
#[test]
fn linear_sizes_against_cap12_and_cap16() {
    let Some(d) = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from).filter(|d| d.join("cap16/out/f256.log").is_file()) else {
        eprintln!("SKIP: set SMELT_CMD_DATA to the folder with sz32/, cap12/out/ and cap16/out/ (vendor data, not in the repo)");
        return;
    };
    let sz32 = Snapshot::load_tri(&d.join("sz32")).expect("sz32");
    let runs: [(&str, &str, u32, u32); 24] = [
        ("cap16", "f160x32", 160, 32), ("cap16", "f192x32", 192, 32), ("cap16", "f32x192", 32, 192), ("cap16", "f224x32", 224, 32),
        ("cap16", "f256", 256, 256), ("cap16", "f512x256", 512, 256), ("cap16", "f512", 512, 512), ("cap16", "f1024x512", 1024, 512),
        ("cap16", "f1024", 1024, 1024), ("cap16", "f2048x1024", 2048, 1024), ("cap16", "f2048", 2048, 2048),
        ("cap16", "f720x1280", 720, 1280), ("cap12", "lscr", 1080, 2410), ("cap12", "h_200x120", 200, 120),
        ("cap12", "h_48x80", 48, 80), ("cap12", "l96x48", 96, 48), ("cap12", "l128", 128, 128), ("cap12", "lwide", 256, 32),
        // Blind (cap16/blind; the frozen rules got +8 wrong in all 6 and the ta buffer one page short in 3).
        ("cap16/blind", "b1080x1920", 1080, 1920), ("cap16/blind", "b640x480", 640, 480), ("cap16/blind", "b300x300", 300, 300),
        ("cap16/blind", "b1024x768", 1024, 768), ("cap16/blind", "b2400x1080", 2400, 1080), ("cap16/blind", "b1440x3120", 1440, 3120),
    ];
    let mut bad = Vec::new();
    for (cap, run, w, h) in runs {
        let t = target(w, h, true, false);
        let desc = Desc::new(t);
        desc.check().unwrap_or_else(|e| panic!("{run}: {e}"));
        let tr = truth(&d.join(cap).join("out"), run);
        let s = score(&prepare(&sz32, &desc), &sz32, &tr);
        println!("{cap} {run} {w}x{h}: changed words {} / {}, all {} / {} in {} buffers", s.changed_right, s.changed, s.right, s.total, s.bufs);
        assert!(s.bufs > 20, "{run}: only {} buffers matched", s.bufs);
        bad.extend(s.wrong.iter().map(|x| format!("{run}: {x}")));
    }
    // capsz blind batch (frozen d2f4854): the six sizes that were right, now accepted.
    if d.join("capsz/out/o780x1740.log").is_file() {
        for (run, w, h, lin) in [("o780x1740", 780, 1740, false), ("o832x1792", 832, 1792, false), ("o104x32", 104, 32, false),
            ("l780x1740", 780, 1740, true), ("l512x224", 512, 224, true), ("l104x32", 104, 32, true)] {
            let desc = Desc::new(target(w, h, lin, false));
            desc.check().unwrap_or_else(|e| panic!("{run}: {e}"));
            let s = score(&prepare(&sz32, &desc), &sz32, &truth(&d.join("capsz/out"), run));
            println!("capsz {run}: changed words {} / {}, all {} / {}", s.changed_right, s.changed, s.right, s.total);
            bad.extend(s.wrong.iter().map(|x| format!("{run}: {x}")));
        }
    }
    // Optimal 1080x2410 (cap21, drawn in colour 0xc3965a21; fit: the FBC header rule was read from it).
    if d.join("cap21/out/single_opt_1080x2410.log").is_file() {
        let mut desc = Desc::new(target(1080, 2410, false, false));
        desc.draws[0].colour = 0xc396_5a21;
        desc.check().expect("optimal 1080x2410 accepted");
        let s = score(&prepare(&sz32, &desc), &sz32, &truth(&d.join("cap21/out"), "single_opt_1080x2410"));
        println!("cap21 single_opt_1080x2410: changed words {} / {}, all {} / {}", s.changed_right, s.changed, s.right, s.total);
        bad.extend(s.wrong.iter().map(|x| format!("single_opt_1080x2410: {x}")));
    }
    for b in &bad {
        println!("WRONG {b}");
    }
    assert!(bad.is_empty(), "{} wrong words", bad.len());
}

/// RGBA16F 32x32 optimal (Format::Rgba16f) against cap14 w03_h1 (memory dump only, colour 0xc3965a21, its own
/// fragment program): prints every word that differs; the four format words and the SPM address must be right.
#[test]
fn rgba16f_32x32_against_w03_h1() {
    let Some(d) = data() else { return };
    let va = d.join("cap14/out/w03_h1.va.ta3d");
    if !va.is_file() {
        return;
    }
    let sz32 = Snapshot::load_tri(&d.join("sz32")).expect("sz32");
    let t = Target { width: 32, height: 32, tiling: Tiling::Optimal, format: Format::Rgba16f };
    let mut dd = Desc::new(t);
    assert!(dd.check().is_err(), "running an optimal RGBA16F target stays refused");
    assert!(Desc::new(Target { tiling: Tiling::Linear, ..t }).check().is_ok()); // tests/capshare.rs
    assert!(Desc::new(Target { width: 64, height: 64, ..t }).check().is_err());
    dd.force = true;
    let tr = Snapshot::load_va(&va).expect("w03_h1");
    let s = score(&prepare(&sz32, &dd), &sz32, &tr);
    println!("w03_h1: changed words {} / {}, all {} / {} in {} buffers", s.changed_right, s.changed, s.right, s.total, s.bufs);
    for w in &s.wrong {
        println!("  differs: {w}");
    }
    assert_eq!(dd.layout.spm, 0x80_0037_2000);
    // Known and refused for a run (Desc::check): per-pixel-size PDS DMA words (0xda0001a000/0xda0001f000), the
    // end-of-tile store words (0xe00024a000 +8/+0x10) and the caller's programs (0xe000246000, 16-bit tile writes);
    // consts 0x8000377000 are the draw's own inputs (positions, colour, half clear value).
    for key in ["0xec00000000 +0x4 ", "0xf040011000 +0x0 ", "0xf040010000 +0x30 ", "0xf040010000 +0x28 ", "0xf040010000 +0x20 "] {
        assert!(!s.wrong.iter().any(|w| w.starts_with(key)), "{key} wrong");
    }
}
