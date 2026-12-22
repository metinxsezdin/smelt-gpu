//! Render passes with several colour attachments (pvr/ATTACH-NOTES.md sections 2, 3, 7, 8; rules of
//! `pvr/tools/attach.py`, fitted on cap6, cap10 and cap14).
//!
//! Input: the attachments (format, load, store, memoryless, clear value) and the target size. Output: the tile layout,
//! the end-of-tile program (built from the store-group rule, up to 4 words per pixel), the clear and reload setup with
//! their PDS data, and the 3D command words that point to them. Pointers are computed from the final placement only
//! ([`place`]), and [`check_pointers`] verifies that every pointer lands on the start of a block of the right kind
//! (the v1_mv_sm hang: +0x54/+0x1d0/+0x1e8 left pointing at old places after blocks moved).
//!
//! Everything no capture proves is refused by name ([`Error::Unmeasured`] with a "refused:" text): tiles above
//! 4 words per pixel (the vendor uses a fixed program there, which is code: the caller must supply it), three
//! RGBA16F attachments, more than 3 colour attachments, tile reads into other registers, writes of computed values.

use crate::{Block, Error, Kind, Placed};
use Kind::{Fit, Input, Measured};

/// Colour attachment formats measured in cap6/cap10/cap14.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttFormat {
    Rgba8,
    Bgra8,
    Rgba16f,
    R32f,
    /// A2R10G10B10 / A2B10G10R10 as c0 only: 2 tile words (8-byte SPM pixel), store code 0x2480 [meas capmix2
    /// s_a2*_3t, capmix3 s1/s2/s3_*: the same c0 store group in 1-, 2- and 3-target passes at 32x32 and 64x48].
    A2r10g10b10,
    A2b10g10r10,
    /// BGRA8Unorm_sRGB (MTLPixelFormat 81) as c0 alone, CLEAR, stored, optimal: 2 tile words (tile mask 00030002, clear
    /// DMA 2, clear words as the 10-bit rule), store code 0x0080 (as BGRA8), image state +0 / FBC word as BGRA8, image
    /// state +0x10 = 0x110 (BGRA8 0x100 | bit 4) [meas capfmt81 srgb_o1/o2/pmclr/pmdraw 4/4 vs capfmt a2r10_* (same
    /// shape: 4 differing format words) and capdc1 BGRA8 (+0, FBC, +0x10 0x100)].
    Bgra8Srgb,
}

impl AttFormat {
    /// 32-bit words per pixel in the tile [meas: clear DMA counts].
    pub fn words(self) -> u32 {
        if matches!(self, AttFormat::Rgba16f | AttFormat::A2r10g10b10 | AttFormat::A2b10g10r10 | AttFormat::Bgra8Srgb) { 2 } else { 1 }
    }
    /// A2R10G10B10 or A2B10G10R10.
    pub fn ten_bit(self) -> bool { matches!(self, AttFormat::A2r10g10b10 | AttFormat::A2b10g10r10) }
    /// Format code in the store group's word B (high half at offset 0) [fit cap10/cap14].
    fn store_code(self) -> u32 {
        match self {
            AttFormat::Rgba8 | AttFormat::Bgra8 | AttFormat::Bgra8Srgb => 0x0080,
            AttFormat::Rgba16f => 0x0400,
            AttFormat::R32f => 0x6420,
            AttFormat::A2r10g10b10 | AttFormat::A2b10g10r10 => 0x2480,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOp {
    Clear,
    Load,
    DontCare,
}

/// One colour attachment, in slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub format: AttFormat,
    pub load: LoadOp,
    /// Stored at the end of the tile (false = storeOp DONT_CARE).
    pub store: bool,
    /// Memoryless (Vulkan TRANSIENT + lazily allocated): never stored, still takes tile space.
    pub memoryless: bool,
    /// Clear value as the words the background program DMAs (RGBA16F: two words).
    pub clear: [u32; 2],
}

impl Attachment {
    pub fn stored(&self) -> bool {
        self.store && !self.memoryless
    }
}

fn refuse(what: &str) -> Error {
    Error::Unmeasured(format!("refused: {what}"))
}

/// Tile-buffer offset (32-bit words) of each slot and the tile size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileLayout {
    pub offsets: Vec<u32>,
    pub words: u32,
}

/// Slot order; each attachment at the lowest free offset aligned to its size; 1-word formats fill holes.
/// Memoryless attachments take space too. [fit cap10+cap14: iOS BGRA8+RGBA16F+R32F = c0 0, c2 1, c1 2-3]
pub fn tile_layout(atts: &[Attachment]) -> Result<TileLayout, Error> {
    if atts.is_empty() || atts.len() > 3 {
        return Err(refuse(&format!("{} colour attachments (1-3 measured)", atts.len())));
    }
    let mut used = 0u32;
    let mut offsets = Vec::new();
    for a in atts {
        let n = a.format.words();
        let mask = (1u32 << n) - 1;
        let mut o = 0;
        while used >> o & mask != 0 {
            o += n;
        }
        used |= mask << o;
        offsets.push(o);
    }
    let words = atts.iter().zip(&offsets).map(|(a, o)| o + a.format.words()).max().unwrap();
    Ok(TileLayout { offsets, words })
}

/// The three offset bits reversed (tile read bits 13-15, tile write bits 17-19) [fit offsets 0-3].
pub fn rev3(o: u32) -> Result<u32, Error> {
    if o > 7 {
        return Err(refuse(&format!("tile offset {o}")));
    }
    Ok((o & 1) << 2 | (o & 2) | (o >> 2 & 1))
}

/// First tile read of a fragment program into the default destination register (`802008ac` family) [fit].
pub fn tile_read(off: u32, words: u32) -> Result<u32, Error> {
    if words == 2 && off & 1 == 1 {
        return Err(refuse("2-word tile read at an odd offset"));
    }
    Ok(0x8020_08ac | rev3(off)? << 13 | if words == 2 { 0x400 } else { 0 })
}

/// Tile read into another destination register: bits 8 and 12 seen (802089ac, 802098ac, 80205cac), not decoded.
pub fn tile_read_to(_off: u32, _words: u32, _dest: u32) -> Result<u32, Error> {
    Err(refuse("tile read into a non-default destination register (bits 8/12 not decoded)"))
}

/// Single tile write of the packed output register (`800076aa` form), `nregs` consecutive tile words [fit].
/// Writes of ALU or read results, blends, write masks, non-contiguous outputs: refused (other, undecoded forms).
pub fn tile_write(off: u32, nregs: u32) -> Result<u32, Error> {
    if !(1..=2).contains(&nregs) {
        return Err(refuse(&format!("tile write of {nregs} registers")));
    }
    if nregs == 2 && off & 1 == 1 {
        return Err(refuse("2-register tile write at an odd offset"));
    }
    Ok(0x8000_76aa | rev3(off)? << 17 | if nregs == 2 { 0x12_0000 } else { 0 })
}

const WRAP0: [u32; 2] = [0x0000_025c, 0x8380_0000];
const WRAP1: [u32; 2] = [0x0000_025c, 0x9380_0000];
const END: u32 = 0x8000_031c;

/// End-of-tile USC program words, one store group per stored attachment (ATTACH-NOTES 2 and 7.2).
/// `wide`: the program for tiles above 4 words (the vendor's fixed program, code the caller supplies; it was identical
/// in 9 captures whatever the formats and store mask). Three RGBA16F attachments: refused (e09 differs).
pub fn eot_program(atts: &[Attachment], wide: Option<&[u32]>) -> Result<Block, Error> {
    eot_program_t(atts, wide, false)
}

/// As [`eot_program`]; `linear`: the first store group's words 0, 1 (A) and 3 (C) differ on linear targets
/// [fit cap21: A, B, C at 32, 64, 100x36, 1080x2410, all the same three words].
pub fn eot_program_t(atts: &[Attachment], wide: Option<&[u32]>, linear: bool) -> Result<Block, Error> {
    let lay = tile_layout(atts)?;
    let mut b = Block::new("end-of-tile program", 0);
    let push = |b: &mut Block, v: u32, k: Kind, n: &'static str| {
        b.words.push(v);
        b.src.push(Some(crate::Src { kind: k, name: n }));
    };
    if lay.words > 4 {
        // The va-mode captures (cap6/10) showed a fixed wide program here; the log-mode captures (cap19 D at
        // 32/64/128, cap21 D_c1st_32) show the plain store groups. The caller may still pass the wide program.
        if let Some(w) = wide {
            for &v in w {
                push(&mut b, v, Input, "wide end-of-tile program (caller's code)");
            }
            return Ok(b);
        }
    }
    let st: Vec<usize> = (0..atts.len()).filter(|&i| atts[i].stored()).collect();
    if atts.iter().skip(1).any(|a| a.format.ten_bit()) {
        return Err(refuse("10-bit attachment other than c0 (captured as c0 only: capmix2 s_a2*_3t, capmix3 s*)"));
    }
    if st.is_empty() {
        return Err(refuse("no stored attachment (end-of-tile without stores not measured)"));
    }
    if st.len() > 1 {
        push(&mut b, WRAP0[0], Measured, "store list start");
        push(&mut b, WRAP0[1], Measured, "store list start");
    }
    for (k, &i) in st.iter().enumerate() {
        let a = atts[i];
        let off = lay.offsets[i];
        let one = a.format.words() == 1;
        let bw = a.format.store_code() | (off & 1) << 6 | (off >> 1 & 1) << 4 | (off >> 2 & 1) << 11; // bit 11: offset 4 [cap21 D_allst, after scoring]
        let d = [0x0, 0x2, 0x8][k] | if one { 0x4 } else { 0 };
        let lin = linear && k == 0;
        let [lin0, lin1] = crate::size::usc_addr_words(0x80_0036_f000);
        push(&mut b, if lin { lin0 } else { 0x0000_019c }, Measured, "store group word 0 (linear target VA)");
        push(&mut b, (if lin { lin1 } else { 0x8000_0400 }) | [0, 4, 2][i], Fit, "store group A: slot and linear target VA");
        push(&mut b, bw << 16 | 0x019c, Fit, "store group B: format code and offset bits");
        let c = if a.format == AttFormat::R32f { 0x8000_4428 } else { 0x8000_4420 };
        push(&mut b, if lin { c + 0x60 } else { c }, Fit, "store group C: R32F or not (linear: + 0x60)");
        push(&mut b, d << 12 | 0x019c, Fit, "store group D: store index and pixel size");
        push(&mut b, 0x8001_0400, Measured, "store group word 5");
        if k > 0 {
            push(&mut b, 0x8000_021c, Measured, "between store groups");
        }
        let last = k == st.len() - 1;
        push(&mut b, if last { 0x0000_50aa } else { 0x0000_10aa }, Fit, "store emit (bit 14 = last)");
        push(&mut b, 0x2100_0030, Measured, "store emit");
        push(&mut b, 0x8000_000e, Measured, "store emit");
    }
    if st.len() > 1 {
        push(&mut b, WRAP1[0], Measured, "store list end");
        push(&mut b, WRAP1[1], Measured, "store list end");
    }
    push(&mut b, END, Measured, "program end");
    Ok(b)
}

