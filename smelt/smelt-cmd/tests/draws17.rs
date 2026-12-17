//! `draws::layout_ext` against the cap17 vendor captures (pipeline switches, vertex buffers, 8-300 draws), word for word
//! (pvr/DRAWS-NOTES.md 8). Needs $SMELT_CMD_DATA with `cap17/out/` (fit) and `cap17/blind/out/` (held out: run after
//! the rules were frozen, scored once); skipped otherwise. Vendor data never goes into the repository.
//! Operands taken from the capture (not counted): push/colour values, program code words and USC entries of each
//! pipeline (the vendor's allocation; our driver chooses its own), the constants base, vertex buffer addresses and
//! sizes, firstVertex. Counted: the VDM stream (+ 4 zero words), every other object (PDS data area, states,
//! literals, records, tails, term), the state record.

use smelt_cmd::draws::{layout_ext, Binding, DrawExt, DrawIn, Pipe, Programs, Rect};
use smelt_cmd::snap::Snapshot;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const STREAM: u64 = 0xeb_0000_2000;
const STATE_RECORD: u64 = 0x80_0002_0d80;
const GEN: u64 = 0x80_0000_0000;
const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;

fn data() -> Option<PathBuf> {
    let d = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from)?;
    d.join("cap17/out/f01_same.va.ta3d").is_file().then_some(d)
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
    for l in std::fs::read_to_string(p).unwrap().lines().filter(|l| l.starts_with("CONFIG17")) {
        for kv in l.split_whitespace().skip(1) {
            if let Some((k, v)) = kv.split_once('=') {
                c.insert(k.to_string(), v.to_string());
            }
        }
    }
    c
}

/// Vendor draw k: (sh code, sh data off, state address, vs code, vs data off, record address).
fn vendor_draws(s: &[u32]) -> Vec<(u32, u32, u64, u32, u32, u64)> {
    let (mut i, mut out) = (0, Vec::new());
    while s[i] == 0x0800_0000 {
        let j = i + s[i..].iter().position(|&w| w == 0x00fc_0020).unwrap();
        let v = j - 11;
        let mut t = v - 1;
        if s[t] == 0 {
            t -= 4;
        }
        out.push((s[i + 2], s[i + 4], GEN + ((s[t - 1] as u64) << 2), s[v + 2], s[v + 4], GEN + ((s[j - 1] as u64) << 2)));
        i = j + 1;
    }
    out
}

