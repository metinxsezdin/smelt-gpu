//! Pass rules rebuilt word for word against cap6, cap10 and cap14 (pvr/ATTACH-NOTES.md). Needs $SMELT_ATTACH_DATA =
//! a folder with cap6/, cap10/, cap14/ (out/NAME.out + NAME.va.ta3d, push/tex/NAME; vendor data, never in the
//! repository); skipped otherwise. Fit and held-out (the plan's HELD runs) are counted apart.
use smelt_cmd::passes::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn load(p: &Path) -> HashMap<u64, Vec<u8>> {
    let d = std::fs::read(p).unwrap();
    let (mut o, mut m) = (0, HashMap::new());
    while o + 24 <= d.len() {
        let a = u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
        let n = u64::from_le_bytes(d[o + 8..o + 16].try_into().unwrap()) as usize;
        o += 24;
        m.insert(a, d[o..o + n].to_vec());
        o += n;
    }
    m
}
fn rd(m: &HashMap<u64, Vec<u8>>, a: u64, n: usize) -> Option<Vec<u32>> {
    for (b, x) in m {
        if *b <= a && a + 4 * n as u64 <= b + x.len() as u64 {
            let s = (a - b) as usize;
            return Some((0..n).map(|i| u32::from_le_bytes(x[s + 4 * i..s + 4 * i + 4].try_into().unwrap())).collect());
        }
    }
    None
}
fn prog(m: &HashMap<u64, Vec<u8>>, a: u64) -> Vec<u32> {
    let mut o = vec![];
    for v in rd(m, a, 64).unwrap_or_default() {
        o.push(v);
        if v == 0x8000_031c { break; }
    }
    o
}
fn eot_of(m: &HashMap<u64, Vec<u8>>) -> Option<Vec<u32>> {
    // Always at 0xe00024a000; the scan below once found the second store program at 0xe000249500 first (ATTACH-NOTES 14).
    if let Some(w) = rd(m, 0xe0_0024_a000, 2) {
        if w == [0x19c, 0x8000_0400] || w == [0x25c, 0x8380_0000] { return Some(prog(m, 0xe0_0024_a000)); }
    }
    let mut a = 0xe0_0024_9000u64;
    while a < 0xe0_0024_b000 {
        if let Some(w) = rd(m, a, 32) {
            let start = (w[0] == 0x19c && w[1] & 0xffff_fff0 == 0x8000_0400) || (w[0] == 0x25c && w[1] == 0x8380_0000);
            if start && w.contains(&0x8000_000e) && !w.contains(&0x0100_54aa) { return Some(prog(m, a)); }
        }
        a += 0x80;
    }
    None
}
fn pds_after_eot(m: &HashMap<u64, Vec<u8>>) -> (Option<u32>, Option<u32>) {
    for base in [0xda_0001_f000u64, 0xda_0002_0000] {
        let w = rd(m, base, 0x40).unwrap_or_default();
        if let Some(i) = w.iter().position(|&x| x == 0x0009_2800) {
            let d: Vec<u32> = w[i..].iter().copied().filter(|x| x >> 24 == 0x90).take(2).collect();
            return (d.first().map(|x| x & 0xfff), d.get(1).map(|x| x >> 12 & 0xfff));
        }
    }
    (None, None)
}
fn reload_samples(m: &HashMap<u64, Vec<u8>>) -> u32 {
    let mut best = 0;
    let mut a = 0xe0_0024_9000u64;
    while a < 0xe0_0024_b000 {
        if let Some(w) = rd(m, a, 32) {
            if w.contains(&0x8004_0000) {
                best = best.max(w.iter().filter(|&&x| x >> 27 == 0x10 && x & 0xffff == 0x100 && x >> 16 & 0xf == 0xd).count() as u32);
            }
        }
        a += 0x80;
    }
    best
}
fn config(out: &str) -> (Vec<Attachment>, bool) {
    let g = |k: &str| out.split_whitespace().find_map(|t| t.strip_prefix(k).map(|v| v.to_string()));
    let natt: usize = g("natt=").and_then(|v| v.parse().ok()).unwrap_or(1);
    let fm = |c: &str| match c { "1" => AttFormat::Bgra8, "2" => AttFormat::Rgba16f, "3" => AttFormat::R32f, _ => AttFormat::Rgba8 };
    let (mut af, mut tr, mut sm, mut ld, mut dc) = (vec!["0".to_string(); 3], 0u32, 0u32, 0u32, 0u32);
    let hx = |v: Option<String>| v.map(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()).unwrap_or(0);
    if let Some(l) = out.lines().find(|l| l.starts_with("CONFIG10")) {
        let g2 = |k: &str| l.split_whitespace().find_map(|t| t.strip_prefix(k).map(|v| v.to_string()));
        af = g2("afmt=").unwrap().split(',').map(String::from).collect();
        tr = hx(g2("trmask=")); sm = hx(g2("stmask=")); ld = hx(g2("ldmask=")); dc = hx(g2("dcmask="));
    } else if let Some(v) = out.lines().find(|l| l.starts_with("CONFIG6")).and_then(|l| l.split_whitespace().find_map(|t| t.strip_prefix("attfmts=").map(String::from))) {
        let f: Vec<String> = v.split(',').map(String::from).collect();
        af = vec!["0".into(), f[0].clone(), f[1].clone()];
        if out.contains("transient=1") { tr = ((1 << natt) - 1) & !1; }
    }
    let bgra = out.contains("format=bgra8");
    let atts = (0..natt).map(|i| {
        let mut f = fm(&af[i]);
        if i == 0 && bgra && f == AttFormat::Rgba8 { f = AttFormat::Bgra8; }
        Attachment { format: f, load: if ld >> i & 1 == 1 { LoadOp::Load } else if dc >> i & 1 == 1 { LoadOp::DontCare } else { LoadOp::Clear },
                     store: sm >> i & 1 == 0, memoryless: tr >> i & 1 == 1, clear: [0, 0] }
    }).collect();
    (atts, out.contains("CONFIG"))
}