/// Clear and reload setup (ATTACH-NOTES 3, 7.2, 8.2).
#[derive(Clone, Debug)]
pub struct ClearSetup {
    /// Words of the first DMA after the end-of-tile address in the PDS data (clear colours).
    pub clear_words: Option<u32>,
    /// Destination of the second one-word DMA (None with one live attachment).
    pub dma2_dest: Option<u32>,
    /// Sample groups in the reload program.
    pub reload_samples: u32,
    /// The clear values the first DMA reads: with any LOAD attachment the word 0x04001100 first, then the CLEAR
    /// attachments' words in attachment order [meas cap10/cap14 l01 l03, cap19 B (c0 load: 04001100 0 3c003404 0)].
    pub clear_values: Block,
}

pub fn clear_setup(atts: &[Attachment]) -> Result<ClearSetup, Error> {
    let lay = tile_layout(atts)?;
    let live: Vec<&Attachment> = atts.iter().filter(|a| a.load != LoadOp::DontCare).collect();
    let cw: u32 = live.iter().filter(|a| a.load == LoadOp::Clear).map(|a| a.format.words()).sum::<u32>()
        + if live.iter().any(|a| a.load == LoadOp::Load) { 1 } else { 0 };
    let reload = if atts[0].format == AttFormat::R32f && atts.len() > 1 && lay.words <= 4 { 0 } else { live.len().max(1) as u32 };
    let mut v = Block::new("clear values", 0);
    if live.iter().any(|a| a.load == LoadOp::Load) {
        v.words.push(0x0400_1100);
        v.src.push(Some(crate::Src { kind: Measured, name: "load marker word (first with a LOAD attachment)" }));
    }
    for a in atts.iter().filter(|a| a.load == LoadOp::Clear) {
        for &c in &a.clear[..a.format.words() as usize] {
            v.words.push(c);
            v.src.push(Some(crate::Src { kind: Input, name: "clear value" }));
        }
    }
    Ok(ClearSetup {
        clear_words: if cw > 0 { Some(cw) } else { None },
        dma2_dest: if live.len() > 1 { Some(2 * (live.len() as u32 - 1)) } else { None },
        reload_samples: reload,
        clear_values: v,
    })
}

/// End-of-tile PDS data: USC program address, clear-value DMA, second one-word DMA [meas layout, cap6/cap10].
pub fn eot_pds_data(eot_usc_va: u64, clear_va: u64, second_va: u64, cs: &ClearSetup) -> Block {
    let mut b = Block::new("end-of-tile PDS data", 0x30);
    b.set(0x0, ((eot_usc_va - 0xe0_0000_0000) >> 2) as u32, Input, "end-of-tile USC program >> 2");
    if let Some(n) = cs.clear_words {
        b.set64(0x10, clear_va, Input, "clear values address");
        b.set(0x18, 0x9000_0000 | n, Fit, "DMA: clear words");
    }
    if let Some(d) = cs.dma2_dest {
        b.set64(0x20, second_va, Input, "second DMA source");
        b.set(0x28, 0x9000_0001 | d << 12, Fit, "DMA: one word to dest");
    }
    b
}

/// Which block a 3D pointer must land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    RenderData,
    BgCode,
    BgData,
    EotCode,
    EotData,
    EotUsc,
    ClearValues,
}

/// A placed pass block.
#[derive(Clone, Debug)]
pub struct PassBlock {
    pub kind: BlockKind,
    pub placed: Placed,
}

/// Places blocks one after another from `base` (aligned to `align`), in the given order. All pointers must be
/// computed from the result, never from an earlier placement.
pub fn place(blocks: Vec<(BlockKind, Block)>, base: u64, align: u64) -> Vec<PassBlock> {
    let mut va = base;
    blocks
        .into_iter()
        .map(|(kind, block)| {
            va = va.div_ceil(align) * align;
            let p = PassBlock { kind, placed: Placed { va, block } };
            va += p.placed.block.len_bytes().max(4) as u64;
            p
        })
        .collect()
}

/// 3D command offsets that point into the PDS heap, with the block kind each must name.
pub const D3_POINTERS: [(usize, BlockKind); 7] = [
    (0x54, BlockKind::RenderData),
    (0x1c8, BlockKind::BgCode),
    (0x1d0, BlockKind::BgData),
    (0x1e0, BlockKind::EotCode),
    (0x1e8, BlockKind::EotData),
    (0x1cc, BlockKind::BgCode),
    (0x1e4, BlockKind::EotCode),
];

/// Writes every 3D pointer from the final placement (offset into `pds_heap`).
pub fn set_pointers(d3: &mut Block, placed: &[PassBlock], pds_heap: u64) -> Result<(), Error> {
    for &(off, kind) in D3_POINTERS.iter().take(5) {
        let p = placed.iter().find(|p| p.kind == kind).ok_or_else(|| refuse(&format!("no {kind:?} block placed")))?;
        d3.set(off, (p.placed.va - pds_heap) as u32, Input, "pass pointer (from final placement)");
    }
    Ok(())
}

/// Every pointer of [`D3_POINTERS`] that is set must equal the start of a placed block of its kind.
pub fn check_pointers(d3: &Block, placed: &[PassBlock], pds_heap: u64) -> Result<(), String> {
    for &(off, kind) in D3_POINTERS.iter() {
        let v = d3.get(off);
        if v == 0 {
            continue;
        }
        let va = pds_heap + v as u64;
        match placed.iter().find(|p| p.placed.va == va) {
            Some(p) if p.kind == kind => {}
            Some(p) => return Err(format!("3D +{off:#x} = {v:#x} lands on a {:?} block, expected {kind:?}", p.kind)),
            None => return Err(format!("3D +{off:#x} = {v:#x} is not the start of any placed block (expected {kind:?})")),
        }
    }
    Ok(())
}

/// [`pass_size_ok`] with the attachments known: one attachment is what the single target's rules accept, iOS's 3 attachments have
/// sizes of their own, colour 0 in rows longer than its width is captured alone and with those 3, and RGBA16F or sRGB only alone.
pub fn pass_ok(d: &crate::Desc, atts: &[Attachment]) -> Result<(), Error> {
    let (w, h, lin) = (d.target.width, d.target.height, d.target.linear());
    if atts.len() == 1 {
        let two = matches!(atts[0].format, AttFormat::Rgba16f | AttFormat::Bgra8Srgb);
        let named = match atts[0].format {
            AttFormat::Rgba16f => d.target.format == crate::Format::Rgba16f,
            AttFormat::Bgra8Srgb => d.target.format == crate::Format::Bgra8Srgb,
            _ => !matches!(d.target.format, crate::Format::Rgba16f | crate::Format::Bgra8Srgb),
        };
        if lin && !named {
            return Err(refuse(&format!("attachment {:?} in a {:?} target", atts[0].format, d.target.format)));
        }
        if lin && atts[0].load != LoadOp::Clear && (two || d.row_pixels() != w) {
            return Err(refuse("linear colour 0 alone, RGBA16F, sRGB or in rows longer than its width: only CLEAR captured"));
        }
        return d.check();
    }
    if lin && matches!(d.target.format, crate::Format::Rgba16f | crate::Format::Bgra8Srgb) {
        return Err(refuse(&format!("linear {:?} colour 0 with more attachments (no checked picture)", d.target.format)));
    }
    let m = |f| Attachment { format: f, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] };
    let same = |a: &Attachment, b: Attachment| Attachment { clear: [0; 2], ..*a } == b;
    let ios3 = atts.len() == 3 && atts[0].format == AttFormat::Bgra8 && atts[0].stored() && atts[0].load != LoadOp::DontCare
        && same(&atts[1], m(AttFormat::Rgba16f)) && same(&atts[2], m(AttFormat::R32f));
    let long = d.row_pixels() != w;
    if long && !(lin && ios3 && d.row_pixels() > w) {
        return Err(refuse(&format!("{} attachments, colour 0 in rows of {} for {w}: only captured with iOS's 3", atts.len(), d.row_pixels())));
    }
    if pass_size_ok(d) || (lin && ios3 && (PASS_SIZES_IOS3.contains(&(w, h)) || long && PASS_SIZES_IOS3_ROWS.contains(&(w, h)))) {
        return Ok(());
    }
    Err(refuse(&format!("{w}x{h} {} pass (not captured; PASS_SIZES)", if lin { "linear" } else { "optimal" })))
}

/// Everything one pass needs from this module.
#[derive(Clone, Debug)]
pub struct PassOut {
    pub layout: TileLayout,
    pub eot: Block,
    pub clear: ClearSetup,
}

/// Builds the pass-level words; size limits as for the single target (`Desc::check`).
pub fn build_pass(atts: &[Attachment], width: u32, height: u32, wide_eot: Option<&[u32]>) -> Result<PassOut, Error> {
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Size { width, height });
    }
    // Every multi-attachment capture is a 32x32 optimal (FBC) target. The end-of-tile `19c` words change with the tile
    // count and with FBC off (TARGET-NOTES 6.2, 6.5), so other sizes are not proven.
    if (width, height) != (32, 32) {
        return Err(refuse(&format!("{width}x{height} multi-attachment pass (only 32x32 optimal targets captured)")));
    }
    Ok(PassOut { layout: tile_layout(atts)?, eot: eot_program(atts, wide_eot)?, clear: clear_setup(atts)? })
}

// ---------------------------------------------------------------- the whole chain (fulllog captures, batch 19)

/// Where the end-of-tile USC program sits [meas: every cap6/10/14/19 capture].
pub const EOT_USC_VA: u64 = 0xe0_0024_a000;

/// Pass sizes captured (fit runs): (width, height, linear). Others are refused unless `Desc::force`.
pub const PASS_SIZES: &[(u32, u32, bool)] = &[(32, 32, false), (64, 64, false), (128, 128, false), (100, 36, false),
    (1080, 2410, false), (780, 1740, false), (32, 32, true), (64, 64, true), (100, 36, true), (1080, 2410, true)];

/// Linear sizes captured for iOS's 3 attachments alone (c0 BGRA8, c1 RGBA16F and c2 R32F memoryless; CLEAR and LOAD, capshare1 p3_*).
pub const PASS_SIZES_IOS3: &[(u32, u32)] = &[(780, 1740)];

/// The same, captured only with colour 0 in rows longer than its width (capshare2 ap3_*_300x300; 100x36 and 780x1740 are captured both ways).
pub const PASS_SIZES_IOS3_ROWS: &[(u32, u32)] = &[(300, 300)];

