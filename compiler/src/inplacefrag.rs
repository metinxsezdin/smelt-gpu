//! Two of iOS's fragment functions that read the picture in place (`fixed_frag_lph_cph` with the constants of pipelines 4d2ac5 and 3f294e, 2.68 and 1.71 % of run1's binds), for draws that leave
//! their gamma tables off: [`crate::lower::lower_when`] gives the functions with that condition, and nobody may use these programs without it.
//!
//! - The copy: colour 0, scaled twice, into colour 1.
//! - The shape: colour 0 over colour 1 by the coverage of a rounded rectangle, both scaled, scaled again, into colour 0.
//!
//! The programs are what the vendor makes of our own shaders (`capkeep`, `cp_k1` and `rr_k1`), built here group by group, with the constants in the registers our draws put them and
//! nothing else changed: calculations from named fields; the marks, single reads and writes as captured words; what unpacks the tile's colours from files outside of git, without which both are refused. By `pvr/tools/learn/symrun.py` the shape's coverage and four channels, and the copy's three colours, are the live programs' expressions with every rounding
//! (pvr/SOLVER-NOTES.md, 2026-12-24). The picture package `inplace` drew both beside iOS's own live programs: the same picture byte for byte, the copy's alpha to 8 bits.

use crate::ir::Func;
use crate::captured;
use crate::isel::{tile_read_word, BlockWord, ColourState};
use crate::matrixfrag::{g, mark, From, Group, Kind::*, I, K, NONE, R, S};
use crate::varying::{Issue, PixelProgram, Shade, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("in-place-fragment: {}", s.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    G(Group),
    /// The start: two components without perspective.
    Start,
    /// 1 / x and 1 / sqrt(x) (bit 17): result register in bits 7, 8, 16, 20, source in 9, 13, 19, 22; `waits`: the scheduling bits, as captured (10, 12, 14, 15, 24).
    Reciprocal { to: u8, from: u8, waits: u32 },
    InverseRoot { to: u8, from: u8, waits: u32 },
    Tile,
    /// The copy's reads of colour 0, at the tile's word 2: red, green and blue as f32 in registers 0 to 2, alpha as a half in the upper part of the value handed on in place 1. The read word is decoded;
    /// the two groups behind it, which unpack, are not: they come out of a file ([`crate::captured`]) and are not in this repository.
    CopyReads,
    /// The shape's: colour 1, at words 0 and 1, as halves in registers 4 and 5; behind the first product colour 0 as f32 in registers 0 to 3, unpacked by a group out of a file as well.
    ShapeReadsBelow,
    ShapeReadsAbove,
    /// Colour 1 of four halves in registers 0 and 1; colour 0 of four halves in registers 1 and 2.
    WriteColour1,
    WriteColour0,
    End,
}
use Item::*;

impl Item {
    fn words(&self) -> Result<Vec<u32>, Error> {
        let unary = |to: u8, from: u8, w: u32| {
            if to > 15 || from > 15 || w & !0x0100_d400 != 0 { return Err(Error::Encode(format!("{self:?}"))) }
            let put = |n: u8, l: [u32; 4]| l.iter().enumerate().fold(0, |a, (i, b)| a | ((n >> i & 1) as u32) << b);
            Ok(vec![1 << 31 | 0x1a | w | put(to, [7, 8, 16, 20]) | put(from, [9, 13, 19, 22])])
        };
        let read = |word: u32, behind: &str| -> Result<Vec<u32>, Error> { Ok([vec![word], captured::get(behind)?].concat()) };
        Ok(match *self {
            G(g) => return g.words(),
            Reciprocal { to, from, waits } => return unary(to, from, waits),
            InverseRoot { to, from, waits } => return unary(to, from, waits).map(|w| vec![w[0] | 1 << 17]),
            Start => vec![0xa000_124c],
            Tile => vec![0x8001_01dc],
            CopyReads => read(tile_read_word(2, 1, 0)?, "copy-unpack")?,
            ShapeReadsBelow => vec![0x802c_24ec],
            // the second read of a program: bit 16 beside the first one's word [as captured]
            ShapeReadsAbove => read(tile_read_word(2, 1, 0)? | 1 << 16, "shape-unpack")?,
            WriteColour1 => vec![0x8053_62ea],
            WriteColour0 => vec![0x8157_60ea],
            End => vec![0x8000_031c],
        })
    }
}

/// Where the constants of the copy stand in shared registers, as f32: the halves at 144 and 148 of buffer 1. Ours as captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyPlaces {
    first: u8,
    second: u8,
}
pub const COPY: CopyPlaces = CopyPlaces { first: 0, second: 1 };

fn copy(at: &CopyPlaces) -> Vec<Item> {
    vec![
        Tile,
        CopyReads,
        // each product a half, twice
        G(g(Mul, S(at.first), R(0), NONE, I(0).lo())),
        G(g(Mul, S(at.first), R(1), NONE, I(0).hi())),
        G(g(Mul, S(at.second), I(0).lo(), NONE, R(0).lo())),
        G(g(Mul, S(at.second), I(0).hi(), NONE, R(0).hi())),
        G(g(Mul, S(at.first), R(2), NONE, I(0).lo())),
        G(g(Mul, S(at.second), I(0).lo(), NONE, I(1).lo())),
        // blue, and alpha beside it
        G(g(Move, NONE, NONE, I(1), R(1)).bits(&[23, 41])),
        WriteColour1,
        End,
    ]
}

