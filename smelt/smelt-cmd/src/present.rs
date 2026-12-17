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

/// The present input through assemble.rs (second caller after pairjob): ours from build.rs, fixed.rs, size.rs,
/// passes.rs, present_draw/layout_prog_opt and the caller's `own` blocks (texture, its state, fragment program);
/// the vendor's from `vendor` blocks, each named "vendor ... (capture)" and loaded by the caller from a local file.
pub struct PresentJob {
    pub desc: crate::Desc,
    pub vendor: Vendor,
    pub vendor_blocks: Vec<crate::Placed>,
    pub own: Vec<crate::Placed>,
    pub sync: u32,
    /// Texture-state heap places of the image and sampler entries (the caller writes them in `own`).
    pub image_entry: u64,
    pub sampler_entry: u64,
    /// Our compiled vertex program reading a vertex buffer, in place of the vendor's gl_VertexIndex form.
    pub fetch: Option<Fetch>,
    /// SPM bytes for the bg USC words (size.rs).
    pub spm_size: u64,
}

/// The vertex-buffer form: compiled program (compiler vp_tex: float4 position at location 0, float2 uv at location 1,
/// 6 outputs: position, uv in slots 4-5, perspective) and its buffer. Stride 32 only (float4, float2, 8 bytes pad: the
/// stride HM1 measured); others are refused.
#[derive(Clone, Debug)]
pub struct Fetch {
    pub usc: Vec<u32>,
    pub vb: u64,
    pub stride: u32,
    pub vertices: Vec<[u32; 8]>,
}

pub const VS_USC: u64 = 0xe0_0024_9480;
pub const VS_PDS_CODE: u64 = 0xda_0001_da80;

pub fn present_job(j: &PresentJob, alloc: &crate::assemble::Alloc, page0: &crate::assemble::Page0) -> Result<crate::snap::Snapshot, String> {
    use crate::{Block, Placed};
    let blk = |name: &'static str, va: u64, words: Vec<u32>| Placed { va, block: Block { name, src: vec![None; words.len()], words } };
    let d = &j.desc;
    let mut built = crate::build(d, &crate::fixed::geom_ctx_input(), j.sync).map_err(|e| e.to_string())?;
    // The present makes no copy: no TDM stream or copy source state (the TDM command is cleared below, as pairjob).
    built.mem.retain(|m| m.va != d.layout.tdm_stream && m.va != d.layout.copy_src_state && !m.block.name.starts_with("TDM"));
    let mut blocks = crate::fixed::all_blocks(&d.layout);
    blocks.retain(|b| !(b.block.name.contains("copy") || b.block.name.starts_with("TDM")));
    blocks.push(blk("bg USC +0..+0xc (size.rs)", crate::fixed::U_SPM, crate::size::usc_spm_words(j.spm_size, d.layout.spm).to_vec()));
    let mut pd = present_draw(&j.vendor, d.target.width, d.target.height)?;
    if let Some(f) = &j.fetch {
        use crate::pds::{self, Attr, DmaProgram, VS_PRELOAD};
        if f.stride != 32 {
            return Err(format!("vertex stride {}: only 32 is measured (HM1); refused", f.stride));
        }
        if f.vertices.len() != 3 {
            return Err(format!("{} vertices: the present draws one triangle", f.vertices.len()));
        }
        let fetch = DmaProgram {
            preload: VS_PRELOAD,
            write: None,
            dmas: vec![],
            usc: Some((VS_USC, 2)),
            fetch: Some((
                vec![pds::Binding { stride: f.stride, addr: f.vb, size: 3 * f.stride, inst: false }],
                vec![Attr { binding: 0, off: 0, ao: 0, n: 4 }, Attr { binding: 0, off: 16, ao: 4, n: 2 }],
            )),
        };
        let (vcode, vdata) = fetch.assemble();
        if 4 * vcode.len() as u64 > 0x80 {
            return Err(format!("vertex PDS code {} words: more than the 0x80 bytes before the shared code", vcode.len()));
        }
        blocks.push(blk("vertex PDS code (pds.rs fetch)", VS_PDS_CODE, vcode));
        blocks.push(blk("vertex USC (compiler vp_tex)", VS_USC, f.usc.clone()));
        for (k, v) in f.vertices.iter().enumerate() {
            blocks.push(blk("vertex buffer", f.vb + (f.stride as u64) * k as u64, v.to_vec()));
        }
        pd.pipes[0].usc_vs = VS_USC;
        pd.pipes[0].vs_code = 0x1000_0000 | ((VS_PDS_CODE - crate::draws::PDS) >> 4) as u32;
        pd.opts[0].vs_data = Some((vdata, 8 + 8 + 4, 3));
    }
    let o = crate::draws::layout_prog_opt(&pd.draws, &pd.ext, &pd.pipes, &pd.programs, &pd.progs, &pd.opts);
    blocks.push(blk("VDM stream (layout_prog_opt)", 0xeb_0000_2000, o.stream.clone()));
    for (va, w) in &o.objects {
        blocks.push(blk("draw object (layout_prog_opt)", *va, w.clone()));
    }
    // Draw 0's state (build.rs consts, at state0 after the literal block) with the textured-draw rules measured on
    // k03L/p2: word 5 bit 31, outputs (6) << 24 | 1 << 16 in word 15, word 16 = 2.
    let cb = &built.mem.iter().find(|m| m.va == d.layout.consts).ok_or("constants block")?.block.words;
    let at = (o.state0.0 - d.layout.consts) as usize / 4;
    let mut st: Vec<u32> = cb.get(at..).ok_or("state0 outside the constants block")?.to_vec();
    st.truncate(23);
    if st.len() < 23 {
        return Err("state0: constants block too short".into());
    }
    st[4] = o.state0.1; // fragment PDS data offset, where layout_prog_opt put it
    st[5] |= 1 << 31;
    st[15] = 6 << 24 | 1 << 16;
    st[16] = 2;
    blocks.push(blk("draw state (build.rs, textured-draw rules)", o.state0.0, st));
    blocks.push(blk("state record word 0 (layout_prog_opt)", d.layout.state_record, vec![o.state_record[0]]));
    blocks.push(blk("state record word 2 (layout_prog_opt)", d.layout.state_record + 8, vec![o.state_record[1]]));
    // The fragment DMA's two words (DESC_PAGE): image-state and sampler-state indices (VA - 0xf000000000) >> 4.
    let idx = |va: u64| ((va - 0xf0_0000_0000) >> 4) as u32;
    blocks.push(blk("fragment texture-state indices", DESC_PAGE, vec![idx(j.image_entry), idx(j.sampler_entry)]));
    blocks.extend(j.vendor_blocks.iter().cloned());
    blocks.extend(j.own.iter().cloned());
    let mut s = crate::assemble::assemble(&built, &blocks, alloc, page0)?;
    s.parts.insert("TDM", vec![0; s.parts["TDM"].len()]);
    for (off, v) in [(0x54, o.render_off), (0x1d0, o.bg_off), (0x1e8, o.eot_off)] {
        s.parts.get_mut("3D").ok_or("no 3D")?[off / 4] = v;
    }
    Ok(s)
}