/// Linear BGRA8 sRGB colour 0 alone, cleared and stored [meas capshare1 t_srgb_*].
pub const SRGB_SIZES: &[(u32, u32)] = &[(64, 64), (512, 224), (780, 1740)];

pub fn pass_size_measured(w: u32, h: u32, linear: bool) -> bool {
    PASS_SIZES.contains(&(w, h, linear))
}

/// Pass gate: captured sizes, plus optimal targets the single-target size rules accept (`Desc::check`). The pass words
/// were identical at all 7 captured optimal sizes (32 to 1080x2410, non-square and non-power-of-two included), so an
/// optimal size the single target builds is taken as covered [extrapolation, labelled: e.g. the blur sizes 104x32,
/// 512x224]. Linear stays at captured sizes (the linear store words changed with the target).
pub fn pass_size_ok(d: &crate::Desc) -> bool {
    let (w, h, lin) = (d.target.width, d.target.height, d.target.linear());
    pass_size_measured(w, h, lin) || (!lin && d.check().is_ok())
}

/// Allocator choices of one pass: inputs, as the caller's layout gives them (PDS heap offsets, USC word).
#[derive(Clone, Copy, Debug)]
pub struct PassPlaces {
    pub render_data: u32,
    pub bg_data: u32,
    pub eot_data: u32,
    /// Word after the two DMAs in the background and end-of-tile data with 2+ tile words (USC address >> 2).
    pub usc_word: u32,
    /// Where the partial-render store program goes (USC; vendor 0xe000249400/480/500 by program order) and its PDS
    /// data (vendor 0xda0001d980): both written by `build_with_pass` when set.
    pub pr: Option<(u64, u64)>,
}

/// 3D words that change with the pass [fit cap19: A, B, C, D shapes at 32/64/128 against single_32/128].
fn d3_pass_words(d3: &mut Block, atts: &[Attachment], lay: &TileLayout) {
    // +0x10: (tile words - 1) / 2 [fit: 1 word 0, 4 words 1, 5 words 2].
    d3.set(0x10, (lay.words - 1) / 2, Fit, "(tile words - 1) / 2");
    if lay.words > 1 {
        // +0x1f0: 0x08000001 with one word or 2 words (cap30 t1, single RGBA16F: missed by the old rule, fixed after
        // scoring), 0x10000001 with 3 to 5 [fit cap19/cap21]
        d3.set(0x1f0, if lay.words <= 2 { 0x0800_0001 } else { 0x1000_0001 }, Fit, "tile above one word");
    }
    // +0x4c/+0x50 (UNKNOWN_3D_04C/050 = 0x47540): bit 6 = `bit6_4c` (a CLEAR attachment in memory); bits 16-19 =
    // 3 above 4 tile words [fit: one shape (D) only].
    let mut v = 0x0004_7540u32;
    if !bit6_4c(atts) {
        v &= !0x40;
    }
    if lay.words > 4 {
        v = v & !0xf_0000 | 0x3_0000;
    }
    d3.set(0x4c, v, Fit, "load and tile-size bits over 0x47540");
    d3.set(0x50, v, Fit, "load and tile-size bits over 0x47540");
    // Each further stored attachment gets target words at +0x110 + 0x18 * (k - 1) [fit cap19 B_add (R32F), cap21 D_c1st
    // (RGBA16F); the 0x18 stride and a third target from the cap21 blind run D_allst_32, after scoring].
    for (k, a) in atts.iter().filter(|a| a.stored()).enumerate().skip(1) {
        let low = match a.format {
            AttFormat::R32f => 0x006d_a108,
            AttFormat::Rgba16f => 0x005a_2108,
            _ => continue, // a second 8-bit target was never captured
        };
        let o = 0x110 + 0x18 * (k - 1);
        d3.set(o, d3.get(0xf8) & 0xff00_0000 | low, Fit, "further target: clog2 sizes of +0xf8 | format bits");
        d3.set(o + 8, d3.get(0x100), Fit, "further target: H16-1");
        d3.set(o + 0xc, d3.get(0x104), Fit, "further target: W16-1");
        d3.set(o + 0x14, d3.get(0x10c), Fit, "further target: row - 1");
    }
}

fn dma(b: &mut Block, off: usize, src: u64, word: u32, k: Kind) {
    b.set64(off, src, Input, "DMA source");
    b.set(off + 8, word, k, "DMA control");
}

/// Words of the vendor's reload background program (USC at `fixed::U_BG`, 10 words in place of the 5-word clear
/// program). The same bytes in capst c_ld_32x32, c_ld_64x48 and c_ld_780x1740: a fixed program that samples the target
/// through the image + sampler entry at target state + 0x40 and writes the tile. Vendor code: the caller takes it at
/// run time (like the VendorCompiler programs), never from git.
pub const RELOAD_PROG_WORDS: usize = 10;

/// One single-word attachment (RGBA8 / BGRA8 c0) with LOAD: `crate::build` plus the words that differ from the clear
/// build in capst c_ld_* vs c_clr_* (32x32, 64x48, 780x1740; the same 18 words at every size, DRAWS-NOTES 2026-12-18):
/// constants + 0x1c0 = load marker 0x04001100 (the clear value's place), + 0x1d0 = emit word | 4, target state +0x00..
/// +0x28 copied to + 0x40 (the sampled image + sampler entry), the reload program at U_BG (`reload`, Input), and 3D
/// +0x4c/+0x50 bit 6 off (`bit6_4c`; measured in log mode on capmix2 l_ld_32x32/64x48, 2026-12-18).
pub fn build_load(d: &crate::Desc, geom: &[u32], sync: u32, reload: &[u32]) -> Result<crate::Built, Error> {
    if reload.len() != RELOAD_PROG_WORDS {
        return Err(refuse(&format!("reload program: {} words, the captured one has {RELOAD_PROG_WORDS}", reload.len())));
    }
    if !d.force && d.row_pixels() != d.target.width {
        return Err(refuse("LOAD of a target with rows longer than its width (not captured alone)"));
    }
    let mut b = crate::build(d, geom, sync)?;
    let k = b.mem.iter_mut().find(|p| p.va == d.layout.consts).ok_or_else(|| refuse("no constants block"))?;
    k.block.set(0x1c0, 0x0400_1100, Measured, "load marker word (in place of the clear value) [meas capst c_ld 3 sizes]");
    k.block.set(0x1d0, 0x0400_1104, Measured, "emit word | 4 with a LOAD [meas capst c_ld 3 sizes]");
    for off in [0x4c, 0x50] {
        let v = b.d3.get(off) & !0x40;
        b.d3.set(off, v, Measured, "bit 6 off: no CLEAR attachment (bit6_4c) [meas capmix2 l_ld_* vs l_clr_*]");
    }
    let t0 = crate::build::target_state(d);
    let mut st2 = Block::new("second target image state", 0x28);
    st2.words[..8].copy_from_slice(&t0.words);
    st2.src[..8].clone_from_slice(&t0.src);
    st2.set(0x20, crate::fixed::TARGET_STATE_20[0], crate::Kind::Unknown, "target state +0x20");
    st2.set(0x24, crate::fixed::TARGET_STATE_20[1], crate::Kind::Unknown, "target state +0x24");
    b.mem.push(Placed { va: d.layout.target_state + 0x40, block: st2 });
    let mut p = Block::new("reload background USC program (vendor, run time)", 4 * RELOAD_PROG_WORDS);
    for (i, w) in reload.iter().enumerate() {
        p.set(4 * i, *w, Input, "vendor reload program word");
    }
    b.mem.push(Placed { va: crate::fixed::U_BG, block: p });
    Ok(b)
}

