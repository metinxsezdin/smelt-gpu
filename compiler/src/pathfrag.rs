//! The fragment programs of iOS's path shapes (pvr/VERTEX-NOTES.md, 2026-12-24): the two clears, `path_rect_frag_lph`, `path_cubic_frag_lph`. Attachments: colour 0 BGRA8, 1 RGBA16F,
//! 2 R32F. And `path_blit_frag_lph`, over colour 0 with a value of the draw, or over colour 1.
//!
//! The clears and [`Shape::Rect`] are meant to be the vendor's live words, bit for bit: whoever uses them compares (`uiown`). [`Shape::Cubic`] is scheduled here, by the rules below, every value in a
//! register; it makes the vendor's operations and roundings in another order, so its words are its own and equal words cannot vouch for it: a picture must. It is the one program that was checked,
//! or a refusal. [`Shape::Blit`] needs a picture too.
//!
//! Float groups are made from decoded fields (`pvr/tools/learn/fdec.py`). Encodings nobody has taken apart are used whole, each with a name and a shader of ours that shows it (learn8).
//!
//! Scheduling, as every capture of this shape has it (56 programs, `pvr/VERTEX-NOTES.md`): the first float group waits for the pixel's position (bit 55); the group right before the first reader of an
//! iterated input waits for the start words (65); the last group that touches the register the tile is read into, before it is, carries bits 23 and 41; the last group before the write carries bit 23.

use crate::ir::{BinOp, Cmp, Func, Input, Op, Output, Soft, V};
use crate::isel::{BlockWord, Blend, ColourState};
use crate::varying::{Issue, PixelProgram, Shade, State};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("path-fragment: {}", s.into()))
}

/// Operand of a float group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    /// A register: iterated inputs from 0 on, then temporaries.
    R(u8),
    /// The constant table: entry 0 is 0.0, 1 is 1.0, 40 is 2.0, 42 is 0.5.
    K(u8),
    /// The value handed on in place 0 or 1.
    I(u8),
    /// A shared register: the draw's constants.
    S(u8),
}

/// What of the result's register is written: all 32 bits, or a half in its lower or upper part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    Low,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A * B + C.
    Fma,
    /// A * B.
    Mul,
    /// A + C.
    Add,
    Min,
    Max,
    /// C.
    Move,
    /// Asks whether A > C, for the next select.
    Greater,
    /// C if the last compare held, else A.
    Select,
}

/// A float group with an f32 result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Float {
    pub kind: Kind,
    pub a: Option<Arg>,
    pub b: Option<Arg>,
    pub c: Option<Arg>,
    pub neg_a: bool,
    pub neg_c: bool,
    /// The absolute value of B, of C.
    pub abs_b: bool,
    pub abs_c: bool,
    /// Held to 0..1.
    pub sat: bool,
    /// R or I.
    pub d: Arg,
    pub part: Part,
    pub waits: Waits,
}

/// The scheduling bits, by what the captures of this shape have in common (above). In a program of another shape they may say more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waits {
    /// Bit 55: the first group that reads the pixel's position, or the first that reads a flat input of mark 0.
    pub position: bool,
    /// Bit 56: the first that reads a flat input of mark 1.
    pub second: bool,
    /// Bit 65.
    pub inputs: bool,
    /// Bits 23 and 41.
    pub before_tile: bool,
    /// Bit 23.
    pub before_write: bool,
}

pub(crate) const A: ([u32; 7], [u32; 3], u32) = ([6, 12, 20, 19, 29, 28, 46], [11, 15, 30], 9);
pub(crate) const B: ([u32; 7], [u32; 3], u32) = ([22, 32, 38, 40, 50, 58, 71], [1, 43, 34], 10);
pub(crate) const C: ([u32; 7], [u32; 3], u32) = ([14, 21, 25, 27, 37, 39, 51], [2, 35, 36], 26);
pub(crate) const D: [u32; 4] = [4, 16, 24, 33];

impl Float {
    pub fn new(kind: Kind, a: Option<Arg>, b: Option<Arg>, c: Option<Arg>, d: Arg) -> Float {
        Float { kind, a, b, c, neg_a: false, neg_c: false, abs_b: false, abs_c: false, sat: false, d, part: Part::Whole, waits: Waits::default() }
    }