#[test]
fn passes_rebuild_captures() {
    let Some(root) = std::env::var_os("SMELT_ATTACH_DATA").map(PathBuf::from) else {
        eprintln!("SMELT_ATTACH_DATA not set: skipped");
        return;
    };
    let mut tot = HashMap::new();
    for cap in ["cap6", "cap10", "cap14"] {
        let dir = root.join(cap).join("out");
        if !dir.is_dir() { continue; }
        let plan = std::fs::read_to_string(root.join(cap).join("plan.txt")).unwrap_or_default();
        let held: Vec<String> = plan.lines().filter(|l| l.contains(" HELD")).filter_map(|l| l.split_whitespace().next().map(String::from)).collect();
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".va.ta3d").map(String::from)).collect();
        names.sort();
        for n in names {
            let Ok(out) = std::fs::read_to_string(dir.join(format!("{n}.out"))) else { continue };
            let (atts, ok) = config(&out);
            if !ok { continue; }
            let m = load(&dir.join(format!("{n}.va.ta3d")));
            let set = if held.contains(&n) { "held" } else { "fit" };
            let e = tot.entry((cap, set)).or_insert([0u32; 3]); // right, wrong, refused
            let r = eot_program(&atts, None);
            match r {
                Ok(b) => { if Some(b.words) == eot_of(&m) { e[0] += 1 } else { e[1] += 1; eprintln!("{cap} {n}: end-of-tile differs") } }
                Err(err) => { e[2] += 1; eprintln!("{cap} {n}: {err}") }
            }
            let cs = clear_setup(&atts).unwrap();
            let (cw, d2) = pds_after_eot(&m);
            for (name, ok) in [("clear words", cs.clear_words == cw), ("dma2", cs.dma2_dest.is_none() || cs.dma2_dest == d2),
                               ("reload", cs.reload_samples == reload_samples(&m))] {
                if ok { e[0] += 1 } else { e[1] += 1; eprintln!("{cap} {n}: {name} differs") }
            }
        }
    }
    let mut keys: Vec<_> = tot.keys().copied().collect();
    keys.sort();
    let mut wrong_fit = 0;
    for k in keys {
        let v = tot[&k];
        eprintln!("{} {}: {} right, {} wrong, {} refused", k.0, k.1, v[0], v[1], v[2]);
        if k.1 == "fit" { wrong_fit += v[1]; }
    }
    assert!(wrong_fit <= 1, "fit runs must rebuild (one known two-draw extraction miss allowed)");
}