/// The full call chain: the single-target build (`crate::build`) with the pass on top: tile layout, end-of-tile
/// program, clear values, the three PDS data blocks and the 3D words. One single-word attachment = `build` as is.
/// The clear values sit at constants + 0x1d0 (where the single target's emit word is) [fit cap19].
pub fn build_with_pass(d: &crate::Desc, geom: &[u32], sync: u32, atts: &[Attachment], pl: &PassPlaces, wide: Option<&[u32]>)
    -> Result<crate::Built, Error> {
    let lay = tile_layout(atts)?;
    if atts.len() == 1 && lay.words == 1 {
        if atts[0].load == LoadOp::Load {
            // capst c_ld_* vs c_clr_* (32x32, 64x48, 780x1740): the same 18 words differ at every size (clear value ->
            // 04001100 marker, second DMA word | 4, target image entry copied to target state + 0x40, and the
            // background USC program at U_BG: 10 words of vendor code instead of the 5-word clear program, which
            // fixed::NEEDED does not cover). crate::build has no LOAD form: it would clear.
            return Err(refuse("single-attachment LOAD pass: use passes::build_load with the reload program taken at run time (capst c_ld_*)"));
        }
        return crate::build(d, geom, sync);
    }
    let (w, h) = (d.target.width, d.target.height);
    if !d.force {
        pass_ok(d, atts)?;
    }
    let mut d = d.clone();
    d.programs.render_data = pl.render_data;
    d.programs.bg_data = pl.bg_data;
    d.programs.eot_data = pl.eot_data;
    let mut b = crate::build::parts(&d, geom, sync)?;
    let heap = d.programs.pds_heap;
    let owned = [heap + pl.bg_data as u64, heap + pl.eot_data as u64];
    b.mem.retain(|p| !owned.contains(&p.va));
    d3_pass_words(&mut b.d3, atts, &lay);
    if d.target.linear() && atts.len() > 1 {
        // The render works on the size rounded up to 8 as soon as one of its images is twiddled, which the memoryless attachments
        // always are [fit cap21 100x36, 1080x2410; capshare1 p3_* 100x36, 780x1740]. A linear target alone keeps the exact size whatever
        // its format: 780x1740 stays 780x1740 for BGRA8, RGBA16F and sRGB (capshare1), as RGBA8 at all sizes of `size::USC_LINEAR_08`.
        let mut p = d.clone();
        p.target.width = w.div_ceil(8) * 8;
        p.target.height = h.div_ceil(8) * 8;
        let q = crate::build::d3(&p);
        for off in (0x68..=0x88).step_by(4) {
            b.d3.set(off, q.get(off), Fit, "size word, linear pass: size rounded up to 8");
        }
    }
    let eot = eot_program_t(atts, wide, d.target.linear())?;
    let cs = clear_setup(atts)?;
    // One attachment of two words has them where the single target's clear word is [meas cap30, capshare1 t_rgba16f_*, t_srgb_*].
    let clear_va = d.layout.consts + if atts.len() == 1 { 0x1c0 } else { 0x1d0 };
    let n = cs.clear_words.unwrap_or(0);
    let second_va = clear_va + (4 * n as u64).div_ceil(16) * 16;
    let first = (clear_va, 0x9000_0000 | n);
    let second = (second_va, 0x9000_0001 | cs.dma2_dest.unwrap_or(0) << 12);
    let mut rd = Block::new("per-render PDS data", 0x30);
    rd.set(0, 0x0009_2800, Measured, "per-render word 0");
    dma(&mut rd, 0x10, first.0, first.1, Fit);
    dma(&mut rd, 0x20, second.0, second.1, Fit);
    let mut bg = Block::new("background PDS data", 0x24);
    dma(&mut bg, 0, first.0, first.1, Fit);
    dma(&mut bg, 0x10, second.0, second.1, Fit);
    // the USC word only with 2+ live attachments; memoryless + DONT_CARE attachments leave one [meas cap6/cap10 l08_dc12]
    if cs.dma2_dest.is_some() {
        bg.set(0x20, pl.usc_word, Input, "USC program >> 2");
    }
    let mut ed = Block::new("end-of-tile PDS data", 0x14);
    dma(&mut ed, 0, second.0, second.1, Fit);
    if cs.dma2_dest.is_some() {
        ed.set(0x10, pl.usc_word, Input, "USC program >> 2");
    }
    b.mem.extend([
        Placed { va: heap + pl.render_data as u64, block: rd },
        Placed { va: heap + pl.bg_data as u64, block: bg },
        Placed { va: heap + pl.eot_data as u64, block: ed },
        Placed { va: EOT_USC_VA, block: eot },
        Placed { va: clear_va, block: cs.clear_values },
        crate::pds::usc_start("bg USC start", heap + crate::fixed::P_BG_DESC as u64, crate::fixed::U_BG, tile_mask_word(atts)?),
    ]);
    if let Some(code) = prbg_code(atts)? {
        let mut ec = Block::new("prbg DMA + USC start code", 8);
        ec.set(0, code[0], Measured, "dout.D data[0:1], data[2]");
        ec.set(4, code[1], Measured, "dout.U data[2:3], data[4] end");
        b.mem.push(Placed { va: heap + crate::fixed::P_EOT_CODE as u64, block: ec });
        b.mem.push(crate::pds::usc_start("prbg USC start", heap + crate::fixed::P_EOT_DESC as u64, crate::fixed::U_PRBG,
            eot_desc_word(atts)?));
    }
    // the second DMA's one word: the term vector's emit word, bit 2 set when an attachment loads [meas cap6/10/14:
    // 04001104 in all 8 load runs, 04001100 / 04003100 (textured) otherwise, left as layout_prog wrote it]
    if atts.iter().any(|a| a.load == LoadOp::Load) {
        let mut w = Block::new("second DMA word (load)", 0);
        w.words.push(second_dma_word(0x0400_1100, atts));
        w.src.push(Some(crate::Src { kind: Measured, name: "emit word | 4 with a LOAD" }));
        b.mem.push(Placed { va: second_va, block: w });
        let t0 = crate::build::target_state(&d);
        let mut st2 = Block::new("second target image state", 0x28);
        st2.words[..8].copy_from_slice(&t0.words);
        st2.src[..8].clone_from_slice(&t0.src);
        st2.set(0x20, crate::fixed::TARGET_STATE_20[0], crate::Kind::Unknown, "target state +0x20");
        st2.set(0x24, crate::fixed::TARGET_STATE_20[1], crate::Kind::Unknown, "target state +0x24");
        b.mem.push(Placed { va: d.layout.target_state + 0x40, block: st2 });
    }
    if let Some((usc, data)) = pl.pr {
        // Colour 0 in longer rows takes more memory, and what lies behind it moves [meas capshare1, capshare2 ap3_*: 3 sizes].
        let spm = pass_spm(atts, w, h, d.target.linear()) + if atts.len() > 1 && d.target.linear() {
            page(d.row_pixels() as u64 * h as u64 * 4) - page(w as u64 * h as u64 * 4)
        } else { 0 };
        b.mem.push(Placed { va: usc, block: pr_program(atts, w, h, spm)? });
        b.mem.push(Placed { va: data, block: pr_pds_data(usc) });
    }
    Ok(b)
}

// ---------------------------------------------------------------- draws (draws.rs layout_ext) + pass

/// A pass with several draws: `draws::layout_ext` lays out the stream, push blocks, states and the PDS data area; the
/// pass replaces the area's last three blocks (per-render, background, end-of-tile) with its own and puts the clear
/// values where the single target's emit word is.
#[derive(Clone, Debug)]
pub struct PassDraws {
    pub draws: crate::draws::DrawsOut,
    /// Where the pass blocks went (PDS heap offsets) and the USC word: feed to [`build_with_pass`].
    pub places: PassPlaces,
    /// Clear values address: the term vector's last word (the single target's emit word) [rule: = constants + 0x1d0 for one draw, cap19].
    pub clear_va: u64,
}

/// Rules (no captured allocator values): the area offsets come from `layout_ext` (render block where it puts its own),
/// bg = render + 0x10, end-of-tile = render + 0x20, then the USC word block [meas cap19: all 14 runs];
/// clear values at the single target's emit word.
/// Not modelled by `layout_ext` and so refused here: fragment programs whose PDS data differs from one colour DMA
/// (multi-output shaders read their literals too: the vendor's block is 0x30 bytes, not 0x20; cap19 A/B/C/D).
pub fn pass_draws(atts: &[Attachment], draws: &[crate::draws::DrawIn], ext: &[crate::draws::DrawExt], pipes: &[crate::draws::Pipe],
    dp: &crate::draws::Programs, usc_word: u32, progs: &[Option<crate::draws::DrawProg>]) -> Result<PassDraws, Error> {
    if pipes.len() > 3 {
        return Err(refuse("more than 3 pipelines in a pass (not captured)"));
    }
    tile_layout(atts)?;
    // progs[k]: draw k's program data (draws.rs layout_prog: literal blocks, fragment/shared DMAs, DOUTU, outputs)
    let mut o = crate::draws::layout_prog(draws, ext, pipes, dp, progs);
    let render = o.render_off;
    // one attachment of one tile word: build_with_pass hands over to crate::build, which does not write the PDS
    // blocks itself, so keep layout_prog's own render/bg/eot blocks (ad3b, blur1 n4one: +0x54 pointed at zeros)
    let single = atts.len() == 1 && tile_layout(atts)?.words == 1;
    let term_words = o.objects.iter().find(|x| x.0 == o.term).map(|x| x.1.len()).unwrap_or(0) as u64;
    // the area: cut the three single-target blocks, leave room for the pass's four (render, dma1, dma2, usc word)
    if single {
        return Ok(PassDraws {
            places: PassPlaces { render_data: render, bg_data: o.bg_off, eot_data: o.eot_off, usc_word, pr: None },
            clear_va: o.term + 4 * (term_words - 5),
            draws: o,
        });
    }
    if let Some(a) = o.objects.iter_mut().find(|x| x.0 == dp.pds_data) {
        let keep = ((render as u64 + crate::draws::PDS - dp.pds_data) / 4) as usize;
        a.1.truncate(keep);
        a.1.resize(keep + 16, 0);
    }
    o.bg_off = render + 0x10;
    o.eot_off = render + 0x20;
    Ok(PassDraws {
        places: PassPlaces { render_data: render, bg_data: render + 0x10, eot_data: render + 0x20, usc_word, pr: None },
        // the clear values sit 4 words before the end of the term vector: term + 4 * (term words - 5) [fit cap19 5/5
        // with the shader's real literal block (state0 checked too); the old "last word" rule only fit while the
        // literal block was 0x10 too short]
        clear_va: o.term + 4 * (term_words - 5),
        draws: o,
    })
}

// ---------------------------------------------------------------- the second store program (partial render)

/// The four-word group every store-to-SPM group ends with [meas: all 200+ captures, constant].
const PR_GROUP: [u32; 4] = [0x5158_c210, 0x0290_340d, 0x0404_2208, 0x8000_0021];

fn page(x: u64) -> u64 {
    x.div_ceil(0x1000) * 0x1000
}

/// SPM buffer address of a pass: 0x800036f000 + every attachment's image (memoryless included) + its FBC header
/// (optimal) [fit: 109 va + 39 log captures, every one without sampled textures; textures move it (50 cap6 runs)].
/// Image = page(Wp * Hp * bytes) + FBC header page(Wp * Hp * bytes / 256) for optimal targets and for memoryless
/// attachments (optimal images even in a linear pass); page(W * H * bytes) for stored linear ones.
pub fn pass_spm(atts: &[Attachment], w: u32, h: u32, linear: bool) -> u64 {
    let (wp, hp) = crate::size::padded(w, h);
    let mut a = 0x80_0036_f000u64;
    for t in atts {
        let b = 4 * t.format.words() as u64;
        a += if linear && !t.memoryless { page(w as u64 * h as u64 * b) } else { page(wp as u64 * hp as u64 * b) + page(wp as u64 * hp as u64 * b / 256) };
    }
    if (w, h) == (780, 1740) && (0x80_0080_0000..0x80_00d3_0000).contains(&a) {
        a = 0x80_00d3_0000;
    }
    a
}

/// SPM words: [hi(size), 0x80000400 | lo(size), hi(spm), 0x80004400 | lo(spm)] by size.rs `usc_spm_words`, plus
/// bit 27 -> low word bit 0 (size: cap21 B_lin, C_lin, B_opt, A_lin 1080x2410; address: B_opt_1080x2410) and
/// address bit 26 -> high word bit 9 (cap21 B_lin, C_lin, A_lin 1080x2410) [fit, TARGET4-NOTES 2026-12-18].
/// Size bit 26 and any bit above 27 never seen: refused.
fn spm_words(size: u64, spm: u64) -> Result<[u32; 4], Error> {
    let x = (spm & 0xff_ffff_ffff).wrapping_sub(0x80_0000_0000);
    if size >> 26 & !2 != 0 || x >> 28 != 0 {
        return Err(refuse(&format!("SPM size {size:#x} / address {spm:#x}: size bit 26 or a bit above 27 (not measured)")));
    }
    let mut w = crate::size::usc_spm_words(size & 0x3ff_ffff, spm & !0xc00_0000);
    w[1] |= (size >> 27 & 1) as u32;
    w[2] |= ((x >> 26 & 1) as u32) << 25;
    w[3] |= (x >> 27 & 1) as u32;
    Ok(w)
}