/// Where the constants of the shape stand in shared registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapePlaces {
    /// As f32 the halves of buffer 1: at 150 for colour 0, at 146 for colour 1, at 148 for the result.
    above: u8,
    below: u8,
    out: u8,
    /// The floats at 0 and 4: the corner's kind where y is the larger, and where x is.
    tall: u8,
    wide: u8,
    /// The four floats from 192 on: the place is held between the first two and the last two.
    bounds: u8,
    /// [`NUMBERS`].
    numbers: u8,
}
/// As the vendor put them for our shader (capkeep), and as our draws do.
pub const CAPTURED: ShapePlaces = ShapePlaces { above: 0, below: 1, out: 2, tall: 6, wide: 7, bounds: 20, numbers: 26 };
pub const SHAPE: ShapePlaces = ShapePlaces { above: 0, below: 1, out: 2, tall: 3, wide: 4, bounds: 5, numbers: 9 };
/// iOS's rounded corner: how the place is stretched for the corner's own circle, the polynomial of the smaller over the larger distance, and the circle's scale and offset.
const NUMBERS: [u32; 9] = [0x3fc3_ab4b, 0xbf07_5697, 0x3f6d_11e0, 0x4049_fc11, 0x3f27_7765, 0x3eb1_1136, 0xc069_09c0, 0x3fa2_4ecf, 0x3e89_7ce5];

fn shape(at: &ShapePlaces) -> Vec<Item> {
    let [stretch, shift, c4, c3, scale, offset, c2, c1, c0] = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|i| at.numbers + i);
    let [x0, y0, x1, y1] = [0, 1, 2, 3].map(|i| at.bounds + i);
    vec![
        Start,
        // the place, held in its bounds: x in I0, y in register 0; the larger of the two
        G(g(Max, S(x0), NONE, R(0), I(0))),
        G(g(Min, S(x1), NONE, I(0), I(0))),
        G(g(Max, S(y0), NONE, R(1), I(1))),
        G(g(Min, S(y1), NONE, I(1), R(0)).hand(From::D, 1)),
        G(g(Max, R(0).abs(), NONE, I(0).abs(), R(3)).bits(&[23])),
        Reciprocal { to: 2, from: 3, waits: 0x1400 },
        // its length, and that of the stretched place
        G(g(Mul, I(1).abs(), R(0).abs(), NONE, R(1))),
        G(g(Fma, I(0).abs(), I(0).abs(), R(1), R(1)).bits(&[23, 41])),
        InverseRoot { to: 4, from: 1, waits: 0xd000 },
        G(g(Fma, S(stretch), I(0).abs(), S(shift), I(1))),
        G(g(Fma, S(stretch), R(0).abs(), S(shift), R(5))),
        G(g(Max, K(0), NONE, I(1), I(1)).bits(&[69])),
        Reciprocal { to: 4, from: 4, waits: 0x4000 },
        G(g(Max, K(0), NONE, R(5), R(1))),
        G(g(Mul, R(1), R(1), NONE, R(1))),
        G(g(Fma, I(1), I(1), R(1), R(1)).bits(&[23])),
        InverseRoot { to: 5, from: 1, waits: 0x1400 },
        // the smaller over the larger distance, 0 where both are, and its polynomial
        G(g(Min, R(0).abs(), NONE, I(0).abs(), I(1))),
        G(g(Mul, R(2), I(1), NONE, I(1)).sat().bits(&[23, 41])),
        G(g(Equal, R(3), NONE, K(0), NONE).bits(&[68])),
        Reciprocal { to: 2, from: 5, waits: 0xd000 },
        G(g(Select, I(1), NONE, K(0), I(1))),
        G(g(Fma, -S(c4), I(1), S(c3), R(1))),
        G(g(Fma, R(1), I(1), S(c2), R(1))),
        G(g(Fma, R(1), I(1), S(c1), R(1))),
        G(g(Fma, R(1), I(1), S(c0), R(1))),
        G(g(Mul, I(1), I(1), NONE, I(1))),
        G(g(Fma, -R(1), I(1), K(1), R(1)).bits(&[23])),
        Reciprocal { to: 1, from: 1, waits: 0x4400 },
        G(g(Add, K(1), NONE, R(4), I(1)).bits(&[23, 41])),
        // between the two outlines, by the side that is larger
        G(g(Greater, R(0).abs(), NONE, I(0).abs(), NONE).bits(&[69])),
        G(g(Fma, S(scale), R(2), S(offset), R(0)).bits(&[65])),
        G(g(Add, -R(1), NONE, I(1), I(0))),
        G(g(Add, -I(0), NONE, R(0), R(0))),
        G(g(Select, S(at.wide), NONE, S(at.tall), R(1))),
        G(g(Fma, R(1), R(0), I(0), I(0))),
        // the distance over how much it changes from pixel to pixel: the coverage, in I0 to the end
        G(g(Add, K(58), NONE, I(0), I(0))),
        G(g(Add, K(1), NONE, I(0), R(0))),
        G(g(Dx, R(0), NONE, NONE, I(1))),
        G(g(Dy, R(0), NONE, NONE, R(0))),
        G(g(Add, R(0).abs(), NONE, I(1).abs(), I(1))),
        G(g(Max, K(38), NONE, I(1), R(0)).bits(&[23])),
        Reciprocal { to: 0, from: 0, waits: 0x0100_1400 },
        G(g(Fma, -R(0), I(0), K(42), I(0)).sat().bits(&[23])),
        // colour 1, each product a half; colour 0, whole
        Tile,
        ShapeReadsBelow,
        G(g(Mul, S(at.below), R(4).lo(), NONE, R(6).lo()).hand(From::A, 1)),
        ShapeReadsAbove,
        G(g(Mul, I(1), R(4).hi(), NONE, R(6).hi())),
        G(g(Mul, I(1), R(5).lo(), NONE, R(4).lo()).bits(&[68])),
        G(g(Mul, S(at.above), R(0), NONE, I(1))),
        G(g(Mul, S(at.above), R(1), NONE, R(1))),
        // from the one to the other by the coverage, and scaled into halves
        G(g(Add, -R(6).lo(), NONE, I(1), R(0))),
        G(g(Fma, R(0), I(0), R(6).lo(), R(7))),
        G(g(Add, -R(6).hi(), NONE, R(1), R(0))),
        G(g(Fma, R(0), I(0), R(6).hi(), R(6))),
        G(g(Mul, S(at.above), R(2), NONE, I(1))),
        G(g(Add, -R(4).lo(), NONE, I(1), R(1))),
        G(g(Fma, R(1), I(0), R(4).lo(), I(1))),
        G(g(Add, -R(5).hi(), NONE, R(3), R(0))),
        G(g(Mul, S(at.out), I(1), NONE, R(2).lo()).hand(From::A, 1)),
        G(g(Fma, I(0), R(0), R(5).hi(), R(2).hi())),
        G(g(Mul, I(1), R(7), NONE, R(1).lo())),
        G(g(Mul, I(1), R(6), NONE, R(1).hi()).bits(&[23, 41])),
        WriteColour0,
        End,
    ]
}

