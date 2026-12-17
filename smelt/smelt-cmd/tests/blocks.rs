//! Built blocks against the vendor data, word by word. Needs $SMELT_CMD_DATA = a folder with `sz32/`, `sz64/`
//! (tri.cmd + tri_va.bin: mktri.py and mksize.py output) and `tri/` (the captri captures r02..r11, fulllog_gfx
//! logs and dumps). Vendor data, never in the repository; skipped when the variable is not set.
//!
//! Fits: the data the formulas came from (32: r02/rawtri, 64: r07, colour: r06, 7 triangles: r08) and mksize's
//! output (agreement with the Python fit only). Held out: r04 (a repeat of the baseline, a noise control) and r11
//! (64x64 with the full-target triangle: positions not used for any fit). TA +0xa0 (the run's sync address) is
//! never compared.

use smelt_cmd::snap::{Cmp, Snapshot};
use smelt_cmd::{build, Desc, Draw, Layout, Target, Tiling};
use std::path::PathBuf;

fn data() -> Option<PathBuf> {
    let Some(d) = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_CMD_DATA to the folder with sz32/, sz64/ and tri/ (vendor data, not in the repo)");
        return None;
    };
    for sub in ["sz32/tri.cmd", "sz64/tri.cmd", "tri/r02_base.log"] {
        if !d.join(sub).is_file() {
            eprintln!("SKIP: no {sub} in {}", d.display());
            return None;
        }
    }
    Some(d)
}

struct Case {
    name: &'static str,
    desc: Desc,
    truth: Snapshot,
}

fn desc(size: u32, tris: u32, corners: [[f32; 2]; 3], colour: u32) -> Desc {
    let mut d = Desc::baseline(size);
    d.draws = vec![Draw::triangles(tris, corners, colour)];
    d
}

fn cmp(d: &Desc, truth: &Snapshot, geom: &[u32]) -> Vec<Cmp> {
    truth.compare(&build(d, geom, 0).expect("build"), &[("TA", 0xa0)])
}

/// (block, byte offset) of every wrong word.
fn wrong(r: &[Cmp]) -> Vec<(&'static str, usize)> {
    r.iter().flat_map(|x| x.wrong.iter().map(move |w| (x.block, w.0))).collect()
}

/// Prints one case; returns (field right, field total, wrong words as text).
fn report(kind: &str, name: &str, r: &[Cmp]) -> (usize, usize, Vec<String>) {
    let (mut fr, mut ft, mut ir, mut it, mut zero, mut bad, mut missing) = (0, 0, 0, 0, 0, Vec::new(), Vec::new());
    for x in r {
        if x.missing {
            missing.push(x.block);
            continue;
        }
        (fr, ft, ir, it) = (fr + x.field_right, ft + x.field_total, ir + x.input_right, it + x.input_total);
        zero += x.total - x.field_total - x.input_total;
        for (off, got, want) in &x.wrong {
            // lin32 keeps rawtri's 32x32 addresses: its SPM buffer is at the kept layout's spm (allocated there),
            // while mksize --keeplayout (the truth here) names the vendor's linear SPM address.
            if name == "lin32" && x.block.starts_with("USC word +0xc") {
                println!("EXPECTED lin32: {} built {got:08x} (kept layout's SPM) truth {want:08x} (vendor's)", x.block);
                continue;
            }
            bad.push(format!("{name}: {} +{off:#x} built {got:08x} truth {want:08x}", x.block));
        }
    }
    println!("{kind:9} {name:10} field words {fr:3} / {ft:3}, input words {ir:3} / {it:3}, zero words {zero}; not in this data: {}",
        if missing.is_empty() { "-".to_string() } else { missing.join(", ") });
    (fr, ft, bad)
}

fn lin32_desc() -> Desc {
    let t = Target { tiling: Tiling::Linear, ..Target::new(32, 32) };
    Desc { layout: Layout::keep(&t).expect("fits"), ..Desc::new(t) }
}