/// The second store program (3D +0x1e4 -> PDS data 0xda0001d980 -> USC; ATTACH-NOTES 16): tiles to the SPM buffer.
/// Tile words 1 / 2 / 4 (3 rounds up to 4) set the size and word 4 [fit: 0x2420 / 0x4020 / 0x0400]; above 4 words
/// two groups (first 4 words, then the rest at spm + size, word 4 = 0x0c00), wrapped [fit: cap10 n10, cap14 e*, cap19 D].
/// `spm`: the SPM buffer address (the caller's layout; [`pass_spm`] is the rule for a pass without other images).
pub fn pr_program(atts: &[Attachment], w: u32, h: u32, spm: u64) -> Result<Block, Error> {
    // Stored DONT_CARE alone: the same words as CLEAR [meas capdc1 d_dc_* 6/6 = capst c_clr_* at 32x32/64x48/780x1740].
    if atts.len() == 1 && atts[0].load == LoadOp::DontCare && !(atts[0].store && !atts[0].memoryless) {
        return Err(refuse("single DONT_CARE attachment: another program sits there (cap6/cap10 l02_dc0, not decoded)"));
    }
    let lay = tile_layout(atts)?;
    let tw = lay.words.min(4).next_power_of_two();
    let (wp, hp) = crate::size::padded(w, h);
    let size = page(wp as u64 * hp as u64 * 4 * tw as u64);
    let mut b = Block::new("partial-render store program", 0);
    let mut push = |v: u32, k: Kind, n: &'static str| {
        b.words.push(v);
        b.src.push(Some(crate::Src { kind: k, name: n }));
    };
    let wide = lay.words > 4;
    if wide {
        push(WRAP0[0], Measured, "store list start");
        push(WRAP0[1], Measured, "store list start");
    }
    for (i, v) in spm_words(size, spm)?.into_iter().enumerate() {
        push(v, Fit, if i < 2 { "SPM size (scattered)" } else { "SPM address (scattered)" });
    }
    let w4 = match tw { 1 => 0x2420, 2 => 0x4020, _ => 0x0400 };
    push(w4 << 16 | 0x019c, Fit, "tile words code");
    push(0x8001_0488, Measured, "store word 5");
    push(0x0000_419c, Measured, "store word 6");
    push(0x8001_4400, Measured, "store word 7");
    for v in PR_GROUP {
        push(v, Measured, "store group");
    }
    push(if wide { 0x0100_14aa } else { 0x0100_54aa }, Fit, "store emit (bit 14 = last)");
    push(0x2100_0030, Measured, "store emit");
    push(0x8000_000e, Measured, "store emit");
    if wide {
        let s2 = spm_words(size, spm + size)?;
        push(s2[2], Fit, "second SPM address (spm + size)");
        push(s2[3], Fit, "second SPM address (spm + size)");
        push(0x0c00_019c, Fit, "tile words code, second part");
        push(0x8001_0488, Measured, "store word 5");
        for v in PR_GROUP {
            push(v, Measured, "store group");
        }
        push(0x8000_061c, Measured, "second part");
        push(0x0100_50aa, Fit, "store emit (last)");
        push(0x2100_0030, Measured, "store emit");
        push(0x8000_000e, Measured, "store emit");
        push(WRAP1[0], Measured, "store list end");
        push(WRAP1[1], Measured, "store list end");
    }
    push(END, Measured, "program end");
    Ok(b)
}

/// PDS data of the second program (at 0xda0001d980 in the vendor layout): USC address >> 2 [meas].
pub fn pr_pds_data(usc: u64) -> Block {
    let mut b = Block::new("partial-render PDS data", 4);
    b.set(0, ((usc - 0xe0_0000_0000) >> 2) as u32, Input, "partial-render USC program >> 2");
    b
}


/// The blur pass of pipeline 020335d65f (M0: 5,679 passes, one draw each): shape A, BGRA8 colour 0 cleared and stored,
/// RGBA16F colour 1 memoryless (dontCare/dontCare). `clear0` = BGRA8 clear word. Returns the full command set (with the
/// partial-render program when `pr` is set) and the draws' objects (stream, push blocks, PDS area) from draws.rs.
#[allow(clippy::too_many_arguments)]
/// Live colour outputs of a pass: bit k is set when attachment k is stored, resolved (`resolved` bit k) or read by a
/// later draw of the pass (`read_later` bit k, tile read). Any other output is dead: its attachment is dropped from
/// the pass and the compiler drops the shader output (the mask is handed to it). Memoryless attachments are never
/// stored. [meas M0 run1: all 5,708 variable_blur_downsample passes are one draw, one pipeline, c1 RGBA16F
/// memoryless load/store dontCare, no resolve, so c1 is dead]
pub fn live_outputs(atts: &[Attachment], resolved: u32, read_later: u32) -> u32 {
    let mut m = 0;
    for (k, a) in atts.iter().enumerate() {
        let stored = a.store && !a.memoryless;
        if stored || (resolved | read_later) >> k & 1 != 0 {
            m |= 1 << k;
        }
    }
    m
}

/// Keeps the live attachments only (in order); refuses a pass whose live outputs are not a prefix (k = 0..n), since
/// renumbering outputs is the compiler's job, not done here.
pub fn drop_dead(atts: &[Attachment], live: u32) -> Result<Vec<Attachment>, Error> {
    let n = live.count_ones() as usize;
    if live != (1u32 << n) - 1 {
        return Err(refuse("live outputs are not c0..cn; renumbering not supported"));
    }
    Ok(atts[..n].to_vec())
}

/// The blur pass of pipeline 020335d65f (variable_blur_downsample): colour 0 BGRA8 clear/store, colour 1 RGBA16F
/// memoryless dontCare. One draw per pass, so c1 is dead (`live_outputs` = 0b1): built as the plain single-target
/// BGRA8 pass (cap19 single shape), and the fragment program must be compiled with output mask `BLUR_LIVE` (c0 only).
pub const BLUR_LIVE: u32 = 0b1;
pub fn blur_pass(d: &crate::Desc, geom: &[u32], sync: u32, clear0: u32, draws: &[crate::draws::DrawIn], ext: &[crate::draws::DrawExt],
    pipes: &[crate::draws::Pipe], dp: &crate::draws::Programs, usc_word: u32, progs: &[Option<crate::draws::DrawProg>],
    pr: Option<(u64, u64)>) -> Result<(crate::Built, crate::draws::DrawsOut), Error> {
    let full = [
        Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [clear0, 0] },
        Attachment { format: AttFormat::Rgba16f, load: LoadOp::DontCare, store: false, memoryless: true, clear: [0, 0] },
    ];
    if d.target.format != crate::Format::Bgra8 {
        return Err(refuse("blur pass: colour 0 is BGRA8 (Desc target format)"));
    }
    if draws.len() != 1 {
        return Err(refuse("blur pass: one draw per pass (M0); a later draw could read c1"));
    }
    let live = live_outputs(&full, 0, 0);
    debug_assert_eq!(live, BLUR_LIVE);
    let atts = drop_dead(&full, live)?;
    pass_job(d, geom, sync, &atts, draws, ext, pipes, dp, usc_word, progs, pr)
}

/// Any pass shape with its draws, all attachments kept as given (no dead-output drop): the commands and pass blocks
/// (`build_with_pass`) plus the draw objects (`pass_draws` on draws::layout_prog). For assemble.rs: the Built's
/// d3/ta/mem and the DrawsOut objects are the job's blocks. [pass words: cap19/cap21 fit and blind, ATTACH-NOTES 13-16]
#[allow(clippy::too_many_arguments)]
pub fn pass_job(d: &crate::Desc, geom: &[u32], sync: u32, atts: &[Attachment], draws: &[crate::draws::DrawIn], ext: &[crate::draws::DrawExt],
    pipes: &[crate::draws::Pipe], dp: &crate::draws::Programs, usc_word: u32, progs: &[Option<crate::draws::DrawProg>],
    pr: Option<(u64, u64)>) -> Result<(crate::Built, crate::draws::DrawsOut), Error> {
    let pd = pass_draws(atts, draws, ext, pipes, dp, usc_word, progs)?;
    let mut places = pd.places;
    places.pr = pr;
    let b = build_with_pass(d, geom, sync, atts, &places, None)?;
    Ok((b, pd.draws))
}

#[cfg(test)]
mod live_tests {
    use super::*;
    #[test]
    fn blur_c1_is_dead() {
        let a = |store, memoryless| Attachment { format: AttFormat::Rgba16f, load: LoadOp::DontCare, store, memoryless, clear: [0, 0] };
        let atts = [a(true, false), a(false, true)];
        assert_eq!(live_outputs(&atts, 0, 0), 0b1);
        assert_eq!(live_outputs(&atts, 0, 0b10), 0b11);
        assert_eq!(live_outputs(&atts, 0b10, 0), 0b11);
        assert_eq!(drop_dead(&atts, 0b1).unwrap().len(), 1);
        assert!(drop_dead(&atts, 0b10).is_err());
    }
}

/// Words of a single RGBA16F colour 0 target that differ from RGBA8 [meas cap14 w03_h1 (fit, optimal); cap27 h2/h4
/// blind 8/8 (optimal, pictures right); cap27 h3 (fit, linear: image state +8/+0xc as RGBA8 linear, 0x36f000 / 0x4007c080)].
/// Only 32x32 was captured; other sizes are refused. Pictures right in cap27 h2-h4 (values outside 0..1 kept, no clamp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba16fTarget {
    /// FBC state table entry 0 +4 (RGBA8 0x8a040c00); None for linear (no FBC entry).
    pub fbc_format: Option<u32>,
    /// Image state 0xf040011000 +0 (RGBA8 0xf8060299, linear 0xf806029c).
    pub image_state0: u32,
    /// Colour image allocation: page(W*H*8), plus the FBC header page when optimal (the SPM buffer follows it).
    pub image_size: u64,
    /// SPM state +0x10 (0xf040010030): 0x200 (RGBA8 0x100), optimal and linear.
    pub spm_state_10: u32,
    /// What FBC entry 0 +0 adds to image VA >> 8: padded bytes >> 16, at least 1 [meas cap28 x3, cap29 f1 held out]; 0 linear.
    pub fbc_units: u32,
}

/// Size limits of the RGBA16F colour 0 rule [meas, optimal: 32x32, 390x102, 92x20, 832x1792 fit; 102x222 held out
/// (cap29 f1, predictions frozen, 7/7 incl. FBC entry 0)]: both sides at least 20 (smallest captured: 92x20) and
/// padded bytes (Wp*Hp*8) at most 16 MiB (largest captured: 832x1792). Linear: the captured sizes (cap27 h3, cap30, capshare1).
pub const RGBA16F_MIN_SIDE: u32 = 20;
/// The captured sizes themselves (kept for desc.rs until it calls `rgba16f_target(..).is_ok()`; the rule accepts more).
pub const RGBA16F_SIZES: &[(u32, u32, bool)] = &[(32, 32, false), (390, 102, false), (92, 20, false), (832, 1792, false), (102, 222, false), (32, 32, true),
    (104, 32, true), (780, 1740, true)];
/// Linear, captured only in rows longer than the width (capshare2 at_rgba16f_*).
pub const RGBA16F_SIZES_ROWS: &[(u32, u32)] = &[(100, 36), (300, 300)];
pub const RGBA16F_MAX_PADDED: u64 = 16 << 20;

