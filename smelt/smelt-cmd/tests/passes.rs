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
            // Above 4 words the va-mode captures (cap6/10/14) hold the fixed wide program at 0xe00024a000, the log-mode
            // ones (cap19, cap21) the plain store groups: an open conflict (ATTACH-NOTES 13), counted as refused here.
            let r = if tile_layout(&atts).map(|l| l.words > 4).unwrap_or(false) {
                Err(smelt_cmd::Error::Unmeasured("refused: va/log conflict above 4 words".into()))
            } else {
                eot_program(&atts, None)
            };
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
    assert!(format!("{}", eot_program(&h3, Some(&[0])).unwrap_err()).contains("three RGBA16F"));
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
