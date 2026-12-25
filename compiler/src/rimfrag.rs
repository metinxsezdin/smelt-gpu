//! iOS's four rims of light (`fixed_frag_lph_cph` with the constants of pipelines b20a27 and 80d4bb, 1.46 and 1.47 % of run1's binds): along the edge of a box, and along iOS's rounded corner, over the picture below.
//!
//! Each program is what the vendor makes of our own shader (caprims3 `b_s` and `c_s`), whole, out of a file ([`crate::captured`]), with its constants in other registers and the matrix as the halves that iOS's buffer
//! has. By the frozen reader of caprims3 and once more behind this packing (`pvr/sh/rimpack.py`) all four channels are the live programs' expressions, every rounding, **for draws whose constants are as in all 4,366 recorded
//! ones**: [`conditions`], which come with the program and which nobody may leave out.
//!
//! **And the discard is left out.** iOS's programs discard a pixel where the rims add up to under .0001. There the picture stays, and these programs write it again, multiplied by the scales at 150 and 148. So the two must
//! bring every 8-bit value back: [`returns`], which is asked of each draw's own bytes. iOS changes them: 1.0859 and .92139 in all of run1, .92090 in step3, and 1.2471 and .80176 lie in its memory.
//!
//! What is worked out once a draw is `Made`, a reciprocal exactly rounded: the GPU's own may differ in the last bit. **No picture has shown these programs yet.**

use crate::blurfrag::{A, B};
use crate::captured;
use crate::isel::{BlockWord, ColourState, Made};
use crate::lower::Condition;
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
pub const BUFFER: u32 = 1;
const fn half(byte: u32) -> BlockWord { BlockWord::HalfToF32 { binding: BUFFER, byte } }
const fn word(byte: u32) -> BlockWord { BlockWord::F32 { binding: BUFFER, byte } }
const fn made(made: Made) -> BlockWord { BlockWord::Made { binding: BUFFER, made } }

/// Both tables by `pvr/sh/rimpack.py`, out of the captures and the reader's map of places. The softness, which a condition holds to one value, stands with the shader's own numbers.
/// The box: 21 a draw, 13 as the buffer has them (the matrix, the last two rims), 4 that never change.
#[rustfmt::skip]
const BOX_BLOCK: [BlockWord; 38] = [
    half(150), half(210), made(Made::OverRest(210)), half(220), made(Made::OverRest(220)), made(Made::Over(232)), made(Made::OverRest(234)), made(Made::Over(238)), made(Made::OverRest(240)),
    made(Made::OneMore(236)), made(Made::OneMore(242)), half(254), half(262), half(136), half(148), word(0), word(4), word(16), word(20), word(24), word(28), word(96), word(100), word(104),
    word(108), word(112), word(116), word(120), word(124), word(128), word(132), word(232), word(236), word(240), BlockWord::Bits(0x3f400000), BlockWord::Bits(0x3f800000),
    BlockWord::Bits(0x38d1c000), BlockWord::Bits(0xbf400000),
];
#[rustfmt::skip]
const BOX_READS: [Read; 63] = [
    (1, 'A', 47, 15, Whole), (2, 'A', 48, 16, Whole), (22, 'A', 9, 5, Whole), (26, 'A', 52, 18, Whole), (27, 'A', 51, 17, Whole), (28, 'A', 54, 20, Whole), (29, 'A', 53, 19, Whole),
    (33, 'A', 8, 31, Low), (37, 'A', 10, 31, High), (38, 'A', 11, 6, Whole), (40, 'A', 16, 32, Low), (40, 'C', 17, 9, Whole), (41, 'A', 100, 36, Whole), (43, 'A', 13, 7, Whole),
    (45, 'A', 12, 32, High), (48, 'A', 14, 33, Low), (49, 'A', 15, 8, Whole), (51, 'A', 18, 33, High), (51, 'C', 19, 10, Whole), (52, 'A', 100, 36, Whole), (58, 'A', 1, 34, Whole),
    (60, 'A', 2, 35, Whole), (63, 'A', 3, 1, Whole), (64, 'A', 4, 2, Whole), (66, 'A', 5, 35, Whole), (69, 'A', 6, 3, Whole), (70, 'A', 7, 4, Whole), (76, 'A', 21, 12, Whole),
    (77, 'A', 20, 11, Whole), (78, 'A', 38, 13, Whole), (82, 'A', 100, 36, Whole), (84, 'A', 0, 0, Whole), (85, 'A', 0, 0, Whole), (88, 'A', 22, 21, Low), (89, 'A', 23, 21, High),
    (90, 'A', 24, 22, Low), (91, 'A', 25, 22, High), (93, 'A', 26, 23, Low), (94, 'A', 27, 23, High), (95, 'A', 28, 24, Low), (96, 'A', 29, 24, High), (98, 'A', 30, 25, Low),
    (100, 'A', 31, 25, High), (102, 'A', 32, 26, Low), (104, 'A', 33, 26, High), (106, 'A', 34, 27, Low), (107, 'A', 35, 27, High), (108, 'A', 36, 28, Low), (109, 'A', 37, 28, High),
    (110, 'C', 40, 29, Low), (111, 'C', 42, 29, High), (112, 'C', 41, 30, Low), (113, 'C', 43, 30, High), (122, 'A', 100, 36, Whole), (127, 'A', 101, 37, Whole), (128, 'C', 38, 13, Whole),
    (129, 'A', 101, 37, Whole), (130, 'C', 38, 13, Whole), (131, 'A', 101, 37, Whole), (132, 'C', 38, 13, Whole), (139, 'A', 39, 14, Whole), (143, 'A', 39, 14, Whole),
    (144, 'A', 39, 14, Whole),
];

