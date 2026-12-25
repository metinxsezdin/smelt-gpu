//! iOS's `variable_blur_downsample_frag_lph` (pipeline 8b2161, 4.19 % of run1's binds) for a texture that is not XR: 13 texels at a stated level, four rings, a rounding to half after every sum.
//!
//! **This program has not come out of any compiler.** It is a captured program of our own shader (capblur4 `e_p_w_s`, whole, out of a file: [`crate::captured`]) with groups of ours in it: that
//! shader adds `K * size`, made before the draw, to the pixel's place, and iOS's program makes `K * size + place` in one step. So the eight additions are such steps here, two moves in front bring the
//! sizes into registers 10 and 11, which nothing else has before the texels come, and eight moves of the pixel's place read its own register and not the place it was handed on in. All of these groups
//! are from decoded fields. By `pvr/tools/learn/symrun.py` the whole is the live program's expression, every rounding (SOLVER-NOTES, 2026-12-24).
//! And by the picture (blurpic, blurpic2, 2026-12-24): one recorded pass, 112x56 out of 224x112 BGRA8, comes out bit for bit as Vulkan's recorded picture, and of noise bit for bit as iOS's own live
//! program draws it. No picture can show whether a texel's place is made in one step or two, nor whether the level is right, for that texture had one level; other sizes and formats were not run.
//!
//! The texture must not be XR: iOS's program chooses by a flag of the draw whether it decodes a texel, and this one never does. The caller knows the texture; this module cannot.

use crate::captured;
use crate::ir::Func;
use crate::isel::{BlockWord, ColourState};
use crate::matrixfrag::{g, mark, Kind::*, NONE, R, S};
use crate::varying::{Issue, PixelProgram, Shade, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("blur-down: {}", s.into()))
}

/// Shared registers: the texture's pair, then one block of [`LENGTH`] words from [`BLOCK_REG`] on.
const IMAGE: u8 = 0;
const SAMPLER: u8 = 1;
pub const BLOCK_REG: u32 = 2;
pub const LENGTH: usize = 14;
/// The steps -3.92, -1.96, 1.96, 3.92; the sizes for x and y; the weights: the inner ring's, the middle's, and in the halves of one register the outer four's and the corners'.
const STEP: u8 = 2;
const SIZE: [u8; 2] = [6, 7];
const WEIGHTS: [u8; 3] = [8, 9, 10];
/// The level stays in the captured register: that its field is the bias's is not shown for others.
const LEVEL: u8 = 15;
/// As the literals of the captured shader, which are iOS's own numbers.
const STEPS: [u32; 4] = [0xc07a_ec5b, 0xbffa_e411, 0x3ffa_e411, 0x407a_ec5b];
const WEIGHT: [u32; 3] = [0x3db8_c000, 0x3dd8_0000, 0x2cef_2b36];

/// Registers: the pixel's place (the iterators bring y before x), and the sizes.
const X: u8 = 2;
const Y: u8 = 1;
const SIZES: [u8; 2] = [10, 11];

/// The bits of the number of a shared register: an operand A and B of a calculation; an image and a sampler of a texel group (`matrixfrag`).
pub(crate) const A: [u32; 7] = [6, 12, 20, 19, 29, 28, 46];
pub(crate) const B: [u32; 7] = [22, 32, 38, 40, 50, 58, 71];
pub(crate) const IMAGE_BITS: [u32; 4] = [20, 11, 7, 9];
pub(crate) const SAMPLER_BITS: [u32; 4] = [19, 14, 8, 10];

/// `group` with the number in `bits` changed from `was` to `to`; an error if it is another one, or if the group is too short for a bit that must be set.
pub(crate) fn renumber(group: &mut [u32], bits: &[u32], was: u8, to: u8) -> Result<(), Error> {
    let mut have = 0;
    for (i, b) in bits.iter().enumerate() {
        let (word, bit) = ((b / 32) as usize, b % 32);
        let Some(w) = group.get_mut(word) else { if to >> i & 1 == 1 { return Err(Error::Encode(format!("blur-down: {to} in a short group"))) } continue };
        have |= (*w >> bit & 1) << i;
        *w = *w & !(1 << bit) | ((to >> i & 1) as u32) << bit;
    }
    if have != was as u32 { return Err(Error::Encode(format!("blur-down: {have} where {was} was captured"))) }
    Ok(())
}

