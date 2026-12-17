//! The builders. Offsets are byte offsets in the block. Labels: Measured / Fit / Guess as in `crate::Kind`;
//! evidence in pvr/GFX-NOTES.md ("TA command", "3D command", "Control stream", "Other buffers") and
//! pvr/TARGET-NOTES.md ("Size words", "Addresses that follow the allocations").

use crate::desc::{Desc, Layout, Programs};
use crate::{unknowns, BitPatch, Block, Error, Kind, Placed, Src};
use Kind::{Fit, Guess, Input, Measured, Partial};

pub const CTX_FRAG_BYTES: usize = 0x78;
pub const CTX_GEOM_BYTES: usize = 0xf8;
pub const TA_BYTES: usize = 176;
pub const D3_BYTES: usize = 584;
pub const TDM_BYTES: usize = 56;
/// Built part of the constants buffer: push constants .. emit word.
pub const CONSTS_BYTES: usize = 0x1d8;
pub const VDM_BYTES: usize = 0x88;

/// Everything built for one render.
#[derive(Clone, Debug)]
pub struct Built {
    pub ctx_frag: Block,
    pub ctx_geom: Block,
    pub ta: Block,
    pub d3: Block,
    pub tdm: Block,
    /// Blocks inside buffers (constants, VDM stream, FBC entry, ...), and address patches into the caller's PDS data.
    pub mem: Vec<Placed>,
    /// Size bits inside the caller's USC code.
    pub bits: Vec<BitPatch>,
}

impl Built {
    pub fn commands(&self) -> [&Block; 5] {
        [&self.ctx_frag, &self.ctx_geom, &self.ta, &self.d3, &self.tdm]
    }
}

/// Builds every block. `geom_input`: the caller's geometry context data (0xf8 bytes as words); its undecoded
/// words are taken as they are. `sync_fw_addr`: firmware address of the TA sync prim (TA +0xa0), known only once
/// the sync block exists (0 is fine for comparisons that skip it).
pub fn build(d: &Desc, geom_input: &[u32], sync_fw_addr: u32) -> Result<Built, Error> {
    d.check()?;
    let (l, p) = (&d.layout, &d.programs);
    let mut mem = vec![
        Placed { va: l.consts, block: consts(d) },
        Placed { va: l.vdm, block: vdm(d) },
        Placed { va: l.fbc_table, block: fbc_entry(l) },
        Placed { va: l.state_record, block: state_record(l) },
        Placed { va: l.tdm_stream, block: tdm_stream(d) },
        Placed { va: l.copy_src_state, block: tex_state_size("copy source texture state", d, UNKNOWN_TEX_COPY_000, 0x28) },
        Placed { va: l.spm_state_a + 0x20, block: spm_state(d) },
        Placed { va: l.spm_state_b, block: tex_state_size("SPM texture state b", d, UNKNOWN_TEX_SPMB_000, 8) },
    ];
    {
        let b = &mut mem[5].block;
        b.unknowns(&[UNKNOWN_TEX_COPY_00C, UNKNOWN_TEX_COPY_010, UNKNOWN_TEX_COPY_01C, UNKNOWN_TEX_COPY_020, UNKNOWN_TEX_COPY_024]);
    }
    mem.extend(pds_pointers(l, p));
    Ok(Built {
        ctx_frag: ctx_frag(l),
        ctx_geom: ctx_geom(l, geom_input)?,
        ta: ta(d, sync_fw_addr),
        d3: d3(d),
        tdm: tdm(l),
        mem,
        bits: usc_size_bits(d),
    })
}

fn lo(a: u64) -> u32 {
    a as u32
}
fn f(x: f32) -> u32 {
    x.to_bits()
}
fn log2(n: u32) -> u32 {
    31 - n.max(1).leading_zeros()
}

// ---------------------------------------------------------------- context data

/// Fragment context data (0x78 bytes): one address, the rest zero [meas].
pub fn ctx_frag(l: &Layout) -> Block {
    let mut b = Block::new("frag context data", CTX_FRAG_BYTES);
    b.set64(0x08, l.frag_ctx_buf, Measured, "address of the 0x2000 buffer 0x8000120000");
    b
}

