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
}

impl AttFormat {
    /// 32-bit words per pixel in the tile [meas: clear DMA counts].
    pub fn words(self) -> u32 {
        if self == AttFormat::Rgba16f { 2 } else { 1 }
    }
    /// Format code in the store group's word B (high half at offset 0) [fit cap10/cap14].
    fn store_code(self) -> u32 {
        match self {
            AttFormat::Rgba8 | AttFormat::Bgra8 => 0x0080,
            AttFormat::Rgba16f => 0x0400,
            AttFormat::R32f => 0x6420,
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
    let lay = tile_layout(atts)?;
    let mut b = Block::new("end-of-tile program", 0);
    let push = |b: &mut Block, v: u32, k: Kind, n: &'static str| {
        b.words.push(v);
        b.src.push(Some(crate::Src { kind: k, name: n }));
    };
    if lay.words > 4 {
        if atts.len() == 3 && atts.iter().all(|a| a.format == AttFormat::Rgba16f) {
            return Err(refuse("three RGBA16F attachments (6-word tile; end-of-tile differs from the wide form)"));
        }
        let Some(w) = wide else {
            return Err(refuse("tile above 4 words per pixel: needs the caller's wide end-of-tile program"));
        };
        for &v in w {
            push(&mut b, v, Input, "wide end-of-tile program (caller's code)");
        }
        return Ok(b);
    }
    let st: Vec<usize> = (0..atts.len()).filter(|&i| atts[i].stored()).collect();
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
        let bw = a.format.store_code() | (off & 1) << 6 | (off >> 1 & 1) << 4;
        let d = [0x0, 0x2, 0x8][k] | if one { 0x4 } else { 0 };
        push(&mut b, 0x0000_019c, Measured, "store group word 0");
        push(&mut b, 0x8000_0400 | [0, 4, 2][i], Fit, "store group A: slot");
        push(&mut b, bw << 16 | 0x019c, Fit, "store group B: format code and offset bits");
        push(&mut b, if a.format == AttFormat::R32f { 0x8000_4428 } else { 0x8000_4420 }, Fit, "store group C: R32F or not");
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
    /// The clear values the first DMA reads, slot order [guess: order not checked by a capture].
    pub clear_values: Block,
}

pub fn clear_setup(atts: &[Attachment]) -> Result<ClearSetup, Error> {
    let lay = tile_layout(atts)?;
    let live: Vec<&Attachment> = atts.iter().filter(|a| a.load != LoadOp::DontCare).collect();
    let cw: u32 = live.iter().filter(|a| a.load == LoadOp::Clear).map(|a| a.format.words()).sum::<u32>()
        + if live.iter().any(|a| a.load == LoadOp::Load) { 1 } else { 0 };
    let reload = if atts[0].format == AttFormat::R32f && atts.len() > 1 && lay.words <= 4 { 0 } else { live.len().max(1) as u32 };
    let mut v = Block::new("clear values", 0);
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