    pub fn words(&self) -> Result<Vec<u32>, Error> {
        let bad = |what: &str| Err(Error::Encode(format!("{what} of {self:?}")));
        let bits = |l: &[u32]| l.iter().fold(0u128, |a, b| a | 1 << b);
        let (op, reads) = match self.kind {
            Kind::Fma => (0, [true, true, true]),
            Kind::Mul => (bits(&[7]), [true, true, false]),
            Kind::Add => (bits(&[13]), [true, false, true]),
            Kind::Min => (bits(&[13, 17, 44, 53]), [true, false, true]),
            Kind::Max => (bits(&[13, 17, 44, 48, 53]), [true, false, true]),
            Kind::Move => (bits(&[17]), [false, false, true]),
            Kind::Greater => (bits(&[5, 7, 8, 17, 45, 49]), [true, false, true]),
            Kind::Select => (bits(&[7, 13, 62]), [true, false, true]),
        };
        if [self.a, self.b, self.c].map(|x| x.is_some()) != reads { return bad("operands") }
        // Signs, clamps and halves only where a capture has them: signs on sums, halves from products, an absolute value in a product's B or in a move.
        let sum = matches!(self.kind, Kind::Add | Kind::Fma);
        if (self.neg_a || self.neg_c) && !sum || self.abs_b && self.kind != Kind::Mul || self.abs_c && self.kind != Kind::Move { return bad("a sign") }
        if self.sat && !(sum || self.kind == Kind::Move || self.kind == Kind::Mul && self.part != Part::Whole) { return bad("a clamp") }
        if self.part != Part::Whole && (self.kind != Kind::Mul || !matches!(self.d, Arg::R(_))) { return bad("a half") }
        if self.sat && self.kind == Kind::Add && self.neg_c && matches!((self.a, self.c), (Some(Arg::R(_)), Some(Arg::R(_)))) { return bad("a clamped difference with its sign in C") }
        let mut w = bits(&[0, 54, 74]) | op | match self.part { Part::Whole => bits(&[3]), Part::Low => 0, Part::High => bits(&[72]) };
        for (x, (idx, [one, two, handed], f32)) in [(self.a, A), (self.b, B), (self.c, C)] {
            // An operand that is not worked on is the constant 0.
            let (bank, n) = match x.unwrap_or(Arg::K(0)) {
                Arg::R(n) if n < 16 => (bits(&[two]), n),
                Arg::K(n) if matches!(n, 0 | 1 | 40 | 42) => (bits(&[one, two]), n),
                Arg::I(n) if n < 2 => (bits(&[two, handed]), n),
                Arg::S(n) if n < 16 && one == A.1[0] && self.kind == Kind::Mul => (0, n),
                _ => return bad("an operand"),
            };
            w |= bank | 1 << f32 | idx.iter().enumerate().fold(0, |a, (i, b)| a | ((n as u128 >> i) & 1) << b);
        }
        let (bank, n) = match self.d {
            // A compare has no result: its bits are the operation's.
            Arg::R(0) if self.kind == Kind::Greater => (0, 0),
            Arg::R(n) if n < 16 && self.kind != Kind::Greater => (0, n),
            Arg::I(n) if n < 2 && self.kind != Kind::Greater => (bits(&[5, 8, 18]), n),
            _ => return bad("the result"),
        };
        w |= bank | D.iter().enumerate().fold(0, |a, (i, b)| a | ((n as u128 >> i) & 1) << b);
        let one = |on: bool, b: u32| (on as u128) << b;
        w |= one(self.neg_a, 47) | one(self.neg_c, 52) | one(self.abs_b, 77) | one(self.abs_c, 70) | one(self.sat, 75);
        w |= one(self.waits.position, 55) | one(self.waits.second, 56) | one(self.waits.inputs, 65) | one(self.waits.before_tile || self.waits.before_write, 23) | one(self.waits.before_tile, 41);
        let mut v: Vec<u32> = (0..3).map(|i| (w >> (32 * i)) as u32).collect();
        for d in [0x0000_0400, 0x0040_0808] { if *v.last().unwrap() != d { break } v.pop(); }
        *v.last_mut().unwrap() |= 1 << 31;
        Ok(v)
    }
}

/// One group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Float(Float),
    /// The pixel program's start with this many perspective inputs iterated: their number stands in bits 10, 6, 11 (learn8 shows 1, 2, 3, 4 and 6).
    Start(u8),
    /// The pixel's y as a float, its middle, handed on in place 1 (learn8 `f_pa2_rect`, `f_pa2_span`, ..).
    PixelY,
    /// The pixel's y into this register and x into the next. The number stands in bits 19, 41, 53, 18 of the two words (captures of ours show 0, 2, 4, 5, 7 and 14, of this order 0, 4 and 7).
    PixelYX(u8),
    /// The end of what may run before the tile is ready (every program).
    Tile,
    /// The flat input in register `from` into register `to`; what reads it first waits for mark 0 (bit 55) or 1 (bit 56). Source in bits 18, 22, 21, result in 9, 10, 23, 24, the mark in 11
    /// (cappath `tr_1` to `tr_8`: 36 of them, sources 0 to 7, results 0 to 10).
    Flat { from: u8, to: u8, mark: u8 },
    /// Colour 2 out of the tile's word 3 into this register, in a program that does not add to it. The register's number stands in bits 12, 8, 13 (cappath: 0, 1, 2, 4, 5).
    ReadColour2Into(u8),
    /// Registers 0 and 1 (red, green; blue, alpha: halves) over colour 0 at the tile's word 2, premultiplied, and register 4 into colour 2 (cappath `b0_*`, 7 programs).
    WriteOverColour0,
    /// The same over colour 1 at the tile's word 0 (cappath `b1_*`).
    WriteOverColour1,
    /// Colour 2 out of the tile's word 3 into register 0 (learn8 `f_pa2_*`: colour 0 BGRA8, 1 RGBA16F, 2 R32F).
    ReadColour2,
    /// Register 0 into colour 2, the sum that a target added to has made (learn8 `f_pa2_*`).
    WriteColour2Sum,
    /// Register 0 into colour 2, nothing read (learn8 `f_pa1_clear`, `f_pa1_one`).
    WriteColour2,
    /// Registers 0 and 1, two halves each, into an RGBA16F colour at the tile's word 0 (learn8 `f_h0_zero`, `f_h0_k`).
    WriteHalves,
    End,
}