/// Geometry context data (0xf8 bytes): two addresses named; four records of 6-8 words (+0x18.., stride 0x38)
/// are not decoded and are taken from the caller's data.
pub fn ctx_geom(l: &Layout, input: &[u32]) -> Result<Block, Error> {
    if input.len() != CTX_GEOM_BYTES / 4 {
        return Err(Error::GeomInput(input.len()));
    }
    let mut b = Block::new("geom context data", CTX_GEOM_BYTES);
    for (i, &w) in input.iter().enumerate() {
        b.set(4 * i, w, Input, "geometry context record words (not decoded)");
    }
    b.set64(0x08, l.geom_ctx_base, Measured, "component-control heap base 0xeb00000000");
    b.set64(0x10, l.geom_ctx_ptr, Measured, "address in GPU-only buffer 0x80000a2000");
    Ok(b)
}

// ---------------------------------------------------------------- TA command

unknowns! {
    /// Upper bits of TA +0x1c (bits 32-39 of the state record address are the low byte).
    UNKNOWN_TA_01C_HIGH @ 0x1c = 0x0002_0000,
    UNKNOWN_TA_020 @ 0x20 = 0x3b9e_d528,
    UNKNOWN_TA_038 @ 0x38 = 0x000d_8c00,
    UNKNOWN_TA_03C @ 0x3c = 0x20,
    UNKNOWN_TA_040 @ 0x40 = 0x20,
    UNKNOWN_TA_044 @ 0x44 = 0x20,
    UNKNOWN_TA_068 @ 0x68 = 0x88,
    UNKNOWN_TA_070 @ 0x70 = 1,
    UNKNOWN_TA_074 @ 0x74 = 0x202,
    UNKNOWN_TA_078 @ 0x78 = 1,
    UNKNOWN_TA_090 @ 0x90 = 3,
}

/// Packed (W-1) | (H-1) << 16 [fit: 32, 64; which half is W is not settled, square only].
fn size_word(d: &Desc) -> u32 {
    (d.width - 1) | (d.height - 1) << 16
}

/// TA command, 176 bytes. +0x00..+0x0c: CMDTA3D_SHARED, written by the kernel.
pub fn ta(d: &Desc, sync_fw_addr: u32) -> Block {
    let l = &d.layout;
    let mut b = Block::new("TA command", TA_BYTES);
    b.set64(0x10, l.ta_ctrl, Measured, "GPU-only page 0x8000122000 + 0x100");
    b.set(0x18, lo(l.state_record), Measured, "per-render state record, bits 0-31");
    b.set(0x1c, UNKNOWN_TA_01C_HIGH.value | (l.state_record >> 32) as u32, Partial, "state record bits 32-39 | UNKNOWN high bits");
    b.unknowns(&[UNKNOWN_TA_020, UNKNOWN_TA_038, UNKNOWN_TA_03C, UNKNOWN_TA_040, UNKNOWN_TA_044]);
    b.set64(0x48, l.geom_a, Measured, "GPU-only address A (0 without geometry)");
    b.set64(0x50, l.geom_b, Measured, "GPU-only address B (0 without geometry)");
    b.set(0x5c, 0x10000, Guess, "has geometry (0 with clear only)");
    b.unknowns(&[UNKNOWN_TA_068, UNKNOWN_TA_070, UNKNOWN_TA_074, UNKNOWN_TA_078]);
    b.set(0x84, size_word(d), Fit, "(W-1) | (H-1) << 16");
    b.unknown(UNKNOWN_TA_090);
    b.set(0xa0, sync_fw_addr, Measured, "firmware address of the TA sync prim (run time)");
    b
}

// ---------------------------------------------------------------- 3D command

unknowns! {
    UNKNOWN_3D_038 @ 0x38 = 0x200,
    UNKNOWN_3D_044 @ 0x44 = 0x0078_7000,
    UNKNOWN_3D_048 @ 0x48 = 0x0078_7000,
    UNKNOWN_3D_04C @ 0x4c = 0x0004_7540,
    UNKNOWN_3D_050 @ 0x50 = 0x0004_7540,
    UNKNOWN_3D_1B8 @ 0x1b8 = 0x000d_8c00,
    UNKNOWN_3D_1BC @ 0x1bc = 0x20,
    UNKNOWN_3D_1C0 @ 0x1c0 = 0x20,
    UNKNOWN_3D_1C4 @ 0x1c4 = 0x20,
    UNKNOWN_3D_1D8 @ 0x1d8 = 0x0800_0001,
    UNKNOWN_3D_1F0 @ 0x1f0 = 0x0800_0001,
    UNKNOWN_3D_210 @ 0x210 = 0x88,
    UNKNOWN_3D_238 @ 0x238 = 0x10,
    /// Low 24 bits of +0xf8 (the top byte is the size code).
    UNKNOWN_3D_0F8_LOW @ 0xf8 = 0x005a_2108,
}

