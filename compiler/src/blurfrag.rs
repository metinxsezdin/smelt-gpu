//! iOS's `variable_blur_downsample_frag_lph` (pipeline 8b2161, 4.19 % of run1's binds) for a texture that is not XR: 13 texels at a stated level, four rings, a rounding to half after every sum.
//!
//! **This program has not come out of any compiler.** It is a captured program of our own shader (capblur4 `e_p_w_s`, whole, out of a file: [`crate::captured`]) with groups of ours in it: that
//! shader adds `K * size`, made before the draw, to the pixel's place, and iOS's program makes `K * size + place` in one step. So the eight additions are such steps here, two moves in front bring the
//! sizes into registers 10 and 11, which nothing else has before the texels come, and eight moves of the pixel's place read its own register and not the place it was handed on in. All of these groups
//! are from decoded fields. By `pvr/tools/learn/symrun.py` the whole is the live program's expression, every rounding (SOLVER-NOTES, 2026-12-24). That is paper: only a picture beside iOS's own live
//! program can show it, and until one has, it is not proven.
//!
//! The texture must not be XR: iOS's program chooses by a flag of the draw whether it decodes a texel, and this one never does. The caller knows the texture; this module cannot.

use crate::captured;
use crate::ir::Func;
use crate::isel::{BlockWord, ColourState};
use crate::matrixfrag::{g, mark, Group, Kind::*, NONE, R, S};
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
const A: [u32; 7] = [6, 12, 20, 19, 29, 28, 46];
const B: [u32; 7] = [22, 32, 38, 40, 50, 58, 71];
const IMAGE_BITS: [u32; 4] = [20, 11, 7, 9];
const SAMPLER_BITS: [u32; 4] = [19, 14, 8, 10];

/// `group` with the number in `bits` changed from `was` to `to`; an error if it is another one, or if the group is too short for a bit that must be set.
fn renumber(group: &mut [u32], bits: &[u32], was: u8, to: u8) -> Result<(), Error> {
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

/// The captured program with our groups and registers in it.
pub fn program() -> Result<Vec<u32>, Error> {
    let whole = captured::get("blur-down")?;
    let mut l: Vec<Vec<u32>> = whole.split_inclusive(|w| w >> 31 == 1).map(<[u32]>::to_vec).collect();
    // `K * size + place` for the captured `place + step`: group, step, along y, result. The file is known by its sum, so the groups stand where they were captured.
    let mut own: Vec<(usize, Group)> = [(1, 0, false, 0), (2, 0, true, 3), (3, 1, false, 8), (4, 1, true, 9), (7, 2, true, 17), (15, 3, true, 38), (17, 2, false, 41), (23, 3, false, 51)]
        .map(|(i, k, y, d)| (i, g(Fma, S(STEP + k), R(SIZES[y as usize]), R(if y { Y } else { X }), R(d)))).to_vec();
    own.extend([(6, Y, 13), (9, X, 25), (11, X, 29), (12, Y, 30), (13, X, 33), (16, X, 37), (20, Y, 46), (24, Y, 52)].map(|(i, c, d)| (i, g(Move, NONE, NONE, R(c), R(d)))));
    for (i, group) in own { l[i] = group.words()? }
    for t in &mut l[25..38] {
        renumber(t, &IMAGE_BITS, 8, IMAGE)?;
        renumber(t, &SAMPLER_BITS, 9, SAMPLER)?;
    }
    for t in &mut l[67..71] { renumber(t, &A, 24, WEIGHTS[0])? }
    for t in &mut l[71..75] { renumber(t, &A, 25, WEIGHTS[1])? }
    // the third of the last four has it handed on by the second
    for i in [82, 83, 85] { renumber(&mut l[i], &B, 26, WEIGHTS[2])? }
    let sizes = [0, 1].map(|i| g(Move, NONE, NONE, S(SIZE[i]), R(SIZES[i])).words());
    for s in sizes.into_iter().rev() { l.insert(1, s?) }
    Ok(l.concat())
}

/// [`mark`] of iOS's function.
const FUNCTION: u64 = 0;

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