/// What becomes of a group of the captured program.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// This group stands there instead.
    Instead(Vec<u32>),
    /// The same group with other numbers: (bits of the number, as captured, ours).
    Numbers(Vec<(&'static [u32], u8, u8)>),
    /// The group stays, and these stand in front of it.
    Before(Vec<Vec<u32>>),
}

/// Every place where our program is not the captured one, by the group's index there, each once. A check of the program goes by this list and the file, not by [`program`]: that is made from both.
pub fn changes() -> Result<Vec<(usize, Change)>, Error> {
    let mut l = vec![(1, Change::Before([0, 1].map(|i| g(Move, NONE, NONE, S(SIZE[i]), R(SIZES[i])).words()).into_iter().collect::<Result<_, _>>()?))];
    // `K * size + place` for the captured `place + step`: group, step, along y, result
    for (i, k, y, d) in [(1, 0, false, 0), (2, 0, true, 3), (3, 1, false, 8), (4, 1, true, 9), (7, 2, true, 17), (15, 3, true, 38), (17, 2, false, 41), (23, 3, false, 51)] {
        l.push((i, Change::Instead(g(Fma, S(STEP + k), R(SIZES[y as usize]), R(if y { Y } else { X }), R(d)).words()?)));
    }
    // the pixel's place, out of its register
    for (i, c, d) in [(6, Y, 13), (9, X, 25), (11, X, 29), (12, Y, 30), (13, X, 33), (16, X, 37), (20, Y, 46), (24, Y, 52)] {
        l.push((i, Change::Instead(g(Move, NONE, NONE, R(c), R(d)).words()?)));
    }
    let mut number = |i: usize, n: Vec<(&'static [u32], u8, u8)>| l.push((i, Change::Numbers(n)));
    for i in 25..38 { number(i, vec![(&IMAGE_BITS, 8, IMAGE), (&SAMPLER_BITS, 9, SAMPLER)]) }
    for i in 67..71 { number(i, vec![(&A, 24, WEIGHTS[0])]) }
    for i in 71..75 { number(i, vec![(&A, 25, WEIGHTS[1])]) }
    // the third of the last four has it handed on by the second
    for i in [82, 83, 85] { number(i, vec![(&B, 26, WEIGHTS[2])]) }
    Ok(l)
}

/// The captured program with our groups and numbers in it. The file is known by its sum, so the groups stand where they were captured.
pub fn program() -> Result<Vec<u32>, Error> {
    let whole = captured::get("blur-down")?;
    let mut l: Vec<Vec<u32>> = whole.split_inclusive(|w| w >> 31 == 1).map(<[u32]>::to_vec).collect();
    let mut before = vec![];
    for (i, c) in changes()? {
        match c {
            Change::Instead(w) => l[i] = w,
            Change::Numbers(n) => for (bits, was, to) in n { renumber(&mut l[i], bits, was, to)? },
            Change::Before(w) => before.push((i, w)),
        }
    }
    for (i, w) in before.into_iter().rev() { l.splice(i..i, w); }
    Ok(l.concat())
}

/// [`mark`] of iOS's function.
const FUNCTION: u64 = 0x94b6_6626_999f_7214;

/// The program of `f`, an optimised scalar function, if it is iOS's and in its state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending; colour 1 not written.
/// **The texture must not be XR:** that is the caller's to check, for every draw.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<PixelProgram, Error> {
    if mark(f) != FUNCTION { return Err(no(format!("not iOS's function: {:016x}", mark(f)))) }
    let [(0, to), (1, other)] = targets else { return Err(no("other colour targets")) };
    if (to.format, to.write_mask, to.tile_word, to.blend.is_some()) != ("BGRA8Unorm", 15, 2, false) || (other.format, other.write_mask) != ("RGBA16Float", 0) { return Err(no(format!("colour state {targets:?}"))) }
    // 1/w, then y, then x: as the vendor asks for them
    let issue = |dest, offset, perspective, last| Issue { dest, offset, comps: 1, shade: Shade::Gouraud, perspective, last };
    let issues = vec![issue(0, 0, false, false), issue(Y, 4, true, false), issue(X, 2, true, true)];
    let float = |byte| BlockWord::F32 { binding: 1, byte };
    let mut block = vec![BlockWord::Bits(0); LENGTH];
    let mut put = |register: u8, w| block[register as usize - BLOCK_REG as usize] = w;
    for (i, k) in STEPS.into_iter().enumerate() { put(STEP + i as u8, BlockWord::Bits(k)) }
    for (r, w) in WEIGHTS.into_iter().zip(WEIGHT) { put(r, BlockWord::Bits(w)) }
    for (r, w) in [(LEVEL, float(0)), (SIZE[0], float(4)), (SIZE[1], float(8))] { put(r, w) }
    Ok(PixelProgram { words: program()?, doutu_hi: 0x36, state: State { issues, st14_bit31: true }, uniform: None, block, block_reg: BLOCK_REG })
}