/// The three float pairs of 3D +0x74..+0x88 at 32x32; the values scale exactly with 1/size and size [fit: 32, 64
/// differ by the exponent only; which word is W and which H is not settled].
const SCALE_INV_A_AT_32: u32 = 0x3c09_309c;
const SCALE_INV_B_AT_32: u32 = 0x3d5d_b3d9;
const SCALE_MUL_AT_32: u32 = 0x43ae_d9e8;

/// 3D command, 584 bytes.
pub fn d3(d: &Desc) -> Block {
    let (l, p) = (&d.layout, &d.programs);
    let (w, h) = (d.width as f32, d.height as f32);
    let mut b = Block::new("3D command", D3_BYTES);
    b.unknowns(&[UNKNOWN_3D_038, UNKNOWN_3D_044, UNKNOWN_3D_048, UNKNOWN_3D_04C, UNKNOWN_3D_050]);
    b.set(0x54, p.render_data, Input, "per-render PDS data offset");
    b.set(0x68, size_word(d), Fit, "(W-1) | (H-1) << 16");
    b.set(0x6c, size_word(d), Fit, "(W-1) | (H-1) << 16");
    let inv_a = f32::from_bits(SCALE_INV_A_AT_32) * 32.0;
    let inv_b = f32::from_bits(SCALE_INV_B_AT_32) * 32.0;
    let mul = f32::from_bits(SCALE_MUL_AT_32) / 32.0;
    b.set(0x74, f(inv_a / w), Fit, "k_a / W");
    b.set(0x78, f(inv_a / h), Fit, "k_a / H");
    b.set(0x7c, f(inv_b / w), Fit, "k_b / W");
    b.set(0x80, f(inv_b / h), Fit, "k_b / H");
    b.set(0x84, f(mul * w), Fit, "k_c * W");
    b.set(0x88, f(mul * h), Fit, "k_c * H");
    b.set64(0x90, l.ta_ctrl, Measured, "GPU-only page 0x8000122000 + 0x100 (= TA +0x10)");
    b.set64(0x98, l.geom_a, Measured, "GPU-only address A (= TA +0x48)");
    b.set64(0xa0, l.geom_b, Measured, "GPU-only address B (= TA +0x50)");
    b.set64(0xa8, l.geom_b, Measured, "GPU-only address B again");
    let lg = log2(d.width.max(d.height));
    b.set(0xf8, UNKNOWN_3D_0F8_LOW.value | lg << 24 | (2 * lg) << 28, Partial, "size code: log2 | 2*log2 << 4 in the top byte");
    b.set(0x100, d.width - 1, Fit, "W-1");
    b.set(0x104, d.height - 1, Fit, "H-1");
    b.set(0x10c, d.width - 1, Fit, "W-1");
    b.unknowns(&[UNKNOWN_3D_1B8, UNKNOWN_3D_1BC, UNKNOWN_3D_1C0, UNKNOWN_3D_1C4]);
    b.set(0x1c8, p.bg_code, Input, "background PDS code");
    b.set(0x1cc, p.bg_code2, Input, "background PDS code (second)");
    b.set(0x1d0, p.bg_data, Input, "background PDS data");
    b.unknown(UNKNOWN_3D_1D8);
    b.set(0x1e0, p.eot_code, Input, "end-of-tile PDS code");
    b.set(0x1e4, p.eot_code2, Input, "end-of-tile PDS code (second)");
    b.set(0x1e8, p.eot_data, Input, "end-of-tile PDS data");
    b.unknowns(&[UNKNOWN_3D_1F0, UNKNOWN_3D_210, UNKNOWN_3D_238]);
    b
}

// ---------------------------------------------------------------- transfer (copy) command and stream

