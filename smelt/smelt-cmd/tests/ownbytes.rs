//! pds.rs and fixed.rs against captures, word for word, and the inventory of OWNBYTES-NOTES.md.
//! Needs $SMELT_CMD_DATA = a folder with `rawtri/`, `gfxown/w3/`, `sz64/`, `lin32/` (tri.cmd + tri_va.bin),
//! `tri/` (captri fulllog captures r*.log + .map.ta3d + runs.txt) and `fragcap/` (f*.va.ta3d). Vendor data,
//! never in the repository; each test is skipped when its folder is missing.

use smelt_cmd::desc::{Desc, Format, Layout, Target, Tiling};
use smelt_cmd::fixed;
use smelt_cmd::pds::{self, Attr, Binding, DrawPds, PDS_HEAP, USC_HEAP};
use smelt_cmd::snap::Snapshot;
use std::path::PathBuf;

fn data(sub: &str) -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("SMELT_CMD_DATA")?).join(sub);
    if d.exists() { Some(d) } else { eprintln!("SKIP: no {}", d.display()); None }
}

fn rd(s: &Snapshot, va: u64, n: usize) -> Option<Vec<u32>> {
    let (b, w) = s.find(va, n)?;
    Some(s.bufs[b].words[w..w + n].to_vec())
}

/// Words of `blocks` that differ from `s` (only the words a block writes).
fn diffs(s: &Snapshot, blocks: &[smelt_cmd::Placed]) -> Vec<String> {
    let mut bad = Vec::new();
    for p in blocks {
        let got = rd(s, p.va, p.block.words.len()).unwrap_or_default();
        for (k, (w, src)) in p.block.words.iter().zip(&p.block.src).enumerate() {
            if src.is_some() && got.get(k) != Some(w) {
                bad.push(format!("{} {:#x}: ours {w:08x} capture {:08x?}", p.block.name, p.va + 4 * k as u64, got.get(k)));
            }
        }
    }
    bad
}

/// Fit: rawtri's 32x32 input (the rules were read from it and from w3). Held out: the vendor's 64x64 (sz64,
/// constants moved) and 32x32 linear (lin32, rawtri's layout kept) inputs.
#[test]
fn render_blocks_match_the_inputs() {
    for (sub, t, part) in [
        ("rawtri", Target::new(32, 32), "fit"),
        ("gfxown/w3", Target::new(32, 32), "fit"),
        ("sz64", Target::new(64, 64), "held-out"),
        // lin32 is mksize --linear --keeplayout: the 32x32 optimal addresses (Layout::keep).
        ("lin32", Target::new(32, 32), "held-out"),
    ] {
        let Some(d) = data(sub) else { continue };
        let s = Snapshot::load_tri(&d).unwrap();
        let blocks = fixed::all_blocks(&Layout::vendor(&t));
        let n: usize = blocks.iter().map(|p| p.block.src.iter().filter(|x| x.is_some()).count()).sum();
        let bad = diffs(&s, &blocks);
        eprintln!("{sub:10} {part:8} {} / {n} words equal", n - bad.len());
        assert!(bad.is_empty(), "{sub}: {bad:#?}");
        // The geometry context input: every record word (not +0x08/+0x10, built by ctx_geom).
        let g = &s.parts["ctxG"];
        let ours = fixed::geom_ctx_input();
        for (i, (a, b)) in ours.iter().zip(g).enumerate() {
            if i != 2 && i != 3 && i != 4 && i != 5 {
                assert_eq!(a, b, "{sub} ctxG +{:#x}", 4 * i);
            }
        }
    }
}

// ---------------------------------------------------------------- the draw's PDS objects, captri captures

const FIT: [&str; 6] = ["r02_base", "r05_clear", "r07_s64", "r09_vb", "f04_xxxx", "f07_k"];
const DATA: u64 = PDS_HEAP + pds::DRAW_DATA as u64;
fn q(lo: u32, hi: u32) -> u64 {
    lo as u64 | (hi as u64) << 32
}

