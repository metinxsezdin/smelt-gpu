//! `draws::layout` against the vendor captures, word for word (pvr/DRAWS-NOTES.md 1 and 5). Needs $SMELT_CMD_DATA =
//! folder with `cap4/out/` and `cap11/out/` (NAME.out + NAME.va.ta3d; vendor data, never in the repository); skipped
//! otherwise. Operands taken from the capture (not counted): push-constant and colour values, the index buffer VA.
//! Compared: VDM stream (+ 4 zero words after it), every object (push/colour excluded), state record words 0 and 2.
//! vb=1 runs (o1, o2): their vertex PDS block differs (vertex fetch, not modelled here), so only records are compared.

use smelt_cmd::draws::{layout, DrawIn, Index, Programs, Rect, HEADER_FULL, HEADER_PDS, HEADER_PDS_VIEWPORT};
use smelt_cmd::draws::state_bytes;
use smelt_cmd::snap::Snapshot;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const STREAM: u64 = 0xeb_0000_2000;
const STATE_RECORD: u64 = 0x80_0002_0d80;

fn data() -> Option<PathBuf> {
    let d = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from)?;
    (d.join("cap4/out/c00_base.va.ta3d").is_file() && d.join("cap11/out/s1_sc2.va.ta3d").is_file()).then_some(d)
}

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    for b in &s.bufs {
        if b.va <= a && a + 4 * n as u64 <= b.va + 4 * b.words.len() as u64 {
            let i = ((a - b.va) / 4) as usize;
            return b.words[i..i + n].to_vec();
        }
    }
    panic!("{a:#x} not in the capture")
}

fn config(p: &Path) -> HashMap<String, String> {
    let mut c = HashMap::new();
    for l in std::fs::read_to_string(p).unwrap().lines().filter(|l| l.starts_with("CONFIG")) {
        for kv in l.split_whitespace().skip(1) {
            if let Some((k, v)) = kv.split_once('=') {
                c.insert(k.to_string(), v.to_string());
            }
        }
    }
    c
}

fn rect(s: &str) -> Rect {
    let v: Vec<u32> = s.split(',').map(|x| x.parse().unwrap()).collect();
    Rect { x: v[0], y: v[1], w: v[2], h: v[3] }
}

/// (right, total, mismatches) for one capture.
fn score(dir: &Path, name: &str) -> (usize, usize, Vec<String>) {
    let snap = Snapshot::load_va(&dir.join(format!("{name}.va.ta3d"))).unwrap();
    let cfg = config(&dir.join(format!("{name}.out")));
    let get = |k: &str| cfg.get(k).map(String::as_str);
    let idx: u32 = get("index").unwrap_or("0").parse().unwrap();
    let vb = get("vb") == Some("1");
    let nd: usize = get("draws").unwrap_or("1").parse().unwrap();
    let vo1: i32 = get("vo1").unwrap_or("0").parse().unwrap();
    let mut p = Programs::vendor32();
    if idx != 0 {
        p.consts = 0x80_0037_6000; // the vendor puts the index buffer first
    }
    let mut draws = Vec::new();
    let mut base = p.consts;
    for k in 0..nd {
        let vp = get(&format!("vp{k}")).map(rect);
        let mut sc = get(&format!("sc{k}")).map(rect);
        if k == 0 && sc.is_none() {
            sc = Some(rect(get("scissor").unwrap_or("0,0,32,32")));
        }
        let header = if k == 0 { HEADER_FULL } else if vp.is_some() { HEADER_PDS_VIEWPORT } else { HEADER_PDS };
        let st = base + 0x110;
        let rec = st + (state_bytes(header) as u64).div_ceil(16) * 16;
        let index = (idx != 0).then(|| {
            let w = rd(&snap, rec, 2);
            Index { va: w[0] as u64 | (w[1] as u64) << 32, bits: idx }
        });
        let vertex_offset = if idx != 0 && k > 0 { (if vb { 0 } else { -3 * k as i32 }) + vo1 } else { 0 };
        draws.push(DrawIn {
            push: rd(&snap, base, 7).try_into().unwrap(),
            colour: rd(&snap, base + 0x20, 4).try_into().unwrap(),
            count: 3,
            first: if (idx != 0 || vb) && k > 0 { 3 * k as u32 } else { 0 },
            index,
            scissor: sc,
            viewport: vp,
            vertex_offset,
        });
        base = rec + if index.is_some() { 0x40 } else { 0x20 };
    }
    let o = layout(&draws, &p);
    let (mut right, mut total, mut bad) = (0, 0, Vec::new());
    let mut cmp = |what: String, got: Vec<u32>, want: &[u32]| {
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            total += 1;
            if g == w {
                right += 1
            } else {
                bad.push(format!("{what}+{:#x} got {g:08x} want {w:08x}", 4 * i))
            }
        }
    };
    let operands: Vec<u64> = draws.iter().enumerate().flat_map(|(k, _)| {
        let b = o.objects.iter().filter(|x| x.1.len() == 7).nth(k).map(|x| x.0).unwrap();
        [b, b + 0x20]
    }).collect();
    for (a, ws) in &o.objects {
        if operands.contains(a) {
            continue;
        }
        if vb && !(ws.len() == 4 && *a >> 32 == 0x80 && a - p.consts >= 0x110 && ws[..] != smelt_cmd::draws::LITERALS) {
            continue;
        }
        cmp(format!("{a:#x}"), rd(&snap, *a, ws.len()), ws);
    }
    if !vb {
        let mut want = o.stream.clone();
        want.extend([0; 4]);
        cmp("stream".into(), rd(&snap, STREAM, want.len()), &want);
        let sr = rd(&snap, STATE_RECORD, 3);
        cmp("state record".into(), vec![sr[0], sr[2]], &o.state_record);
    }
    (right, total, bad)
}

fn run(set: &[(&str, &[&str], &[&str])]) {
    let Some(d) = data() else {
        eprintln!("SMELT_CMD_DATA not set (needs cap4/out and cap11/out): skipped");
        return;
    };
    let mut failed = Vec::new();
    for (sub, fit, held) in set {
        for (part, names) in [("fit", fit), ("held-out", held)] {
            let (mut caps, mut ok, mut r, mut t) = (0, 0, 0, 0);
            for n in names.iter() {
                let (right, total, bad) = score(&d.join(sub), n);
                caps += 1;
                ok += bad.is_empty() as usize;
                r += right;
                t += total;
                if !bad.is_empty() {
                    failed.push(format!("{n}: {}", bad[..bad.len().min(4)].join("; ")));
                }
            }
            eprintln!("{sub} {part}: captures {ok}/{caps}, words {r}/{t}");
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn cap4_multi_draw_index_scissor() {
    run(&[(
        "cap4/out",
        &["c00_base", "md00_two", "md02_i16"],
        &["md03_i32", "md06_over", "sc00_static", "sc01_dyn", "sc02_top", "sc03_odd"],
    )]);
}

#[test]
fn cap11_scissor_viewport_index_offset() {
    run(&[(
        "cap11/out",
        &["s1_sc2", "s2_sc3", "s3_sc4full", "v1_vpoff", "v2_vpq", "v3_vp2", "x1_pad16", "x2_pad32", "o1_vo3", "o2_vom2"],
        &["s4_sc3same", "s5_sc2odd", "v4_vpodd", "v5_vp3", "v6_vpsc", "x3_pad2", "o3_vo2", "o4_vom4"],
    )]);
}