#[test]
fn builders_and_refusals() {
    let a = |f, mem| Attachment { format: f, load: LoadOp::Clear, store: true, memoryless: mem, clear: [0, 0] };
    let ios = [a(AttFormat::Bgra8, false), a(AttFormat::Rgba16f, true), a(AttFormat::R32f, true)];
    assert_eq!(tile_layout(&ios).unwrap(), TileLayout { offsets: vec![0, 2, 1], words: 4 });
    assert_eq!(tile_read(2, 2).unwrap(), 0x8020_4cac);
    assert_eq!(tile_read(1, 1).unwrap(), 0x8020_88ac);
    assert_eq!(tile_write(0, 2).unwrap(), 0x8012_76aa);
    assert_eq!(tile_write(2, 2).unwrap(), 0x8016_76aa);
    assert_eq!(tile_write(1, 1).unwrap(), 0x8008_76aa);
    let h3 = [a(AttFormat::Rgba16f, false), a(AttFormat::Rgba16f, false), a(AttFormat::Rgba16f, false)];
    assert!(eot_program(&h3, None).is_ok()); // e09: plain groups [cap14, after the 0xe00024a000 fix]
    let wide = [a(AttFormat::Rgba16f, false), a(AttFormat::Rgba16f, true), a(AttFormat::R32f, true)];
    assert_eq!(eot_program(&wide, None).unwrap().words.len(), 10); // plain one-group program [log mode, cap19/cap21]
    assert!(tile_read_to(0, 1, 1).is_err());
    assert!(tile_layout(&[ios[0]; 4]).is_err());
}

#[test]
fn pointers_follow_final_placement() {
    use smelt_cmd::Block;
    let heap = 0xda_0000_0000u64;
    let blk = |n| Block::new(n, 0x40);
    let kinds = [BlockKind::RenderData, BlockKind::BgCode, BlockKind::BgData, BlockKind::EotCode, BlockKind::EotData];
    let placed = place(kinds.iter().map(|&k| (k, blk("x"))).collect(), heap + 0x1d000, 0x80);
    let mut d3 = Block::new("3d", 0x200);
    set_pointers(&mut d3, &placed, heap).unwrap();
    check_pointers(&d3, &placed, heap).unwrap();
    // A block moved after the pointers were written: the check must catch the stale pointer.
    let moved = place(kinds.iter().map(|&k| (k, blk("x"))).collect(), heap + 0x1e000, 0x80);
    assert!(check_pointers(&d3, &moved, heap).is_err());
    // A pointer onto a block of the wrong kind.
    let mut bad = d3.clone();
    bad.set(0x1e8, d3.get(0x1d0), smelt_cmd::Kind::Input, "wrong");
    assert!(check_pointers(&bad, &placed, heap).unwrap_err().contains("BgData"));
}

