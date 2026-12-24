//! iOS's four rims of light (`fixed_frag_lph_cph` with the constants of pipelines b20a27 and 80d4bb, 1.46 and 1.47 % of run1's binds): along the edge of a box, and along iOS's rounded corner, over the picture below.
//!
//! Each program is what the vendor makes of our own shader (caprims3 `b_s` and `c_s`), whole, out of a file ([`crate::captured`]), with its constants in other registers and the matrix as the halves that iOS's buffer
//! has. By the frozen reader of caprims3 and once more behind this packing (`pvr/sh/rimpack.py`) all four channels are the live programs' expressions, every rounding, **for draws whose constants are as in all 4,366 recorded
//! ones**: [`conditions`], which come with the program and which nobody may leave out.
//!
//! **And the discard is left out.** iOS's programs discard a pixel where the rims add up to under .0001. There the picture stays, and these programs write it again, multiplied by the scales at 150 and 148. With
//! 1.0859375 and 0.92138671875 every 8-bit value comes back (SOLVER-NOTES: 256 of 256, and none of 9.4 million cases with a rim under .0001 changes one); so the two scales and the limit are conditions as well.
//!
//! What is worked out once a draw is `Made`, a reciprocal exactly rounded: the GPU's own may differ in the last bit. **No picture has shown these programs yet.**

use crate::blurfrag::{A, B};
use crate::captured;
use crate::ir::Func;
use crate::isel::{BlockWord, ColourState, Made};
use crate::lower::Condition;
use crate::matrixfrag::mark;
use crate::varying::{Issue, PixelProgram, Shade, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("rims: {}", s.into()))
}

/// Which part of a shared register an operand reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    Low,
    High,
}
use Part::*;

/// A constant that the captured program reads: its group, the operand, the captured register, ours, and the part read of it.
pub type Read = (usize, char, u8, u8, Part);

/// iOS's buffer of constants.
const BUFFER: u32 = 1;
const fn half(byte: u32) -> BlockWord { BlockWord::HalfToF32 { binding: BUFFER, byte } }
const fn word(byte: u32) -> BlockWord { BlockWord::F32 { binding: BUFFER, byte } }
const fn made(made: Made) -> BlockWord { BlockWord::Made { binding: BUFFER, made } }

/// Both tables by `pvr/sh/rimpack.py`, out of the captures and the reader's map of places. What a condition holds to one value stands with the shader's own numbers.
/// The box: 24 a draw, 10 of the matrix as they are, 6 that never change.
#[rustfmt::skip]
const BOX_BLOCK: [BlockWord; 40] = [
    half(210), made(Made::OverRest(210)), half(220), made(Made::OverRest(220)), half(232), made(Made::Over(232)), half(234), made(Made::OverRest(234)), half(238), made(Made::Over(238)),
    half(240), made(Made::OverRest(240)), half(236), made(Made::OneMore(236)), half(242), made(Made::OneMore(242)), half(254), half(262), word(0), word(4), word(16), word(20), word(24),
    word(28), word(96), word(100), word(104), word(108), word(112), word(116), word(120), word(124), word(128), word(132), BlockWord::Bits(0x3f8b0000), BlockWord::Bits(0x3f400000),
    BlockWord::Bits(0x3f800000), BlockWord::Bits(0x3f6be000), BlockWord::Bits(0x38d1c000), BlockWord::Bits(0xbf400000),
];
#[rustfmt::skip]
const BOX_READS: [Read; 63] = [
    (1, 'A', 47, 18, Whole), (2, 'A', 48, 19, Whole), (22, 'A', 9, 5, Whole), (26, 'A', 52, 21, Whole), (27, 'A', 51, 20, Whole), (28, 'A', 54, 23, Whole), (29, 'A', 53, 22, Whole),
    (33, 'A', 8, 4, Whole), (37, 'A', 10, 6, Whole), (38, 'A', 11, 7, Whole), (40, 'A', 16, 12, Whole), (40, 'C', 17, 13, Whole), (41, 'A', 100, 38, Whole), (43, 'A', 13, 9, Whole),
    (45, 'A', 12, 8, Whole), (48, 'A', 14, 10, Whole), (49, 'A', 15, 11, Whole), (51, 'A', 18, 14, Whole), (51, 'C', 19, 15, Whole), (52, 'A', 100, 38, Whole), (58, 'A', 1, 35, Whole),
    (60, 'A', 2, 36, Whole), (63, 'A', 3, 0, Whole), (64, 'A', 4, 1, Whole), (66, 'A', 5, 36, Whole), (69, 'A', 6, 2, Whole), (70, 'A', 7, 3, Whole), (76, 'A', 21, 17, Whole),
    (77, 'A', 20, 16, Whole), (78, 'A', 38, 34, Whole), (82, 'A', 100, 38, Whole), (84, 'A', 0, 34, Whole), (85, 'A', 0, 34, Whole), (88, 'A', 22, 24, Low), (89, 'A', 23, 24, High),
    (90, 'A', 24, 25, Low), (91, 'A', 25, 25, High), (93, 'A', 26, 26, Low), (94, 'A', 27, 26, High), (95, 'A', 28, 27, Low), (96, 'A', 29, 27, High), (98, 'A', 30, 28, Low),
    (100, 'A', 31, 28, High), (102, 'A', 32, 29, Low), (104, 'A', 33, 29, High), (106, 'A', 34, 30, Low), (107, 'A', 35, 30, High), (108, 'A', 36, 31, Low), (109, 'A', 37, 31, High),
    (110, 'C', 40, 32, Low), (111, 'C', 42, 32, High), (112, 'C', 41, 33, Low), (113, 'C', 43, 33, High), (122, 'A', 100, 38, Whole), (127, 'A', 101, 39, Whole), (128, 'C', 38, 34, Whole),
    (129, 'A', 101, 39, Whole), (130, 'C', 38, 34, Whole), (131, 'A', 101, 39, Whole), (132, 'C', 38, 34, Whole), (139, 'A', 39, 37, Whole), (143, 'A', 39, 37, Whole),
    (144, 'A', 39, 37, Whole),
];

