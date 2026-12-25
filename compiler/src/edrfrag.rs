//! iOS's `edr_scale_lph` (pipeline e450fc, 1.38 % of run1's binds): the picture in place, without its alpha and scaled; through a table of 32,768 halves; scaled again; through a second table; some noise, but none on black; and
//! its alpha again.
//!
//! The program is what the vendor makes of our own shader (capaddr `e_k`), whole, out of a file ([`crate::captured`]). All that shader is given lies in one block of eight words, so nothing is left to a program that runs once a draw.
//! Two constants and the noise's pair have other registers here, in fields that are decoded; the other six words stay in the registers they were captured in, for groups read them whose fields are not.
//! Its roundings are iOS's in what the readers see (`pvr/sh/gencapnext.py`): what goes into either table, and the end. What they do not see, the look-ups themselves, a picture has shown: edrpic, 2026-12-25, 16 draws over noise with three pairs of tables, 0 of 1,357,200 pixels other than iOS's.
//!
//! Our compiler does not lower iOS's function (a half's bits taken as a whole number), so the caller must know it by its pipeline.

use crate::blurfrag::{renumber, A, IMAGE_BITS, SAMPLER_BITS};
use crate::captured;
use crate::isel::{BlockWord, ColourState};
use crate::varying::{PixelProgram, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("edr-scale: {}", s.into()))
}

/// Shared registers: the noise's pair in 0 and 1, then one block of [`LENGTH`] words.
pub const BLOCK_REG: u32 = 2;
pub const LENGTH: usize = 8;
/// iOS's fragment slot of the noise, which has a sampler made in the shader, and the noise's format in every recorded pass (BGRA8Unorm, Metal's 80).
pub const NOISE: u32 = 9;
pub const NOISE_FORMAT: u32 = 80;
/// The two tables: 32,768 halves each, one behind the other, from the start of what is bound at buffer 7.
pub const TABLES: u32 = 7;
pub const TABLE: u32 = 65536;

const fn table(byte: u32, high: bool) -> BlockWord { BlockWord::Address { binding: TABLES, byte, len: TABLE, high } }
/// What the block holds, and where the captured program has it.
const BLOCK: [(u8, BlockWord); LENGTH] = [
    (2, BlockWord::HalfToF32 { binding: 5, byte: 0 }), // the noise's amount
    (3, BlockWord::Bits(0x38d1_c000)),                 // the least alpha that is divided by, as iOS's program has it
    (4, table(0, false)),
    (5, table(0, true)),
    (6, table(TABLE, false)),
    (7, table(TABLE, true)),
    (0, BlockWord::HalfToF32 { binding: 1, byte: 0 }), // the first scale
    (1, BlockWord::HalfToF32 { binding: 1, byte: 2 }), // the second
];

/// The groups of the captured program that read one of the two scales, as their operand A, and its captured register; the one that reads the noise, and the captured numbers of its image and sampler.
pub const READS: [(usize, u8); 6] = [(17, 0), (20, 0), (21, 0), (33, 1), (35, 1), (36, 1)];
pub const SAMPLE: (usize, u8, u8) = (3, 8, 9);

/// The captured program with our registers in it.
pub fn program() -> Result<Vec<u32>, Error> {
    let whole = captured::get("edr-scale")?;
    let mut l: Vec<Vec<u32>> = whole.split_inclusive(|w| w >> 31 == 1).map(<[u32]>::to_vec).collect();
    for (group, was) in READS {
        let at = BLOCK.iter().position(|b| b.0 == was).ok_or_else(|| no("a constant without a place"))?;
        renumber(&mut l[group], &A, was, BLOCK_REG as u8 + at as u8)?;
    }
    renumber(&mut l[SAMPLE.0], &IMAGE_BITS, SAMPLE.1, 0)?;
    renumber(&mut l[SAMPLE.0], &SAMPLER_BITS, SAMPLE.2, 1)?;
    Ok(l.concat())
}

/// The program for iOS's edr_scale in its state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending, and nothing into the others. That the function is iOS's, the caller must know.
pub fn select(targets: &[(u32, ColourState)]) -> Result<PixelProgram, Error> {
    let Some(((0, to), others)) = targets.split_first() else { return Err(no("other colour targets")) };
    if (to.format, to.write_mask, to.tile_word, to.blend.is_some()) != ("BGRA8Unorm", 15, 2, false) || others.iter().any(|t| t.1.write_mask != 0) { return Err(no(format!("colour state {targets:?}"))) }
    Ok(PixelProgram { words: program()?, doutu_hi: 8, state: State { issues: vec![], st14_bit31: false }, uniform: None, block: BLOCK.map(|b| b.1).to_vec(), block_reg: BLOCK_REG })
}