/// The partial-render store program (`pr_program`) against every va capture: the program PDS data 0xda0001d980 names.
/// Fit = the runs the rule was read from (cap6, cap10, cap14 at 32x32 plus all sizes); scored together, not blind.
#[test]
fn pr_program_against_va_captures() {
    let Some(root) = std::env::var_os("SMELT_ATTACH_DATA").map(PathBuf::from) else { return };
    let (mut right, mut wrong, mut refused, mut spm_right, mut spm_wrong) = (0, 0, 0, 0, Vec::new());
    for cap in ["cap6", "cap10", "cap14", "cap24"] {
        let dir = root.join(cap).join("out");
        if !dir.is_dir() { continue; }
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".va.ta3d").map(String::from)).collect();
        names.sort();
        for n in names {
            let Ok(out) = std::fs::read_to_string(dir.join(format!("{n}.out"))) else { continue };
            let Some(cl) = out.lines().find(|l| l.starts_with("CONFIG ")) else { continue };
            let g = |k: &str| cl.split_whitespace().find_map(|t| t.strip_prefix(k).and_then(|v| v.parse::<u32>().ok()));
            let (w, h) = (g("width=").unwrap_or(32), g("height=").unwrap_or(32));
            let linear = cl.contains("tiling=linear");
            let (mut atts, _) = config(&out);
            if !out.contains("CONFIG10") && !out.contains("CONFIG6") {
                atts = vec![Attachment { format: if cl.contains("format=bgra8") { AttFormat::Bgra8 } else { AttFormat::Rgba8 }, load: LoadOp::Clear, store: true, memoryless: false, clear: [0, 0] }];
                if cl.contains("format=") && !cl.contains("format=bgra8") && !cl.contains("format=rgba8") { continue; } // other formats: not modelled
            }
            let m = load(&dir.join(format!("{n}.va.ta3d")));
            let Some(d) = rd(&m, 0xda_0001_d980, 1) else { continue };
            let got = prog(&m, 0xe0_0000_0000 + 4 * d[0] as u64);
            // SPM address words (+8/+0xc, and +0x44/+0x48 in the wide form) are scored apart: the address is the
            // layout's (textures and other images move it); the rule `pass_spm` covers passes without other images.
            let spm_at = |b: &[u32]| -> Vec<usize> { if b[0] == 0x25c { vec![4, 5, 19, 20] } else { vec![2, 3] } };
            match pr_program(&atts, w, h, pass_spm(&atts, w, h, linear)) {
                Ok(b) => {
                    let sp = spm_at(&b.words);
                    let same_len = b.words.len() == got.len();
                    let rest = same_len && (0..got.len()).all(|i| sp.contains(&i) || b.words[i] == got[i]);
                    let spm_ok = same_len && sp.iter().all(|&i| b.words[i] == got[i]);
                    if rest { right += 1 } else { wrong += 1; eprintln!("PR {cap} {n} {w}x{h} lin={linear}: built {:08x?}\n   capture {:08x?}", b.words, got); }
                    if spm_ok { spm_right += 1 } else if rest { spm_wrong.push(format!("{cap} {n}")) }
                }
                Err(e) => { refused += 1; eprintln!("PR {cap} {n}: {e}"); }
            }
        }
    }
    eprintln!("PR program va: {right} right, {wrong} wrong, {refused} refused (SPM address words apart); SPM address rule {spm_right} right, wrong in {spm_wrong:?}");
}

/// Shape A with colour 1 memoryless and dontCare (the blur pass of 020335d65f): PDS data as cap10 l08_dc12 shows it
/// (one clear word, second DMA of one word to dest 0, no USC word).
#[test]
fn blur_shape_pds_blocks() {
    use smelt_cmd::{Desc, Format, Target, Tiling};
    let mut d = Desc::new(Target { width: 104, height: 32, tiling: Tiling::Optimal, format: Format::Bgra8 });
    d.layout.consts = 0x80_0037_d000;
    let atts = [
        Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [0xff40_0000, 0] },
        Attachment { format: AttFormat::Rgba16f, load: LoadOp::DontCare, store: false, memoryless: true, clear: [0, 0] },
    ];
    let pl = PassPlaces { render_data: 0x1f080, bg_data: 0x1f090, eot_data: 0x1f0a0, usc_word: 0x924e0, pr: None };
    let b = build_with_pass(&d, &[0; 62], 0, &atts, &pl, None).expect("104x32 optimal pass");
    let at = |va: u64| b.mem.iter().find(|p| p.va == va).map(|p| p.block.words.clone()).unwrap();
    assert_eq!(at(0xda_0001_f090), vec![0x0037_d1d0, 0x80, 0x9000_0001, 0, 0x0037_d1e0, 0x80, 0x9000_0001, 0, 0]);
    assert_eq!(at(0xda_0001_f0a0), vec![0x0037_d1e0, 0x80, 0x9000_0001, 0, 0]);
}