pub fn rgba16f_target(width: u32, height: u32, linear: bool) -> Result<Rgba16fTarget, Error> {
    if linear && !RGBA16F_SIZES.contains(&(width, height, true)) {
        return Err(refuse("RGBA16F colour 0 linear: only 32x32, 104x32 and 780x1740 captured"));
    }
    if width < RGBA16F_MIN_SIDE || height < RGBA16F_MIN_SIDE {
        return Err(refuse("RGBA16F colour 0: a side below 20 (not captured)"));
    }
    if width.next_power_of_two() as u64 * height.next_power_of_two() as u64 * 8 > RGBA16F_MAX_PADDED {
        return Err(refuse("RGBA16F colour 0: padded size above 16 MiB (not captured)"));
    }
    let (wp, hp) = (width.next_power_of_two() as u64, height.next_power_of_two() as u64);
    // +0 bits 27-31 = (W-1) low 5 bits, the RGBA8 size field [meas cap28 s1 0x28.., s2 0xd8..]; format bits 0x0e0299
    let size_bits = ((width - 1) & 31) << 27;
    Ok(if linear {
        Rgba16fTarget { fbc_format: None, image_state0: size_bits | 0x000e_029c, image_size: page(width as u64 * height as u64 * 8), spm_state_10: 0x200, fbc_units: 0 }
    } else {
        // image = padded pixels at 8 bytes plus an FBC header of padded bytes / 256 [meas cap28: SPM address right in 4/4,
        // 832x1792: header 0x10000, double RGBA8's]
        Rgba16fTarget { fbc_format: Some(0x8a04_1c00), image_state0: size_bits | 0x000e_0299, image_size: page(wp * hp * 8) + page(wp * hp * 8 / 256), spm_state_10: 0x200,
            fbc_units: ((wp * hp * 8) >> 16).max(1) as u32 }
    })
}

/// 3D PDS area words 0xda0001d684 / d784 / d884 (same value in all three): high half = mask of the tile words of the
/// live attachments (load not DONT_CARE, or stored; holes and dead ones stay 0), low half = words of the cleared
/// attachments rounded up to even, at least 2. [fit cap6/cap10/cap14 va runs, 157/158 (cap14 l04_ld01, two loads: 000d0004, unexplained), e.g. one 1-word target
/// 00010002, BGRA8+RGBA16F+R32F all cleared 000f0004, RGBA16F+RGBA8+RGBA16F 00370006, l08 (c1, c2 dontCare) 00010002,
/// l07 / l01 (one loaded) 000d0002; cap28 RGBA16F loaded 00030002]
pub fn tile_mask_word(atts: &[Attachment]) -> Result<u32, Error> {
    let t = tile_layout(atts)?;
    let live = |a: &Attachment| a.load != LoadOp::DontCare || (a.store && !a.memoryless);
    let mask = atts.iter().zip(&t.offsets).filter(|(a, _)| live(a)).fold(0u32, |m, (a, o)| m | ((1 << a.format.words()) - 1) << o);
    let cleared: u32 = atts.iter().filter(|a| a.load == LoadOp::Clear).map(|a| a.format.words()).sum();
    Ok(mask << 16 | (cleared.div_ceil(2) * 2).max(2))
}

/// 3D PDS area word 0xda0001d784 (the second background / prbg USC-start descriptor's high word): high half = the
/// [`tile_mask_word`] mask, low half = the larger of its low half and 2 x live attachments (load not DONT_CARE).
/// [fit 198/200 cap6/cap10/cap14/cap19/cap21/capios/capff2, e.g. 1 target 00010002, A BGRA8+RGBA16F 000d0004,
/// B/ff1 BGRA8+RGBA16F+R32F 000f0006, C RGBA16F(load)+RGBA16F 000f0004, D 001f0006; refused: no live attachment
/// (cap10 l02 has 0), three attachments with R32F first (cap14 u03_rrr 00070004, unexplained)]
pub fn eot_desc_word(atts: &[Attachment]) -> Result<u32, Error> {
    let live = atts.iter().filter(|a| a.load != LoadOp::DontCare).count() as u32;
    if live == 0 {
        return Err(refuse("second background descriptor with no live attachment (cap10 l02: word 0)"));
    }
    if atts[0].format == AttFormat::R32f && atts.len() > 2 {
        return Err(refuse("second background descriptor, 3 attachments with R32F first (cap14 u03 unexplained)"));
    }
    let t = tile_mask_word(atts)?;
    Ok(t & 0xffff_0000 | (t & 0xffff).max(2 * live))
}

/// PDS code at 0xda0001d800 of the second background program: `dout.D data[0:1], data[2]` then `dout.U data[2:3],
/// data[4] end` (f0001000 f4001812) with 2+ live attachments; None leaves the one-target code (f4001000).
/// [meas every multi-attachment capture with a second DMA]
pub fn prbg_code(atts: &[Attachment]) -> Result<Option<[u32; 2]>, Error> {
    use crate::pds::{dout, Dst};
    Ok(clear_setup(atts)?.dma2_dest.map(|_| [dout(Dst::D, 0, 2, false), dout(Dst::U, 2, 3, true)]))
}

/// 0xed entry word 2 of the pass: bit 27 set with more than one attachment [fit cap19, cap21 log runs 31/31 and
/// capios/capff2 8/8; the va runs of cap6/10/14 also set it on some one-target passes: the bit is not natt alone].
pub fn ed_word2(base: u32, atts: &[Attachment]) -> u32 {
    base | if atts.len() > 1 { 1 << 27 } else { 0 }
}

/// 3D +0x4c/+0x50 bit 6: set iff some attachment CLEARs and is not memoryless (transient). [meas 2026-12-18: 128
/// log runs of cap19/cap21/.../capmix2, 0 misses: l_ld_* (one LOAD) 0, l_clr_* 1, cap19 B/C (c0 LOAD, the others
/// memoryless CLEAR) 0, capmix2 h_ld3_* (c0 LOAD, c1/c2 CLEAR in memory) 1; the old "off with any LOAD" missed h_ld3.]
pub fn bit6_4c(atts: &[Attachment]) -> bool {
    atts.iter().any(|a| a.load == LoadOp::Clear && !a.memoryless)
}

/// The second DMA's one word (the emit word): bit 2 set when an attachment loads, else unchanged
/// [meas cap6/10/14 8 load runs, cap19/cap21: B/C load 04001104, A/B_clear/D 04001100].
pub fn second_dma_word(emit: u32, atts: &[Attachment]) -> u32 {
    emit | if atts.iter().any(|a| a.load == LoadOp::Load) { 4 } else { 0 }
}

#[cfg(test)]
mod word_tests {
    use super::*;
    fn a(format: AttFormat, load: LoadOp, store: bool, memoryless: bool) -> Attachment {
        Attachment { format, load, store, memoryless, clear: [0; 2] }
    }
    use AttFormat::*;
    use LoadOp::*;
    #[test]
    fn pass_words_measured() {
        let one = [a(Bgra8, Clear, true, false)];
        let ios = [a(Bgra8, Clear, true, false), a(Rgba16f, Clear, false, true), a(R32f, Clear, false, true)];
        let bld = [a(Bgra8, Load, true, false), a(Rgba16f, Clear, false, true), a(R32f, Clear, false, true)];
        let aa = [a(Bgra8, Clear, true, false), a(Rgba16f, Clear, false, true)];
        let c = [a(Rgba16f, Load, true, false), a(Rgba16f, Clear, false, true)];
        let dd = [a(Rgba16f, Clear, true, false), a(Rgba16f, Clear, true, false), a(R32f, Clear, false, true)];
        let l08 = [a(Bgra8, Clear, true, false), a(Rgba16f, DontCare, false, true), a(R32f, DontCare, false, true)];
        let n11 = [a(R32f, Clear, true, false), a(R32f, Clear, true, false)];
        for (x, d684, d784) in [(&one[..], 0x0001_0002, 0x0001_0002), (&ios[..], 0x000f_0004, 0x000f_0006),
            (&bld[..], 0x000f_0004, 0x000f_0006), (&aa[..], 0x000d_0004, 0x000d_0004), (&c[..], 0x000f_0002, 0x000f_0004),
            (&dd[..], 0x001f_0006, 0x001f_0006), (&l08[..], 0x0001_0002, 0x0001_0002), (&n11[..], 0x0003_0002, 0x0003_0004)] {
            assert_eq!(tile_mask_word(x).unwrap(), d684, "{x:?}");
            assert_eq!(eot_desc_word(x).unwrap(), d784, "{x:?}");
        }
        let r = a(R32f, Clear, true, false);
        assert!(eot_desc_word(&[r, r, r]).is_err());
        assert_eq!(prbg_code(&one).unwrap(), None);
        assert_eq!(prbg_code(&l08).unwrap(), None);
        assert_eq!(prbg_code(&ios).unwrap(), Some([0xf000_1000, 0xf400_1812]));
        assert_eq!(ed_word2(0x1040_0601, &ios), 0x1840_0601);
        assert_eq!(ed_word2(0x1000_0101, &one), 0x1000_0101);
        assert_eq!(second_dma_word(0x0400_3100, &ios), 0x0400_3100);
        assert_eq!(second_dma_word(0x0400_1100, &bld), 0x0400_1104);
    }
}

/// RGBA16F clear value words: R | G << 16, B | A << 16, each float rounded to the nearest half (ties to even), no clamp
/// [meas cap27 h1, cap29 f1, w03_h1].
pub fn half_clear_words(c: [f32; 4]) -> [u32; 2] {
    let h = |f: f32| -> u32 {
        let x = f.to_bits();
        let (s, e, m) = (x >> 16 & 0x8000, (x >> 23 & 0xff) as i32, x & 0x7f_ffff);
        if e == 0xff { return s | 0x7c00 | if m != 0 { 0x200 } else { 0 }; }
        let ee = e - 127 + 15;
        if ee >= 31 { return s | 0x7c00; }
        if ee <= 0 {
            if ee < -10 { return s; }
            let m = m | 0x80_0000;
            let sh = (14 - ee) as u32;
            let (mut v, r, half) = (m >> sh, m & ((1 << sh) - 1), 1u32 << (sh - 1));
            if r > half || (r == half && v & 1 == 1) { v += 1; }
            return s | v;
        }
        let (mut v, r) = ((ee as u32) << 10 | m >> 13, m & 0x1fff);
        if r > 0x1000 || (r == 0x1000 && v & 1 == 1) { v += 1; }
        s | v
    };
    [h(c[0]) | h(c[1]) << 16, h(c[2]) | h(c[3]) << 16]
}