/// The draw's fields read from the operands the capture's programs move (vtx.py `inputs`): DMA sources, ao,
/// counts, USC starts, vb binding; never the words being checked. None for clear-only captures.
fn inputs(s: &Snapshot, vb_cfg: bool, clear: bool) -> Option<DrawPds> {
    let d = rd(s, DATA, 40)?;
    if clear {
        return None;
    }
    let vb = vb_cfg || d[6] == 0x8000_0002;
    let vbf = vb.then(|| (vec![Binding { stride: d[0], addr: q(d[2], d[3]), size: d[4], inst: false }],
        vec![Attr { binding: 0, off: 0, ao: (d[6] >> 13) & 0x1fff, n: d[6] & 0xfff }]));
    let i = if vb { 8 } else { 2 };
    let (vs_usc, vs_hi) = (USC_HEAP + ((d[i] as u64) << 2), d[i + 1]);
    let mut j = if vb { 16 } else { 8 };
    let dmas_at = |k: usize| {
        let mut l = vec![(q(d[k], d[k + 1]), (d[k + 2] >> 13) & 0x1fff, d[k + 2] & 0xfff)];
        if d[k + 2] >> 31 == 0 {
            l.push((q(d[k + 4], d[k + 5]), (d[k + 3] >> 13) & 0x1fff, d[k + 3] & 0xfff));
        }
        l
    };
    let fs = dmas_at(j);
    let fs_usc = if d[j + 5] != 0x80 {
        let u = Some((USC_HEAP + ((d[j + 4] as u64) << 2), d[j + 5]));
        j += 8;
        u
    } else {
        j += 4;
        None
    };
    let sh = dmas_at(j);
    let sh_usc = (sh.len() == 2).then(|| USC_HEAP + ((d[j + 6] as u64) << 2));
    j += if sh.len() == 2 { 12 } else { 4 };
    Some(DrawPds {
        vs_usc, vs_hi, vb: vbf, fs_dmas: Some(fs), fs_usc, sh_dmas: sh, sh_usc,
        render_usc: USC_HEAP + ((d[j] as u64) << 2),
        term: q(d[j + 4], d[j + 5]) - 0x30,
    })
}

#[test]
fn draw_pds_matches_captri() {
    let (Some(tri), Some(frag)) = (data("tri"), data("fragcap")) else { return };
    let runs = std::fs::read_to_string(tri.join("runs.txt")).unwrap_or_default();
    let mut caps: Vec<(String, Snapshot, bool, bool)> = Vec::new();
    let mut names: Vec<String> = std::fs::read_dir(&tri).unwrap().filter_map(|e| {
        let n = e.ok()?.file_name().into_string().ok()?;
        (n.starts_with('r') && n.ends_with(".log")).then(|| n.trim_end_matches(".log").to_string())
    }).collect();
    names.sort();
    for n in names {
        let line = runs.lines().find(|l| l.contains(&format!(" {n} "))).unwrap_or("");
        let (vb, clear) = (line.contains("vb=1"), line.contains("clear=1"));
        if let Ok(s) = Snapshot::load_capture(&tri, &n) {
            caps.push((n, s, vb, clear));
        }
    }
    if let Ok(s) = Snapshot::load_va(&tri.join("r03_va.va.ta3d")) {
        caps.push(("r03_va".into(), s, false, false));
    }
    let mut f: Vec<_> = std::fs::read_dir(&frag).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with('f') && n.ends_with(".va.ta3d")).collect();
    f.sort();
    for n in f {
        caps.push((n.trim_end_matches(".va.ta3d").into(), Snapshot::load_va(&frag.join(&n)).unwrap(), false, false));
    }
    let mut tot = [[0usize; 2]; 2];
    for (n, s, vb, clear) in &caps {
        let Some(f) = inputs(s, *vb, *clear) else { continue };
        let o = pds::draw(&f);
        let mut objs = vec![(PDS_HEAP + pds::VS_CODE as u64, o.code_vs.clone()), (PDS_HEAP + pds::SH_CODE as u64, o.code_sh.clone()),
            (DATA, o.area.clone())];
        if let Some(c) = &o.code_fs {
            objs.push((PDS_HEAP + pds::FS_CODE as u64, c.clone()));
        }
        let ok = objs.iter().all(|(a, ws)| rd(s, *a, ws.len()).as_ref() == Some(ws));
        let p = FIT.contains(&n.as_str()) as usize ^ 1;
        tot[p][0] += ok as usize;
        tot[p][1] += 1;
        eprintln!("{n:10} {} {}", ["fit", "held-out"][p], if ok { "OK" } else { "FAIL" });
        for (a, ws) in &objs {
            let got = rd(s, *a, ws.len());
            assert_eq!(got.as_ref(), Some(ws), "{n} at {a:#x}");
        }
    }
    eprintln!("fit {}/{}, held-out {}/{} captures, every PDS code word and data area word equal",
        tot[0][0], tot[0][1], tot[1][0], tot[1][1]);
    assert!(tot[1][1] > 0 && tot[0][1] > 0);
}

