//! The builders. Offsets are byte offsets in the block. Labels: Measured / Fit / Guess as in `crate::Kind`;
//! evidence in pvr/GFX-NOTES.md ("TA command", "3D command", "Control stream", "Other buffers") and
//! pvr/TARGET-NOTES.md section 6 (size, tiling and format rules; 6.2 wins over the older guesses of section 1).

use crate::desc::{Desc, Format, Layout, Programs};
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
    if matches!(d.target.format, Format::Rgba16f | Format::Bgra8Srgb) && !d.force {
        d.check()?;
        return Err(Error::Unmeasured(format!("{:?} target: its clear value has two words, build it with passes::build_with_pass", d.target.format)));
    }
    parts(d, geom_input, sync_fw_addr)
}

/// [`build`] for `passes::build_with_pass`, which replaces the clear value and the blocks that load it.
pub(crate) fn parts(d: &Desc, geom_input: &[u32], sync_fw_addr: u32) -> Result<Built, Error> {
    d.check()?;
    let (l, p) = (&d.layout, &d.programs);
    let mut mem = vec![
        Placed { va: l.consts, block: consts(d) },
        Placed { va: l.vdm, block: vdm(d) },
    ];
    // The FBC table entry only when the target is compressed: a linear target has no FBC table at all [meas s14].
    if d.target.fbc() {
        mem.push(Placed { va: l.fbc_table, block: fbc_entry(d) });
    }
    mem.extend([
        Placed { va: l.state_record, block: state_record(l) },
        Placed { va: l.tdm_stream, block: tdm_stream(d) },
        Placed { va: l.copy_src_state, block: copy_src_state(d) },
        Placed { va: l.spm_state, block: spm_state(d) },
        Placed { va: l.target_state, block: target_state(d) },
    ]);
    mem.extend(pds_pointers(l, p));
    Ok(Built {
        ctx_frag: ctx_frag(l),
        ctx_geom: ctx_geom(l, geom_input)?,
        ta: ta(d, sync_fw_addr),
        d3: d3(d),
        tdm: tdm(l),
        mem,
        bits: usc_words(d),
    })
}

