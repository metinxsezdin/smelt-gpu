//! A textured one-draw job from its parameters, through assemble.rs (no capture base): N literals, M uniform words,
//! one texture + sampler, our fragment USC program (draws::frag_job), on the captri pipeline (vertex, shared and
//! fixed programs: fixed::NEEDED from the external page-0 file; their operands in `Pipeline`). Linear 32x32 BGRA8
//! target, as tap1-3 / blurC / blurD / blurBL. Caller: examples/tex_job.rs.
use crate::assemble::{self, Alloc, Page0};
use crate::draws::{frag_job, FragJob, Operands, PDS, USC};
use crate::snap::Snapshot;
use crate::{passes, Block, Desc, Format, Placed, Target, Tiling};

/// The vendor captri pipeline's operands (fixed vertex / shared programs, push block, draw): the same in every
/// textured capture of this shape; `draws::operands_from` reads them, `ops.prog` is replaced by ours.
pub type Pipeline = Operands;

/// Our inputs.
pub struct TexJob {
    /// Fragment USC program words and its address, DOUTU second word (0: per-draw program writing shared registers,
    /// the blur form).
    pub usc: Vec<u32>,
    pub usc_va: u64,
    pub doutu_hi: u32,
    pub frag: FragJob,
    /// Uniform buffer contents (bytes 0..), written at frag.ubo.0.
    pub ubo_words: Vec<u32>,
    /// 4x4 RGBA8 linear texels at `tex_va` (rawtex --guest makes it guest memory) and its image entry.
    pub texels: [u32; 16],
    pub tex_va: u64,
    /// Descriptor block (frag.desc): sampler/image words, then the uniform-buffer record. [meas tap1-3, blurC]
    pub desc_words: [u32; 8],
    pub sync: u32,
    /// Vertex USC program (at fixed::U_VS) emitting position + uv, and the per-pixel (uv iteration) program:
    /// compiler outputs, the same shape as pairjob's (vs, pix, douti, ie).
    pub vs: Vec<u32>,
    pub pix: PixProg,
    /// Image entry of the texture (texstate::sampled_image / guest_linear_image) and its sampler.
    pub image: [u32; 8],
    pub sampler: crate::texstate::Sampler,
    /// Allocator positions: state record, SPM buffer.
    pub state_record: u64,
    pub spm: u64,
}

/// Per-pixel program: USC words (0xe000249600), its descriptor {exe >> 2, hi, 0, 0} (PDS 0x1db80), PDS code
/// (0x1dc00), DOUTI block (0x1dc80) and the 0xed entry 0xd1.
pub struct PixProg {
    pub usc: Vec<u32>,
    pub desc: [u32; 4],
    pub code: Vec<u32>,
    pub douti: Vec<u32>,
    pub ie: [u32; 4],
}

fn blk(name: &'static str, va: u64, words: Vec<u32>) -> Placed {
    Placed { va, block: Block { name, src: vec![None; words.len()], words } }
}

pub const IMAGE_ENTRY: u64 = 0xf0_0001_0020;
const STREAM: u64 = 0xeb_0000_2000;

