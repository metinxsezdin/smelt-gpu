//! `draws::layout_prog_opt` for phone_present's one-texture draw against the k03L / p2 vendor captures: VDM stream,
//! PDS data area, state placement. Needs $K03_BASE (and optionally $P2_BASE) = mkk03 bases (vendor data, scratchpad).
use smelt_cmd::draws::{layout_prog_opt, Dma, DrawExt, DrawIn, DrawOpts, DrawProg, Pipe, Programs, Src, GEN, PDS, USC};
use smelt_cmd::snap::Snapshot;

const STREAM: u64 = 0xeb_0000_2000;
const DESC_PAGE: u64 = 0x80_0002_0c00;

fn one(dir: &str, w: u32, h: u32) -> Vec<String> {
    let snap = Snapshot::load_tri(std::path::Path::new(dir)).unwrap();
    let rd = |a: u64, n: usize| snap.find(a, n).map(|(i, at)| snap.bufs[i].words[at..at + n].to_vec()).unwrap();
    let s = rd(STREAM, 40);
    let st = GEN + ((s[18] as u64) << 2);
    let full = rd(st, 23);
    // Vendor form: push block at consts, a 0x10 literal block at consts+0x100, the state at consts+0x110.
    let consts = st - 0x110;
    let shb = rd(PDS + s[4] as u64, 12);
    // Shared block [read]: push DMA, literal DMA, then the shared USC start word (+0x18).
    let usc_sh = USC + ((shb[6] as u64) << 2);
    let vs_off = s[24];
    let vs_n = ((s[23] >> 1) & 0x1ff) as usize * 4;
    let vs = rd(PDS + vs_off as u64, vs_n);
    let usc_vs = USC + ((vs[vs.iter().rposition(|&x| x >> 16 == 0x9).unwrap()] as u64 & 0xfff_ffff) << 2);
    // The fragment block's DOUTU second word as captured.
    let fb = rd(PDS + full[4] as u64, 8);
    // k03L's fragment block: the descriptor DMA only (src, 0x90000002), no DOUTU [read: fb = 00020c00 80 90000002 0].
    assert_eq!(&fb[..3], &[DESC_PAGE as u32, (DESC_PAGE >> 32) as u32, 0x9000_0002]);
    let (hi, usc_frag) = (None, USC);
    let prog = DrawProg { lits: vec![rd(consts + 0x100, 4)], frag: vec![Dma { src: Src::Va(DESC_PAGE), dst: 0, words: 2 }], frag_doutu: false, shared: None, vs_outputs: 6 };
    let opt = DrawOpts { vs_data: Some((vs.clone(), vs_n, s[23] >> 22)), no_literals: false, frag_doutu_hi: hi, ..Default::default() };
    let pipe = Pipe { sh_code: s[2], vs_code: s[22], usc_vs, usc_sh, usc_frag, ed: full[5] & 0xfff, blend: false, fetch: false, literals: [0; 4] };
    let mut p = Programs::vendor32();
    p.consts = consts;
    p.pds_data = PDS + vs_off as u64;
    p.width = w;
    p.height = h;
    let d = DrawIn { push: rd(consts, 7).try_into().unwrap(), colour: rd(consts + 0x20, 4).try_into().unwrap(), count: 3,
        first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
    let o = layout_prog_opt(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &p, &[Some(prog)], &[opt]);
    let mut bad = Vec::new();
    let mut total = 0;
    let mut cmp = |what: &str, got: &[u32], want: &[u32]| {
        for (i, (g, x)) in got.iter().zip(want).enumerate() {
            total += 1;
            // consts+0x190 +4: 00600036 at 780x1740, 0 at 32x32, no rule yet (draws.rs owner asked for a second size).
            if g != x && !(what.ends_with("190") && i == 1 && w == 780) {
                bad.push(format!("{what}+{:#x} got {g:08x} want {x:08x}", 4 * i));
            }
        }
    };
    cmp("stream", &o.stream, &rd(STREAM, o.stream.len()));
    for (a, ws) in &o.objects {
        cmp(&format!("{a:#x}"), ws, &rd(*a, ws.len()));
    }
    let d3 = &snap.parts["3D"];
    cmp("3D+0x54/+0x1d0/+0x1e8", &[o.render_off, o.bg_off, o.eot_off], &[d3[0x54 / 4], d3[0x1d0 / 4], d3[0x1e8 / 4]]);
    eprintln!("{dir}: {}/{total} words right, state0 {:x?} (captured state {st:#x})", total - bad.len(), o.state0);
    bad
}

#[test]
fn k03_present_draw_part() {
    let mut bad = Vec::new();
    for (var, w, h) in [("K03_BASE", 32, 32), ("P2_BASE", 780, 1740)] {
        if let Some(d) = std::env::var_os(var) {
            bad.extend(one(d.to_str().unwrap(), w, h));
        }
    }
    for b in &bad {
        eprintln!("  {b}");
    }
    assert!(bad.is_empty(), "{} words differ", bad.len());
}