unknowns! {
    UNKNOWN_TDM_010 @ 0x10 = 0x20,
    UNKNOWN_TDM_014 @ 0x14 = 0x20,
    UNKNOWN_TDM_020 @ 0x20 = 0x080c_0001,
    UNKNOWN_TDM_024 @ 0x24 = 0x0001_0010,
    UNKNOWN_TDM_028 @ 0x28 = 0x0001_0000,
    UNKNOWN_TDMS_000 @ 0x00 = 0x0400_3100,
    UNKNOWN_TDMS_080 @ 0x80 = 0x2000_0005,
    UNKNOWN_TDMS_084 @ 0x84 = 0x002d_a100,
    /// Upper bits of +0xa0 (bits 32-39 of the destination are the low byte).
    UNKNOWN_TDMS_0A0_HIGH @ 0xa0 = 0x0016_8000,
    UNKNOWN_TDMS_0A4 @ 0xa4 = 2,
    UNKNOWN_TDMS_0A8 @ 0xa8 = 0x5400_0000,
    UNKNOWN_TDMS_0C4 @ 0xc4 = 0x0800_0001,
    UNKNOWN_TDMS_0C8 @ 0xc8 = 8,
}

/// Transfer command (137.4), 56 bytes: the copy of the colour target to the linear readback buffer.
pub fn tdm(l: &Layout) -> Block {
    let mut b = Block::new("TDM command", TDM_BYTES);
    b.set64(0x08, l.tdm_scratch, Measured, "zero page 0x8000022000");
    b.unknowns(&[UNKNOWN_TDM_010, UNKNOWN_TDM_014]);
    b.set64(0x18, l.tdm_stream + 0x80, Measured, "TDM stream + 0x80");
    b.unknowns(&[UNKNOWN_TDM_020, UNKNOWN_TDM_024, UNKNOWN_TDM_028]);
    b
}

/// TDM control stream, first 0xcc bytes: sizes and the linear destination.
pub fn tdm_stream(d: &Desc) -> Block {
    let (l, p) = (&d.layout, &d.programs);
    let mut b = Block::new("TDM stream", 0xcc);
    b.unknowns(&[UNKNOWN_TDMS_000, UNKNOWN_TDMS_080, UNKNOWN_TDMS_084]);
    b.set(0x8c, d.width - 1, Fit, "W-1");
    b.set(0x90, d.height - 1, Fit, "H-1");
    b.set(0x98, d.width - 1, Fit, "W-1");
    b.set(0x9c, lo(l.readback), Measured, "destination (readback) bits 0-31");
    b.set(0xa0, UNKNOWN_TDMS_0A0_HIGH.value | (l.readback >> 32) as u32, Partial, "destination bits 32-39 | UNKNOWN_TDMS_0A0_HIGH");
    b.unknowns(&[UNKNOWN_TDMS_0A4, UNKNOWN_TDMS_0A8]);
    b.set(0xac, d.width - 1, Fit, "W-1");
    b.set(0xb0, d.height - 1, Fit, "H-1");
    b.set(0xb4, p.tdm_a, Input, "TDM PDS offset");
    b.set(0xb8, p.tdm_b, Input, "TDM PDS offset");
    b.set(0xc0, p.tdm_data, Input, "TDM PDS data offset");
    b.unknowns(&[UNKNOWN_TDMS_0C4, UNKNOWN_TDMS_0C8]);
    b
}

// ---------------------------------------------------------------- texture states (size bits)

unknowns! {
    /// Low bits of the 64-bit size word of the copy source / SPM state a (size is at bits 27-40, 42-55).
    UNKNOWN_TEX_COPY_000 @ 0x00 = 0x000c_0b61,
    UNKNOWN_TEX_COPY_00C @ 0x0c = 0x4000_2000,
    UNKNOWN_TEX_COPY_010 @ 0x10 = 0x100,
    UNKNOWN_TEX_COPY_01C @ 0x1c = 0x0002_0000,
    UNKNOWN_TEX_COPY_020 @ 0x20 = 0xfff,
    UNKNOWN_TEX_COPY_024 @ 0x24 = 0x0002_4000,
    UNKNOWN_TEX_SPMB_000 @ 0x00 = 0x0006_0299,
    /// Upper bits of SPM state a +0x0c (bits 32-39 of the SPM address are the low byte).
    UNKNOWN_TEX_SPMA_00C_HIGH @ 0x0c = 0x4000_0000,
    UNKNOWN_TEX_SPMA_010 @ 0x10 = 0x100,
}