/// 10-bit (A2R10G10B10 / A2B10G10R10) c0 clear value words: the RGBA16F packing R | G << 16, B | A << 16 of the float
/// clear colour, but each float rounded TOWARD ZERO to a half (RGBA16F rounds to nearest), no clamp (1.5, -0.5, 2.0,
/// -0.1 kept), no 10-/2-bit quantising (alpha 0.33 -> 0x3547), no swizzle (both formats give the same words)
/// [meas capfbc c_a2r10_0..3 / c_a2b10_0..3 + capfmt/capmix2/capmix3; discriminating: 0.6 0.3 0.33 in R, G, A].
/// Refused: NaN/inf, |x| >= 65504 and nonzero |x| < 2^-14 (overflow and subnormal behaviour not captured).
/// BGRA8Unorm_sRGB c0 clear value words: the 10-bit packing (linear floats as halves rounded toward zero, NOT the sRGB
/// encode) [meas capfmt81: 0.1 0.6 0.9 1 -> 38cc2e66 3c003b33 (0.6 -> 0x38cc: toward zero), 0 0 0 0 -> 0 0]. Only
/// components in 0..=1 (no capture outside); others refused by name.
pub fn srgb_clear_words(c: [f32; 4]) -> Result<[u32; 2], Error> {
    if let Some(f) = c.iter().find(|f| !(0.0..=1.0).contains(*f)) {
        return Err(Error::Unmeasured(format!("sRGB clear component {f}: outside 0..1 not captured (capfmt81)")));
    }
    ten_bit_clear_words(c)
}

/// The image state word +0x10 of an sRGB c0 [meas capfmt81 4/4: 0x110; BGRA8 0x100 capdc1/build.rs s07 s12].
pub const SRGB_IMAGE_STATE_10: u32 = 0x110;

pub fn ten_bit_clear_words(c: [f32; 4]) -> Result<[u32; 2], Error> {
    let mut h = [0u32; 4];
    for (i, &f) in c.iter().enumerate() {
        let a = f.abs();
        if !f.is_finite() || a >= 65504.0 || (a != 0.0 && a < 1.0 / 16384.0) {
            return Err(Error::Unmeasured(format!("10-bit clear component {f}: overflow/subnormal/NaN not captured")));
        }
        let x = f.to_bits();
        let (s, e, m) = (x >> 16 & 0x8000, (x >> 23 & 0xff) as i32, x & 0x7f_ffff);
        h[i] = if a == 0.0 { s } else { s | ((e - 127 + 15) as u32) << 10 | m >> 13 };
    }
    Ok([h[0] | h[1] << 16, h[2] | h[3] << 16])
}

#[cfg(test)]
mod half_tests {
    #[test]
    fn half_clear_words_measured() {
        assert_eq!(super::half_clear_words([0.1, 0.5, 2.5, -1.0]), [0x3800_2e66, 0xbc00_4100]); // cap27 h1
        assert_eq!(super::half_clear_words([0.0, 0.0, 0x40 as f32 / 255.0, 1.0]), [0, 0x3c00_3404]); // w03_h1
        assert_eq!(super::half_clear_words([65520.0, 1.5, -0.25, 0.333]), [0x3e00_7c00, 0x3554_b400]);
    }
    #[test]
    fn ten_bit_clear_words_measured() {
        let t = |c| super::ten_bit_clear_words(c).unwrap();
        assert_eq!(t([0.6, 0.3, 0.1, 0.33]), [0x34cc_38cc, 0x3547_2e66]); // capfbc c_a2*_0
        assert_eq!(t([1.5, -0.5, 0.9, 0.5]), [0xb800_3e00, 0x3800_3b33]); // c_a2*_1
        assert_eq!(t([0.25, 0.75, 0.6, 0.67]), [0x3a00_3400, 0x395c_38cc]); // c_a2*_2
        assert_eq!(t([-0.1, 2.0, 0.4, 1.0]), [0x4000_ae66, 0x3c00_3666]); // c_a2*_3
        assert_eq!(t([0.1, 0.6, 0.9, 1.0]), [0x38cc_2e66, 0x3c00_3b33]); // capfmt
        assert!(super::ten_bit_clear_words([f32::NAN, 0.0, 0.0, 0.0]).is_err());
        assert!(super::ten_bit_clear_words([1e-6, 0.0, 0.0, 0.0]).is_err());
    }
}

// ---------------------------------------------------------------- the iOS pass as proven on the phone (pm2 / pm4)

/// Where a word of [`ios_pass`] comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IosOrigin {
    /// Built here by our rules (passes.rs / draws.rs).
    Ours,
    /// Program words handed in by the caller from our compiler (e.g. `isel::premul_over`'s write word).
    Compiler,
    /// Copied from the caller's input blocks (today: from captures, never in git; no encoding rule yet).
    Input,
}

/// One block of words to write at `va`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosBlock {
    pub va: u64,
    pub words: Vec<u32>,
    pub origin: IosOrigin,
    pub name: &'static str,
}

/// The 37 words pm4 still takes from captures: caller input (platform passes them, the repository has none).
#[derive(Clone, Debug)]
pub struct IosInputs {
    /// Clear (background) USC program, 12 words (pm4: capios ff1 at 0xe000249280).
    pub clear_prog: [u32; 12],
    /// Second-background USC program, 18 words (pm4: cap21 B_lin_32 at 0xe000249300).
    pub bg2_prog: [u32; 18],
    /// DOUT U USC program, 7 words (pm4: cap21 B_lin_32 at 0xe000249380).
    pub dout_u_prog: [u32; 7],
}

/// Allocator choices of the job the pass goes into (addresses and the words the pass ORs into): inputs.
#[derive(Clone, Copy, Debug)]
pub struct IosPlaces {
    pub pds_heap: u64,
    /// Clear values (term vector, constants + 0x1d0 in pm4) and the second DMA's word right after them.
    pub clear_values: u64,
    pub second_word: u64,
    /// The second DMA word as the draw layout wrote it (the term vector's emit word).
    pub second_word_base: u32,
    /// Background PDS data (its two DMAs, then the USC word).
    pub bg_data: u64,
    /// USC address >> 2 after the DMAs.
    pub usc_word: u32,
    pub clear_prog: u64,
    pub bg2_prog: u64,
    pub dout_u_prog: u64,
    /// Partial-render store program (USC).
    pub pr_usc: u64,
    /// 0xed entry word 2 and its value without the pass bits.
    pub ed: u64,
    pub ed_base: u32,
    /// The colour target's image state (0xf040011000 in the captri19 va layout); None where not known (pm4 base).
    pub target_state: Option<u64>,
}

impl IosPlaces {
    /// The places of the rawtex input pm2 / pm3 / pm4 ran in (ios3pm, PHONE-RUNS 2026-12-18 00:07-00:38).
    pub fn rawtex_pm4() -> IosPlaces {
        IosPlaces { pds_heap: 0xda_0000_0000, clear_values: 0x80_0039_71d0, second_word: 0x80_0039_71e0, second_word_base: 0x0400_3100,
            bg_data: 0xda_0002_0088 - 8, usc_word: 0x0009_24e0, clear_prog: 0xe0_0024_9280, bg2_prog: 0xe0_0024_9300,
            dout_u_prog: 0xe0_0024_9380, pr_usc: 0xe0_0024_9400, ed: 0xed_0000_0d18, ed_base: 0x1040_0601,
            target_state: None }
    }
}

/// One draw of the pass: its draw-state ISPA word (pipeline value without blend) and the compiler's program words.
#[derive(Clone, Debug)]
pub struct IosDraw {
    pub ispa_va: u64,
    pub ispa: u32,
    /// Premultiplied-over blend (ISPA bit 25, draws.rs HEADER_PIPE_BLEND) [meas pm1 fail / pm2 pass].
    pub blend: bool,
    /// (va, words) from our compiler, e.g. the write word of `isel::premul_over` (pm2: f4b22c6a at 0xe000249634).
    pub programs: Vec<(u64, Vec<u32>)>,
}

/// The iOS 3-target attachments: c0 BGRA8 clear+store, c1 RGBA16F and c2 R32F memoryless clear (to 0).
/// The iOS 2-attachment layout (variable_blur_clamp_downsample): c0 BGRA8 clear+store, c1 RGBA16F memoryless clear
/// [meas capdc1 t_2att_* 32x32/64x48/780x1740].
pub fn ios_two_attachments(clear_bgra8: u32) -> [Attachment; 2] {
    let a = ios_attachments(clear_bgra8);
    [a[0], a[1]]
}

pub fn ios_attachments(clear_bgra8: u32) -> [Attachment; 3] {
    let m = |format| Attachment { format, load: LoadOp::Clear, store: false, memoryless: true, clear: [0; 2] };
    [Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [clear_bgra8, 0] },
        m(AttFormat::Rgba16f), m(AttFormat::R32f)]
}

/// The pass shape proven by pm2/pm4 (1024/1024 on the phone): the iOS 3-target layout around BGRA8 c0, with the
/// draws' blend words. `spm`: the SPM buffer (None = [`pass_spm`] rule). Only 32x32 was run. Everything not marked
/// Input or Compiler in the result is ours; the vertex buffer, constants and texture state stay the job's own.
pub fn ios_pass(width: u32, height: u32, linear: bool, spm: Option<u64>, clear_bgra8: u32, draws: &[IosDraw],
    pl: &IosPlaces, inp: &IosInputs) -> Result<Vec<IosBlock>, Error> {
    ios_pass_load(width, height, linear, spm, clear_bgra8, draws, pl, inp, None)
}

/// c0 LOAD in the iOS pass: the words `build_load` writes (capst c_ld_*), as blocks. The reload program is vendor code
/// taken at run time; `state` = the colour target's image state words +0..+0x20 (copied to `target_state_va + 0x40`).
#[derive(Clone, Debug)]
pub struct IosLoad {
    pub reload: [u32; RELOAD_PROG_WORDS],
    pub target_state_va: u64,
    pub state: [u32; 8],
}

/// [`ios_pass`] with an optional c0 LOAD: c0 becomes a LOAD attachment, so the clear values start with the 04001100
/// marker in c0's place (then c1/c2's clear words) and the second DMA word gets | 4 [meas capmix2 h_ld3_* 32x32,
/// 64x48, 128x96: clear values 04001100 0 3c003404 0, next word 04001104; = clear_setup, cap19 B]. The 3D command is
/// not a block here: its +0x4c/+0x50 bit 6 follows `bit6_4c` (off for this layout: c1/c2 memoryless).
pub fn ios_pass_load(width: u32, height: u32, linear: bool, spm: Option<u64>, clear_bgra8: u32, draws: &[IosDraw],
    pl: &IosPlaces, inp: &IosInputs, load: Option<&IosLoad>) -> Result<Vec<IosBlock>, Error> {
    let mut a = ios_attachments(clear_bgra8);
    if load.is_some() {
        a[0].load = LoadOp::Load;
    }
    ios_pass_atts(width, height, linear, spm, &a, draws, pl, inp, load)
}