impl Item {
    pub fn words(&self) -> Result<Vec<u32>, Error> {
        let bit = |n: u8, i: u32| (n >> i & 1) as u32;
        Ok(match *self {
            Item::Float(f) => return f.words(),
            Item::Start(n) if matches!(n, 1..=4 | 6) => vec![0xa011_100c | bit(n, 0) << 10 | bit(n, 1) << 6 | bit(n, 2) << 11],
            Item::PixelYX(n) if n < 15 => vec![0x4302_e1e0 | bit(n, 0) << 19 | bit(n, 3) << 18, 0xd091_a15a | bit(n, 1) << 9 | bit(n, 2) << 21],
            Item::Flat { from, to, mark } if from < 8 && to < 11 && mark < 2 => {
                vec![0x400b_a0ca | bit(from, 0) << 18 | bit(from, 1) << 22 | bit(from, 2) << 21 | bit(to, 0) << 9 | bit(to, 1) << 10 | bit(to, 2) << 23 | bit(to, 3) << 24 | bit(mark, 0) << 11, 0x800, 0x8040_0034]
            }
            Item::ReadColour2Into(n) if n < 6 => vec![0x8020_c8ac | bit(n, 0) << 12 | bit(n, 1) << 8 | bit(n, 2) << 13],
            Item::WriteOverColour0 => vec![0xf4b6_042a, 0x820c_6a6a],
            Item::WriteOverColour1 => vec![0xf4b2_062a, 0x820c_6a6a],
            Item::Start(_) | Item::PixelYX(_) | Item::Flat { .. } | Item::ReadColour2Into(_) => return Err(Error::Encode(format!("{self:?}"))),
            Item::PixelY => vec![0x34f1_a3f8, 0xa5a6_090c],
            Item::Tile => vec![0x8001_01dc],
            Item::ReadColour2 => vec![0x8028_c26c],
            Item::WriteColour2Sum => vec![0x804c_66ea],
            Item::WriteColour2 => vec![0x800c_76aa],
            Item::WriteHalves => vec![0x8012_76aa],
            Item::End => vec![0x8000_031c],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// 0 into colour 2, or into all of colour 1.
    Clear,
    Rect,
    /// Its words are not the vendor's.
    Cubic,
    /// Over colour 0 with a value of the draw, or over colour 1. Its words are the vendor's for our own shader of the same function, not its live ones: those also choose between two reads by a
    /// branch and load the value through an address.
    Blit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathProgram {
    pub shape: Shape,
    pub items: Vec<Item>,
    pub pixel: PixelProgram,
    /// The function rounds values to half that this program, like the vendor's live one, does not round (cappath: each of 15 shaders with such roundings is, word for word, its twin without them).
    pub unrounded: bool,
}

/// One, one, add; colour 2 has red alone, so what alpha would do (one, zero) is not asked.
pub const SUM: Blend = Blend { src_rgb: 1, dst_rgb: 1, src_a: 1, dst_a: 0, op_rgb: 0, op_a: 0 };
/// Metal's write mask for red.
const RED: u8 = 8;

/// The program of `f`, an optimised scalar fragment function, in a pipeline with these colour targets (index and state; a tile word counts for the one written), or why there is none.
pub fn select(f: &Func, targets: &[(u32, ColourState)]) -> Result<PathProgram, Error> {
    if targets.iter().map(|t| (t.0, t.1.format)).ne([(0, "BGRA8Unorm"), (1, "RGBA16Float"), (2, "R32Float")]) { return Err(no("other colour targets")) }
    if targets[2].1.write_mask == RED && targets[..2].iter().any(|t| t.1.write_mask != 0) { return blit(f, targets) }
    let mut written = targets.iter().filter(|t| t.1.write_mask != 0);
    let (Some(&(target, to)), None) = (written.next(), written.next()) else { return Err(no("not one colour alone that is written")) };
    let outs: Vec<(u8, V)> = f.insts.iter().filter_map(|i| match &i.op { Op::Output { output: Output::Color { target: t }, comp, val } if *t == target => Some((*comp, *val)), _ => None }).collect();
    if f.insts.iter().any(|i| matches!(&i.op, Op::StoreBuf { .. }) || matches!(&i.op, Op::Output { output, .. } if !matches!(output, Output::Color { .. }))) { return Err(no("another output than colours")) }
    let zero = |v: V| matches!(&f.insts[v as usize].op, Op::Const(c) if c[..] == [Some(0)]);
    let comps: Vec<u8> = outs.iter().map(|o| o.0).collect();
    let place = |want: u8| if to.tile_word == want { Ok(()) } else { Err(no(format!("colour {target} at tile word {}", to.tile_word))) };
    match (target, to.write_mask, to.blend, &comps[..]) {
        (1, 0xf, None, [0, 1, 2, 3]) if outs.iter().all(|o| zero(o.1)) => {
            place(0)?;
            let move_to = |c, d| Float::new(Kind::Move, None, None, Some(c), Arg::R(d));
            let last = Float { waits: Waits { before_write: true, ..Waits::default() }, ..move_to(Arg::R(0), 1) };
            finish(Shape::Clear, vec![Item::Float(move_to(Arg::K(0), 0)), Item::Float(last), Item::Tile, Item::WriteHalves, Item::End], &[], 2, false)
        }
        (2, RED, None, [0]) if zero(outs[0].1) => {
            place(3)?;
            let last = Float { waits: Waits { before_write: true, ..Waits::default() }, ..Float::new(Kind::Move, None, None, Some(Arg::K(0)), Arg::R(0)) };
            finish(Shape::Clear, vec![Item::Float(last), Item::Tile, Item::WriteColour2, Item::End], &[], 1, false)
        }
        (2, RED, Some(SUM), [0]) => {
            place(3)?;
            rect(f, outs[0].1).map_or_else(|| cubic(f, outs[0].1), |r| r)
        }
        _ => Err(no(format!("colour {target}, mask {:#x}, blending {:?}: not one that was read", to.write_mask, to.blend))),
    }
}

/// The items' words with the state. `inputs`: what register 0, 1, .. is iterated from, as the scalar's place among the vertex function's varyings; `registers` are in use.
fn finish(shape: Shape, items: Vec<Item>, inputs: &[u8], registers: u32, unrounded: bool) -> Result<PathProgram, Error> {
    let mut words = Vec::new();
    for i in &items { words.extend(i.words()?) }
    // 1 / w first, then an issue for every run of scalars that lie side by side. A perspective input is stored in the register below the one the issue names. The offsets are the
    // vertex layout's: the caller finds them.
    let mut issues = Vec::new();
    if !inputs.is_empty() { issues.push(Issue { dest: 0, offset: 0, comps: 1, shade: Shade::Gouraud, perspective: false, last: false }) }
    for (n, &place) in inputs.iter().enumerate() {
        match issues.last_mut() {
            Some(l) if n > 0 && inputs[n - 1] + 1 == place && l.comps < 4 => l.comps += 1,
            _ => issues.push(Issue { dest: n as u8 + 1, offset: 0, comps: 1, shade: Shade::Gouraud, perspective: true, last: false }),
        }
    }
    if let Some(l) = issues.last_mut() { l.last = true }
    finish_with(shape, items, issues, registers, unrounded, vec![], words)
}

fn finish_with(shape: Shape, items: Vec<Item>, issues: Vec<Issue>, registers: u32, unrounded: bool, block: Vec<BlockWord>, words: Vec<u32>) -> Result<PathProgram, Error> {
    let state = State { st14_bit31: !issues.is_empty(), issues };
    let doutu_hi = registers.next_multiple_of(2).max(2);
    Ok(PathProgram { shape, items, pixel: PixelProgram { words, doutu_hi, state, uniform: None, block, block_reg: 0 }, unrounded })
}

struct Look<'a>(&'a Func);

impl<'a> Look<'a> {
    fn op(&self, v: V) -> &'a Op {
        &self.0.insts[v as usize].op
    }
    fn is(&self, v: V, x: f32) -> bool {
        matches!(self.op(v), Op::Const(c) if c[..] == [Some(x.to_bits())])
    }
    /// `a op b` in either order, with what `pick` finds in one of them, and the other.
    fn either<T>(&self, v: V, o: BinOp, pick: impl Fn(V) -> Option<T>) -> Option<(T, V)> {
        let Op::Bin(p, a, b) = *self.op(v) else { return None };
        if p != o { return None }
        pick(a).map(|x| (x, b)).or_else(|| pick(b).map(|x| (x, a)))
    }
    fn input(&self, v: V, name: &str) -> Option<()> {
        matches!(self.op(v), Op::Input { input: Input::Varying { key, flat: false, persp: true }, comp: 0 } if key == name).then_some(())
    }
    /// What `v` holds to 0..1.
    fn clamped(&self, v: V) -> Option<V> {
        let ((), m) = self.either(v, BinOp::FMin, |x| self.is(x, 1.0).then_some(()))?;
        self.either(m, BinOp::FMax, |x| self.is(x, 0.0).then_some(())).map(|x| x.1)
    }
}

const P0Y: &str = "generated(3p0yf)";
const P1Y: &str = "generated(3p1yf)";
const ORIENTATION: &str = "generated(11orientationf)";
const P0: &str = "generated(2p0Dv2_f)";
const DIVS: &str = "generated(4divsDv2_f)";

/// `path_rect_frag_lph`: colour 2 + orientation * clamp(min(y + 1, p1y) - max(y, p0y)), if `out` is that. The function rounds the clamped length to half before the product; the vendor's live program
/// does not, and neither does this one. The order of the groups, their places and their waits are those of our own `f_pa2_rect`; which operand stands in A and which in C, and which side of the
/// difference has the sign, is as in iOS's program, for the words are to be its.
fn rect(f: &Func, out: V) -> Option<Result<PathProgram, Error>> {
    let l = Look(f);
    let (_, part) = l.either(out, BinOp::FMul, |x| l.input(x, ORIENTATION))?;
    let (part, unrounded) = match l.op(part) { Op::Soft(Soft::RoundHalf, x) => (x[0], true), _ => (part, false) };
    let Op::Bin(BinOp::FSub, hi, lo) = *l.op(l.clamped(part)?) else { return None };
    let y = |v: V| matches!(l.op(v), Op::Input { input: Input::Builtin(b), comp: 1 } if b == "position").then_some(());
    let (_, next) = l.either(hi, BinOp::FMin, |x| l.input(x, P1Y))?;
    let (_, one) = l.either(next, BinOp::FAdd, y)?;
    let (_, top) = l.either(lo, BinOp::FMax, y)?;
    if !l.is(one, 1.0) { return None }
    l.input(top, P0Y)?;
    use Arg::{I, K, R};
    let g = |kind, a, c, d| Float::new(kind, Some(a), None, Some(c), d);
    let w = Waits::default();
    let items = vec![
        Item::Start(3),
        Item::PixelY,
        Item::Float(Float { waits: Waits { position: true, inputs: true, ..w }, ..g(Kind::Add, K(1), I(1), I(0)) }),
        Item::Float(g(Kind::Min, R(1), I(0), R(1))),
        Item::Float(Float { waits: Waits { before_tile: true, ..w }, ..g(Kind::Max, R(0), I(1), I(0)) }),
        Item::Float(Float { neg_a: true, sat: true, ..g(Kind::Add, I(0), R(1), I(0)) }),
        Item::Tile,
        Item::ReadColour2,
        Item::Float(Float { waits: Waits { before_write: true, ..w }, ..Float::new(Kind::Fma, Some(R(2)), Some(I(0)), Some(R(0)), R(0)) }),
        Item::WriteColour2Sum,
        Item::End,
    ];
    Some(finish(Shape::Rect, items, &[0, 1, 2], 3, unrounded))
}

/// `path_blit_frag_lph`: s = |colour 2| held to 0..1, q = colour * s; colour 0 takes (q.rgb * g, q.a), with g the float at byte 0 of buffer 1, or colour 1 takes q; colour 2 takes 0. The function
/// rounds the colour, colour 2, q, g and q.rgb * g to half; no program of the vendor's does.
fn blit(f: &Func, targets: &[(u32, ColourState)]) -> Result<PathProgram, Error> {
    let l = Look(f);
    let over = |t: &ColourState| t.write_mask == 0xf && t.blend == Some(Blend::PREMUL_OVER);
    let first = match (&targets[0].1, &targets[1].1) {
        (a, b) if over(a) && b.write_mask == 0 => 0,
        (a, b) if a.write_mask == 0 && over(b) => 1,
        _ => return Err(no("path_blit: not premultiplied over colour 0 or 1 alone")),
    };
    if targets[2].1.blend.is_some() || targets[2].1.tile_word != 3 { return Err(no(format!("path_blit: colour 2 {:?}", targets[2].1))) }
    let other = || no("not path_blit's function");
    // Rounded or not: the same program.
    let plain = |v: V| match l.op(v) { Op::Soft(Soft::RoundHalf, x) => x[0], _ => v };
    let out = |t: u32, c: u8| {
        let mut o = f.insts.iter().filter_map(|i| match &i.op { Op::Output { output: Output::Color { target }, comp, val } if (*target, *comp) == (t, c) => Some(*val), _ => None });
        match (o.next(), o.next()) { (Some(v), None) => Ok(v), _ => Err(other()) }
    };
    if f.insts.iter().any(|i| matches!(&i.op, Op::StoreBuf { .. }) || matches!(&i.op, Op::Output { output, .. } if !matches!(output, Output::Color { .. }))) { return Err(other()) }
    if !l.is(out(2, 0)?, 0.0) { return Err(other()) }
    let colour = |v: V, c: u8| matches!(l.op(plain(v)), Op::Input { input: Input::Varying { flat: true, .. }, comp } if *comp == c).then_some(());
    let mask = |v: V| {
        let Op::FAbs(x) = *l.op(l.clamped(v)?) else { return None };
        matches!(l.op(plain(x)), Op::Input { input: Input::ColorIn { target: 2 }, comp: 0 }).then_some(())
    };
    let scale = |v: V| match l.op(plain(v)) { Op::LoadBuf { binding, offset } => match l.op(*offset) { Op::Const(c) if c[..] == [Some(0)] => Some(*binding), _ => None }, _ => None };
    let product = |v: V, c: u8| l.either(plain(v), BinOp::FMul, |x| colour(x, c)).and_then(|(_, m)| mask(m)).ok_or_else(other);
    // Every scalar of the colour is of the one varying.
    let mut keys = f.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::Varying { key, .. }, .. } => Some(key), _ => None });
    let key = keys.next().ok_or_else(other)?;
    if keys.any(|k| k != key) { return Err(other()) }
    use Arg::{I, K, R, S};
    let w = Waits::default();
    let flat = |from, to, mark| Item::Flat { from, to, mark };
    let times = |a, b, d, part, sat, waits| Item::Float(Float { part, sat, waits, ..Float::new(Kind::Mul, Some(a), Some(b), None, d) });
    let zero = Item::Float(Float::new(Kind::Move, None, None, Some(K(0)), R(4)));
    let held = Item::Float(Float { sat: true, abs_c: true, ..Float::new(Kind::Move, None, None, Some(R(5)), I(0)) });
    let (one, two, last) = (Waits { position: true, ..w }, Waits { second: true, ..w }, Waits { before_write: true, ..w });
    let (items, block) = if first == 0 {
        let mut from = None;
        for c in 0..3 {
            let (b, q) = l.either(plain(out(0, c)?), BinOp::FMul, scale).ok_or_else(other)?;
            product(q, c)?;
            if from.replace(b).is_some_and(|x| x != b) { return Err(other()) }
        }
        product(out(0, 3)?, 3)?;
        let items = vec![
            flat(2, 1, 0), flat(3, 0, 0), flat(0, 2, 1), flat(1, 3, 1), zero, Item::Tile, Item::ReadColour2Into(5), held,
            times(R(1), I(0), I(1), Part::Whole, false, one),
            times(S(3), I(1), R(1), Part::Low, true, w),
            times(R(0), I(0), R(1), Part::High, true, w),
            times(R(2), I(0), I(1), Part::Whole, false, two),
            times(R(3), I(0), I(0), Part::Whole, false, w),
            times(S(3), I(1), R(0), Part::Low, true, w),
            times(S(3), I(0), R(0), Part::High, true, last),
            Item::WriteOverColour0, Item::End,
        ];
        // Four words from shared register 0 on; the program reads the fourth.
        (items, vec![BlockWord::Bits(0), BlockWord::Bits(0), BlockWord::Bits(0), BlockWord::F32 { binding: from.ok_or_else(other)?, byte: 0 }])
    } else {
        for c in 0..4 { product(out(1, c)?, c)? }
        let items = vec![
            flat(0, 0, 0), flat(1, 1, 0), flat(2, 3, 1), flat(3, 2, 1), zero, Item::Tile, Item::ReadColour2Into(5), held,
            times(R(0), I(0), R(0), Part::Low, false, one),
            times(R(1), I(0), R(0), Part::High, false, w),
            times(R(3), I(0), R(1), Part::Low, false, two),
            times(R(2), I(0), R(1), Part::High, false, last),
            Item::WriteOverColour1, Item::End,
        ];
        (items, vec![])
    };
    let mut words = Vec::new();
    for i in &items { words.extend(i.words()?) }
    let unrounded = f.insts.iter().any(|i| matches!(i.op, Op::Soft(Soft::RoundHalf, _)));
    finish_with(Shape::Blit, items, vec![Issue { dest: 0, offset: 0, comps: 4, shade: Shade::FlatVertex0, perspective: false, last: true }], 6, unrounded, block, words)
}

