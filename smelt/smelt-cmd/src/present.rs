//! The one-texture present draw (phone_present, assemble.rs): its layout_prog_opt inputs.
//! Still read from the vendor's program today: the vertex/shared PDS code words, USC entries and the vertex PDS
//! data block (`Vendor`). Ours: push (oversized triangle, n=1), colour, LITERALS, fragment descriptor DMA, layout.

use crate::draws::{Dma, DrawExt, DrawIn, DrawOpts, DrawProg, Pipe, Programs, Src, GEN, LITERALS, PDS, USC};

pub const DESC_PAGE: u64 = 0x80_0002_0c00;

/// The vendor program's operands: stream words 2/4/18/22/23/24, the state's +0x14 word (0xed index), the
/// shared PDS block word 6, and the vertex PDS data block.
pub struct Vendor {
    pub st0: Vec<u32>,
    pub ed: u32,
    pub sh_usc: u32,
    pub vs: Vec<u32>,
}

impl Vendor {
    pub fn state(&self) -> u64 { GEN + ((self.st0[18] as u64) << 2) }
    pub fn consts(&self) -> u64 { self.state() - 0x110 }
}

pub struct PresentDraw {
    pub draws: Vec<DrawIn>,
    pub ext: Vec<DrawExt>,
    pub pipes: Vec<Pipe>,
    pub programs: Programs,
    pub progs: Vec<Option<DrawProg>>,
    pub opts: Vec<DrawOpts>,
}

/// consts+0x194: measured at the two captured sizes only (the rule (ceil(w/32)-1) << 18 | (ceil(h/32)-1) fits
/// both, not yet held out).
pub fn record_190_4(w: u32, h: u32) -> Result<u32, String> {
    match (w, h) {
        (32, 32) => Ok(0),
        (780, 1740) => Ok(0x0060_0036),
        _ => Err(format!("draw record consts+0x194 for {w}x{h}: measured at 32x32 and 780x1740 only (rule not yet held out)")),
    }
}

pub fn present_draw(v: &Vendor, w: u32, h: u32) -> Result<PresentDraw, String> {
    let st0 = &v.st0;
    let vs_off = st0[24];
    let vs_n = ((st0[23] >> 1) & 0x1ff) as usize * 4;
    if v.vs.len() != vs_n {
        return Err(format!("vertex PDS block {} words, stream says {vs_n}", v.vs.len()));
    }
    let doutu = v.vs.iter().rposition(|&x| x >> 16 == 0x9).ok_or("no vertex DOUTU")?;
    let usc_vs = USC + ((v.vs[doutu] as u64 & 0xfff_ffff) << 2);
    let prog = DrawProg { lits: vec![LITERALS.to_vec()], frag: vec![Dma { src: Src::Va(DESC_PAGE), dst: 0, words: 2 }], frag_doutu: false, shared: None, vs_outputs: 6 };
    let opt = DrawOpts { vs_data: Some((v.vs.clone(), vs_n, st0[23] >> 22)), ..Default::default() };
    let pipe = Pipe { sh_code: st0[2], vs_code: st0[22], usc_vs, usc_sh: USC + ((v.sh_usc as u64) << 2), usc_frag: USC, ed: v.ed & 0xfff, blend: false, fetch: false, literals: LITERALS };
    let mut p = Programs::vendor32();
    p.consts = v.consts();
    p.pds_data = PDS + vs_off as u64;
    p.width = w;
    p.height = h;
    let f = |x: f32| x.to_bits();
    let push = [f(-1.0), f(-1.0), f(3.0), f(-1.0), f(-1.0), f(3.0), 1];
    let d = DrawIn { push, colour: [f(1.0), 0, 0, f(1.0)], count: 3, first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
    Ok(PresentDraw { draws: vec![d], ext: vec![DrawExt { pipe: 0, bindings: vec![], new_push: true }], pipes: vec![pipe], programs: p, progs: vec![Some(prog)], opts: vec![opt] })
}

#[cfg(test)]
mod tests {
    #[test]
    fn record_190_4_measured_sizes_only() {
        assert_eq!(super::record_190_4(32, 32), Ok(0));
        assert_eq!(super::record_190_4(780, 1740), Ok(0x0060_0036));
        assert!(super::record_190_4(64, 64).unwrap_err().contains("measured at 32x32 and 780x1740 only"));
    }
}