/// The corner: 29 a draw, 10 of the matrix as they are, 15 that never change.
#[rustfmt::skip]
const CORNER_BLOCK: [BlockWord; 54] = [
    made(Made::CornerReach(32)), made(Made::CornerInset(32)), made(Made::OverCornerReach(32)), half(210), made(Made::OverRest(210)), half(220), made(Made::OverRest(220)), half(232),
    made(Made::Over(232)), half(234), made(Made::OverRest(234)), half(238), made(Made::Over(238)), half(240), made(Made::OverRest(240)), half(236), made(Made::OneMore(236)), half(242),
    made(Made::OneMore(242)), half(254), half(262), word(0), word(4), word(16), word(20), word(24), word(28), word(32), word(36), word(96), word(100), word(104), word(108), word(112),
    word(116), word(120), word(124), word(128), word(132), BlockWord::Bits(0x3f8b0000), BlockWord::Bits(0x3f400000), BlockWord::Bits(0x3f800000), BlockWord::Bits(0x3f6be000),
    BlockWord::Bits(0x3fc3ab4b), BlockWord::Bits(0xbf075697), BlockWord::Bits(0x3f6d11e0), BlockWord::Bits(0x4049fc11), BlockWord::Bits(0x3f277765), BlockWord::Bits(0x3eb11136),
    BlockWord::Bits(0x38d1c000), BlockWord::Bits(0xc06909c0), BlockWord::Bits(0x3fa24ecf), BlockWord::Bits(0x3e897ce5), BlockWord::Bits(0xbf400000),
];
#[rustfmt::skip]
const CORNER_READS: [Read; 83] = [
    (1, 'A', 50, 21, Whole), (2, 'A', 51, 22, Whole), (3, 'C', 2, 1, Whole), (4, 'C', 2, 1, Whole), (10, 'C', 1, 0, Whole), (11, 'A', 3, 2, Whole), (12, 'C', 1, 0, Whole),
    (13, 'A', 3, 2, Whole), (21, 'A', 118, 43, Whole), (21, 'C', 119, 44, Whole), (22, 'A', 118, 43, Whole), (22, 'C', 119, 44, Whole), (37, 'A', 120, 45, Whole), (37, 'C', 121, 46, Whole),
    (38, 'C', 125, 50, Whole), (39, 'C', 126, 51, Whole), (40, 'C', 127, 52, Whole), (66, 'A', 55, 24, Whole), (67, 'A', 54, 23, Whole), (68, 'A', 57, 26, Whole), (69, 'A', 56, 25, Whole),
    (74, 'A', 122, 47, Whole), (74, 'C', 123, 48, Whole), (76, 'A', 58, 27, Whole), (78, 'A', 59, 28, Whole), (84, 'B', 1, 0, Whole), (92, 'A', 12, 8, Whole), (93, 'A', 11, 7, Whole),
    (98, 'A', 13, 9, Whole), (99, 'A', 14, 10, Whole), (101, 'A', 19, 15, Whole), (101, 'C', 20, 16, Whole), (102, 'A', 124, 49, Whole), (104, 'A', 16, 12, Whole), (106, 'A', 15, 11, Whole),
    (109, 'A', 17, 13, Whole), (110, 'A', 18, 14, Whole), (112, 'A', 21, 17, Whole), (112, 'C', 22, 18, Whole), (113, 'A', 124, 49, Whole), (119, 'A', 4, 40, Whole), (121, 'A', 5, 41, Whole),
    (124, 'A', 6, 3, Whole), (125, 'A', 7, 4, Whole), (127, 'A', 8, 41, Whole), (130, 'A', 9, 5, Whole), (131, 'A', 10, 6, Whole), (137, 'A', 24, 20, Whole), (138, 'A', 23, 19, Whole),
    (139, 'A', 41, 39, Whole), (143, 'A', 124, 49, Whole), (145, 'A', 0, 39, Whole), (146, 'A', 0, 39, Whole), (149, 'A', 25, 29, Low), (150, 'A', 26, 29, High), (151, 'A', 27, 30, Low),
    (152, 'A', 28, 30, High), (154, 'A', 29, 31, Low), (155, 'A', 30, 31, High), (156, 'A', 31, 32, Low), (157, 'A', 32, 32, High), (159, 'A', 33, 33, Low), (161, 'A', 34, 33, High),
    (163, 'A', 35, 34, Low), (165, 'A', 36, 34, High), (167, 'A', 37, 35, Low), (168, 'A', 38, 35, High), (169, 'A', 39, 36, Low), (170, 'A', 40, 36, High), (171, 'C', 43, 37, Low),
    (172, 'C', 45, 37, High), (173, 'C', 44, 38, Low), (174, 'C', 46, 38, High), (183, 'A', 124, 49, Whole), (188, 'A', 128, 53, Whole), (189, 'C', 41, 39, Whole), (190, 'A', 128, 53, Whole),
    (191, 'C', 41, 39, Whole), (192, 'A', 128, 53, Whole), (193, 'C', 41, 39, Whole), (200, 'A', 42, 42, Whole), (204, 'A', 42, 42, Whole), (205, 'A', 42, 42, Whole),
];