/// `path_cubic_frag_lph`'s inputs in the order the vendor iterates them, each with its place among the varyings (p0, divs, p1y, orientation).
const CUBIC_INPUTS: [(&str, u8, u8); 6] = [(P0, 0, 0), (P0, 1, 1), (P1Y, 0, 4), (DIVS, 1, 3), (DIVS, 0, 2), (ORIENTATION, 0, 5)];

/// An operand before registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Src {
    V(V),
    K(u8),
}

struct Step {
    kind: Kind,
    ops: [Option<Src>; 3],
    neg: [bool; 2],
    abs_b: bool,
    sat: bool,
    /// The value it makes; none for a compare.
    to: Option<V>,
}

/// Colour 2 + orientation * x, for an x made of f32 sums, products, minima, maxima, clamps and selects of the pixel's place and the inputs of `path_cubic_frag_lph`.
fn cubic(f: &Func, out: V) -> Result<PathProgram, Error> {
    let l = Look(f);
    let Some((_, cover)) = l.either(out, BinOp::FMul, |x| l.input(x, ORIENTATION)) else { return Err(no("the sum's part is no product with an orientation")) };
    let steps = steps(f, cover)?;
    // The inputs from register 0 on, then y and x.
    let mut at: std::collections::BTreeMap<V, u8> = Default::default();
    for (v, i) in f.insts.iter().enumerate() {
        let Op::Input { input, comp } = &i.op else { continue };
        let r = match input {
            Input::Builtin(b) if b == "position" && *comp < 2 => 7 - comp,
            Input::Varying { key, flat: false, persp: true } => match CUBIC_INPUTS.iter().position(|c| (c.0, c.1) == (key.as_str(), *comp)) { Some(r) => r as u8, None => return Err(no(format!("input {key}"))) },
            i => return Err(no(format!("input {i:?}"))),
        };
        at.insert(v as V, r);
    }
    let orientation = 5;
    let last_use = |v: V| steps.iter().rposition(|s| s.ops.contains(&Some(Src::V(v))));
    let mut free: Vec<u8> = (0..16).filter(|r| !at.values().any(|x| x == r)).collect();
    let mut g: Vec<Float> = Vec::new();
    let mut top = 7;
    for (n, s) in steps.iter().enumerate() {
        let arg = |o: Option<Src>| o.map(|o| match o { Src::K(k) => Ok(Arg::K(k)), Src::V(v) => at.get(&v).map(|r| Arg::R(*r)).ok_or_else(|| Error::Encode(format!("value {v} before it is made"))) }).transpose();
        let mut x = Float::new(s.kind, arg(s.ops[0])?, arg(s.ops[1])?, arg(s.ops[2])?, Arg::R(0));
        (x.neg_a, x.neg_c, x.abs_b, x.sat) = (s.neg[0], s.neg[1], s.abs_b, s.sat);
        // A register nobody reads after this group is free for its result.
        let done: Vec<V> = at.iter().filter(|(v, r)| **r != orientation && last_use(**v).is_none_or(|u| u <= n) && **v != cover).map(|(v, _)| *v).collect();
        for v in done { free.push(at.remove(&v).unwrap()) }
        free.sort();
        if let Some(v) = s.to {
            // Register 0 is the tile's: what is needed behind the read stays out of it.
            let k = free.iter().position(|r| v != cover || *r != 0).ok_or_else(|| no("no register left"))?;
            let r = free.remove(k);
            (x.d, top) = (Arg::R(r), top.max(r));
            at.insert(v, r);
        }
        g.push(x);
    }
    let reads = |x: &Float, r: &dyn Fn(u8) -> bool| [x.a, x.b, x.c].iter().any(|a| matches!(a, Some(Arg::R(n)) if r(*n)));
    // Which registers still hold an iterated input: those below 6 until something else is written there.
    let mut held: Vec<u8> = (0..6).collect();
    let mut first = None;
    for (n, x) in g.iter().enumerate() {
        if first.is_none() && reads(x, &|r| held.contains(&r)) { first = Some(n) }
        if x.kind != Kind::Greater { held.retain(|r| Arg::R(*r) != x.d) }
    }
    let Some(before) = first.and_then(|n| n.checked_sub(1)) else { return Err(no("no group in front of the first reader of an input")) };
    g[0].waits.position = true;
    g[before].waits.inputs = true;
    let touch = g.iter().rposition(|x| reads(x, &|r| r == 0) || x.kind != Kind::Greater && x.d == Arg::R(0)).ok_or_else(|| no("nothing touches the tile's register"))?;
    g[touch].waits.before_tile = true;
    let cover = *at.get(&cover).ok_or_else(|| no("the part is an input"))?;
    let sum = Float { waits: Waits { before_write: true, ..Waits::default() }, ..Float::new(Kind::Fma, Some(Arg::R(orientation)), Some(Arg::R(cover)), Some(Arg::R(0)), Arg::R(0)) };
    let mut items = vec![Item::Start(6), Item::PixelYX(6)];
    items.extend(g.into_iter().map(Item::Float));
    items.extend([Item::Tile, Item::ReadColour2, Item::Float(sum), Item::WriteColour2Sum, Item::End]);
    let p = finish(Shape::Cubic, items, &CUBIC_INPUTS.map(|c| c.2), top as u32 + 1, false)?;
    // Nothing but the program that was held against the vendor's: another function, or a change in here, makes another one, and that one was not checked.
    if mark(&p.pixel.words) != CUBIC { return Err(no("a program that was not held against the vendor's")) }
    Ok(p)
}

