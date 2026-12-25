//! One-texture fragment draws for the Metal path: joins smelt-kmd's `TextureStateHeap`, smelt-cmd's `texstate`
//! (image and sampler entries, guest linear images) and smelt-shaderc's `sample::encode` into the blocks a textured
//! draw needs: the fragment program, the PDS descriptor DMA, the descriptor pair, the image and sampler entries.
//!
//! Proven frame (cap23 b_none, b_u; SAMPLE-NOTES 4-5): `a011804c` (varying-iteration start), the sample group,
//! `800101dc 0000029c 80040000`, the RGBA8 no-blend tile write `8012686a`, end `8000031c`. Only a varying coordinate
//! straight to the output (plain, or with a bias/LOD from a shared slot) has this frame measured; the other forms
//! (computed coordinate, consumers other than the output) need ALU groups from the fragment backend and are refused
//! here. Blending in this frame was never captured: refused.
//!
//! Not joined yet: smelt-shaderc's lowering refuses texture calls ("texture form: ... not in selection yet"), so the
//! `Form` comes from the caller until the compiler maps an AIR sample onto it (SAMPLE-NOTES 5, step 1).

use smelt_cmd::draws::{self, BoundBuf, ConstBlock, ConstSrc, DrawProg, FragJob};
use smelt_cmd::texstate::{self, Allocator, Format, Sampler};
use smelt_shaderc::isel::BlockWord;
use smelt_shaderc::sample::{self, Coord, DescDma, Form, Use};
use smelt_shaderc::varying::PixelProgram;

/// RGBA8 tile write without blending, as in every cap23 one-texture program.
pub const TILE_WRITE_RGBA8: u32 = 0x8012_686a;
const START_VARYING: u32 = 0xa011_804c;
const AFTER_SAMPLE: [u32; 3] = [0x8001_01dc, 0x0000_029c, 0x8004_0000];
const END: u32 = 0x8000_031c;

/// The guest's texture: a linear single-level image in wrapped guest memory (`MemContext::wrap_host`).
#[derive(Clone, Copy, Debug)]
pub struct GuestTexture {
    pub buf_va: u64,
    pub buf_size: u64,
    pub offset: u64,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub pitch: u32,
    pub levels: u32,
}

/// Everything a one-texture draw puts into memory besides the vendor-derived command blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TexturedDraw {
    /// USC words of the fragment program.
    pub program: Vec<u32>,
    /// What the fragment PDS DMAs (descriptor page + src_off -> shared).
    pub desc_dma: DescDma,
    /// The descriptor pair written at descriptor page + 8 x binding: (image index, sampler index).
    pub desc_pair: [u32; 2],
    pub image: [u32; 8],
    pub image_va: u64,
    pub sampler: [u32; 4],
    pub sampler_va: u64,
}

/// Fragment program for a canonical one-texture form, in the cap23 frame.
pub fn program(form: &Form) -> Result<(Vec<u32>, DescDma), String> {
    if form.coord != Coord::Varying || form.use_ != Use::Output {
        return Err("textured program: only a varying coordinate straight to the output has a measured frame".into());
    }
    let s = sample::encode(form)?;
    let mut w = vec![START_VARYING];
    w.extend(&s.words);
    w.extend(AFTER_SAMPLE);
    w.extend([TILE_WRITE_RGBA8, END]);
    Ok((w, s.desc))
}

/// All blocks of a one-texture draw over a guest texture; entries allocated from `alloc`.
pub fn plan(form: &Form, tex: &GuestTexture, swizzle: &str, smp: &Sampler, alloc: &mut Allocator) -> Result<TexturedDraw, String> {
    let (program, desc_dma) = program(form)?;
    let image = texstate::guest_linear_image(tex.buf_va, tex.buf_size, tex.offset, tex.width, tex.height, tex.format, swizzle,
                                             tex.pitch, tex.levels)?;
    let sampler = texstate::sampler(smp)?;
    let (ii, image_va) = alloc.image()?;
    let (si, sampler_va) = alloc.sampler()?;
    Ok(TexturedDraw { program, desc_dma, desc_pair: [ii, si], image, image_va, sampler, sampler_va })
}