fn lo(a: u64) -> u32 {
    a as u32
}
fn f(x: f32) -> u32 {
    x.to_bits()
}
/// ceil(log2(n)), 0 for n <= 1.
fn clog2(n: u32) -> u32 {
    n.max(1).next_power_of_two().trailing_zeros()
}
/// f32 of an exact double computation (as pvr/tools/mksize.py does; bit exact on all runs).
fn f64f(x: f64) -> u32 {
    (x as f32).to_bits()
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

/// Packed (W8-1) | (H8-1) << 16: W low [meas s01, s02], rounded up to 8 for optimal (s05), exact for linear (s13).
fn size_word(d: &Desc) -> u32 {
    let (w8, h8) = d.target.size8();
    (w8 - 1) | (h8 - 1) << 16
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
    b.set(0x5c, if l.geom_a == 0 { 0 } else { 0x10000 }, Guess, "0 without a draw (capempty, 8 of 8), and where the vertex program gives the position alone (capui4)");
    b.unknowns(&[UNKNOWN_TA_068, UNKNOWN_TA_070, UNKNOWN_TA_074, UNKNOWN_TA_078]);
    b.set(0x84, size_word(d), Measured, "(W8-1) | (H8-1) << 16");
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
    /// Bits of +0xf8 that never changed (layout, format, FBC and size bits are named fields).
    UNKNOWN_3D_0F8_LOW @ 0xf8 = 0x0018_2100,
}

/// The float pairs of 3D +0x74..+0x80 at 32x32: they scale exactly with 1/W8, 1/H8 [meas, bit exact on all runs].
const SCALE_INV_A_AT_32: u32 = 0x3c09_309c;
const SCALE_INV_B_AT_32: u32 = 0x3d5d_b3d9;
/// 3D +0x84/+0x88 = f32(K * W8), f32(K * H8) [fit]; the second K was fitted without s13 (for held-out scores).
const K84: f64 = 10.92820011;
const K84_FIT_ONLY: f64 = 10.928199958801269;

/// 3D command, 584 bytes.
pub fn d3(d: &Desc) -> Block {
    let (l, p) = (&d.layout, &d.programs);
    let t = &d.target;
    let (w8, h8) = t.size8();
    let (w16, h16) = t.size16();
    let mut b = Block::new("3D command", D3_BYTES);
    b.unknowns(&[UNKNOWN_3D_038, UNKNOWN_3D_044, UNKNOWN_3D_048, UNKNOWN_3D_04C, UNKNOWN_3D_050]);
    b.set(0x54, p.render_data, Input, "per-render PDS data offset");
    b.set(0x68, size_word(d), Measured, "(W8-1) | (H8-1) << 16");
    b.set(0x6c, size_word(d), Measured, "(W8-1) | (H8-1) << 16");
    let inv = |at32: u32, n: u32| f64f(f32::from_bits(at32) as f64 * 32.0 / n as f64);
    b.set(0x74, inv(SCALE_INV_A_AT_32, w8), Measured, "tan15 / W8");
    b.set(0x78, inv(SCALE_INV_A_AT_32, h8), Measured, "tan15 / H8");
    b.set(0x7c, inv(SCALE_INV_B_AT_32, w8), Measured, "sqrt3 / W8");
    b.set(0x80, inv(SCALE_INV_B_AT_32, h8), Measured, "sqrt3 / H8");
    let k = if d.fit_only { K84_FIT_ONLY } else { K84 };
    if d.fit_only {
        b.set(0x84, f64f(k * w8 as f64), Fit, "K * W8");
        b.set(0x88, f64f(k * h8 as f64), Fit, "K * H8");
    } else {
        // f32(n / C), C = f32 0x3dbb67b2 [fit: 17 distinct n, capsz 174x174 included; f32(K * n) was 1 ulp off at 176].
        let c = f32::from_bits(0x3dbb_67b2);
        b.set(0x84, (w8 as f32 / c).to_bits(), Fit, "W8 / C");
        b.set(0x88, (h8 as f32 / c).to_bits(), Fit, "H8 / C");
    }
    b.set64(0x90, l.ta_ctrl, Measured, "GPU-only page 0x8000122000 + 0x100 (= TA +0x10)");
    b.set64(0x98, l.geom_a, Measured, "GPU-only address A (= TA +0x48)");
    b.set64(0xa0, l.geom_b, Measured, "GPU-only address B (= TA +0x50)");
    b.set64(0xa8, l.geom_b, Measured, "GPU-only address B again");
    // +0xf8/+0xfc, one 64-bit word [meas s01-s13]: clog2(W) bits 24-27 and clog2(H) bits 29-32 (0 for linear);
    // bit 22 twiddled; bit 17 RGBA8 / bit 11 BGRA8; bit 3 FBC on.
    let mut q = UNKNOWN_3D_0F8_LOW.value as u64;
    if !t.linear() || d.morton {
        q |= (clog2(t.width) as u64) << 24 | (clog2(t.height) as u64) << 29 | 1 << 22;
    }
    if t.fbc() {
        q |= 1 << 3;
    }
    // RGBA16F has RGBA8's word [meas cap30 t2_lin, capshare1: 32x32, 104x32, 780x1740 linear].
    // 10-bit targets [meas capmix2 l_fmt_*, 2026-12-18]: the bit follows the channel order, A2R10G10B10 bit 11 as
    // BGRA8, A2B10G10R10 bit 17 as RGBA8 (whole +0xf8 equal to the 8-bit run of the same order).
    match t.format {
        Format::Bgra8 | Format::A2r10g10b10 => q |= 1 << 11,
        // BGRA8's word with bit 5 set [meas capshare1 t_srgb_* 64x64, 512x224, 780x1740; clear in every other log capture].
        Format::Bgra8Srgb => q |= 1 << 11 | 1 << 5,
        _ => q |= 1 << 17,
    }
    b.set(0xf8, q as u32, Partial, "clog2 W, clog2 H, twiddled, format, FBC bits over UNKNOWN_3D_0F8_LOW");
    b.set(0xfc, (q >> 32) as u32, Measured, "bit 0: clog2(H) bit 3");
    b.set(0x100, h16 - 1, Measured, "H16-1");
    b.set(0x104, w16 - 1, Measured, "W16-1");
    let row = if t.linear() { d.row_pixels() } else { t.pow2().0 };
    b.set(0x10c, row - 1, Measured, "Wp-1 (optimal) / pixels per row - 1 (linear)");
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

/// TDM control stream, first 0xcc bytes: sizes (exact, also linear) and the linear destination.
pub fn tdm_stream(d: &Desc) -> Block {
    let (l, p) = (&d.layout, &d.programs);
    let (w, h) = (d.width(), d.height());
    let mut b = Block::new("TDM stream", 0xcc);
    b.unknowns(&[UNKNOWN_TDMS_000, UNKNOWN_TDMS_080, UNKNOWN_TDMS_084]);
    // RGBA16F: bit 15 off, and other high bits beside the destination [meas cap27, cap30, capshare1; the same bits as upload.rs].
    let wide = d.target.format == Format::Rgba16f;
    if wide {
        b.set(0x84, 0x002d_2100, Measured, "copy of 8-byte pixels");
    }
    b.set(0x8c, h - 1, Measured, "H-1");
    b.set(0x90, w - 1, Measured, "W-1");
    b.set(0x98, w - 1, Measured, "W-1");
    b.set(0x9c, lo(l.readback), Measured, "destination (readback) bits 0-31");
    b.set(0xa0, if wide { 0x0011_8000 } else { UNKNOWN_TDMS_0A0_HIGH.value } | (l.readback >> 32) as u32, Partial, "destination bits 32-39 | UNKNOWN_TDMS_0A0_HIGH");
    b.unknowns(&[UNKNOWN_TDMS_0A4, UNKNOWN_TDMS_0A8]);
    b.set(0xac, w - 1, Measured, "W-1");
    b.set(0xb0, h - 1, Measured, "H-1");
    b.set(0xb4, p.tdm_a, Input, "TDM PDS offset");
    b.set(0xb8, p.tdm_b, Input, "TDM PDS offset");
    b.set(0xc0, p.tdm_data, Input, "TDM PDS data offset");
    b.unknowns(&[UNKNOWN_TDMS_0C4, UNKNOWN_TDMS_0C8]);
    b
}

// ---------------------------------------------------------------- image states

unknowns! {
    /// Bits of word +0 of the copy source / SPM state that never changed (layout bits 0-2 and size are fields).
    UNKNOWN_TEX_COPY_000 @ 0x00 = 0x000c_0b60,
    UNKNOWN_TEX_COPY_010 @ 0x10 = 0x100,
    UNKNOWN_TEX_COPY_020 @ 0x20 = 0xfff,
    UNKNOWN_TEX_COPY_024 @ 0x24 = 0x0002_4000,
    /// Bits of word +0 of the colour target's state that never changed (layout, format and size are fields).
    UNKNOWN_TGT_000 @ 0x00 = 0x0006_0218,
    /// Upper bits of state +0x0c (bits 32-39 of the address, the stride and the FBC bit are fields).
    UNKNOWN_TEX_00C_HIGH @ 0x0c = 0x4000_0000,
    UNKNOWN_TEX_SPMA_010 @ 0x10 = 0x100,
}

/// First 64-bit word of an image state: (W-1) bits 27-40, (H-1) bits 42-55, exact [meas s01 s02 s05], over `low`.
fn size_bits(d: &Desc, low: u64) -> u64 {
    low | ((d.width() - 1) as u64) << 27 | ((d.height() - 1) as u64) << 42
}

/// An image state that names the colour target (its own state, or the copy's source) [meas s07 s08 s12 s13]:
/// +0 bits 0-2 layout (1 twiddled, 4 linear); +8 image VA bits 0-31 (0 with FBC: the FBC table has it);
/// +0xc 0x40000000 | 0x2000 with FBC, else VA bits 32-39 | (pixels per row - 1) << 14 for linear; +0x1c 0x20000 with FBC.
fn image_state(name: &'static str, d: &Desc, low: u64, bytes: usize) -> Block {
    let (t, l) = (&d.target, &d.layout);
    let mut b = Block::new(name, bytes);
    let q = size_bits(d, low | if t.linear() && !d.morton { 4 } else { 1 });
    b.set(0, q as u32, Partial, "layout (bits 0-2), (W-1) << 27 over UNKNOWN low bits");
    b.set(4, (q >> 32) as u32, Measured, "size: (W-1) >> 5 | (H-1) << 10");
    if t.fbc() {
        b.set(0x0c, UNKNOWN_TEX_00C_HIGH.value | 0x2000, Partial, "FBC (bit 13) | UNKNOWN high bits");
        b.set(0x1c, 0x0002_0000, Measured, "FBC on (0x20000)");
    } else {
        b.set(0x08, lo(l.image), Measured, "colour target bits 0-31");
        let stride = if t.linear() && !d.morton { (d.row_pixels() - 1) << 14 } else { 0 };
        b.set(0x0c, UNKNOWN_TEX_00C_HIGH.value | (l.image >> 32) as u32 | stride, Partial,
            "colour target bits 32-39 | (pixels per row - 1) << 14 | UNKNOWN high bits");
    }
    b
}

/// The colour target's own state 0xf040011000 (section 1 called it "SPM texture state b"), 0x20 bytes;
/// BGRA8: +0 bit 7 -> bit 13 and +0x10 = 0x100 [meas s07 s12].
pub fn target_state(d: &Desc) -> Block {
    let bgra = matches!(d.target.format, Format::Bgra8 | Format::Bgra8Srgb);
    let low = match d.target.format {
        // [meas w03_h1, cap28 4 sizes; linear cap27, cap30, capshare1: 0x0e029c with the layout bits]
        Format::Rgba16f => 0x000e_0298,
        _ => UNKNOWN_TGT_000.value as u64 | if bgra { 1 << 13 } else { 1 << 7 },
    };
    let mut b = image_state("colour target image state", d, low, 0x20);
    let w0 = b.get(0);
    b.set(0, w0, Partial, "layout (bits 0-2), format (bit 7 RGBA8 / bit 13 BGRA8), (W-1) << 27 over UNKNOWN low bits");
    if bgra {
        b.set(0x10, 0x100, Measured, "BGRA8 (0x100)");
    }
    if d.target.format == Format::Bgra8Srgb {
        b.set(0x10, crate::passes::SRGB_IMAGE_STATE_10, Measured, "BGRA8 sRGB (0x110) [meas capfmt81, capshare1]");
    }
    if let Some(f) = d.target.format.target10() {
        b.set(0, w0 & !0x07ff_ffff | f.image_state0_low, Measured, "10-bit: format field 0x07, selects as RGBA8/BGRA8 [meas capfmt]");
        if f.image_state_10 != 0 {
            b.set(0x10, f.image_state_10, Measured, "A2R10G10B10 (0x100, as BGRA8) [meas capfmt]");
        }
    }
    b
}

/// Bits of word +0 of an 8-byte-pixel state (copy source, SPM), without layout and size bits [meas cap30, capshare1; the SPM state also
/// w03_h1, capfmt, capfmt81].
const WIDE_000: u64 = 0x0011_8360;

/// The 137.4 copy's source state 0xf040031000 (the colour target; its format does not change with BGRA8 or sRGB).
pub fn copy_src_state(d: &Desc) -> Block {
    let wide = d.target.format == Format::Rgba16f;
    let mut b = image_state("copy source image state", d, if wide { WIDE_000 } else { UNKNOWN_TEX_COPY_000.value as u64 }, 0x28);
    b.unknowns(&[UNKNOWN_TEX_COPY_010, UNKNOWN_TEX_COPY_020, UNKNOWN_TEX_COPY_024]);
    if wide {
        b.set(0x10, 0x200, Measured, "RGBA16F: 0x100 per 4 bytes of pixel [meas cap30, capshare1]");
    }
    b
}

/// SPM texture state, from +0x20 of its page: size word, then the SPM buffer address (twiddled, uncompressed).
/// The SPM address the SPM state block holds (+0x08, +0x0c low byte), for tests.
#[doc(hidden)]
pub fn spm_state_for_test(d: &Desc) -> u64 {
    let b = spm_state(d);
    b.get(0x08) as u64 | ((b.get(0x0c) & 0xff) as u64) << 32
}

fn spm_state(d: &Desc) -> Block {
    let l = &d.layout;
    let mut b = Block::new("SPM texture state (+0x20)", 0x14);
    // 8-byte SPM pixels: RGBA16F, sRGB and the 10-bit targets have the same two words [meas w03_h1, capfmt, capshare1].
    let wide = d.target.spm_bytes_per_pixel() == 8;
    let q = size_bits(d, if wide { WIDE_000 } else { UNKNOWN_TEX_COPY_000.value as u64 } | 1);
    b.set(0, q as u32, Partial, "size: (W-1) << 27 over UNKNOWN low bits");
    b.set(4, (q >> 32) as u32, Measured, "size: (W-1) >> 5 | (H-1) << 10");
    b.set(0x08, lo(l.spm), Measured, "SPM buffer bits 0-31");
    b.set(0x0c, UNKNOWN_TEX_00C_HIGH.value | (l.spm >> 32) as u32, Partial, "SPM buffer bits 32-39 | UNKNOWN high bits");
    if wide {
        b.set(0x10, 0x200, Measured, "8-byte SPM pixels: 0x100 per 4 bytes");
    } else {
        b.unknown(UNKNOWN_TEX_SPMA_010);
    }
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
    let (tx, ty) = d.target.tiles();
    b.set(0x128, 0x8000_0000 | (tx - 1), Measured, "0x80000000 | (tiles_x - 1), 32x32 tiles");
    b.set(0x12c, ty - 1, Measured, "tiles_y - 1");
    let (w, h) = (d.width(), d.height());
    for (o, n, name) in [(0x130, w, "viewport scale: W / 2"), (0x134, w, "viewport scale: W / 2"),
        (0x138, h, "viewport scale: H / 2"), (0x13c, h, "viewport scale: H / 2")] {
        b.set(o, f64f(n as f64 / 2.0), Measured, name);
    }
    b.unknowns(&[UNKNOWN_K_144, UNKNOWN_K_148, UNKNOWN_K_14C, UNKNOWN_K_15C]);
    b.set(0x170, dr.vertices, Measured, "draw record: vertex count");
    b.set(0x174, 1, Guess, "draw record: instance count");
    b.unknowns(&[UNKNOWN_K_184, UNKNOWN_K_190]);
    b.set(0x194, (ty - 1) | (tx - 1) << 18, Measured, "(tiles_y - 1) | (tiles_x - 1) << 18");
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
    b.set(0x20, d.width() << 16, Measured, "viewport W << 16");
    b.set(0x24, d.height() << 16, Measured, "viewport H << 16");
    b.unknowns(&[UNKNOWN_VDM_028, UNKNOWN_VDM_02C]);
    b.set(0x30, d.width() << 16, Measured, "scissor W << 16");
    b.set(0x34, d.height() << 16, Measured, "scissor H << 16");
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
    /// Bits of the FBC entry's format word that never changed (bit 18 = RGBA8 is a field).
    UNKNOWN_FBC_004 @ 0x04 = 0x8a00_0c00,
    UNKNOWN_SR_004 @ 0x04 = 0x2010,
    /// Upper bits of state record +0x0c (bits 32-39 of the address are the low byte).
    UNKNOWN_SR_00C_HIGH @ 0x0c = 0x0001_0000,
}

/// FBC state table entry 0 (16 bytes): the colour target (optimal targets only).
pub fn fbc_entry(d: &Desc) -> Block {
    let mut b = Block::new("FBC table entry 0", 16);
    let (nib, measured) = d.fbc_nibble();
    let _ = nib; // the measured-size check stays with fbc_nibble; the value comes from the rule
    if d.target.rgba16f().is_some() {
        // RGBA16F: padded bytes (next power of two, 8 bytes a pixel) >> 16, min 1 [meas cap28: 8 at 390x102, 1 at
        // 92x20, 0x100 at 832x1792; 1 at 32x32 w03_h1]
        let (wp, hp) = (d.width().next_power_of_two() as u64, d.height().next_power_of_two() as u64);
        b.set(0x00, ((d.layout.image >> 8) as u32) + ((wp * hp * 8) >> 16).max(1) as u32, Measured, "(image VA >> 8) + RGBA16F padded bytes >> 16 (min 1)");
    } else {
        b.set(0x00, ((d.layout.image >> 8) as u32) + crate::size::fbc_units(d.width(), d.height()), if measured { Measured } else { Guess },
            "(image VA >> 8) + padded size in 64 KiB units (min 1)");
    }
    if let Some(f) = d.target.format.target10() {
        b.set(0x04, f.ec_word, Measured, "10-bit format word (bits 9-12 0xe00, bit 18 R first) [meas capfmt]");
    } else if let Some(f) = d.target.rgba16f().and_then(|f| f.fbc_format) {
        b.set(0x04, f, Measured, "RGBA16F format word [meas w03_h1]");
    } else {
        let rgba = if d.target.format == Format::Rgba8 { 1 << 18 } else { 0 };
        b.set(0x04, UNKNOWN_FBC_004.value | rgba, Partial, "RGBA8 (bit 18) | UNKNOWN_FBC_004");
    }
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

/// Whole-word patches of the caller's USC code [meas, tables in desc.rs]: the four tile-count words, and the
/// three words of the per-render program that change when FBC is off (size-independent in 32x32 and 100x36).
/// Unmeasured tile counts and linear sizes are refused by `Desc::check` unless forced (then: nearest, Guess).
pub fn usc_words(d: &Desc) -> Vec<BitPatch> {
    let p = &d.programs;
    // One rule for every size [SPM rule, crate::size::usc_spm_words]; proven = the size is accepted (blind-right
    // or measured), no second table.
    let k = if d.size_accepted() { Measured } else { Guess };
    let c_name = if d.target.linear() { "USC word +0xc of a linear target" } else { "USC tile-count word (+0xc)" };
    let mut out = Vec::new();
    let w = d.usc_words_rule();
    let names = ["USC tile-count word (+0)", "USC tile-count word (+4)", "USC tile-count word (+8)", c_name];
    for (i, v) in w.into_iter().enumerate() {
        out.push(BitPatch { va: p.usc_tile_words + 4 * i as u64, mask: !0, value: v, src: Src { kind: k, name: names[i] } });
    }
    if !d.target.fbc() {
        let [e0, e1] = crate::size::usc_addr_words(d.layout.image);
        for (off, v) in [(0, e0), (4, e1), (0xc, 0x8000_4480)] {
            out.push(BitPatch { va: p.usc_render_words + off, mask: !0, value: v,
                src: Src { kind: Measured, name: "per-render USC word without FBC" } });
        }
    }
    out
}