/// A texture state whose first 64-bit word holds (A-1) at bits 27-40 and (B-1) at bits 42-55 [fit: square only,
/// A = W assumed], over the unknown low bits `low`.
fn tex_state_size(name: &'static str, d: &Desc, low: crate::Unknown, bytes: usize) -> Block {
    let mut b = Block::new(name, bytes);
    let q = low.value as u64 | ((d.width - 1) as u64) << 27 | ((d.height - 1) as u64) << 42;
    b.set(0, q as u32, Partial, "size: (W-1) << 27 (bits 27-31) over UNKNOWN low bits");
    b.set(4, (q >> 32) as u32, Fit, "size: (W-1) >> 5 | (H-1) << 10");
    b
}

/// SPM texture state a, from +0x20 of its page: size word, then the SPM buffer address.
fn spm_state(d: &Desc) -> Block {
    let l = &d.layout;
    let mut b = tex_state_size("SPM texture state a (+0x20)", d, UNKNOWN_TEX_COPY_000, 0x14);
    b.set(0x08, lo(l.spm), Measured, "SPM buffer bits 0-31");
    b.set(0x0c, UNKNOWN_TEX_SPMA_00C_HIGH.value | (l.spm >> 32) as u32, Partial, "SPM buffer bits 32-39 | UNKNOWN high bits");
    b.unknown(UNKNOWN_TEX_SPMA_010);
    b
}

// ---------------------------------------------------------------- constants buffer

unknowns! {
    UNKNOWN_K_10C @ 0x10c = 6,
    UNKNOWN_K_110 @ 0x110 = 0x00ff_0d87,
    UNKNOWN_K_114 @ 0x114 = 0x2001_0000,
    UNKNOWN_K_118 @ 0x118 = 0x002e_0f00,
    UNKNOWN_K_11C @ 0x11c = 0x0e00_0000,
    UNKNOWN_K_124 @ 0x124 = 0xd1,
    UNKNOWN_K_144 @ 0x144 = 0x3f80_0000,
    UNKNOWN_K_148 @ 0x148 = 0x29e1_2e13,
    UNKNOWN_K_14C @ 0x14c = 0x0401_0000,
    UNKNOWN_K_15C @ 0x15c = 0x0001_06a0,
    UNKNOWN_K_184 @ 0x184 = 0x1000_0000,
    UNKNOWN_K_190 @ 0x190 = 0x0200_0000,
    UNKNOWN_K_1A0 @ 0x1a0 = 0x400,
    UNKNOWN_K_1A4 @ 0x1a4 = 0x11,
    UNKNOWN_K_1B8 @ 0x1b8 = 1,
    /// The end-of-tile "emit" word (same for 32, 64, depth, green).
    UNKNOWN_K_1D0 @ 0x1d0 = 0x0400_1100,
}

/// Constants buffer, first 0x1d8 bytes: push constants (positions, triangle count, colour), shader literals, the
/// fragment state block, viewport, tile counts, the draw record {vertex count, instance count}, the clear word.
pub fn consts(d: &Desc) -> Block {
    let mut b = Block::new("constants (push constants, draw record)", CONSTS_BYTES);
    let dr = &d.draws[0];
    for (k, c) in dr.corners.iter().enumerate() {
        b.set(8 * k, f(c[0]), Measured, "vertex shader push constant: corner x");
        b.set(8 * k + 4, f(c[1]), Measured, "vertex shader push constant: corner y");
    }
    b.set(0x18, dr.vertices / 3, Measured, "vertex shader push constant: triangle count n");
    for i in 0..4 {
        b.set(0x20 + 4 * i, f((dr.colour >> (8 * i) & 0xff) as f32 / 255.0), Measured, "fragment push constant: colour RGBA float");
    }
    b.set(0x100, 0x5555_5556, Guess, "vertex shader literal: magic for / 3");
    b.set(0x104, f(0.5), Guess, "vertex shader literal 0.5");
    b.set(0x108, f(1.0), Guess, "vertex shader literal 1.0");
    b.unknowns(&[UNKNOWN_K_10C, UNKNOWN_K_110, UNKNOWN_K_114, UNKNOWN_K_118, UNKNOWN_K_11C]);
    b.set(0x120, d.programs.frag_data, Input, "fragment PDS data offset (state block)");
    b.unknown(UNKNOWN_K_124);
    let (tx, ty) = (d.width.div_ceil(32), d.height.div_ceil(32));
    b.set(0x128, 0x8000_0000 | (tx - 1), Fit, "0x80000000 | (tiles_x - 1), 32x32 tiles");
    b.set(0x12c, ty - 1, Fit, "tiles_y - 1");
    for (o, n) in [(0x130, d.width), (0x134, d.height), (0x138, d.width), (0x13c, d.height)] {
        b.set(o, f(n as f32 / 2.0), Fit, "viewport scale: size / 2");
    }
    b.unknowns(&[UNKNOWN_K_144, UNKNOWN_K_148, UNKNOWN_K_14C, UNKNOWN_K_15C]);
    b.set(0x170, dr.vertices, Measured, "draw record: vertex count");
    b.set(0x174, 1, Guess, "draw record: instance count");
    b.unknowns(&[UNKNOWN_K_184, UNKNOWN_K_190]);
    let tiles = if tx * ty == 1 { 0 } else { 0x0004_0001 };
    b.set(0x194, tiles, Fit, "0 for 1 tile, 0x40001 for 2x2 tiles (two points)");
    b.unknowns(&[UNKNOWN_K_1A0, UNKNOWN_K_1A4, UNKNOWN_K_1B8]);
    b.set(0x1c0, d.clear, Guess, "clear pixel word (DMA'd by the background program)");
    b.unknown(UNKNOWN_K_1D0);
    b
}