/// The corner: 26 a draw, 13 as the buffer has them (the matrix, the last two rims), 13 that never change.
#[rustfmt::skip]
const CORNER_BLOCK: [BlockWord; 52] = [
    half(150), made(Made::CornerReach(32)), made(Made::CornerInset(32)), made(Made::OverCornerReach(32)), half(210), made(Made::OverRest(210)), half(220), made(Made::OverRest(220)),
    made(Made::Over(232)), made(Made::OverRest(234)), made(Made::Over(238)), made(Made::OverRest(240)), made(Made::OneMore(236)), made(Made::OneMore(242)), half(254), half(262), half(136),
    half(148), word(0), word(4), word(16), word(20), word(24), word(28), word(32), word(36), word(96), word(100), word(104), word(108), word(112), word(116), word(120), word(124), word(128),
    word(132), word(232), word(236), word(240), BlockWord::Bits(0x3f400000), BlockWord::Bits(0x3f800000), BlockWord::Bits(0x3fc3ab4b), BlockWord::Bits(0xbf075697), BlockWord::Bits(0x3f6d11e0),
    BlockWord::Bits(0x4049fc11), BlockWord::Bits(0x3f277765), BlockWord::Bits(0x3eb11136), BlockWord::Bits(0x38d1c000), BlockWord::Bits(0xc06909c0), BlockWord::Bits(0x3fa24ecf),
    BlockWord::Bits(0x3e897ce5), BlockWord::Bits(0xbf400000),
];
#[rustfmt::skip]
const CORNER_READS: [Read; 83] = [
    (1, 'A', 50, 18, Whole), (2, 'A', 51, 19, Whole), (3, 'C', 2, 2, Whole), (4, 'C', 2, 2, Whole), (10, 'C', 1, 1, Whole), (11, 'A', 3, 3, Whole), (12, 'C', 1, 1, Whole),
    (13, 'A', 3, 3, Whole), (21, 'A', 118, 41, Whole), (21, 'C', 119, 42, Whole), (22, 'A', 118, 41, Whole), (22, 'C', 119, 42, Whole), (37, 'A', 120, 43, Whole), (37, 'C', 121, 44, Whole),
    (38, 'C', 125, 48, Whole), (39, 'C', 126, 49, Whole), (40, 'C', 127, 50, Whole), (66, 'A', 55, 21, Whole), (67, 'A', 54, 20, Whole), (68, 'A', 57, 23, Whole), (69, 'A', 56, 22, Whole),
    (74, 'A', 122, 45, Whole), (74, 'C', 123, 46, Whole), (76, 'A', 58, 24, Whole), (78, 'A', 59, 25, Whole), (84, 'B', 1, 1, Whole), (92, 'A', 12, 8, Whole), (93, 'A', 11, 36, Low),
    (98, 'A', 13, 36, High), (99, 'A', 14, 9, Whole), (101, 'A', 19, 37, Low), (101, 'C', 20, 12, Whole), (102, 'A', 124, 47, Whole), (104, 'A', 16, 10, Whole), (106, 'A', 15, 37, High),
    (109, 'A', 17, 38, Low), (110, 'A', 18, 11, Whole), (112, 'A', 21, 38, High), (112, 'C', 22, 13, Whole), (113, 'A', 124, 47, Whole), (119, 'A', 4, 39, Whole), (121, 'A', 5, 40, Whole),
    (124, 'A', 6, 4, Whole), (125, 'A', 7, 5, Whole), (127, 'A', 8, 40, Whole), (130, 'A', 9, 6, Whole), (131, 'A', 10, 7, Whole), (137, 'A', 24, 15, Whole), (138, 'A', 23, 14, Whole),
    (139, 'A', 41, 16, Whole), (143, 'A', 124, 47, Whole), (145, 'A', 0, 0, Whole), (146, 'A', 0, 0, Whole), (149, 'A', 25, 26, Low), (150, 'A', 26, 26, High), (151, 'A', 27, 27, Low),
    (152, 'A', 28, 27, High), (154, 'A', 29, 28, Low), (155, 'A', 30, 28, High), (156, 'A', 31, 29, Low), (157, 'A', 32, 29, High), (159, 'A', 33, 30, Low), (161, 'A', 34, 30, High),
    (163, 'A', 35, 31, Low), (165, 'A', 36, 31, High), (167, 'A', 37, 32, Low), (168, 'A', 38, 32, High), (169, 'A', 39, 33, Low), (170, 'A', 40, 33, High), (171, 'C', 43, 34, Low),
    (172, 'C', 45, 34, High), (173, 'C', 44, 35, Low), (174, 'C', 46, 35, High), (183, 'A', 124, 47, Whole), (188, 'A', 128, 51, Whole), (189, 'C', 41, 16, Whole), (190, 'A', 128, 51, Whole),
    (191, 'C', 41, 16, Whole), (192, 'A', 128, 51, Whole), (193, 'C', 41, 16, Whole), (200, 'A', 42, 17, Whole), (204, 'A', 42, 17, Whole), (205, 'A', 42, 17, Whole),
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

/// What a draw's constants must be, byte for byte, as they were in every recorded draw; and besides [`returns`] must hold. One that differs has the vendor's program.
pub fn conditions() -> Vec<Condition> {
    let half = |byte, value: u16| Condition { binding: BUFFER, byte, bits: 16, mask: 0xffff, value: value as u32 };
    let one = 0x3c00;
    let mut l = vec![
        // no turning towards the round normal
        Condition { binding: BUFFER, byte: 12, bits: 32, mask: u32::MAX, value: 0 },
        // the limit is kept to colour by colour
        half(138, 0),
        // the first two rims: width 1, not pressed; the light (0, -1); no inset; the distance not divided by the normal's length
        half(208, one), half(212, 0), half(218, one), half(222, 0), half(216, 0xbc00), half(230, 0), half(244, 0),
        // the light's x, 0 or -0 (97 draws of run1's 4,366 have that): the sum it goes into is the same
        Condition { binding: BUFFER, byte: 214, bits: 16, mask: 0x7fff, value: 0 },
        // how much of the first two rims stays inside: .75
        half(228, 0x3a00),
    ];
    l.sort();
    l
}

/// Where [`returns`] finds its three halves in the buffer: the limit, and the scales behind and in front of the calculation.
pub const LIMIT: u32 = 136;
pub const LAST_SCALE: u32 = 148;
pub const FIRST_SCALE: u32 = 150;

/// Whether a pixel that iOS's program discards is the same 8-bit value when ours writes it: value times `first` times `last`, a rim of under .0001 with it, rounded to a half and to 8 bits.
///
/// In steps of 1/255 the product of the scales may move 255 by at most .3; a rim of .0001 whose colour lies in -.75 .. `limit` (2 at most) moves it by less than .08, and the half by less than .07: under half a step in all. Of
/// the scales 1 to 4 with their reciprocals rounded to halves, 2,049, every one passes.
pub fn returns(limit: f32, last: f32, first: f32) -> bool {
    limit > 0.0 && limit <= 2.0 && last > 0.0 && last <= 1.0 && first >= 1.0 && first <= 4.0 && (last as f64 * first as f64 - 1.0).abs() * 255.0 <= 0.3
}

/// The program in iOS's state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending, nothing into the other two; with the conditions under which it is iOS's. It reads the picture in place: what is below it
/// must be the picture, no mark.
///
/// **Which function a pipeline has is the caller's to know:** this compiler refuses iOS's two (they discard), so nothing here looks at them. The pipeline's identity (library, function, constants) and the vendor's program for
/// it must both be the ones that were read.
pub fn select(of: Outline, targets: &[(u32, ColourState)]) -> Result<(PixelProgram, Vec<Condition>), Error> {
    if targets.iter().map(|t| (t.0, t.1.format, t.1.tile_word)).ne([(0, "BGRA8Unorm", 2), (1, "RGBA16Float", 0), (2, "R32Float", 3)]) { return Err(no("other colours than iOS's three")) }
    if targets.iter().zip([15, 0, 0]).any(|(t, m)| t.1.write_mask != m || m != 0 && t.1.blend.is_some()) { return Err(no("another state of the colours")) }
    let issues = vec![Issue { dest: 0, offset: 0, comps: 2, shade: Shade::Gouraud, perspective: false, last: true }];
    Ok((PixelProgram { words: program(of)?, doutu_hi: of.doutu_hi(), state: State { issues, st14_bit31: true }, uniform: None, block: of.block().to_vec(), block_reg: 0 }, conditions()))
}