/// One of the two programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    /// b20a27: a box.
    Box,
    /// 80d4bb: iOS's rounded corner.
    Corner,
}

impl Outline {
    fn file(self) -> &'static str { match self { Outline::Box => "rims-box", Outline::Corner => "rims-corner" } }
    pub fn block(self) -> &'static [BlockWord] { match self { Outline::Box => &BOX_BLOCK, Outline::Corner => &CORNER_BLOCK } }
    pub fn reads(self) -> &'static [Read] { match self { Outline::Box => &BOX_READS, Outline::Corner => &CORNER_READS } }
    /// How many words at the block's end are the shader's own numbers, the same for every draw.
    pub fn numbers(self) -> usize { self.block().iter().rev().take_while(|w| matches!(w, BlockWord::Bits(_))).count() }
    /// Temporaries, as captured.
    fn doutu_hi(self) -> u32 { match self { Outline::Box => 12, Outline::Corner => 14 } }
}

/// The bits of operand C's number; which bit says that a whole register is read, and which that it is the upper half (`matrixfrag`).
const C: [u32; 7] = [14, 21, 25, 27, 37, 39, 51];
const WHOLE: [u32; 3] = [9, 10, 26];
const UPPER: [u32; 3] = [81, 80, 79];
/// The 128 of operand A's shared register [reading: nine groups of ours, registers 128 and 130]. Ours are all below 64.
const A128: u32 = 64;