// ---------------------------------------------------------------- VDM control stream

unknowns! {
    UNKNOWN_VDM_000 @ 0x00 = 0x0800_0000,
    UNKNOWN_VDM_004 @ 0x04 = 0x0480_0000,
    UNKNOWN_VDM_00C @ 0x0c = 0x0001_0006,
    UNKNOWN_VDM_01C @ 0x1c = 0x0900_0000,
    UNKNOWN_VDM_028 @ 0x28 = 1,
    UNKNOWN_VDM_02C @ 0x2c = 0x0900_0000,
    UNKNOWN_VDM_038 @ 0x38 = 1,
    UNKNOWN_VDM_03C @ 0x3c = 0x0800_0000,
    UNKNOWN_VDM_044 @ 0x44 = 0x0a00_0000,
    UNKNOWN_VDM_04C @ 0x4c = 0x0105_c020,
    UNKNOWN_VDM_050 @ 0x50 = 0x0820_0000,
    UNKNOWN_VDM_054 @ 0x54 = 0x0402_7e00,
    UNKNOWN_VDM_05C @ 0x5c = 0x0040_0004,
    UNKNOWN_VDM_068 @ 0x68 = 0x0020_0080,
    UNKNOWN_VDM_06C @ 0x6c = 0x0600_0000,
    UNKNOWN_VDM_074 @ 0x74 = 0x0080_0010,
    UNKNOWN_VDM_07C @ 0x7c = 0x00fc_0020,
    UNKNOWN_VDM_084 @ 0x84 = 0x0100_c020,
}

/// VDM control stream (0x88 bytes): PDS state of the shared program, viewport, scissor, topology, the fragment
/// state block pointer, the vertex program, the draw (pointer to {vertex count, instance count}).
pub fn vdm(d: &Desc) -> Block {
    let (l, p) = (&d.layout, &d.programs);
    let k = lo(l.consts);
    let mut b = Block::new("VDM control stream", VDM_BYTES);
    b.unknowns(&[UNKNOWN_VDM_000, UNKNOWN_VDM_004]);
    b.set(0x08, p.shared_code >> 4, Input, "shared PDS code offset >> 4");
    b.unknown(UNKNOWN_VDM_00C);
    b.set(0x10, p.shared_data, Input, "shared PDS data offset");
    b.unknown(UNKNOWN_VDM_01C);
    b.set(0x20, d.width << 16, Fit, "viewport W << 16");
    b.set(0x24, d.height << 16, Fit, "viewport H << 16");
    b.unknowns(&[UNKNOWN_VDM_028, UNKNOWN_VDM_02C]);
    b.set(0x30, d.width << 16, Fit, "scissor W << 16");
    b.set(0x34, d.height << 16, Fit, "scissor H << 16");
    b.unknowns(&[UNKNOWN_VDM_038, UNKNOWN_VDM_03C]);
    b.set(0x40, 3, Guess, "primitive topology: triangle list");
    b.unknown(UNKNOWN_VDM_044);
    b.set(0x48, (k + 0x110) >> 2, Measured, "fragment state block (constants + 0x110) >> 2");
    b.unknowns(&[UNKNOWN_VDM_04C, UNKNOWN_VDM_050, UNKNOWN_VDM_054]);
    b.set(0x58, 0x1000_0000 | p.vtx_code >> 4, Input, "vertex PDS code offset >> 4 | 0x10000000");
    b.unknown(UNKNOWN_VDM_05C);
    b.set(0x60, p.vtx_data, Input, "vertex PDS data offset");
    b.unknowns(&[UNKNOWN_VDM_068, UNKNOWN_VDM_06C]);
    b.set(0x70, (k + 0x180) >> 3, Measured, "link/state pointer (constants + 0x180) >> 3");
    b.unknown(UNKNOWN_VDM_074);
    b.set(0x78, (k + 0x170) >> 2, Measured, "draw: pointer to {vertex count, instance count} >> 2");
    b.unknown(UNKNOWN_VDM_07C);
    b.set(0x80, (k + 0x190) >> 2, Measured, "(constants + 0x190) >> 2");
    b.unknown(UNKNOWN_VDM_084);
    b
}