fn score(dir: &Path, name: &str) -> (usize, usize, Vec<String>) {
    let snap = Snapshot::load_va(&dir.join(format!("{name}.va.ta3d"))).unwrap();
    let cfg = config(&dir.join(format!("{name}.out")));
    let nd: usize = cfg["draws"].parse().unwrap();
    let letters: Vec<char> = cfg["pipes"].chars().filter(|c| c.is_alphabetic()).collect();
    let seq: Vec<usize> = cfg["seq"].split(',').map(|x| x.parse().unwrap()).collect();
    let stride: u32 = cfg["stride"].parse().unwrap();
    let samepush = cfg["samepush"] == "1";
    let vs_stream = rd(&snap, STREAM, 16000.min(4 * 1024 * 4));
    let vd = vendor_draws(&vs_stream);
    assert_eq!(vd.len(), nd, "{name}: vendor draws");
    let pds = |off: u32, n| rd(&snap, PDS + off as u64, n);
    let mut p = Programs::vendor32();
    p.consts = vd[0].2 - 0x110;
    p.pds_data = PDS + vd[0].4 as u64;
    // pipelines in first-use order, operands from the first draw using each
    let mut order: Vec<usize> = Vec::new();
    let mut pipes: Vec<Pipe> = Vec::new();
    let mut ext = Vec::new();
    let mut draws = Vec::new();
    for k in 0..nd {
        let li = seq[k % seq.len()];
        let c = letters[li];
        let fetch = c == 'v' || c == 'w';
        let st = rd(&snap, vd[k].2, 5);
        let fs_off = match (k, st[0]) {
            (0, _) => st[4],
            (_, 0x181) => st[2],
            (_, 0x183) => st[3],
            _ => st[1],
        };
        let vsb = pds(vd[k].4, 16);
        let nb = if c == 'w' { 2 } else { 1 };
        let pi = match order.iter().position(|&x| x == li) {
            Some(q) => q,
            None => {
                order.push(li);
                let shb = pds(vd[k].1, 8);
                pipes.push(Pipe {
                    sh_code: vd[k].0,
                    vs_code: vd[k].3,
                    usc_vs: USC + ((if fetch { vsb[6 * nb + 2] } else { vsb[2] } as u64) << 2),
                    usc_sh: USC + ((if fetch { 0 } else { shb[6] } as u64) << 2),
                    usc_frag: USC + ((pds(fs_off, 6)[4] as u64) << 2),
                    ed: 0xd1 + order.len() as u32 - 1,
                    blend: c == 'b',
                    fetch,
                    literals: rd(&snap, vd[k].2 - 0x10, 4).try_into().unwrap(),
                });
                order.len() - 1
            }
        };
        let bindings = if fetch {
            let mut b = vec![Binding { stride, va: vsb[2] as u64 | (vsb[3] as u64) << 32, size: vsb[4] }];
            if nb == 2 {
                b.push(Binding { stride: 4, va: vsb[8] as u64 | (vsb[9] as u64) << 32, size: vsb[10] });
            }
            b
        } else {
            vec![]
        };
        let rec = rd(&snap, vd[k].5, 4);
        ext.push(DrawExt { pipe: pi, bindings, new_push: !(samepush && k > 0) });
        draws.push(DrawIn { push: [0; 7], colour: [0; 4], count: 3, first: rec[2], index: None, scissor: None, viewport: None, vertex_offset: 0 });
    }
    // push / colour operands: first pass finds their addresses, second pass uses the captured values
    let o = layout_ext(&draws, &ext, &pipes, &p);
    let operands: Vec<u64> = o.objects.iter().filter(|x| x.1.len() == 7 && x.1 == vec![0; 7]).flat_map(|x| [x.0, x.0 + 0x20]).collect();
    let mut m = 0;
    for (k, e) in ext.iter().enumerate() {
        if e.new_push || k == 0 {
            draws[k].push = rd(&snap, operands[2 * m], 7).try_into().unwrap();
            draws[k].colour = rd(&snap, operands[2 * m + 1], 4).try_into().unwrap();
            m += 1;
        }
    }
    let o = layout_ext(&draws, &ext, &pipes, &p);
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
    for (a, ws) in &o.objects {
        if operands.contains(a) {
            continue;
        }
        cmp(format!("{a:#x}"), rd(&snap, *a, ws.len()), ws);
    }
    let mut want = o.stream.clone();
    want.extend([0; 4]);
    cmp("stream".into(), rd(&snap, STREAM, want.len()), &want);
    // the vendor's state record moves 0x100 per extra pipeline (seen up to 3; with 4, f18, not found): compared up to 3
    if pipes.len() <= 3 {
        let sr = rd(&snap, STATE_RECORD + 0x100 * (pipes.len() as u64 - 1), 3);
        cmp("state record".into(), vec![sr[0], sr[2]], &o.state_record);
    }
    let _ = Rect { x: 0, y: 0, w: 0, h: 0 };
    (right, total, bad)
}

fn run(sub: &str, names: &[&str], part: &str) {
    let Some(d) = data() else {
        eprintln!("SMELT_CMD_DATA not set (needs cap17/out): skipped");
        return;
    };
    let (mut ok, mut r, mut t, mut failed) = (0, 0, 0, Vec::new());
    for n in names {
        let (right, total, bad) = score(&d.join(sub), n);
        ok += bad.is_empty() as usize;
        r += right;
        t += total;
        if !bad.is_empty() {
            failed.push(format!("{n}: {} bad, {}", bad.len(), bad[..bad.len().min(4)].join("; ")));
        }
    }
    eprintln!("cap17 {part}: captures {ok}/{}, words {r}/{t}", names.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn cap17_fit() {
    run("cap17/out", &["f01_same", "f02_frag", "f03_vert", "f04_blend", "f05_back", "f06_vb0", "f07_vb1", "f08_vb2", "f09_w0",
        "f10_s16", "f11_samep", "f12_kv", "f13_d8", "f14_d40", "f15_d200", "f16_d8ks", "f17_d40v", "f18_kszb", "f19_s1",
        "f20_v1", "f21_w1s12", "f22_d200ks", "f23_d40ksz"], "fit");
}

#[test]
fn cap17_held_out() {
    run("cap17/blind/out", &["b01_kzk", "b02_kbk", "b03_sk", "b04_ksz5", "b05_s24", "b06_w2", "b07_d16v2", "b08_d100",
        "b09_vk", "b10_d12kb", "b11_d300", "b12_vw"], "held-out");
}