fn words(l: &[Item]) -> Result<Vec<u32>, Error> {
    let mut w = Vec::new();
    for i in l { w.extend(i.words()?) }
    Ok(w)
}
pub fn copy_program(at: &CopyPlaces) -> Result<Vec<u32>, Error> {
    words(&copy(at))
}
pub fn shape_program(at: &ShapePlaces) -> Result<Vec<u32>, Error> {
    words(&shape(at))
}

/// The two functions, by [`mark`] of what `lower_when` and `passes::optimise` make of them.
const COPY_FUNCTION: u64 = 0x6816_d291_9e5b_ed15;
const SHAPE_FUNCTION: u64 = 0x70c3_cdcf_0db1_d16d;

/// Whether each colour is iOS's, where it puts it, without blending, and with this write mask.
fn state(targets: &[(u32, ColourState)], masks: [u8; 3]) -> Result<(), Error> {
    if targets.iter().map(|t| (t.0, t.1.format, t.1.tile_word)).ne([(0, "BGRA8Unorm", 2), (1, "RGBA16Float", 0), (2, "R32Float", 3)]) { return Err(no("other colours than iOS's three")) }
    if targets.iter().zip(masks).any(|(t, m)| t.1.write_mask != m || m != 0 && t.1.blend.is_some()) { return Err(no("another state of the colours")) }
    Ok(())
}

/// The program of `f`, an optimised scalar function out of `lower_when`, if it is one of the two in its state. Its constants are one block from register 0 on. Both read the picture in place: what is
/// below them must be the picture, no mark. The conditions that came with `f` stay with the caller.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<PixelProgram, Error> {
    let half = |byte| BlockWord::HalfToF32 { binding: 1, byte };
    let float = |byte| BlockWord::F32 { binding: 1, byte };
    match mark(f) {
        COPY_FUNCTION => {
            state(targets, [0, 15, 0])?;
            Ok(PixelProgram { words: copy_program(&COPY)?, doutu_hi: 4, state: State { issues: vec![], st14_bit31: false }, uniform: None, block: vec![half(144), half(148)], block_reg: 0 })
        }
        SHAPE_FUNCTION => {
            state(targets, [15, 0, 0])?;
            let issues = vec![Issue { dest: 0, offset: 0, comps: 2, shade: Shade::Gouraud, perspective: false, last: true }];
            let mut block = vec![half(150), half(146), half(148), float(0), float(4), float(192), float(196), float(200), float(204)];
            block.extend(NUMBERS.map(BlockWord::Bits));
            Ok(PixelProgram { words: shape_program(&SHAPE)?, doutu_hi: 8, state: State { issues, st14_bit31: true }, uniform: None, block, block_reg: 0 })
        }
        _ => Err(no("neither the copy nor the shape")),
    }
}
