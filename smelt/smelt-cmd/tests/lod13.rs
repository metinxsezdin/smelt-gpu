//! `draws::layout_prog` against the lod13 vendor captures (020335d65f shape: textureLod samples, literals, two outputs;
//! SAMPLE-NOTES 6), word for word for the draw part: VDM stream, the vertex / fragment / shared PDS blocks, literal
//! placement, state address, records. Needs $SMELT_CMD_DATA/lod13/{fit,blind}/out (vendor data, never in the repo).
//! Operands from the capture (the compiled programs' side): USC entries and code words, each DMA's destination and word
//! count, literal contents, the descriptor address, the constants and PDS data bases, the full state of draw 0.
//! Rules under test: slot packing of every block, DOUTU presence as given, literal blocks after the push block padded to
//! 16 bytes, state right after them, records/tail, vertex header from the output count, stream form.
//! Not compared: the pass blocks after the shared block and the term (pass_draws / build_with_pass, ATTACH-NOTES).

use smelt_cmd::draws::{layout_prog, Dma, DrawExt, DrawIn, DrawProg, Pipe, Programs, Src};
use smelt_cmd::snap::Snapshot;
use std::path::{Path, PathBuf};

const STREAM: u64 = 0xeb_0000_2000;
const GEN: u64 = 0x80_0000_0000;
const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;