/// Writes the two entries into the texture-state heap (each write is cleaned from the CPU cache by the heap).
pub fn write_entries(heap: &smelt_kmd::TextureStateHeap<'_>, d: &TexturedDraw) -> Result<(), String> {
    heap.write(d.image_va, &d.image).map_err(|e| e.to_string())?;
    heap.write(d.sampler_va, &d.sampler).map_err(|e| e.to_string())
}

/// The compiler's names of what is worked out of a draw's constants, and the command side's.
pub fn made_of(m: smelt_shaderc::isel::Made) -> draws::Made {
    use smelt_shaderc::isel::Made as M;
    match m {
        M::Product(x) => draws::Made::Product(x),
        M::Over(x) => draws::Made::Over(x),
        M::OverRest(x) => draws::Made::OverRest(x),
        M::OneMore(x) => draws::Made::OneMore(x),
        M::CornerReach(x) => draws::Made::CornerReach(x),
        M::OverCornerReach(x) => draws::Made::OverCornerReach(x),
        M::CornerInset(x) => draws::Made::CornerInset(x),
    }
}

/// Maps one compiler constant-block word (`isel::BlockWord`) to the command side's `draws::ConstSrc`.
pub fn const_src(w: BlockWord) -> ConstSrc {
    match w {
        BlockWord::F32 { binding, byte } => ConstSrc::F32 { binding, byte },
        BlockWord::HalfToF32 { binding, byte } => ConstSrc::HalfToF32 { binding, byte },
        BlockWord::Made { binding, made } => ConstSrc::Made { binding, made: made_of(made) },
        BlockWord::Bits(x) => ConstSrc::Bits(x),
        BlockWord::Flag { binding, byte, bits, mask, set } => ConstSrc::Flag { binding, byte, bits, mask, set },
        BlockWord::Address { binding, .. } => ConstSrc::Address { binding },
    }
}

/// Maps a compiler `PixelProgram::block` slice to a command-side `draws::ConstBlock`.
pub fn const_block(words: &[BlockWord]) -> ConstBlock {
    ConstBlock { words: words.iter().copied().map(const_src).collect() }
}

/// Resolves a compiled `PixelProgram`'s per-draw constant block at commit time from the draw's bound fragment buffers.
pub fn commit_pixel_block<'a>(
    prog: &PixelProgram,
    bound: &dyn Fn(u32) -> Option<BoundBuf<'a>>,
) -> Result<Vec<u32>, String> {
    if prog.uniform.is_some() {
        return Err("refused: PixelProgram uses uniform DMA, not a per-draw constant block".into());
    }
    draws::commit_const_block(&const_block(&prog.block), bound)
}

/// Builds the fin-form `DrawProg` (no literals, no fragment DOUTU, descriptor at sh 0, 2 uniform words at sh 7)
/// for a compiled `PixelProgram` whose constant block was written at `block_va`.
pub fn fin_frag_job(
    prog: &PixelProgram,
    block_va: u64,
    desc_va: u64,
    shared_lits: Vec<u32>,
    vs_outputs: u32,
) -> Result<DrawProg, String> {
    if prog.uniform.is_some() {
        return Err("refused: fin_frag_job expects a constant-block PixelProgram, not uniform DMA".into());
    }
    if prog.block.is_empty() {
        return Err("refused: fin_frag_job requires a non-empty PixelProgram.block".into());
    }
    if prog.block_reg != smelt_shaderc::isel::FIN_BLOCK_REG {
        return Err(format!("refused: fin_frag_job puts the block at sh{}, the program reads it at sh{}", smelt_shaderc::isel::FIN_BLOCK_REG, prog.block_reg));
    }
    let offs = (0..prog.block.len() as u32).map(|i| 4 * i).collect();
    draws::frag_job(&FragJob {
        lits: vec![],
        ubo: (block_va, offs),
        desc: desc_va,
        desc_ao: 0,
        shared_lits,
        doutu: false,
        vs_outputs,
    })
}