/// [`mark`] of the 62 words that gave the vendor's live program's bits in 20,000 random cases (pvr/VERTEX-NOTES.md, 2026-12-24).
const CUBIC: u64 = 0x2f24_b2bd_7819_8c8c;

/// FNV-1a over the words, little endian.
fn mark(words: &[u32]) -> u64 {
    words.iter().flat_map(|w| w.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The groups that make `root`, in the function's order. A product used once is one operation with the sum it goes into (the first of two), as in every program of the vendor's; a clamp is part of its sum.
fn steps(f: &Func, root: V) -> Result<Vec<Step>, Error> {
    let l = Look(f);
    let mut uses = vec![0u32; f.insts.len()];
    let mut todo = vec![root];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(v) = todo.pop() {
        if !seen.insert(v) { continue }
        for o in l.op(v).operands() { uses[o as usize] += 1; todo.push(o) }
    }
    let once = |v: V| uses[v as usize] == 1;
    let src = |v: V| match l.op(v) {
        Op::Const(c) => match c[..] {
            [Some(b)] => [(0.0f32, 0), (1.0, 1), (2.0, 40), (0.5, 42)].iter().find(|k| k.0.to_bits() == b).map(|k| Src::K(k.1)).ok_or_else(|| no(format!("constant {}", f32::from_bits(b)))),
            _ => Err(no("a constant without a value")),
        },
        _ => Ok(Src::V(v)),
    };
    // A constant stands in A, as in every capture.
    let ab = |a: V, b: V| if matches!(l.op(b), Op::Const(_)) { (b, a) } else { (a, b) };
    let product = |v: V| match *l.op(v) { Op::Bin(BinOp::FMul, a, b) if once(v) => Some(ab(a, b)), _ => None };
    // What is part of another value's group.
    let mut within = std::collections::BTreeSet::new();
    let mut made = Vec::new();
    // From the last value to the first, so that a clamp claims its sum and a sum its product.
    for &v in seen.iter().rev() {
        if within.contains(&v) || matches!(l.op(v), Op::Const(_) | Op::Input { .. }) { continue }
        let mut sat = false;
        let mut w = v;
        if let Some(x) = l.clamped(v) {
            let Some(m) = l.op(v).operands().into_iter().find(|m| matches!(l.op(*m), Op::Bin(BinOp::FMax, ..))) else { return Err(no("a clamp of another form")) };
            if !once(m) || !once(x) || !matches!(l.op(x), Op::Bin(BinOp::FAdd | BinOp::FSub, ..)) { return Err(no("a clamp of something else than a sum")) }
            within.extend([m, x]);
            (sat, w) = (true, x);
        }
        let mut s = Step { kind: Kind::Add, ops: [None; 3], neg: [false; 2], abs_b: false, sat, to: Some(v) };
        match *l.op(w) {
            Op::Bin(o @ (BinOp::FAdd | BinOp::FSub), a, b) => {
                let minus = o == BinOp::FSub;
                if let Some((x, y)) = product(a) {
                    within.insert(a);
                    (s.kind, s.ops, s.neg) = (Kind::Fma, [Some(src(x)?), Some(src(y)?), Some(src(b)?)], [false, minus]);
                } else if let Some((x, y)) = product(b) {
                    within.insert(b);
                    (s.kind, s.ops, s.neg) = (Kind::Fma, [Some(src(x)?), Some(src(y)?), Some(src(a)?)], [minus, false]);
                } else if minus && sat {
                    // A clamped difference as the vendor mostly writes it, the negative one in A (cappath2: 12 shaders, 6 pairs of registers; the other way round only 2 pairs in the 16 that ask).
                    (s.ops, s.neg) = ([Some(src(b)?), None, Some(src(a)?)], [true, false]);
                } else {
                    (s.ops, s.neg) = ([Some(src(a)?), None, Some(src(b)?)], [false, minus]);
                }
            }
            Op::Bin(BinOp::FMul, a, b) => {
                s.kind = Kind::Mul;
                let abs = |v: V| match *l.op(v) { Op::FAbs(x) if once(v) => Some(x), _ => None };
                let (a, b) = if abs(a).is_some() { (b, a) } else { ab(a, b) };
                let inner = abs(b);
                if inner.is_some() { within.insert(b); s.abs_b = true }
                s.ops = [Some(src(a)?), Some(src(inner.unwrap_or(b))?), None];
            }
            Op::Bin(o @ (BinOp::FMin | BinOp::FMax), a, b) => (s.kind, s.ops) = (if o == BinOp::FMin { Kind::Min } else { Kind::Max }, [Some(src(a)?), None, Some(src(b)?)]),
            Op::Select(c, t, e) => {
                let Op::Cmp(Cmp::F { lt: false, eq: false, gt: true, unordered: false }, a, b) = *l.op(c) else { return Err(no("a select by another compare")) };
                if !once(c) { return Err(no("a compare used twice")) }
                within.insert(c);
                (s.kind, s.ops) = (Kind::Select, [Some(src(e)?), None, Some(src(t)?)]);
                made.push(s);
                // Right in front of it, seen from behind.
                s = Step { kind: Kind::Greater, ops: [Some(src(a)?), None, Some(src(b)?)], neg: [false; 2], abs_b: false, sat: false, to: None };
            }
            Op::Soft(Soft::RoundHalf, _) => return Err(no("half-rounding")),
            ref o => return Err(no(format!("operation {}", format!("{o:?}").split([' ', '(', '{']).next().unwrap_or("?")))),
        }
        made.push(s);
    }
    made.reverse();
    // An operand that stands twice in a group, or two constants, is nothing a capture shows.
    if made.iter().any(|s| s.ops.iter().flatten().filter(|o| matches!(o, Src::K(_))).count() > 1) { return Err(no("a group of constants")) }
    Ok(made)
}