fn data() -> Option<PathBuf> {
    let d = std::env::var_os("SMELT_CMD_DATA").map(PathBuf::from)?;
    d.join("lod13/fit/out/n4.va.ta3d").is_file().then_some(d)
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

/// Slot positions (address pair, control) of n DOUTDs, then DOUTU (pair, control) if `u`; and the block length.
fn slots(n: usize, u: bool) -> (Vec<(usize, usize)>, Option<(usize, usize)>, usize) {
    let mut used: Vec<bool> = Vec::new();
    let mut put = |k: usize| {
        let mut i = 0;
        while (0..k).any(|j| used.get(i + j) == Some(&true)) || (k == 2 && i % 2 == 1) {
            i += 1;
        }
        if used.len() < i + k {
            used.resize(i + k, false);
        }
        for j in 0..k {
            used[i + j] = true;
        }
        i
    };
    let d: Vec<(usize, usize)> = (0..n).map(|_| (put(2), put(1))).collect();
    let uu = u.then(|| (put(2), put(1)));
    (d, uu, used.len())
}

/// Decode a vendor PDS data block into (dst, words, address) list and DOUTU (usc word, hi); the shape whose control words
/// are well formed (bit 28 set, last bit only on the last) and whose tail words up to 16-byte padding are zero.
fn decode(w: &[u32]) -> (Vec<(u32, u32, u64)>, Option<(u32, u32)>) {
    for n in (1..5).rev() {
        for u in [true, false] {
            let (d, uu, len) = slots(n, u);
            if len > w.len() {
                continue;
            }
            let ok = d.iter().enumerate().all(|(i, &(_, c))| w[c] >> 28 & 1 == 1 && (w[c] >> 31 == 1) == (i + 1 == n))
                && w[len..(len.div_ceil(4) * 4).min(w.len())].iter().all(|&x| x == 0)
                && uu.map_or(true, |(a, c)| w[c] == 0 && w[a] != 0 && w[a] >> 28 == 0);
            if ok {
                let l = d.iter().map(|&(a, c)| (w[c] >> 13 & 0x1fff, w[c] & 0xfff, w[a] as u64 | (w[a + 1] as u64) << 32)).collect();
                return (l, uu.map(|(a, _)| (w[a], w[a + 1])));
            }
        }
    }
    panic!("block not decoded: {w:08x?}")
}

fn score(dir: &Path, name: &str) -> (usize, usize, Vec<String>) {
    let snap = Snapshot::load_va(&dir.join(format!("{name}.va.ta3d"))).unwrap();
    let s = rd(&snap, STREAM, 40);
    let sh_off = s[4];
    let vs_hdr_outputs = match s[20] {
        0x0820_0000 => 4,
        0x0828_0078 => 5,
        0x0830_006c => 6,
        0x0840_005c => 8,
        0x0860_0048 => 12,
        x => panic!("vertex header {x:08x}"),
    };
    let st = GEN + ((s[18] as u64) << 2);
    let full = rd(&snap, st, 23);
    let fs_off = full[4];
    let vs_off = s[24];
    let vsb = rd(&snap, PDS + vs_off as u64, 4);
    let (fl, fu) = decode(&rd(&snap, PDS + fs_off as u64, 16));
    let (sl, su) = decode(&rd(&snap, PDS + sh_off as u64, 16));
    let consts = sl[0].2; // the shared block's first DMA is the push block
    let mut lits: Vec<(u64, u32)> = fl.iter().chain(&sl).filter(|x| x.2 >= consts + 0x100 && x.2 < st).map(|x| (x.2, x.1)).collect();
    lits.sort();
    lits.dedup_by_key(|x| x.0);
    let src = |a: u64| {
        if a >= consts && a < consts + 0x100 {
            Src::Push((a - consts) as u32)
        } else if let Some(i) = lits.iter().position(|x| x.0 == a) {
            Src::Lit(i)
        } else {
            Src::Va(a)
        }
    };
    let dmas = |l: &Vec<(u32, u32, u64)>| l.iter().map(|&(d, w, a)| Dma { src: src(a), dst: d, words: w }).collect::<Vec<_>>();
    let prog = DrawProg {
        lits: lits.iter().map(|&(a, n)| rd(&snap, a, n as usize)).collect(),
        frag: dmas(&fl),
        frag_doutu: fu.is_some(),
        shared: Some(dmas(&sl)),
        vs_outputs: vs_hdr_outputs,
    };
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + vs_off as u64;
    let pipe = Pipe {
        sh_code: s[2],
        vs_code: s[22],
        usc_vs: USC + ((vsb[2] as u64) << 2),
        usc_sh: USC + ((su.unwrap().0 as u64) << 2),
        usc_frag: USC + ((fu.map_or(0x925a0, |u| u.0) as u64) << 2),
        ed: full[5] & 0xfff,
        blend: false,
        fetch: false,
        literals: [0; 4],
    };
    let d = DrawIn {
        push: rd(&snap, consts, 7).try_into().unwrap(),
        colour: rd(&snap, consts + 0x20, 4).try_into().unwrap(),
        count: 3,
        first: 0,
        index: None,
        scissor: None,
        viewport: None,
        vertex_offset: 0,
    };
    let o = layout_prog(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &p, &[Some(prog)]);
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
        if *a == o.term || *a == consts || *a == consts + 0x20 {
            continue;
        }
        if *a == p.pds_data {
            // up to the end of the shared block (the pass blocks follow)
            let n = ((PDS + o.render_off as u64 - p.pds_data) / 4) as usize;
            cmp("pds".into(), rd(&snap, *a, n), &ws[..n]);
            continue;
        }
        cmp(format!("{a:#x}"), rd(&snap, *a, ws.len()), ws);
    }
    let n = o.stream.len() - 3; // up to and including the term pointer
    cmp("stream".into(), rd(&snap, STREAM, n), &o.stream[..n]);
    (right, total, bad)
}

fn run(sub: &str, names: &[&str], part: &str) {
    let Some(d) = data() else {
        eprintln!("SMELT_CMD_DATA not set (needs lod13): skipped");
        return;
    };
    let (mut ok, mut r, mut t, mut failed) = (0, 0, 0, Vec::new());
    for n in names {
        let (right, total, bad) = score(&d.join(sub), n);
        ok += bad.is_empty() as usize;
        r += right;
        t += total;
        if !bad.is_empty() {
            failed.push(format!("{n}: {} bad, {}", bad.len(), bad[..bad.len().min(6)].join("; ")));
        }
    }
    eprintln!("lod13 {part}: captures {ok}/{}, words {r}/{t}", names.len());
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn lod13_draw_part() {
    run("lod13/fit/out", &["n1", "n2", "n4", "n4u", "n8", "n13", "n1c", "n2sw", "n4w"], "fit");
    run("lod13/blind/out", &["B_n3", "B_n6w", "B_n13r"], "blind (rules already seen, not blind for draws.rs)");
}