/// The whole input. Refuses (frag_job) literal / uniform shapes no capture proves.
pub fn tex_job(j: &TexJob, pl: &Pipeline, alloc: &Alloc, page0: &Page0) -> Result<Snapshot, String> {
    let mut prog = frag_job(&j.frag)?;
    prog.vs_outputs = pl.prog.vs_outputs;
    let mut pipe = pl.pipe;
    pipe.usc_frag = j.usc_va;
    let mut d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Linear, format: Format::Bgra8 });
    let mut p = pl.programs;
    p.clear = d.clear;
    p.eot_word = 0x0400_3100; // [meas every textured capture]
    d.programs.pds_heap = PDS;
    d.layout.consts = p.consts;
    d.layout.state_record = j.state_record;
    d.layout.spm = j.spm;
    let (mut b, o) = passes::blur_pass(&d, &crate::fixed::geom_ctx_input(), j.sync, d.clear, &[pl.draw.clone()], &[pl.ext.clone()],
        &[pipe], &p, 0, &[Some(prog.clone())], None).map_err(|e| e.to_string())?;
    let consts_blk = b.mem.iter().find(|m| m.va == d.layout.consts).ok_or("no constants block")?.block.words.clone();
    let keep = |n: &str| n.contains("image state") && !n.contains("copy source") || n.contains("texture state");
    b.mem.retain(|m| keep(m.block.name) || m.block.name == "state record");
    for m in b.mem.iter_mut().filter(|m| m.block.name == "colour target image state") {
        m.va = 0xf0_4003_1000;
    }
    let mut blocks = crate::fixed::all_blocks(&d.layout);
    blocks.push(blk("bg USC +0..+0xc (size.rs)", crate::fixed::U_SPM, crate::size::usc_spm_words(0x1000, j.spm).to_vec()));
    let mut st = consts_blk[0x110 / 4..0x110 / 4 + 23].to_vec();
    st[4] = o.state0.1;
    st[5] |= 0x8000_0000;
    st[16] = prog.vs_outputs - 4; // [meas: 2 with 6 outputs, 4 with 8 (f2_fma2)]
    st[15] = st[15] & 0x00ff_ffff | prog.vs_outputs << 24;
    blocks.push(blk("draw 0 full state", o.state0.0, st));
    for (a, w) in &o.objects {
        blocks.push(blk("draw object (layout_prog_opt)", *a, w.clone()));
    }
    blocks.push(blk("VDM stream", STREAM, o.stream.clone()));
    blocks.push(blk("state record word 0", j.state_record, vec![o.state_record[0]]));
    blocks.push(blk("state record word 2", j.state_record + 8, vec![o.state_record[1]]));
    // DOUTU second word of our fragment block (tap/blur forms); the fin form has no DOUTU
    if prog.frag_doutu {
        let fs = PDS + o.state0.1 as u64;
        let u = ((j.usc_va - USC) >> 2) as u32;
        let fb = o.objects.iter().find(|(a, _)| *a == p.pds_data).ok_or("PDS data area")?;
        let k = ((fs - p.pds_data) / 4) as usize;
        let i = fb.1[k..k + 16].iter().position(|&w| w == u).ok_or("DOUTU word not in the fragment block")?;
        blocks.push(blk("DOUTU second word", fs + 4 * (i as u64 + 1), vec![j.doutu_hi]));
        blocks.push(blk("fragment USC (ours)", j.usc_va, j.usc.clone()));
    }
    // programs and data
    blocks.push(blk("descriptor + uniform record", j.frag.desc, j.desc_words.to_vec()));
    blocks.push(blk("uniform buffer", j.frag.ubo.0, j.ubo_words.clone()));
    blocks.push(blk("texture", j.tex_va, j.texels.to_vec()));
    blocks.push(blk("image entry", IMAGE_ENTRY, j.image.to_vec()));
    blocks.push(blk("sampler 0x04000ffe", 0xf0_4000_ffe0, crate::texstate::sampler(&j.sampler)?.to_vec()));
    // the driver's own sampler 0x04000fff, read with ours [meas tap1-3, blurC: every textured capture; content open]
    blocks.push(blk("driver sampler 0x04000fff", 0xf0_4000_fff0, vec![0xfe00_0fff, 0x0124_801f]));
    // colour target image state words 8-9 [meas tap1-3, blurC; meaning open]
    blocks.push(blk("colour target image state +0x20", 0xf0_4003_1020, vec![0x0fff, 0x0102_4000]));
    blocks.push(blk("vertex USC (compiler)", crate::fixed::U_VS, j.vs.clone()));
    blocks.push(blk("per-pixel USC (compiler)", crate::fixed::U_PIX, j.pix.usc.clone()));
    blocks.push(blk("per-pixel descriptor", PDS + 0x1db80, j.pix.desc.to_vec()));
    blocks.push(blk("per-pixel PDS code", PDS + 0x1dc00, j.pix.code.clone()));
    blocks.push(blk("per-pixel DOUTI block", PDS + 0x1dc80, j.pix.douti.clone()));
    blocks.push(blk("0xed entry 0xd1", 0xed_0000_0d10, j.pix.ie.to_vec()));
    let mut s = assemble::assemble(&b, &blocks, alloc, page0)?;
    for (off, v) in [(0x54, o.render_off), (0x1d0, o.bg_off), (0x1e8, o.eot_off)] {
        s.parts.get_mut("3D").unwrap()[off / 4] = v;
    }
    s.parts.insert("TDM", vec![0; s.parts["TDM"].len()]);
    Ok(s)
}

/// 16 distinct texels for a 4x4 test texture (own_input's).
pub fn own_texels() -> [u32; 16] {
    std::array::from_fn(|i| 0xff00_0000 | (0x11 * (i as u32 + 1)) << 16 | (0xf0 - 0x0f * i as u32) << 8 | (0x30 + 0x09 * ((5 * i as u32) % 16)))
}