// ---------------------------------------------------------------- FBC table entry, state record

unknowns! {
    /// Format/layout word of the FBC entry for RGBA8 (same at 32 and 64).
    UNKNOWN_FBC_004 @ 0x04 = 0x8a04_0c00,
    UNKNOWN_SR_004 @ 0x04 = 0x2010,
    /// Upper bits of state record +0x0c (bits 32-39 of the address are the low byte).
    UNKNOWN_SR_00C_HIGH @ 0x0c = 0x0001_0000,
}

/// FBC state table entry 0 (16 bytes): the colour target.
pub fn fbc_entry(l: &Layout) -> Block {
    let mut b = Block::new("FBC table entry 0", 16);
    b.set(0x00, ((l.image >> 8) | 1) as u32, Measured, "(image VA >> 8) | 1");
    b.unknown(UNKNOWN_FBC_004);
    b
}

/// Per-render state record (TA +0x18), 16 bytes.
pub fn state_record(l: &Layout) -> Block {
    let k = lo(l.consts);
    let mut b = Block::new("state record", 16);
    b.set(0x00, (k + 0x1a0) >> 3, Measured, "(constants + 0x1a0) >> 3");
    b.unknown(UNKNOWN_SR_004);
    b.set(0x08, k + 0x1b0, Measured, "constants + 0x1b0, bits 0-31");
    b.set(0x0c, UNKNOWN_SR_00C_HIGH.value | (l.consts >> 32) as u32, Partial, "bits 32-39 | UNKNOWN high bits");
    b
}

// ---------------------------------------------------------------- patches into the caller's programs

/// DMA source addresses at the start of the caller's PDS data blocks: they follow the constants and TDM stream.
pub fn pds_pointers(l: &Layout, p: &Programs) -> Vec<Placed> {
    let at = |off: u32| p.pds_heap + off as u64;
    let one = |name: &'static str, va: u64, target: u64| {
        let mut b = Block::new(name, 8);
        b.set64(0, target, Measured, name);
        Placed { va, block: b }
    };
    vec![
        one("frag PDS data: colour address", at(p.frag_data), l.consts + 0x20),
        one("shared PDS data: push constant address", at(p.shared_data), l.consts),
        one("shared PDS data: literal address", at(p.shared_data) + 0x10, l.consts + 0x100),
        one("background PDS data: clear word address", at(p.bg_data), l.consts + 0x1c0),
        one("end-of-tile PDS data: emit word address", at(p.eot_data), l.consts + 0x1d0),
        one("TDM PDS data: stream address", at(p.tdm_data), l.tdm_stream),
    ]
}

/// Size field (bits 4-7) of two USC words [fit: 4 at 32, 1 at 64; other sizes not known, left alone].
pub fn usc_size_bits(d: &Desc) -> Vec<BitPatch> {
    let v = match d.width.max(d.height) {
        32 => 4,
        64 => 1,
        _ => return Vec::new(),
    };
    let src = Src { kind: Fit, name: "USC size field, bits 4-7" };
    d.programs.usc_size_words.iter().map(|&va| BitPatch { va, mask: 0xf0, value: v << 4, src }).collect()
}