#[test]
fn blocks_against_captures() {
    let Some(d) = data() else { return };
    let sz32 = Snapshot::load_tri(&d.join("sz32")).expect("sz32");
    // lin32: mksize.py --linear --keeplayout output (32x32 addresses kept).
    let lin32 = Snapshot::load_tri(&d.join("lin32")).expect("lin32");
    let geom = sz32.parts["ctxG"].clone();
    let tri = d.join("tri");
    let cap = |n: &str| Snapshot::load_capture(&tri, n).unwrap_or_else(|e| panic!("{n}: {e}"));
    let base = Draw::BASE_CORNERS;

    // Fits: the data the fields and formulas were read from.
    let fits = vec![
        Case { name: "sz32", desc: Desc::baseline(32), truth: sz32.clone() },
        Case { name: "sz64", desc: Desc::baseline(64), truth: Snapshot::load_tri(&d.join("sz64")).expect("sz64") },
        Case { name: "lin32", desc: lin32_desc(), truth: lin32 },
        Case { name: "r02_base", desc: Desc::baseline(32), truth: cap("r02_base") },
        Case { name: "r07_s64", desc: Desc::baseline(64), truth: cap("r07_s64") },
        Case { name: "r06_green", desc: desc(32, 1, base, 0xff00_ff00), truth: cap("r06_green") },
        Case { name: "r08_t7", desc: desc(32, 7, base, Desc::RED), truth: cap("r08_t7") },
    ];
    let mut bad = Vec::new();
    let mut per_case = Vec::new();
    for c in &fits {
        let (r, t, b) = report("FIT", c.name, &cmp(&c.desc, &c.truth, &geom));
        per_case.push((r, t));
        bad.extend(b);
    }
    let all_right = per_case.iter().all(|(r, t)| r == t);
    println!("FIT total: {} distinct non-zero field words per case (incl. UNKNOWN_*), {} in all {} fit cases",
        per_case[0].1, if all_right { "right" } else { "NOT all right" }, fits.len());

    // Held out: only the words that differ from the same-size fit case are a prediction.
    let held = [
        ("r04_rep", Desc::baseline(32), cap("r04_rep"), Desc::baseline(32)),
        ("r11_pos2", desc(64, 1, Draw::FULL_CORNERS, Desc::RED), cap("r11_pos2"), Desc::baseline(64)),
    ];
    for (name, dd, truth, reference) in &held {
        let varying = wrong(&cmp(reference, truth, &geom));
        let r = cmp(dd, truth, &geom);
        let w = wrong(&r);
        let right = varying.iter().filter(|v| !w.contains(v)).count();
        let (_, _, b) = report("HELD-OUT", name, &r);
        println!("HELD-OUT {name}: {right} / {} words that differ from the fit case predicted{}", varying.len(),
            if varying.is_empty() { " (a repeat: noise control only)" } else { "" });
        bad.extend(b);
    }

    // Outside the model: vertex buffer (r09), depth (r10), clear only (r05). The baseline blocks are compared and
    // every difference must lie in the words the notes name for that variant.
    let vb_words: &[(&str, &[usize])] = &[
        ("VDM control stream", &[0x0c, 0x10, 0x5c]),
        ("constants (push constants, draw record)", &[0x00, 0x04, 0x08, 0x0c, 0x14, 0x18, 0x100, 0x104, 0x108, 0x10c, 0x120]),
    ];
    let r09 = cmp(&Desc::baseline(32), &cap("r09_vb"), &geom);
    let w09 = wrong(&r09);
    let outside: Vec<_> = w09.iter().filter(|(b, o)| {
        !vb_words.iter().any(|(n, offs)| n == b && offs.contains(o)) && !b.contains("PDS data")
    }).collect();
    let pds = w09.iter().filter(|(b, _)| b.contains("PDS data")).count();
    let total: usize = r09.iter().map(|x| x.total).sum();
    println!("OUTSIDE  r09_vb: {} / {total} words equal, {} differ: {} in the vertex-fetch words of the notes, {pds} in PDS data address \
        slots (the vb PDS data is laid out differently), {} elsewhere", total - w09.len(), w09.len(), w09.len() - pds - outside.len(), outside.len());
    for o in &outside {
        println!("  r09 unexpected: {} +{:#x}", o.0, o.1);
    }
    for n in ["r10_depth", "r05_clear"] {
        let r = cmp(&Desc::baseline(32), &cap(n), &geom);
        let w = wrong(&r);
        let mut blocks: Vec<&str> = w.iter().map(|x| x.0).collect();
        blocks.dedup();
        println!("OUTSIDE  {n}: {} words differ from the baseline model, in: {}", w.len(), blocks.join(", "));
    }
    for b in &bad {
        println!("WRONG {b}");
    }
    assert!(bad.is_empty(), "{} wrong words", bad.len());
    assert!(outside.is_empty(), "r09 differs outside the vertex-fetch words");
}