/// `rgba16f_target` against every RGBA16F colour 0 capture (fmt0=2): fit w03_h1 (single target), held = the others.
/// The SPM state word is checked on the single target only (more attachments change it). Counts printed apart.
#[test]
fn rgba16f_target_against_captures() {
    use smelt_cmd::passes::rgba16f_target;
    let Some(root) = std::env::var_os("SMELT_ATTACH_DATA").map(PathBuf::from) else { return };
    
    assert!(rgba16f_target(64, 64, true).is_err() && rgba16f_target(74, 6, false).is_err() && rgba16f_target(2048, 2048, false).is_err());
    let mut score = HashMap::new();
    for cap in ["cap10", "cap14", "cap27", "cap28", "cap29"] {
        let dir = root.join(cap).join("out");
        let Ok(rd_dir) = std::fs::read_dir(&dir) else { continue };
        for e in rd_dir.filter_map(|e| e.ok()) {
            let f = e.file_name().into_string().unwrap();
            let Some(n) = f.strip_suffix(".va.ta3d") else { continue };
            let Ok(out) = std::fs::read_to_string(dir.join(format!("{n}.out"))) else { continue };
            if !out.contains("fmt0=2 ") { continue; }
            let num = |k: &str| out.split(k).nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok());
            let (w, h) = match (num(" size="), num(" width="), num(" height=")) { (Some(s), _, _) => (s, s), (_, Some(w), Some(h)) => (w, h), _ => continue };
            let lin = out.contains("tiling=linear");
            let Ok(t) = rgba16f_target(w, h, lin) else { continue };
            let m = load(&dir.join(&f));
            let single = out.contains("natt=1 ");
            if cap == "cap28" || cap == "cap29" { assert!(single); }
            // cap27 ran after the rule was committed (f851902): a blind check
            let set = if n == "w03_h1" || n == "h3_lin" || cap == "cap28" { "fit" } else if n == "f1_102x222_clr" { "held" } else if cap == "cap27" { "blind" } else { "seen" };
            let mut ok = vec![t.fbc_format.is_none() || rd(&m, 0xec_0000_0004, 1) == t.fbc_format.map(|v| vec![v]), rd(&m, 0xf0_4001_1000, 1) == Some(vec![t.image_state0])];
            if !lin { ok.push(rd(&m, 0xec_0000_0000, 1) == Some(vec![0x8000_0000 | (0x36f000 >> 8) + t.fbc_units])); }
            if single {
                ok.push(rd(&m, 0xf0_4001_0030, 1) == Some(vec![t.spm_state_10]));
                // SPM buffer address = image + image size
                ok.push(rd(&m, 0xf0_4001_0028, 1) == Some(vec![(0x36f000 + t.image_size) as u32]));
            }
            let s = score.entry(set).or_insert((0, 0));
            for x in ok { if x { s.0 += 1 } else { s.1 += 1; eprintln!("{cap} {n}: rgba16f word differs") } }
        }
    }
    eprintln!("rgba16f target: {score:?} (right, wrong)");
    assert!(score.values().all(|v| v.1 == 0));
}

/// `tile_mask_word` against every va capture with a config (cap6, cap10, cap14): all fit, counts printed.
#[test]
fn tile_mask_word_against_captures() {
    use smelt_cmd::passes::tile_mask_word;
    let Some(root) = std::env::var_os("SMELT_ATTACH_DATA").map(PathBuf::from) else { return };
    let (mut right, mut wrong) = (0, Vec::new());
    for cap in ["cap6", "cap10", "cap14"] {
        let dir = root.join(cap).join("out");
        let Ok(rd_dir) = std::fs::read_dir(&dir) else { continue };
        for e in rd_dir.filter_map(|e| e.ok()) {
            let f = e.file_name().into_string().unwrap();
            let Some(n) = f.strip_suffix(".va.ta3d") else { continue };
            let Ok(out) = std::fs::read_to_string(dir.join(format!("{n}.out"))) else { continue };
            let (atts, ok) = config(&out);
            if !ok { continue; }
            let m = load(&dir.join(&f));
            let Some(got) = rd(&m, 0xda_0001_d684, 1) else { continue };
            let Ok(want) = tile_mask_word(&atts) else { continue };
            if got[0] == want { right += 1 } else { wrong.push(format!("{cap} {n}: {:08x} rule {want:08x}", got[0])) }
        }
    }
    eprintln!("tile mask word: {right} right, wrong {wrong:?}");
    assert!(wrong.len() <= 1);
}