/// `group` with the shared register of one operand changed. An error if it reads another one than the captured, or another part than all of it or, in a half, that half.
fn repoint(group: &[u32], (_, operand, was, to, part): Read) -> Result<Vec<u32>, Error> {
    let bad = |what: &str| Error::Encode(format!("rims: {what}: operand {operand}, register {was}"));
    let (k, number) = match operand { 'A' => (0, A), 'B' => (1, B), 'C' => (2, C), _ => return Err(bad("no such operand")) };
    if group.is_empty() || group.len() > 3 || to >= 64 { return Err(bad("not a group for this")) }
    // The short form of a group is the long one with these words behind it.
    let mut g = group.to_vec();
    if g.len() < 3 { *g.last_mut().unwrap() &= !(1 << 31); g.extend(&[0x0040_0808, 0x8000_0400][g.len() - 1..]) }
    let get = |g: &[u32], b: u32| g[b as usize / 32] >> (b % 32) & 1;
    let have = number.iter().enumerate().fold(0, |n, (i, b)| n | get(&g, *b) << i) | if k == 0 { get(&g, A128) << 7 } else { 0 };
    if have != was as u32 { return Err(bad(&format!("it reads {have}"))) }
    if g[0] & 1 != 1 || (k != 0 && get(&g, A128) == 1) { return Err(bad("another kind of group")) }
    let mut put = |b: u32, on: bool| { let w = &mut g[b as usize / 32]; *w = *w & !(1 << (b % 32)) | (on as u32) << (b % 32) };
    for (i, b) in number.iter().enumerate() { put(*b, to >> i & 1 == 1) }
    if k == 0 { put(A128, false) }
    put(WHOLE[k], part == Whole);
    put(UPPER[k], part == High);
    g[2] &= !(1 << 31);
    for d in [0x0000_0400, 0x0040_0808] { if *g.last().unwrap() != d { break } g.pop(); }
    *g.last_mut().unwrap() |= 1 << 31;
    Ok(g)
}

/// The captured program with our registers in it.
pub fn program(of: Outline) -> Result<Vec<u32>, Error> {
    let whole = captured::get(of.file())?;
    let mut l: Vec<Vec<u32>> = whole.split_inclusive(|w| w >> 31 == 1).map(<[u32]>::to_vec).collect();
    for r in of.reads() {
        let g = l.get_mut(r.0).ok_or_else(|| no("a program with fewer groups"))?;
        *g = repoint(g, *r)?;
    }
    Ok(l.concat())
}

/// What a draw's constants must be, byte for byte, as they were in every recorded draw. One that differs has the vendor's program.
pub fn conditions() -> Vec<Condition> {
    let half = |byte, value: u16| Condition { binding: BUFFER, byte, bits: 16, mask: 0xffff, value: value as u32 };
    let one = 0x3c00;
    let mut l = vec![
        // no turning towards the round normal
        Condition { binding: BUFFER, byte: 12, bits: 32, mask: u32::MAX, value: 0 },
        // the limit 1.0859375, kept to colour by colour; the scales .92138671875 and 1.0859375
        half(136, 0x3c58), half(138, 0), half(148, 0x3b5f), half(150, 0x3c58),
        // the first two rims: width 1, not pressed; the light (0, -1); no inset; the distance not divided by the normal's length
        half(208, one), half(212, 0), half(218, one), half(222, 0), half(214, 0), half(216, 0xbc00), half(230, 0), half(244, 0),
        // how much of the first two rims stays inside: .75
        half(228, 0x3a00),
    ];
    l.sort();
    l
}

/// [`mark`] of iOS's two functions.
const FUNCTIONS: [(u64, Outline); 2] = [(0, Outline::Box), (1, Outline::Corner)];

/// The program of `f`, an optimised scalar function, if it is one of the two in its state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending, nothing into the other two; with the conditions under
/// which it is iOS's. It reads the picture in place: what is below it must be the picture, no mark.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<(PixelProgram, Vec<Condition>), Error> {
    let of = FUNCTIONS.iter().find(|x| x.0 == mark(f)).ok_or_else(|| no(format!("neither the box nor the corner: {:016x}", mark(f))))?.1;
    if targets.iter().map(|t| (t.0, t.1.format, t.1.tile_word)).ne([(0, "BGRA8Unorm", 2), (1, "RGBA16Float", 0), (2, "R32Float", 3)]) { return Err(no("other colours than iOS's three")) }
    if targets.iter().zip([15, 0, 0]).any(|(t, m)| t.1.write_mask != m || m != 0 && t.1.blend.is_some()) { return Err(no("another state of the colours")) }
    let issues = vec![Issue { dest: 0, offset: 0, comps: 2, shade: Shade::Gouraud, perspective: false, last: true }];
    Ok((PixelProgram { words: program(of)?, doutu_hi: of.doutu_hi(), state: State { issues, st14_bit31: true }, uniform: None, block: of.block().to_vec(), block_reg: 0 }, conditions()))
}