/// The iOS pass shapes: `atts` is the 3-target layout ([`ios_attachments`], c0 BGRA8 / RGBA8) or c0 alone (RGBA8 or
/// BGRA8, CLEAR, stored). c0 alone writes only the words measured equal on pm2 (one BGRA8 c0, 32x32, ran on the phone,
/// PHONE-RUNS 2026-12-18 00:07): tile mask, end-of-tile descriptor, clear values, bg DMA 1, second DMA word, 0xed
/// word, partial-render program (its SPM words are the job's); bg DMA 2 / USC word and the prbg code are left to the
/// job (no second DMA with one attachment). RGBA8 and BGRA8 give the same pass words (one tile word, store code
/// 0x0080 [meas]); the target's own format bits (3D +0xf8, FBC) stay the job's. c0 LOAD alone is `build_load`'s
/// shape (reload program at run time), refused here.
#[allow(clippy::too_many_arguments)]
pub fn ios_pass_atts(width: u32, height: u32, linear: bool, spm: Option<u64>, a: &[Attachment], draws: &[IosDraw],
    pl: &IosPlaces, inp: &IosInputs, load: Option<&IosLoad>) -> Result<Vec<IosBlock>, Error> {
    if a.first().map(|c| c.format) == Some(AttFormat::Bgra8Srgb) {
        // [meas capfmt81]: c0 alone, CLEAR, stored, optimal 32x32 only; the image state +0x10 bit 4 is ours.
        if a.len() != 1 || a[0].load != LoadOp::Clear || !a[0].store || a[0].memoryless || load.is_some() {
            return Err(refuse("iOS pass c0 BGRA8_sRGB: only alone, CLEAR, stored is measured (capfmt81); MSAA/resolve, LOAD, DONT_CARE, more attachments not"));
        }
        if linear || (width, height) != (32, 32) {
            // The linear words are known (build_with_pass, SRGB_SIZES), but one of them is in the 3D command, which is the job's own here.
            return Err(refuse("iOS pass c0 BGRA8_sRGB: only optimal 32x32 captured (capfmt81); a linear one also needs 3D +0xf8 bit 5 (capshare1), which this pass does not write"));
        }
        let Some(ts) = pl.target_state else {
            return Err(refuse("iOS pass c0 BGRA8_sRGB: the target image state place is unknown (needed for +0x10 = 0x110)"));
        };
        let mut v = ios_pass_one(width, height, linear, spm, a, draws, pl)?;
        v.push(IosBlock { va: ts + 0x10, words: vec![SRGB_IMAGE_STATE_10], origin: IosOrigin::Ours, name: "image state +0x10 (sRGB bit 4)" });
        return Ok(v);
    }
    let c0_ok = matches!(a.first().map(|c| c.format), Some(AttFormat::Bgra8 | AttFormat::Rgba8)) && a[0].store && !a[0].memoryless;
    let three = a.len() == 3 && a[1..] == ios_attachments(0)[1..];
    let c1 = ios_two_attachments(0)[1];
    let two = a.len() == 2 && (a[1].format, a[1].load, a[1].store, a[1].memoryless) == (c1.format, c1.load, c1.store, c1.memoryless);
    if !c0_ok || !(three || two || a.len() == 1) {
        return Err(refuse("iOS pass: c0 RGBA8/BGRA8 stored, alone, with c1 RGBA16F memoryless, or with the c1 RGBA16F / c2 R32F memoryless layout"));
    }
    if a.len() > 1 && a[0].load == LoadOp::DontCare {
        return Err(refuse("iOS pass: c0 DONT_CARE with more attachments (capdc1 measured c0 DONT_CARE alone only)"));
    }
    if two && a[0].load != LoadOp::Clear {
        return Err(refuse("iOS pass with 2 attachments: only c0 CLEAR is measured (capdc1 t_2att)"));
    }
    if (load.is_some()) != (a[0].load == LoadOp::Load) {
        return Err(refuse("iOS pass: c0 LOAD needs the reload inputs (and only with them)"));
    }
    // Only the partial-render program changes with the size (pr_program / spm_words); the other words we build were
    // the same at 32, 64, 128, 100x36 (cap19, cap21 pass chains, 0 wrong). Sizes whose SPM words need unmeasured
    // bits are refused there.
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(Error::Size { width, height });
    }
    if a.len() == 1 {
        if a[0].load == LoadOp::Load {
            return Err(refuse("iOS pass with c0 alone: LOAD is build_load's shape (passes::build_load)"));
        }
        return ios_pass_one(width, height, linear, spm, a, draws, pl);
    }
    let cs = clear_setup(a)?;
    let (n, d2) = (cs.clear_words.unwrap_or(0), cs.dma2_dest.unwrap_or(0));
    let spm = spm.unwrap_or_else(|| pass_spm(a, width, height, linear));
    let heap = pl.pds_heap;
    let code = prbg_code(a)?.ok_or_else(|| refuse("iOS pass without a second DMA"))?;
    use IosOrigin::*;
    let b = |va, words: Vec<u32>, origin, name| IosBlock { va, words, origin, name };
    let mut v = vec![
        b(heap + crate::fixed::P_BG_DESC as u64 + 4, vec![tile_mask_word(a)?], Ours, "bg USC start: tile mask"),
        b(heap + crate::fixed::P_EOT_DESC as u64 + 4, vec![eot_desc_word(a)?], Ours, "prbg USC start descriptor"),
        b(heap + crate::fixed::P_EOT_CODE as u64, code.to_vec(), Ours, "prbg DMA + USC start code"),
        b(pl.clear_values, cs.clear_values.words.clone(), Ours, "clear values"),
        b(pl.bg_data + 8, vec![0x9000_0000 | n], Ours, "bg DMA 1: clear words"),
        b(pl.bg_data + 0x18, vec![0x9000_0001 | d2 << 12, 0, pl.usc_word], Ours, "bg DMA 2 + USC word"),
        b(pl.second_word, vec![second_dma_word(pl.second_word_base, a)], Ours, "second DMA word"),
        b(pl.pr_usc, pr_program(a, width, height, spm)?.words, Ours, "partial-render store program"),
        b(pl.clear_prog, inp.clear_prog.to_vec(), Input, "clear program"),
        b(pl.bg2_prog, inp.bg2_prog.to_vec(), Input, "second-background program"),
        b(pl.dout_u_prog, inp.dout_u_prog.to_vec(), Input, "DOUT U program"),
    ];
    // 0xed word 2: bit 27 with the 3-target layout; with 2 attachments the job's word stays (capdc1 t_2att: 10000101,
    // no bit 27; the bit is not natt alone, see ed_word2).
    if three {
        v.push(b(pl.ed, vec![ed_word2(pl.ed_base, a)], Ours, "0xed entry word 2"));
    }
    for d in draws {
        v.push(b(d.ispa_va, vec![d.ispa | (d.blend as u32) << 25], Ours, "draw ISPA (bit 25 blend)"));
        for (va, w) in &d.programs {
            v.push(b(*va, w.clone(), Compiler, "draw program words"));
        }
    }
    if let Some(l) = load {
        // Marker and | 4 come from clear_setup / second_dma_word above; as build_load: target state copied to + 0x40
        // (+0x20/+0x24 fixed), the reload program at U_BG [meas capst c_ld].
        let mut st = l.state.to_vec();
        st.extend_from_slice(&crate::fixed::TARGET_STATE_20);
        v.push(b(l.target_state_va + 0x40, st, Ours, "second target image state"));
        v.push(b(crate::fixed::U_BG, l.reload.to_vec(), Input, "reload program"));
    }
    Ok(v)
}

/// [`ios_pass_atts`] with c0 alone (CLEAR, stored, RGBA8 / BGRA8): the blocks pm2 confirms (see there).
#[allow(clippy::too_many_arguments)]
fn ios_pass_one(width: u32, height: u32, linear: bool, spm: Option<u64>, a: &[Attachment], draws: &[IosDraw], pl: &IosPlaces)
    -> Result<Vec<IosBlock>, Error> {
    if a[0].load == LoadOp::DontCare {
        // [meas capdc1 d_dc_{rgba8,bgra8}_* 6/6]: the vendor leaves out the clear program, its PDS slot and the clear
        // DMA (the layout moves up one slot: relocation only). Ours: the tile mask (as CLEAR, 00010002), the prbg
        // descriptor word 0 (no live attachment; also cap10 l02), the partial-render program (= c_clr's), 0xed word.
        let spm = spm.unwrap_or_else(|| pass_spm(a, width, height, linear));
        let b = |va, words: Vec<u32>, name| IosBlock { va, words, origin: IosOrigin::Ours, name };
        let mut v = vec![
            b(pl.pds_heap + crate::fixed::P_BG_DESC as u64 + 4, vec![tile_mask_word(a)?], "bg USC start: tile mask"),
            b(pl.pds_heap + crate::fixed::P_EOT_DESC as u64 + 4, vec![0], "prbg USC start descriptor (none)"),
            b(pl.pr_usc, pr_program(a, width, height, spm)?.words, "partial-render store program"),
            b(pl.ed, vec![ed_word2(pl.ed_base, a)], "0xed entry word 2"),
        ];
        for d in draws {
            v.push(b(d.ispa_va, vec![d.ispa | (d.blend as u32) << 25], "draw ISPA (bit 25 blend)"));
            for (va, w) in &d.programs {
                v.push(IosBlock { va: *va, words: w.clone(), origin: IosOrigin::Compiler, name: "draw program words" });
            }
        }
        return Ok(v);
    }
    let cs = clear_setup(a)?;
    let n = cs.clear_words.unwrap_or(0);
    let spm = spm.unwrap_or_else(|| pass_spm(a, width, height, linear));
    let b = |va, words: Vec<u32>, name| IosBlock { va, words, origin: IosOrigin::Ours, name };
    let mut v = vec![
        b(pl.pds_heap + crate::fixed::P_BG_DESC as u64 + 4, vec![tile_mask_word(a)?], "bg USC start: tile mask"),
        b(pl.pds_heap + crate::fixed::P_EOT_DESC as u64 + 4, vec![eot_desc_word(a)?], "prbg USC start descriptor"),
        b(pl.clear_values, cs.clear_values.words.clone(), "clear values"),
        b(pl.bg_data + 8, vec![0x9000_0000 | n], "bg DMA 1: clear words"),
        b(pl.second_word, vec![second_dma_word(pl.second_word_base, a)], "second DMA word"),
        b(pl.pr_usc, pr_program(a, width, height, spm)?.words, "partial-render store program"),
        b(pl.ed, vec![ed_word2(pl.ed_base, a)], "0xed entry word 2"),
    ];
    for d in draws {
        v.push(b(d.ispa_va, vec![d.ispa | (d.blend as u32) << 25], "draw ISPA (bit 25 blend)"));
        for (va, w) in &d.programs {
            v.push(IosBlock { va: *va, words: w.clone(), origin: IosOrigin::Compiler, name: "draw program words" });
        }
    }
    Ok(v)
}