/// 3-target iOS pass layout (c0 BGRA8 stored, c1 RGBA16F memoryless, c2 R32F memoryless) for a draw writing only c0,
/// checked word-for-word against capios/ff1..2, capff2/fv1..4, and cap19/B_premul_32. Needs $SMELT_SP or $SMELT_ATTACH_DATA.
#[test]
fn ios_3target_c0_only_against_captures() {
    use smelt_cmd::build::target_state;
    use smelt_cmd::fixed::TARGET_STATE_20;
    use smelt_cmd::snap::Snapshot;
    use smelt_cmd::{Desc, Format, Target, Tiling};
    let Some(root) = std::env::var_os("SMELT_SP").or_else(|| std::env::var_os("SMELT_ATTACH_DATA")).map(PathBuf::from) else {
        return;
    };
    let atts = [
        Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [0; 2] },
        Attachment { format: AttFormat::Rgba16f, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] },
        Attachment { format: AttFormat::R32f, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] },
    ];
    let lay = tile_layout(&atts).unwrap();
    assert_eq!((lay.offsets.as_slice(), lay.words), ([0u32, 2, 1].as_slice(), 4));
    let want_eot = eot_program_t(&atts, None, false).unwrap().words;
    let cs = clear_setup(&atts).unwrap();
    assert_eq!((cs.clear_words, cs.dma2_dest), (Some(4), Some(4)));
    let want_mask = tile_mask_word(&atts).unwrap();
    assert_eq!(want_mask, 0x000f_0004);
    let want_pr = pr_program(&atts, 32, 32, pass_spm(&atts, 32, 32, false)).unwrap().words;
    let d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Optimal, format: Format::Bgra8 });
    let mut want_t0 = target_state(&d).words;
    want_t0.extend_from_slice(&TARGET_STATE_20);

    let runs = [
        ("capios/out", "ff1_unpremul"),
        ("capios/out", "ff2_cmpsel"),
        ("capff2/out", "fv1_max0125"),
        ("capff2/out", "fv2_nomax"),
        ("capff2/out", "fv3_ge"),
        ("capff2/out", "fv4_swap"),
    ];
    let mut checked = 0;
    for (sub, name) in runs {
        let p = root.join(sub).join(format!("{name}.va.ta3d"));
        if !p.is_file() { continue; }
        let m = load(&p);
        assert_eq!(eot_of(&m).as_deref(), Some(want_eot.as_slice()), "{name}: eot");
        assert_eq!(pds_after_eot(&m), (Some(4), Some(4)), "{name}: eot PDS DMAs");
        assert_eq!(rd(&m, 0xda_0001_d684, 1), Some(vec![want_mask]), "{name}: tile_mask_word");
        assert_eq!(rd(&m, 0xda_0001_d800, 2), Some(vec![0xf000_1000, 0xf400_1812]), "{name}: P_EOT_CODE");
        let pr_ptr = rd(&m, 0xda_0001_d980, 1).unwrap()[0];
        let got_pr = prog(&m, 0xe0_0000_0000 + 4 * pr_ptr as u64);
        assert_eq!(got_pr.len(), want_pr.len(), "{name}: pr_program len");
        for i in 0..got_pr.len() {
            if i != 2 && i != 3 {
                assert_eq!(got_pr[i], want_pr[i], "{name}: pr_program[{i}]");
            }
        }
        assert_eq!(rd(&m, 0xf0_4001_1000, 10), Some(want_t0.clone()), "{name}: target_state");
        assert_eq!(rd(&m, 0xed_0000_0d18, 1), Some(vec![0x0800_0101]), "{name}: 0xed word 2");
        assert_eq!(rd(&m, 0xda_0001_f028, 1), Some(vec![0x9000_0004]), "{name}: frag colour DMA");
        checked += 1;
    }
    assert_eq!(checked, 6, "expected all 6 capios/capff2 c0-only captures under {}", root.display());

    let c19 = root.join("cap19/out");
    if c19.join("B_premul_32.log").is_file() {
        let tr = Snapshot::load_capture(&c19, "B_premul_32").unwrap();
        let tr_rd = |va: u64, n: usize| tr.find(va, n).map(|(i, k)| tr.bufs[i].words[k..k + n].to_vec());
        assert_eq!(tr_rd(0xf0_4001_1040, 10), tr_rd(0xf0_4001_1000, 10), "B_premul_32: target_state +0x40");
        assert_eq!(tr_rd(0xed_0000_0d18, 1), Some(vec![0x0800_0101]), "B_premul_32: 0xed word 2");
        assert_eq!(tr_rd(0xda_0001_f028, 1), Some(vec![0x9000_4004]), "B_premul_32: blended frag DMA");
        assert_eq!(tr_rd(0x80_0037_d128, 1), Some(vec![0x022e_0f00]), "B_premul_32: draw state ISPA premul");
    }
}
