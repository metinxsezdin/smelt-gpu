//! iOS's colour matrix over the colour behind it (`fixed_frag_lph_cph` with the constants of pipeline 89802d, 9.11 % of run1's binds): colour 0 read in place, its colours over its alpha through a
//! 4x5 matrix of halves, held under a limit, times one texel's alpha, over the colour that was there, times a half.
//!
//! The program is what the vendor makes of our own shader of that function (`capmat`, shader `all`), built here group by group from named fields, with the constants in the registers our draws put them
//! ([`DRAW`]) and nothing else changed. Its arithmetic is the live program's, bit for bit, in 180 of 180 random cases, by a reader that was changed after the captures were seen
//! (pvr/SOLVER-NOTES.md, 2026-12-24). That is no proof: a shadow run must show it, by the bar written there.
//!
//! Its two relatives (2a7a41: a colour's alpha more; ab60de: the texel's red) and every other function are refused by name.

use crate::ir::Func;
use crate::isel::{BlockWord, ColourState};
use crate::pathfrag::{A, B, C, D};
use crate::varying::{Issue, PixelProgram, Shade, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("matrix-fragment: {}", s.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bank { R, S, I, K, None }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part { Whole, Low, High, Both }

/// A register, or what is in half of it; a shared register; a value handed on; an entry of the constant table (0: 0.0, 1: 1.0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arg { bank: Bank, n: u8, part: Part, neg: bool, abs: bool }
pub(crate) const NONE: Arg = Arg { bank: Bank::None, n: 0, part: Part::Whole, neg: false, abs: false };
#[allow(non_snake_case)]
pub(crate) const fn R(n: u8) -> Arg { Arg { bank: Bank::R, n, ..NONE } }
#[allow(non_snake_case)]
pub(crate) const fn S(n: u8) -> Arg { Arg { bank: Bank::S, n, ..NONE } }
#[allow(non_snake_case)]
pub(crate) const fn I(n: u8) -> Arg { Arg { bank: Bank::I, n, ..NONE } }
#[allow(non_snake_case)]
pub(crate) const fn K(n: u8) -> Arg { Arg { bank: Bank::K, n, ..NONE } }
impl Arg {
    pub(crate) const fn lo(self) -> Arg { Arg { part: Part::Low, ..self } }
    pub(crate) const fn hi(self) -> Arg { Arg { part: Part::High, ..self } }
    pub(crate) const fn abs(self) -> Arg { Arg { abs: true, ..self } }
    /// Both halves of the register: an addition adds them and C.
    const fn both(self) -> Arg { Arg { part: Part::Both, ..self } }
}
impl std::ops::Neg for Arg {
    type Output = Arg;
    fn neg(self) -> Arg { Arg { neg: !self.neg, ..self } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Fma,
    Mul,
    Add,
    Min,
    Max,
    /// C as it is.
    Move,
    /// C if the last compare held, else A.
    Select,
    /// The difference to the neighbouring pixel, along x and along y.
    Dx,
    Dy,
    Greater,
    Equal,
}
use Kind::*;

/// Which of a group's values goes on to the next one besides its result: an operand, or the result itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From { A, B, C, D }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Group { kind: Kind, a: Arg, b: Arg, c: Arg, d: Arg, sat: bool, held: bool, hand: Option<(From, u8)>, waits: &'static [u32] }
pub(crate) const fn g(kind: Kind, a: Arg, b: Arg, c: Arg, d: Arg) -> Group { Group { kind, a, b, c, d, sat: false, held: false, hand: None, waits: &[] } }
impl Group {
    pub(crate) const fn sat(self) -> Group { Group { sat: true, ..self } }
    /// Only if the last compare held.
    pub(crate) const fn if_held(self) -> Group { Group { held: true, ..self } }
    pub(crate) const fn hand(self, from: From, place: u8) -> Group { Group { hand: Some((from, place)), ..self } }
    /// Scheduling bits (23, 41, 55, 56, 64 to 69) as the captured program has them: not explained outside the path shapes, so neither moved nor added.
    pub(crate) const fn bits(self, waits: &'static [u32]) -> Group { Group { waits, ..self } }

    pub(crate) fn words(&self) -> Result<Vec<u32>, Error> {
        let bad = |what: &str| Err(Error::Encode(format!("{what} of {self:?}")));
        let bits = |l: &[u32]| l.iter().fold(0u128, |a, b| a | 1 << b);
        let on = |x: bool, b: u32| (x as u128) << b;
        let (op, reads) = match self.kind {
            Fma => (0, [true, true, true]),
            Mul => (bits(&[7]), [true, true, false]),
            Add => (bits(&[13]), [true, false, true]),
            Min => (bits(&[13, 17, 44, 53]), [true, false, true]),
            Max => (bits(&[13, 17, 44, 48, 53]), [true, false, true]),
            Move => (bits(&[17]), [false, false, true]),
            Select => (bits(&[7, 13, 62]), [true, false, true]),
            Dx => (bits(&[62]), [true, false, false]),
            Dy => (bits(&[7, 13]), [true, false, false]),
            Greater => (bits(&[3, 5, 7, 8, 17, 45, 49]), [true, false, true]),
            Equal => (bits(&[3, 5, 7, 8, 17, 45, 48]), [true, false, true]),
        };
        if [self.a, self.b, self.c].map(|x| x.bank != Bank::None) != reads { return bad("operands") }
        let mut w = bits(&[0, 74]) | op | on(self.sat, 75) | on(self.held, 59) | self.waits.iter().fold(0, |a, b| a | 1 << b);
        for ((x, (idx, [one, two, handed], f32)), high) in [(self.a, A), (self.b, B), (self.c, C)].into_iter().zip([81, 80, 79]) {
            let x = if x.bank == Bank::None { K(0) } else { x };
            w |= match x.bank {
                Bank::R if x.n < 32 => bits(&[two]),
                Bank::S if x.n < 64 => 0,
                Bank::I if x.n < 2 => bits(&[two, handed]),
                // 0: 0.0, 1: 1.0, 38: 0.0001, 42: 0.5, 58: -1.0
                Bank::K if matches!(x.n, 0 | 1 | 38 | 42 | 58) => bits(&[one, two]),
                _ => return bad("an operand"),
            };
            w |= idx.iter().enumerate().fold(0, |a, (i, b)| a | on(x.n >> i & 1 == 1, *b));
            w |= on(matches!(x.part, Part::Whole | Part::Both), f32) | on(matches!(x.part, Part::High | Part::Both), high);
        }
        // A pair only where three halves are added; a sign only in a sum's A or an addition's C; an absolute value only where captures have it.
        if self.a.part == Part::Both && self.kind != Add || self.b.part == Part::Both || self.c.part == Part::Both { return bad("a pair") }
        if self.a.neg && !matches!(self.kind, Add | Fma) || self.b.neg || self.c.neg && self.kind != Add { return bad("a sign") }
        if self.a.abs && !matches!(self.kind, Mul | Fma | Add | Min | Max | Greater) || self.b.abs && !matches!(self.kind, Mul | Fma) || self.c.abs && !matches!(self.kind, Add | Min | Max | Greater) { return bad("an absolute value") }
        w |= on(self.a.neg, 47) | on(self.c.neg, 52) | on(self.a.abs, 60) | on(self.b.abs, 77) | on(self.c.abs, 70);
        match (self.kind, self.d.bank) {
            (Greater | Equal, Bank::None) => {}
            (Greater | Equal, _) => return bad("the result"),
            (_, bank @ (Bank::R | Bank::I)) if self.d.n < if bank == Bank::R { 58 } else { 2 } && self.d.part != Part::Both => {
                // 16 and 32 of a register's number (SOLVER-NOTES: every one from 16 to 57, 305 values of ours)
                w |= on(self.d.n >> 4 & 1 == 1, 42) | on(self.d.n >> 5 & 1 == 1, 45);
                w |= D.iter().enumerate().fold(0, |a, (i, b)| a | on(self.d.n >> i & 1 == 1, *b));
                w |= on(self.d.part == Part::Whole, 3) | on(self.d.part == Part::High, 72) | if bank == Bank::I { bits(&[5, 8, 18]) } else { 0 };
            }
            _ => return bad("the result"),
        }
        w |= match self.hand {
            None => bits(&[54]),
            Some(_) if self.d.bank == Bank::I => return bad("a second value handed on"),
            Some((from, place)) if place < 2 => on(place == 1, 67) | match from { From::A => 0, From::B => bits(&[73]), From::C => bits(&[76]), From::D => bits(&[73, 76]) },
            Some(_) => return bad("the place"),
        };
        let mut v: Vec<u32> = (0..3).map(|i| (w >> (32 * i)) as u32).collect();
        for d in [0x0000_0400, 0x0040_0808] { if *v.last().unwrap() != d { break } v.pop(); }
        *v.last_mut().unwrap() |= 1 << 31;
        Ok(v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    G(Group),
    /// The start: two components without perspective.
    Start,
    /// One texel's alpha into register 7, biased.
    Texel,
    Tile,
    /// Colour 0 at the tile's word 2, then its four channels as f32 in registers 0 to 3.
    ReadColour0,
    Unpack,
    /// 1 / x: result register in bits 7, 8, 16, 20, source in 9, 13, 19, 22; `waits`: the rest of the word, as captured. `held`: only if the last compare held.
    Reciprocal { to: u8, from: u8, held: bool, waits: u32 },
    /// The captured program's jumps, whole: how far they go is not decoded, so nothing between them may change its length.
    If(u32),
    Join,
    Skip,
    Back,
    WriteColour0,
    End,
}
use Item::*;
const LIMIT: u32 = 0x0007_841c;
const MODE: u32 = 0x0003_a81c;

/// Where the constants stand in shared registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    /// As f32: the half at 150 of buffer 1; the four rows' halves at 96 to 126; the limit at 136; the half at 148.
    scale_in: u8,
    rows: [u8; 16],
    limit: u8,
    scale_out: u8,
    /// The words at 128 and 132 as they are: red and alpha, blue and green take a half of these.
    last: [u8; 4],
    /// The word at 136: its upper half is the way the limit is kept.
    mode: u8,
    /// 0.0001 as a half, and -0.75, both as f32.
    least: u8,
    low: u8,
    /// The first word of buffer 2.
    bias: u8,
    /// The texture's register; its sampler's is the next.
    image: u8,
}

const fn rows(from: u8) -> [u8; 16] {
    let mut r = [0; 16];
    let mut i = 0;
    while i < 16 { r[i] = from + i as u8; i += 1 }
    r
}

/// As the vendor put them for our shader (capmat).
pub const CAPTURED: Places = Places { scale_in: 0, rows: rows(1), limit: 17, scale_out: 18, last: [19, 21, 20, 22], mode: 23, least: 50, low: 51, bias: 47, image: 24 };
/// As our draws put them: the texture's pair in registers 0 and 1, then one block ([`block`]).
pub const DRAW: Places = Places { scale_in: 2, rows: rows(3), limit: 19, scale_out: 20, last: [21, 21, 22, 22], mode: 23, least: 24, low: 25, bias: 26, image: 0 };
pub const BLOCK_REG: u32 = 2;

/// The block's 25 words, for registers 2 to 26. `halves`: buffer 1; `bias`: buffer 2.
fn block(halves: u32, bias: u32) -> Vec<BlockWord> {
    let half = |byte| BlockWord::HalfToF32 { binding: halves, byte };
    let raw = |byte| BlockWord::F32 { binding: halves, byte };
    let mut b = vec![half(150)];
    b.extend((96..128).step_by(2).map(half));
    b.extend([half(136), half(148), raw(128), raw(132), raw(136), BlockWord::Bits(0x38d1_c000), BlockWord::Bits((-0.75f32).to_bits()), BlockWord::F32 { binding: bias, byte: 0 }]);
    b
}

fn items(at: &Places) -> Vec<Item> {
    vec![
        // the start; is there a limit (asked once, used below); the texel
        Start,
        G(g(Greater, S(at.limit), NONE, K(0), NONE)),
        Texel,
        // the tile: colour 0, its colours scaled
        Tile,
        ReadColour0,
        Unpack,
        G(g(Max, S(at.least), NONE, R(3), R(8)).bits(&[23, 41])),
        Reciprocal { to: 8, from: 8, held: false, waits: 0x901a },
        G(g(Mul, S(at.scale_in), R(0), NONE, R(11)).hand(From::D, 0)),
        G(g(Mul, S(at.scale_in), R(1), NONE, R(10)).hand(From::A, 1)),
        G(g(Mul, I(1), R(2), NONE, R(9)).bits(&[68])),
        // over alpha, through the four rows: products and sums in halves
        G(g(Mul, R(8), I(0), NONE, I(0))),
        G(g(Mul, S(at.rows[0]), I(0), NONE, I(1).hi())),
        G(g(Mul, S(at.rows[1]), I(0), NONE, R(0).hi())),
        G(g(Mul, S(at.rows[2]), I(0), NONE, R(1).hi())),
        G(g(Mul, S(at.rows[3]), I(0), NONE, R(2).hi())),
        G(g(Mul, R(8), R(10), NONE, I(0))),
        G(g(Mul, S(at.rows[4]), I(0), NONE, I(1).lo())),
        G(g(Mul, S(at.rows[5]), I(0), NONE, R(0).lo())),
        G(g(Mul, S(at.rows[6]), I(0), NONE, R(1).lo())),
        G(g(Mul, S(at.rows[7]), I(0), NONE, R(2).lo()).bits(&[65])),
        G(g(Mul, R(8), R(9), NONE, R(5)).hand(From::D, 0)),
        G(g(Mul, S(at.rows[8]), I(0), NONE, R(4).lo())),
        G(g(Add, I(1).both(), NONE, R(4).lo(), R(4).hi())),
        G(g(Mul, S(at.rows[9]), I(0), NONE, I(0).lo())),
        G(g(Add, R(0).both(), NONE, I(0).lo(), I(0).hi())),
        G(g(Mul, S(at.rows[10]), R(5), NONE, I(0).lo())),
        G(g(Add, R(1).both(), NONE, I(0).lo(), R(0).hi())),
        G(g(Mul, S(at.rows[11]), R(5), NONE, I(0).lo())),
        G(g(Add, R(2).both(), NONE, I(0).lo(), I(1).hi())),
        G(g(Mul, S(at.rows[12]), R(3), NONE, R(4).lo())),
        G(g(Mul, S(at.rows[13]), R(3), NONE, I(0).lo())),
        G(g(Mul, S(at.rows[14]), R(3), NONE, R(0).lo())),
        G(g(Mul, S(at.rows[15]), R(3), NONE, I(1).lo())),
        // the last row
        G(g(Add, R(4).both(), NONE, S(at.last[0]).lo(), R(1).hi())),
        G(g(Add, I(0).both(), NONE, S(at.last[1]).hi(), R(1).lo())),
        G(g(Add, R(0).both(), NONE, S(at.last[2]).lo(), I(0).hi())),
        G(g(Add, I(1).both(), NONE, S(at.last[3]).hi(), I(0).lo()).sat()),
        // times alpha and the texel
        G(g(Mul, I(0).lo(), R(7), NONE, R(0))),
        G(g(Mul, I(0).lo(), R(1).hi(), NONE, I(1))),
        G(g(Mul, I(0).lo(), R(1).lo(), NONE, R(1))),
        G(g(Mul, I(0).lo(), I(0).hi(), NONE, I(0))),
        G(g(Mul, I(1), R(7), NONE, R(6)).hand(From::B, 1)),
        G(g(Mul, R(1), I(1), NONE, R(4))),
        G(g(Mul, I(0), R(7), NONE, R(2)).bits(&[23])),
        // the limit: over alpha, then scaled (here) or cut (behind)
        If(LIMIT),
        G(g(Max, S(at.least), NONE, R(0), R(1)).bits(&[23])),
        Reciprocal { to: 1, from: 1, held: false, waits: 0x441a },
        G(g(Greater, S(at.mode).hi(), NONE, K(0), NONE).bits(&[65])),
        G(g(Mul, R(1), R(6), NONE, R(6)).hand(From::A, 0)),
        G(g(Mul, I(0), R(4), NONE, R(5))),
        G(g(Mul, I(0), R(2), NONE, R(1)).bits(&[23, 41])),
        If(MODE),
        G(g(Max, R(5), NONE, R(6), I(0))),
        G(g(Max, I(0), NONE, R(1), R(2)).hand(From::D, 0)),
        G(g(Greater, I(0), NONE, S(at.limit), NONE).hand(From::C, 1).bits(&[23])),
        Reciprocal { to: 2, from: 2, held: true, waits: 0x20_441a },
        G(g(Mul, R(2), I(1), NONE, I(0)).if_held()),
        G(g(Mul, I(0), R(6), NONE, R(6)).if_held()),
        G(g(Mul, I(0), R(5), NONE, R(5)).if_held()),
        G(g(Mul, I(0), R(1), NONE, R(1)).if_held().bits(&[23, 41])),
        // where both arms meet: times alpha
        Join,
        G(g(Mul, R(6), R(0), NONE, R(6)).hand(From::B, 0)),
        G(g(Mul, R(5), I(0), NONE, R(4))),
        G(g(Mul, R(1), I(0), NONE, R(2)).bits(&[23])),
        // the arm that cuts
        Skip,
        G(g(Max, S(at.low), NONE, R(6), I(0))),
        G(g(Min, I(0), NONE, S(at.limit), R(6))),
        G(g(Max, S(at.low), NONE, R(5), I(0))),
        G(g(Min, I(0), NONE, S(at.limit), R(5))),
        G(g(Max, S(at.low), NONE, R(1), I(0))),
        G(g(Min, I(0), NONE, S(at.limit), R(1)).bits(&[23])),
        Back,
        // over the target, times the last scale
        G(g(Add, K(1), NONE, -R(0), I(0))),
        G(g(Fma, I(0), R(9), R(2), I(1))),
        G(g(Mul, S(at.scale_out), I(1), NONE, R(1).lo())),
        G(g(Fma, I(0), R(3), R(0), R(1).hi())),
        G(g(Fma, I(0), R(11), R(6), I(1))),
        G(g(Fma, I(0), R(10), R(4), I(0))),
        G(g(Mul, S(at.scale_out), I(1), NONE, R(0).lo())),
        G(g(Mul, S(at.scale_out), I(0), NONE, R(0).hi()).bits(&[23])),
        WriteColour0,
        End,
    ]
}

impl Item {
    fn words(&self, at: &Places) -> Result<Vec<u32>, Error> {
        let bit = |n: u8, i: u32| (n >> i & 1) as u32;
        Ok(match *self {
            G(g) => return g.words(),
            Start => vec![0xa002_804c],
            // Image register: bits 20, 11, 7, 9; sampler's: 19, 14, 8, 10; 16 of either: 27 and 30 together (404 captures, seven places). Bias in word 1: 10, 8, 11, 6, 12, 13 (345 captures, 18 registers).
            Texel => {
                let (i, s, b) = (at.image, at.image + 1, at.bias);
                if i >> 4 != s >> 4 || s > 31 || b > 63 { return Err(Error::Encode(format!("{at:?}"))) }
                let place = |n: u8, l: [u32; 4]| (0..4).fold(0, |a, k| a | bit(n, k) << l[k as usize]);
                let w = 0x3404_303e | place(i, [20, 11, 7, 9]) | place(s, [19, 14, 8, 10]) | bit(i, 4) << 27 | bit(i, 4) << 30;
                vec![w, 0xc040_0000 | bit(b, 0) << 10 | bit(b, 1) << 8 | bit(b, 2) << 11 | bit(b, 3) << 6 | bit(b, 4) << 12 | bit(b, 5) << 13]
            }
            Tile => vec![0x8001_01dc],
            ReadColour0 => vec![0x8020_426c],
            Unpack => vec![0x4003_89ca, 0x8073_3010],
            Reciprocal { to, from, held, waits } if to < 16 && from < 16 => {
                let place = |n: u8, l: [u32; 4]| (0..4).fold(0, |a, k| a | bit(n, k) << l[k as usize]);
                let w = waits | place(to, [7, 8, 16, 20]) | place(from, [9, 13, 19, 22]);
                if held { vec![w, 0x8000_0220] } else { vec![w | 1 << 31] }
            }
            Reciprocal { .. } => return Err(Error::Encode(format!("{self:?}"))),
            If(w) => vec![w, 0x8000_8400],
            Join => vec![0x8000_0a9c],
            Skip => vec![0x8001_e41c],
            Back => vec![0x7ffd_c41c, 0x8000_1bff],
            WriteColour0 => vec![0x8016_74aa],
            End => vec![0x8000_031c],
        })
    }
}

/// The program with its constants in these places.
pub fn program(at: &Places) -> Result<Vec<u32>, Error> {
    let mut w = Vec::new();
    for i in items(at) { w.extend(i.words(at)?) }
    Ok(w)
}

/// [`mark`] of iOS's function in pipeline 89802d.
const FUNCTION: u64 = 0x0370_e5e0_567d_fd96;

/// FNV-1a over a function's operations with their types.
pub fn mark(f: &Func) -> u64 {
    f.insts.iter().flat_map(|i| format!("{:?} {:?};", i.ty, i.op).into_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The program of `f`, an optimised scalar fragment function, if it is iOS's function of 89802d in its state: colour 0 BGRA8 at the tile's word 2, all of it written, no blending, nothing else written.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<PixelProgram, Error> {
    if mark(f) != FUNCTION { return Err(no("not the function of 89802d")) }
    if targets.iter().map(|t| (t.0, t.1.format)).ne([(0, "BGRA8Unorm"), (1, "RGBA16Float"), (2, "R32Float")]) { return Err(no("other colour targets")) }
    let to = targets[0].1;
    if to.write_mask != 0xf || to.blend.is_some() || to.tile_word != 2 || targets[1..].iter().any(|t| t.1.write_mask != 0) { return Err(no(format!("colour state {targets:?}"))) }
    let issues = vec![Issue { dest: 0, offset: 0, comps: 2, shade: Shade::Gouraud, perspective: false, last: true }];
    Ok(PixelProgram { words: program(&DRAW)?, doutu_hi: 12, state: State { issues, st14_bit31: true }, uniform: None, block: block(1, 2), block_reg: BLOCK_REG })
}
