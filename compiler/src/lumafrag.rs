//! iOS's `luma_boost_lph` (pipeline 4848f9, 1.38 % of run1's binds) for a curve that is not XR: the picture in place, its luma looked up in a curve, and that much added to each colour.
//!
//! The program is what the vendor makes of our own shader (capnext `l_k`), whole, out of a file ([`crate::captured`]), with the constants in the registers our draws put them and nothing else changed.
//! By a second reader, written after that capture was seen (`pvr/sh/gencapnext.py read2`; by the frozen one it was no good), its three colours are the live program's expressions with every rounding, if the
//! constants hold what they are given here: the product of the halves at 4 and 0 is made once a draw, and the numbers are iOS's own (the captured shader's were one bit off). Alpha is the picture's own
//! [reading: the group that hands it on is not decoded]. **Its picture is iOS's, bit for bit:** lumapic, 2026-12-25, 16 draws over noise with three curves.
//!
//! The curve must not be XR: the caller's to check, for every draw.

use crate::blurfrag::{renumber, A, IMAGE_BITS, SAMPLER_BITS};
use crate::captured;
use crate::ir::Func;
use crate::isel::{BlockWord, ColourState, Made};
use crate::matrixfrag::mark;
use crate::varying::{PixelProgram, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("luma-boost: {}", s.into()))
}

/// Shared registers: the curve's pair in 0 and 1, then one block of [`LENGTH`] words.
pub const BLOCK_REG: u32 = 2;
pub const LENGTH: usize = 6;
/// What the block holds, and where the captured program has it. The numbers: the weights of green, red and blue, and the curve's scale (127 / 128), as iOS's program has them.
const BLOCK: [(u8, BlockWord); LENGTH] = [
    (0, BlockWord::HalfToF32 { binding: 1, byte: 2 }),
    (1, BlockWord::Made { binding: 1, made: Made::Product([4, 0]) }),
    (14, BlockWord::Bits(0x3f37_2000)),
    (15, BlockWord::Bits(0x3e59_c000)),
    (16, BlockWord::Bits(0x3d93_e000)),
    (17, BlockWord::Bits(0x3f7e_0000)),
];

/// The groups of the captured program that read a constant, all as their operand A, and the captured register; the one that reads the curve, and the captured numbers of its image and sampler.
pub const READS: [(usize, u8); 6] = [(5, 14), (6, 15), (7, 16), (8, 0), (9, 17), (11, 1)];
pub const CURVE: (usize, u8, u8) = (10, 2, 3);

/// The captured program with our registers in it.
pub fn program() -> Result<Vec<u32>, Error> {
    let whole = captured::get("luma-boost")?;
    let mut l: Vec<Vec<u32>> = whole.split_inclusive(|w| w >> 31 == 1).map(<[u32]>::to_vec).collect();
    for (group, was) in READS {
        let at = BLOCK.iter().position(|b| b.0 == was).ok_or_else(|| no("a constant without a place"))?;
        renumber(&mut l[group], &A, was, BLOCK_REG as u8 + at as u8)?;
    }
    renumber(&mut l[CURVE.0], &IMAGE_BITS, CURVE.1, 0)?;
    renumber(&mut l[CURVE.0], &SAMPLER_BITS, CURVE.2, 1)?;
    Ok(l.concat())
}

/// [`mark`] of iOS's function.
const FUNCTION: u64 = 0x7a83_dc25_ca6f_fb2c;

/// The program of `f`, an optimised scalar function, if it is iOS's and in its state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending, and nothing into the others. It reads the picture in
/// place: what is below it must be the picture, no mark. **The curve must not be XR:** that is the caller's to check, for every draw.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<PixelProgram, Error> {
    if mark(f) != FUNCTION { return Err(no(format!("not iOS's function: {:016x}", mark(f)))) }
    let Some(((0, to), others)) = targets.split_first() else { return Err(no("other colour targets")) };
    if (to.format, to.write_mask, to.tile_word, to.blend.is_some()) != ("BGRA8Unorm", 15, 2, false) || others.iter().any(|t| t.1.write_mask != 0) { return Err(no(format!("colour state {targets:?}"))) }
    Ok(PixelProgram { words: program()?, doutu_hi: 6, state: State { issues: vec![], st14_bit31: false }, uniform: None, block: BLOCK.map(|b| b.1).to_vec(), block_reg: BLOCK_REG })
}
