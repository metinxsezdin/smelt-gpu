//! `draws::layout_prog_opt` (DrawOpts: caller's vertex data, no literal block, no fragment block, shared block without
//! DOUTU) against the HM1 vendor capture [fit]: VDM stream up to the term pointer, the PDS data area up to the pass
//! blocks, state placement. Needs $HM1_BASE = a mkk03 base of HM1 (tri.cmd, tri_va.bin; vendor data, scratchpad only).
use smelt_cmd::draws::{decode_pds_data, layout_prog_opt, Dma, DrawExt, DrawIn, DrawOpts, DrawProg, Pipe, Programs, Src, GEN, PDS, USC};
use smelt_cmd::snap::Snapshot;

const STREAM: u64 = 0xeb_0000_2000;

#[test]
fn hm1_draw_part() {
    let Some(dir) = std::env::var_os("HM1_BASE") else {
        eprintln!("HM1_BASE not set: skipped");
        return;
    };
    let snap = Snapshot::load_tri(std::path::Path::new(&dir)).unwrap();
    let rd = |a: u64, n: usize| snap.find(a, n).map(|(i, at)| snap.bufs[i].words[at..at + n].to_vec()).unwrap();
    let s = rd(STREAM, 40);
    let st = GEN + ((s[18] as u64) << 2);
    let full = rd(st, 23);
    assert_eq!(full[4], 0, "HM1 has no fragment block");
    let (sl, su) = decode_pds_data(&rd(PDS + s[4] as u64, 16)).unwrap();
    assert!(su.is_none());
    let consts = st - 0x100;
    let vs_off = s[24];
    let vs_n = ((s[23] >> 1) & 0x1ff) as usize * 4;
    let vs = rd(PDS + vs_off as u64, vs_n);
    let usc_vs = USC + ((vs[vs.iter().rposition(|&w| w >> 16 == 0x9).unwrap()] as u64 & 0xfff_ffff) << 2);
    let prog = DrawProg {
        lits: vec![],
        frag: vec![],
        frag_doutu: false,
        shared: Some(sl.iter().map(|&(d, w, a)| Dma { src: if a >= consts && a < consts + 0x100 { Src::Push((a - consts) as u32) } else { Src::Va(a) }, dst: d, words: w }).collect()),
        vs_outputs: (2..=16).find(|&n| smelt_cmd::draws::vertex_header(n) == Some(s[20])).unwrap(),
    };
    let opt = DrawOpts { vs_data: Some((vs.clone(), vs_n, s[23] >> 22)), no_literals: true, no_frag_block: true, shared_no_doutu: true, frag_doutu_hi: None };
    let pipe = Pipe { sh_code: s[2], vs_code: s[22], usc_vs, usc_sh: 0, usc_frag: 0, ed: full[5] & 0xfff, blend: false, fetch: false, literals: [0; 4] };
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + vs_off as u64;
    let d = DrawIn { push: rd(consts, 7).try_into().unwrap(), colour: rd(consts + 0x20, 4).try_into().unwrap(), count: rd(GEN + ((s[30] as u64) << 2), 1)[0],
        first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
    let o = layout_prog_opt(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &p, &[Some(prog)], &[opt]);
    let mut bad = Vec::new();
    let mut total = 0;
    let mut cmp = |what: &str, got: &[u32], want: &[u32]| {
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            total += 1;
            if g != w {
                bad.push(format!("{what}+{:#x} got {g:08x} want {w:08x}", 4 * i));
            }
        }
    };
    let n = o.stream.len() - 3;
    cmp("stream", &o.stream[..n], &rd(STREAM, n));
    for (a, ws) in &o.objects {
        if *a == o.term {
            continue;
        }
        if *a == p.pds_data {
            let k = ((PDS + o.render_off as u64 - p.pds_data) / 4) as usize;
            cmp("pds", &ws[..k], &rd(*a, k));
            continue;
        }
        cmp(&format!("{a:#x}"), ws, &rd(*a, ws.len()));
    }
    assert_eq!(o.state0, (st, 0));
    eprintln!("hm1 fit: words {}/{total}", total - bad.len());
    assert!(bad.is_empty(), "{bad:#?}");
}