// ---------------------------------------------------------------- inventory (OWNBYTES-NOTES.md)

/// Replays pvrexec's run_desc on rawtri's input for a linear BGRA8 target of `w` x `h` (phone_tri), then applies
/// pds.rs + fixed.rs, and tags every non-zero word: built by build.rs, generated here, compiler, or still from
/// the file (needed = non-zero in gfxown/w3, the smallest input that drew right, at the same place).
#[test]
fn inventory() {
    let (Some(raw), Some(w3)) = (data("rawtri"), data("gfxown/w3")) else { return };
    for (w, h) in [(32, 32), (1080, 2410)] {
        let t = Target { width: w, height: h, tiling: Tiling::Linear, format: Format::Bgra8 };
        let d = Desc::new(t);
        let base = Layout::vendor(&Target::new(32, 32));
        let prep = |dir: &PathBuf| {
            let mut s = Snapshot::load_tri(dir).unwrap();
            s.relocate(&base, &d.layout);
            s.remove(d.layout.fbc_table);
            s
        };
        let (mut s, need) = (prep(&raw), prep(&w3));
        let file = s.clone();
        let geom = s.parts["ctxG"].clone();
        let built = smelt_cmd::build(&d, &geom, 0).unwrap();
        s.apply(&built).unwrap();
        let own = fixed::all_blocks(&d.layout);
        fixed::apply(&mut s, &own).unwrap();
        // Tags per address: 0 file, 1 build.rs, 2 pds/fixed, 3 compiler (fragment program + its uniforms).
        let mut tag = std::collections::HashMap::<u64, u8>::new();
        for p in &built.mem {
            for (k, x) in p.block.src.iter().enumerate() {
                if x.is_some() { tag.insert(p.va + 4 * k as u64, 1); }
            }
        }
        for b in &built.bits { tag.insert(b.va, 1); }
        for p in &own {
            for (k, x) in p.block.src.iter().enumerate() {
                if x.is_some() { tag.insert(p.va + 4 * k as u64, 2); }
            }
        }
        for k in 0..15 { tag.insert(fixed::U_FRAG + 4 * k, 3); }
        for k in 0..4 { tag.insert(d.layout.consts + 0x20 + 4 * k, 3); }
        let ctx_words = fixed::geom_ctx_input().iter().filter(|x| **x != 0).count();
        println!("== {w}x{h} linear BGRA8: commands {} non-zero words, all from build.rs; ctxG input {} words now from fixed.rs",
            built.commands().iter().map(|b| b.words.iter().filter(|x| **x != 0).count()).sum::<usize>(), ctx_words);
        println!("{:>12} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}", "buffer", "nonzero", "build", "ours", "cc", "fileN", "fileX");
        let mut tot = [0usize; 6];
        for (b, f) in s.bufs.iter().zip(&file.bufs) {
            let nb = need.bufs.iter().find(|x| x.va == b.va);
            let mut c = [0usize; 6];
            for (i, &x) in b.words.iter().enumerate() {
                let va = b.va + 4 * i as u64;
                let t = tag.get(&va).copied().unwrap_or(0);
                let nz = x != 0 || (t == 0 && f.words[i] != 0);
                if !nz { continue; }
                c[0] += 1;
                match t {
                    1 => c[1] += 1,
                    2 => c[2] += 1,
                    3 => c[3] += 1,
                    _ => {
                        let needed = nb.is_some_and(|n| n.words.get(i).copied().unwrap_or(0) != 0);
                        if needed { c[4] += 1 } else { c[5] += 1 }
                    }
                }
            }
            if c[0] > 0 {
                println!("{:>12x} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}", b.va, c[0], c[1], c[2], c[3], c[4], c[5]);
            }
            for k in 0..6 { tot[k] += c[k]; }
        }
        println!("{:>12} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}", "total", tot[0], tot[1], tot[2], tot[3], tot[4], tot[5]);
        let _ = PDS_HEAP;
    }
}
