//! Vertex programs with arithmetic on temporaries, made group by group from decoded fields (pvr/VERTEX-NOTES.md, 2026-12-23; `pvr/tools/learn/vdec.py` reads the same fields).
//! For iOS's path shapes: float add, subtract, multiply, fused multiply-add, min, max, compare with select, and halves moved to outputs. Everything else is refused by name.
//!
//! [`select`]'s programs are not the vendor's: they keep every value in a register the fetch filled and nobody reads any more (bank V, as the vendor does), or in a temporary (bank T),
//! and hand no value on. [`apart`]'s are the vendor's, word for word.
//! What a group may be is only what captures show: V, T and handed-on values in every slot, uniforms in A and C, result registers V0 to V15.
//! A division is the reciprocal of its divisor times the dividend, as the vendor has it. The reciprocal is a group of its own unit: it takes an output's slot, and its result may be read only
//! after a wait for that slot (60 captured reciprocals, `pvr/VERTEX-NOTES.md`).
//!
//! Scheduling, as read from every capture: an output takes one of three slots in turn, and a register it reads is written again only after a wait for that slot or a later one; the group that
//! makes an output's value sets one of two marks, which the output waits for; groups wait for each other by themselves; the last output waits for itself.

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{BinOp, Cmp, Func, Input, Op, Output, Stage, V as Val};
use crate::isel::BlockWord;
use crate::vertex::{AttrFetch, Layout, VaryingSlot};
use crate::Error;

fn no(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("vertex arithmetic: {}", s.into()))
}

const A_IDX: [u32; 7] = [6, 12, 20, 19, 29, 28, 46];
const B_IDX: [u32; 7] = [22, 32, 38, 40, 50, 58, 71];
const C_IDX: [u32; 7] = [14, 21, 25, 27, 37, 39, 51];
const D_IDX: [u32; 4] = [4, 16, 24, 33];
/// Bits of every group here: a float group with an f32 result (3), not handed on (54), and 74; the operands' f32 flags are theirs.
const BASE: u128 = 1 | 1 << 3 | 1 << 74;
/// Bit of the wait for output slot 1, 2, 3: in a float group, and in an output group.
const WAIT: [u32; 3] = [65, 68, 69];
const OUT_WAIT: [u32; 3] = [21, 20, 23];
/// Highest result register, and highest operand registers, of the captures.
const TOP: u8 = 15;
/// Temporaries, as results and operands: to 10 in iOS's live programs (operands to 24).
const TOP_T: u8 = 10;
const TOP_S: u8 = 41;
pub const END: u32 = 0x8000_031c;
/// First shared register of the constants.
pub const BLOCK_REG: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reg {
    V(u8),
    S(u8),
    /// A temporary (the start counts them), and one of the two places a value is handed on in: only [`apart`]'s programs have them.
    T(u8),
    I(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fma,
    Mul,
    Add,
    Min,
    Max,
    /// C if the last compare held, else A.
    Sel,
    /// C, one half of a register, made f32.
    Half { high: bool },
    /// A against C; no result.
    Less,
    Equal,
    Greater,
    /// 1 / A: no float group, [`Rcp`].
    Rcp,
}

/// A float group. An operand the kind does not read is None.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub a: Option<Reg>,
    pub b: Option<Reg>,
    pub c: Option<Reg>,
    pub neg_a: bool,
    pub neg_c: bool,
    /// |C|, of a maximum.
    pub abs_c: bool,
    /// The result's register; V0 for a compare, which has none.
    pub d: Reg,
    /// An output reads the result: the mark it sets.
    pub mark: Option<u8>,
    /// The output slot (1 to 3) to wait for when this group is done.
    pub wait: Option<u8>,
    /// Operand B is handed on in place 0 as well.
    pub hand_b: bool,
}

fn put(w: &mut u128, idx: &[u32], x: u32) {
    for (i, b) in idx.iter().enumerate() { *w |= ((x >> i & 1) as u128) << b }
}

impl Group {
    pub fn words(&self) -> Result<Vec<u32>, Error> {
        let bits = |l: &[u32]| l.iter().fold(0u128, |a, b| a | 1 << b);
        let (op, reads): (u128, [bool; 3]) = match self.kind {
            Kind::Fma => (0, [true, true, true]),
            Kind::Mul => (bits(&[7]), [true, true, false]),
            Kind::Add => (bits(&[13]), [true, false, true]),
            Kind::Min => (bits(&[13, 17, 44, 53]), [true, false, true]),
            Kind::Max => (bits(&[13, 17, 44, 48, 53]), [true, false, true]),
            Kind::Sel => (bits(&[7, 13, 62]), [true, false, true]),
            Kind::Half { .. } => (bits(&[17]), [false, false, true]),
            Kind::Less => (bits(&[5, 7, 8, 17, 44, 45, 48, 49]), [true, false, true]),
            Kind::Equal => (bits(&[5, 7, 8, 17, 45, 48]), [true, false, true]),
            Kind::Greater => (bits(&[5, 7, 8, 17, 45, 49]), [true, false, true]),
            Kind::Rcp => return Err(Error::Encode(format!("{self:?} is no float group"))),
        };
        if [self.a, self.b, self.c].map(|x| x.is_some()) != reads { return Err(Error::Encode(format!("operands of {self:?}"))) }
        let mut w = BASE | op;
        // Slot: the bits of its bank (attribute, constant table with entry 0 where nothing is read), its index, its f32 flag.
        for (x, [v, t, i], idx, f32) in [(self.a, [11, 15, 30], &A_IDX, 9), (self.b, [1, 43, 34], &B_IDX, 10), (self.c, [2, 35, 36], &C_IDX, 26)] {
            match x {
                None => w |= bits(&[v, t, f32]),
                Some(r) => {
                    let (bank, n) = match r {
                        Reg::V(n) if n <= TOP => (bits(&[v]), n),
                        Reg::S(n) if n <= TOP_S && f32 != 10 => (0, n),
                        Reg::T(n) if n <= TOP_T => (bits(&[t]), n),
                        Reg::I(n) if n <= 1 => (bits(&[t, i]), n),
                        _ => return Err(no(format!("register {r:?} was not captured in this place"))),
                    };
                    w |= bank;
                    put(&mut w, idx, n as u32);
                    if !matches!(self.kind, Kind::Half { .. }) { w |= 1 << f32 }
                }
            }
        }
        if let Kind::Half { high } = self.kind { w |= (high as u128) << 79 }
        if (self.neg_a || self.neg_c) && self.kind != Kind::Add { return Err(no("a sign outside an addition")) }
        if self.abs_c && self.kind != Kind::Max { return Err(no("an absolute value outside a maximum")) }
        w |= (self.abs_c as u128) << 70;
        w |= (self.neg_a as u128) << 47 | (self.neg_c as u128) << 52;
        let tests = matches!(self.kind, Kind::Less | Kind::Equal | Kind::Greater);
        if tests && (self.d != Reg::V(0) || self.mark.is_some() || self.hand_b) { return Err(Error::Encode(format!("{self:?}"))) }
        let (bank, n) = match self.d {
            Reg::V(n) if n <= TOP => (bits(&[5]), n),
            Reg::T(n) if n <= TOP_T => (0, n),
            // Not both: a value handed on and an operand.
            Reg::I(n) if n <= 1 && !self.hand_b && self.mark.is_none() => (bits(&[5, 8, 18]), n),
            r => return Err(no(format!("result register {r:?}"))),
        };
        w |= bank;
        put(&mut w, &D_IDX, n as u32);
        w |= if self.hand_b { 1 << 73 } else { 1 << 54 };
        if self.hand_b && self.b.is_none() { return Err(Error::Encode(format!("{self:?}"))) }
        if let Some(m) = self.mark { w |= 1 << 23 | ((m & 1) as u128) << 41 }
        if let Some(s) = self.wait { w |= 1 << WAIT[s as usize - 1] }
        // Trailing words that hold their default are left out; the last one has the end bit.
        let mut v: Vec<u32> = (0..3).map(|i| (w >> (32 * i)) as u32).collect();
        for d in [0x0000_0400, 0x0040_0808] {
            if *v.last().unwrap() != d { break }
            v.pop();
        }
        *v.last_mut().unwrap() |= 1 << 31;
        Ok(v)
    }
}

/// An output group: `d` from a register, noted in `slot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub d: u8,
    pub from: Reg,
    pub slot: u8,
    pub mark: Option<u8>,
    /// Slots it waits for: bit 0 for slot 1, and so on.
    pub waits: u8,
    pub last: bool,
}

impl Move {
    pub fn word(&self) -> Result<u32, Error> {
        let (src, temp) = match self.from {
            Reg::V(r) => (crate::vertex::Src::R(r), false),
            Reg::T(r) => (crate::vertex::Src::R(r), true),
            Reg::S(r) => (crate::vertex::Src::S(r), false),
            Reg::I(_) => return Err(Error::Encode(format!("{self:?}"))),
        };
        // `group` gives the last one its own wait already.
        let w = crate::vertex::group(self.d, src, self.slot, self.last)? & !((temp as u32) << 14);
        let waits = (0..3).filter(|k| self.waits >> k & 1 == 1).fold(0, |a, k| a | 1 << OUT_WAIT[k as usize]);
        Ok(w | self.mark.map_or(0, |m| 1 << (16 + m)) | waits)
    }
}

/// `d` = 1 / `a`, both of bank V, noted in `slot`; `mark`: the source is a group's result with that mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rcp {
    pub d: u8,
    pub a: u8,
    pub slot: u8,
    pub mark: Option<u8>,
}

impl Rcp {
    pub fn word(&self) -> Result<u32, Error> {
        if self.d > TOP || self.a > TOP || !(1..=3).contains(&self.slot) { return Err(Error::Encode(format!("{self:?}"))) }
        let mut w = 0u128;
        put(&mut w, &[9, 13, 19, 22], self.a as u32);
        put(&mut w, &[7, 8, 16, 20], self.d as u32);
        put(&mut w, &[14, 12], self.slot as u32);
        Ok(0x8880_001a | w as u32 | self.mark.map_or(0, |m| if m & 1 == 0 { 1 << 10 } else { 1 << 15 }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Group(Group),
    Move(Move),
    Rcp(Rcp),
}

impl Item {
    pub fn words(&self) -> Result<Vec<u32>, Error> {
        match self { Item::Group(g) => g.words(), Item::Move(m) => Ok(vec![m.word()?]), Item::Rcp(r) => Ok(vec![r.word()?]) }
    }
}

/// A program and what it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct General {
    pub words: Vec<u32>,
    pub items: Vec<Item>,
    /// Attributes in registers from V0 on.
    pub fetch: Vec<AttrFetch>,
    /// Registers of bank V in use, and the high word of the start, which counts the temporaries.
    pub registers: u8,
    pub doutu_hi: u32,
    /// Shared registers from [`BLOCK_REG`] on.
    pub block: Vec<BlockWord>,
    pub outputs: u8,
    pub varyings: Vec<VaryingSlot>,
}

/// One step of the program before registers are given out.
#[derive(Clone, Copy, Debug)]
struct Step {
    kind: Kind,
    a: Option<Val>,
    b: Option<Val>,
    c: Option<Val>,
    neg_a: bool,
    neg_c: bool,
    abs_c: bool,
    d: Option<Val>,
}

pub fn select(f: &Func, l: &Layout) -> Result<General, Error> {
    crate::passes::soft(f)?;
    if f.stage != Stage::Vertex || !f.is_scalar() {
        return Err(Error::Invalid("vgen::select needs an optimised scalar vertex function".into()));
    }
    let op = |v: Val| &f.insts[v as usize].op;
    // Attributes: packed from V0 in location order, as many words as are read or as the layout says.
    let mut most: BTreeMap<u32, u8> = BTreeMap::new();
    for i in &f.insts {
        if let Op::Input { input: Input::VertexAttr { location }, comp } = &i.op { let m = most.entry(*location).or_default(); *m = (*m).max(*comp) }
    }
    let half = |loc: u32| l.half_attrs.contains(&loc) || crate::passes::instance_attr(loc).is_some_and(|a| a.half);
    let (mut fetch, mut at) = (Vec::new(), 0u16);
    for (&location, &m) in &most {
        let least = if half(location) { m / 2 + 1 } else { m + 1 };
        let words = l.attr_words.iter().find(|a| a.0 == location).map_or(if location == crate::lower::MASK_LOCATION || location == crate::passes::TABLE_LOCATION { 4 } else { least }, |a| a.1);
        if words < least || words > 4 { return Err(no(format!("attribute {location} of {words} words"))) }
        fetch.push(AttrFetch { location, ao: at, words });
        at += words as u16;
    }
    // The constants in the order of their first use.
    let mut block: Vec<BlockWord> = Vec::new();
    let mut shared = |w: BlockWord| -> Result<Reg, Error> {
        let i = block.iter().position(|x| *x == w).unwrap_or_else(|| { block.push(w); block.len() - 1 });
        Ok(Reg::S(BLOCK_REG + i as u8))
    };
    // Where a value that no group makes lies.
    let mut fixed: BTreeMap<Val, Reg> = BTreeMap::new();
    let mut halves: BTreeMap<Val, (Reg, bool)> = BTreeMap::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut outs: Vec<(u8, Val)> = Vec::new();
    let mut var: Vec<(String, u8)> = Vec::new();
    for i in &f.insts {
        if let Op::Output { output: Output::Varying { key }, comp, .. } = &i.op {
            match var.iter_mut().find(|v| v.0 == *key) { Some(v) => v.1 = v.1.max(comp + 1), None => var.push((key.clone(), comp + 1)) }
        }
    }
    let mut varyings = Vec::new();
    let mut slot = 4u8;
    for (key, comps) in &var {
        if l.flat.contains(key) { return Err(no("a flat varying")) }
        varyings.push(VaryingSlot { key: key.clone(), first_slot: slot, comps: *comps, flat: false });
        slot += comps;
    }
    let plain = |kind, a, b, c, d| Step { kind, a, b, c, neg_a: false, neg_c: false, abs_c: false, d };
    // |x| that a maximum reads; the reciprocal of each divisor, a value the function does not have; products with one, which wait until they are needed.
    let mut absolute: BTreeMap<Val, Val> = BTreeMap::new();
    let mut inverse: BTreeMap<Val, Val> = BTreeMap::new();
    let mut late: Vec<Step> = Vec::new();
    let count = f.insts.len() as Val;
    for (v, i) in f.insts.iter().enumerate() {
        let v = v as Val;
        if !late.is_empty() && !matches!(i.op, Op::Output { .. }) {
            let mut needed = i.op.operands();
            if let Op::Select(p, ..) = i.op { needed.extend(op(p).operands()) }
            if needed.iter().any(|x| late.iter().any(|s| s.d == Some(*x))) { steps.append(&mut late) }
        }
        match &i.op {
            Op::Input { input: Input::VertexAttr { location }, comp } => {
                let a = fetch.iter().find(|a| a.location == *location).unwrap();
                if half(*location) { halves.insert(v, (Reg::V((a.ao + *comp as u16 / 2) as u8), comp % 2 == 1)); } else { fixed.insert(v, Reg::V((a.ao + *comp as u16) as u8)); }
            }
            Op::Input { input, .. } => return Err(no(format!("input {input:?}"))),
            // Integer constants are offsets of loads; one that is used otherwise has no register, which its user finds.
            Op::Const(_) => {}
            Op::LoadBuf { binding, offset } | Op::LoadHalf { binding, offset } => {
                let Op::Const(o) = op(*offset) else { return Err(no("a load at a computed place")) };
                let byte = o.first().copied().flatten().ok_or_else(|| no("a load at an undefined place"))?;
                fixed.insert(v, shared(if matches!(i.op, Op::LoadBuf { .. }) { BlockWord::F32 { binding: *binding, byte } } else { BlockWord::HalfToF32 { binding: *binding, byte } })?);
            }
            Op::Fma(a, b, c) => steps.push(plain(Kind::Fma, Some(*a), Some(*b), Some(*c), Some(v))),
            Op::Bin(BinOp::FDiv, a, b) => {
                let next = count + inverse.len() as Val;
                let r = *inverse.entry(*b).or_insert_with(|| { steps.push(plain(Kind::Rcp, Some(*b), None, None, Some(next))); next });
                late.push(plain(Kind::Mul, Some(*a), Some(r), None, Some(v)));
            }
            Op::Bin(o, a, b) => steps.push(match o {
                BinOp::FMul => plain(Kind::Mul, Some(*a), Some(*b), None, Some(v)),
                BinOp::FAdd => plain(Kind::Add, Some(*a), None, Some(*b), Some(v)),
                BinOp::FSub => Step { neg_c: true, ..plain(Kind::Add, Some(*a), None, Some(*b), Some(v)) },
                BinOp::FMin => plain(Kind::Min, Some(*a), None, Some(*b), Some(v)),
                BinOp::FMax => match (absolute.get(a), absolute.get(b)) {
                    (None, None) => plain(Kind::Max, Some(*a), None, Some(*b), Some(v)),
                    (None, Some(x)) => Step { abs_c: true, ..plain(Kind::Max, Some(*a), None, Some(*x), Some(v)) },
                    (Some(x), None) => Step { abs_c: true, ..plain(Kind::Max, Some(*b), None, Some(*x), Some(v)) },
                    _ => return Err(no("a maximum of two absolute values")),
                },
                _ => return Err(no(format!("{o:?}"))),
            }),
            Op::Cmp(..) => {}
            // Its user finds it, or finds no register.
            Op::FAbs(x) => { absolute.insert(v, *x); }
            Op::Select(p, t, e) => {
                let Op::Cmp(c, a, b) = op(*p) else { return Err(no("a select without a compare")) };
                let kind = match c {
                    Cmp::F { lt: true, eq: false, gt: false, unordered: false } => Kind::Less,
                    Cmp::F { lt: false, eq: true, gt: false, unordered: false } => Kind::Equal,
                    Cmp::F { lt: false, eq: false, gt: true, unordered: false } => Kind::Greater,
                    _ => return Err(no(format!("compare {c:?}"))),
                };
                // One compare for all selects behind it that ask the same.
                let last = steps.iter().rev().find(|s| matches!(s.kind, Kind::Less | Kind::Equal | Kind::Greater));
                if !last.is_some_and(|s| (s.kind, s.a, s.c) == (kind, Some(*a), Some(*b))) { steps.push(plain(kind, Some(*a), None, Some(*b), None)) }
                steps.push(plain(Kind::Sel, Some(*e), None, Some(*t), Some(v)));
            }
            Op::Output { output, comp, val } => {
                let d = match output {
                    Output::Position if *comp < 4 => *comp,
                    Output::Varying { key } => varyings.iter().find(|x| x.key == *key).unwrap().first_slot + comp,
                    _ => return Err(no(format!("output {output:?}"))),
                };
                outs.push((d, *val));
            }
            o => return Err(no(format!("{}", format!("{o:?}").split([' ', '(', '{']).next().unwrap_or("?")))),
        }
    }
    steps.append(&mut late);
    let n = slot;
    if outs.len() != n as usize || (0..n).any(|d| outs.iter().filter(|o| o.0 == d).count() != 1) { return Err(no("outputs that are not each written once")) }
    if n > 20 { return Err(no(format!("{n} outputs"))) }
    // A constant that is an operand or an output.
    let used: BTreeSet<Val> = steps.iter().flat_map(|s| [s.a, s.b, s.c]).flatten().chain(outs.iter().map(|o| o.1)).filter(|v| *v < count).collect();
    for &v in &used {
        if let Op::Const(c) = op(v) {
            let x = c.first().copied().flatten().ok_or_else(|| no("an undefined value"))?;
            fixed.insert(v, shared(BlockWord::Bits(x))?);
        }
    }
    // A half that a group reads would need its own operand form; one that goes to an output is made f32 on the way.
    if steps.iter().flat_map(|s| [s.a, s.b, s.c]).flatten().any(|v| halves.contains_key(&v)) { return Err(no("a half as an operand")) }
    if used.iter().any(|v| matches!(op(*v), Op::Cmp(..))) { return Err(no("a condition as a value")) }
    // Halves to outputs: each needs a step of its own. Last, when the arithmetic is done with its registers.
    let mut moves: Vec<Step> = Vec::new();
    for &(_, v) in &outs {
        if let Some(&(_, high)) = halves.get(&v) { if !moves.iter().any(|s| s.d == Some(v)) { moves.push(plain(Kind::Half { high }, None, None, Some(v), Some(v))) } }
    }
    let steps: Vec<Step> = steps.into_iter().chain(moves).collect();
    emit(&steps, &outs, &fixed, &halves, &fetch, at as u8).map(|(items, temporaries)| -> Result<General, Error> {
        let mut words = Vec::new();
        for i in &items { words.extend(i.words()?) }
        words.push(END);
        Ok(General { words, items, fetch: fetch.clone(), registers: at as u8, doutu_hi: high(temporaries), block: block.clone(), outputs: n, varyings: varyings.clone() })
    })?
}

/// Whether the program of `words` puts the high half of register V(`from`) into output `slot`, by the one group right before that output and nothing else: read by making each such pair of groups
/// and comparing, so what is not exactly one is none.
pub fn moves_high_half(words: &[u32], from: u8, slot: u8) -> bool {
    let mut groups: Vec<&[u32]> = Vec::new();
    let mut at = 0;
    for (i, w) in words.iter().enumerate() { if w >> 31 == 1 { groups.push(&words[at..=i]); at = i + 1 } }
    // An output's marks, waits and end say nothing of what it moves.
    const REST: u32 = 0xff << 16 & !(1 << 18 | 1 << 19) | 3 << 24;
    let mut found = 0;
    for (i, g) in groups.iter().enumerate() {
        let [w] = g else { continue };
        for d in 0..=TOP {
            for turn in 1..=3 {
                let Ok(o) = crate::vertex::group(slot, crate::vertex::Src::R(d), turn, false) else { continue };
                if (w ^ o) & !REST != 0 { continue }
                let mark = match (w >> 16 & 1, w >> 17 & 1) { (1, 0) => 0, (0, 1) => 1, _ => return false };
                let made = |wait| Group { kind: Kind::Half { high: true }, a: None, b: None, c: Some(Reg::V(from)), neg_a: false, neg_c: false, abs_c: false, d: Reg::V(d), mark: Some(mark), wait, hand_b: false }.words();
                if i == 0 || ![None, Some(1), Some(2), Some(3)].into_iter().any(|x| made(x).is_ok_and(|m| m == groups[i - 1])) { return false }
                found += 1;
            }
        }
    }
    found == 1
}

/// The start's high word for so many temporaries: they come in twos (0 to 3 temporaries in the 411 captured vertex
/// programs whose groups all read; iOS's live ones have 16, 17, 21 and 25 and the start says 16, 18, 22 and 26).
pub fn high(temporaries: u8) -> u32 {
    2 * (temporaries as u32).div_ceil(2)
}

/// Registers and waits. -> the items, and how many temporaries they use.
fn emit(steps: &[Step], outs: &[(u8, Val)], fixed: &BTreeMap<Val, Reg>, halves: &BTreeMap<Val, (Reg, bool)>, fetch: &[AttrFetch], fetched: u8) -> Result<(Vec<Item>, u8), Error> {
    let mut reg: BTreeMap<Val, Reg> = fixed.clone();
    // The last step that reads each register the fetch fills, and each value.
    let mut last: BTreeMap<Val, usize> = BTreeMap::new();
    let mut held: BTreeMap<Reg, usize> = BTreeMap::new();
    for (i, s) in steps.iter().enumerate() {
        for v in [s.a, s.b, s.c].into_iter().flatten() {
            last.insert(v, i);
            let at = halves.get(&v).map(|h| h.0).or(fixed.get(&v).copied());
            if let Some(r @ Reg::V(_)) = at { held.insert(r, i); }
        }
    }
    // A reciprocal reads its source at its own pace: the source stands until the first step that reads the result, which waits for it. Both lie in bank V, as in every capture but one form.
    let mut in_v: BTreeSet<Val> = BTreeSet::new();
    let mut sources: BTreeSet<Val> = BTreeSet::new();
    for s in steps.iter().filter(|s| s.kind == Kind::Rcp) {
        let (a, d) = (s.a.unwrap(), s.d.unwrap());
        let read = steps.iter().position(|x| [x.a, x.b, x.c].contains(&Some(d))).ok_or_else(|| no("a reciprocal nobody reads"))?;
        let e = last.get_mut(&a).unwrap();
        *e = (*e).max(read);
        match fixed.get(&a) { Some(r @ Reg::V(_)) => { let e = held.get_mut(r).unwrap(); *e = (*e).max(read) } Some(_) => return Err(no("the reciprocal of a uniform")), None => {} }
        in_v.extend([a, d]);
        sources.insert(a);
        if outs.iter().any(|o| o.1 == a || o.1 == d) { return Err(no("a reciprocal or its source as an output")) }
    }
    // Slots of reciprocals nobody has waited for yet, by result.
    let mut busy: BTreeMap<Val, u8> = BTreeMap::new();
    let mut marks: BTreeMap<Val, u8> = BTreeMap::new();
    // `held`: what stands in a register, until which step. Results go to the fetched registers and to temporaries.
    let fetched = fetch.iter().map(|a| a.ao as u8 + a.words).max().unwrap_or(0).max(fetched).min(TOP + 1);
    let mut temporaries = 0u8;
    let mut items: Vec<Item> = Vec::new();
    // Registers an output may still read.
    let mut pending: BTreeSet<Reg> = BTreeSet::new();
    let (mut slot, mut mark) = (0u8, 0u8);
    // In turn, but not a slot a reciprocal still has.
    fn turn(slot: &mut u8, busy: &BTreeMap<Val, u8>) -> Result<u8, Error> {
        if busy.len() > 2 { return Err(no("more than two reciprocals at once")) }
        loop { *slot = *slot % 3 + 1; if !busy.values().any(|b| b == slot) { return Ok(*slot) } }
    }
    let out = |items: &mut Vec<Item>, pending: &mut BTreeSet<Reg>, slot: u8, d: u8, from: Reg, mark: Option<u8>| {
        if !matches!(from, Reg::S(_)) { pending.insert(from); }
        items.push(Item::Move(Move { d, from, slot, mark, waits: 0, last: false }));
    };
    // Outputs that no group makes: the fetched registers, then the constants, each group from the last output down as the vendor's.
    let mut early: Vec<(u8, Reg)> = outs.iter().filter_map(|(d, v)| fixed.get(v).map(|r| (*d, *r))).collect();
    early.sort_by_key(|(d, r)| (matches!(r, Reg::S(_)), std::cmp::Reverse(*d)));
    for (d, r) in early { out(&mut items, &mut pending, turn(&mut slot, &busy)?, d, r, None) }
    for (i, s) in steps.iter().enumerate() {
        let find = |v: Option<Val>| -> Result<Option<Reg>, Error> {
            v.map(|v| halves.get(&v).filter(|_| matches!(s.kind, Kind::Half { .. })).map(|h| h.0).or(reg.get(&v).copied()).ok_or_else(|| no("a value without a register"))).transpose()
        };
        let (mut a, mut b, mut c) = (find(s.a)?, find(s.b)?, find(s.c)?);
        let (mut kind, mut neg_a, mut neg_c) = (s.kind, s.neg_a, s.neg_c);
        let is_s = |r: Option<Reg>| matches!(r, Some(Reg::S(_)));
        match kind {
            // B is always a V register.
            Kind::Mul | Kind::Fma if is_s(b) => std::mem::swap(&mut a, &mut b),
            // The uniform in A, as nearly every capture has it.
            _ if s.abs_c && is_s(c) => return Err(no("the absolute value of a uniform")),
            Kind::Add | Kind::Min | Kind::Max if is_s(c) && !is_s(a) && !s.abs_c => { std::mem::swap(&mut a, &mut c); std::mem::swap(&mut neg_a, &mut neg_c) }
            _ => {}
        }
        if is_s(b) || matches!(kind, Kind::Add | Kind::Min | Kind::Max) && is_s(a) && is_s(c) { return Err(no("an operation on uniforms alone (the CPU's to do)")) }
        if matches!(kind, Kind::Less | Kind::Greater) && is_s(a) && !is_s(c) {
            std::mem::swap(&mut a, &mut c);
            kind = if kind == Kind::Less { Kind::Greater } else { Kind::Less };
        }
        for v in [s.a, s.b, s.c].into_iter().flatten() { busy.remove(&v); }
        // Registers whose last reader this step is are free for its result: a group reads before it writes.
        held.retain(|_, e| *e > i);
        let mut d = Reg::V(0);
        let mine: Vec<u8> = s.d.map_or(vec![], |v| outs.iter().filter(|o| o.1 == v).map(|o| o.0).collect());
        if let Some(v) = s.d {
            let pool: Vec<Reg> = (0..fetched).map(Reg::V).chain((0..temporaries).map(Reg::T)).filter(|r| !held.contains_key(r) && (matches!(r, Reg::V(_)) || !in_v.contains(&v))).collect();
            // One nothing waits on, else one an output reads, else a new temporary.
            d = match pool.iter().find(|r| !pending.contains(r)).or(pool.first()) {
                Some(r) => *r,
                None if in_v.contains(&v) => return Err(no("no register for a reciprocal")),
                None => { temporaries += 1; Reg::T(temporaries - 1) }
            };
            if matches!(d, Reg::T(t) if t > TOP_T) { return Err(no(format!("more than {} temporaries", TOP_T + 1))) }
            // `wait` puts one before this group if an output still reads the register; it ends all that came before.
            if pending.contains(&d) { pending.clear() }
            reg.insert(v, d);
            if let Some(&e) = last.get(&v) { held.insert(d, e); }
        }
        if kind == Kind::Rcp {
            let (Some(Reg::V(a)), Reg::V(d)) = (a, d) else { return Err(no("a reciprocal outside the fetched registers")) };
            let slot = turn(&mut slot, &busy)?;
            items.push(Item::Rcp(Rcp { d, a, slot, mark: marks.remove(&s.a.unwrap()) }));
            busy.insert(s.d.unwrap(), slot);
            continue;
        }
        let read = s.d.is_some_and(|v| sources.contains(&v));
        // The marks in turn, but not one a reciprocal has still to take.
        let m = if mine.is_empty() && !read { None } else {
            if marks.values().any(|m| *m == mark) { mark ^= 1 }
            if marks.values().any(|m| *m == mark) { return Err(no("both marks wait for reciprocals")) }
            mark ^= 1;
            Some(mark ^ 1)
        };
        if let (true, Some(m)) = (read, m) { marks.insert(s.d.unwrap(), m); }
        items.push(Item::Group(Group { kind, a, b, c, neg_a, neg_c, abs_c: s.abs_c, d, mark: m, wait: None, hand_b: false }));
        for (k, o) in mine.iter().enumerate() { out(&mut items, &mut pending, turn(&mut slot, &busy)?, *o, d, m.filter(|_| k == 0)) }
    }
    wait(&mut items)?;
    Ok((items, temporaries))
}

/// Holds a program to the rules every capture keeps, from its items alone: no register is written while an output may still read it, each output that reads a group's result first waits for its
/// mark, a select has its compare, registers are written before they are read, and the last group is the last output. `fetched`: registers V0 up that the fetch fills; `shared`: those the
/// constants fill.
pub fn check(items: &[Item], outputs: u8, fetched: u8, shared: std::ops::Range<u8>) -> Result<(), String> {
    let mut known: BTreeSet<(u8, u8)> = (0..fetched).map(|r| (0, r)).collect();
    let key = |r: Reg| match r { Reg::V(r) => Some((0, r)), Reg::T(r) => Some((1, r)), Reg::I(r) => Some((2, r)), Reg::S(_) => None };
    let (mut pending, mut count, mut slots) = (BTreeMap::<(u8, u8), u32>::new(), 0u32, [0u32; 3]);
    let mut marks: BTreeMap<(u8, u8), u8> = BTreeMap::new();
    // Reciprocals nobody waited for: slot, source, result.
    let mut open: Vec<(u8, (u8, u8), (u8, u8))> = Vec::new();
    let plain = !items.iter().any(|i| matches!(i, Item::Rcp(_)));
    let mut compared = false;
    let mut done = BTreeSet::new();
    for (i, x) in items.iter().enumerate() {
        let read = |known: &BTreeSet<(u8, u8)>, open: &[(u8, (u8, u8), (u8, u8))], r: Reg| match r { Reg::S(r) => shared.contains(&r), r => known.contains(&key(r).unwrap()) && !open.iter().any(|o| Some(o.2) == key(r)) };
        let free = |open: &[(u8, (u8, u8), (u8, u8))], d: (u8, u8)| !open.iter().any(|o| o.1 == d || o.2 == d);
        let mut waits = 0u8;
        match x {
            Item::Move(m) => {
                count += 1;
                if !read(&known, &open, m.from) || !done.insert(m.d) { return Err(format!("item {i}: {m:?} reads nothing or writes twice")) }
                let turn = !(1..=3).contains(&m.slot) || open.iter().any(|o| o.0 == m.slot) || plain && m.slot as u32 != (count - 1) % 3 + 1;
                if turn || m.last != (i + 1 == items.len()) || m.last && m.waits >> (m.slot - 1) & 1 == 0 { return Err(format!("item {i}: slot or end of {m:?}")) }
                slots[m.slot as usize - 1] = count;
                match key(m.from) {
                    Some(k) => {
                        if marks.remove(&k) != m.mark { return Err(format!("item {i}: mark of {m:?}")) }
                        pending.insert(k, count);
                    }
                    None if m.mark.is_some() => return Err(format!("item {i}: a mark for a constant")),
                    None => {}
                }
                waits = m.waits;
            }
            Item::Rcp(r) => {
                let (a, d) = ((0, r.a), (0, r.d));
                if !read(&known, &open, Reg::V(r.a)) || open.iter().any(|o| o.0 == r.slot) || !(1..=3).contains(&r.slot) { return Err(format!("item {i}: source or slot of {r:?}")) }
                if marks.remove(&a) != r.mark { return Err(format!("item {i}: mark of {r:?}")) }
                if pending.contains_key(&d) || !free(&open, d) || marks.contains_key(&d) { return Err(format!("item {i}: {r:?} writes a register in use")) }
                known.insert(d);
                open.push((r.slot, a, d));
            }
            Item::Group(g) => {
                if ![g.a, g.b, g.c].iter().flatten().all(|r| read(&known, &open, *r)) { return Err(format!("item {i}: {g:?} reads what is not there")) }
                if g.hand_b { known.insert((2, 0)); }
                match g.kind {
                    Kind::Less | Kind::Equal | Kind::Greater => compared = true,
                    _ => {
                        let d = key(g.d).ok_or("a result in a shared register")?;
                        if g.kind == Kind::Sel && !compared { return Err(format!("item {i}: a select without a compare")) }
                        if pending.contains_key(&d) { return Err(format!("item {i}: {:?} is written while an output reads it", g.d)) }
                        if !free(&open, d) { return Err(format!("item {i}: {:?} is written while a reciprocal has it", g.d)) }
                        // A mark nobody waited for would be taken by the next output.
                        if marks.values().any(|m| Some(*m) == g.mark) || marks.contains_key(&d) { return Err(format!("item {i}: a mark is set twice")) }
                        known.insert(d);
                        if let Some(m) = g.mark { marks.insert(d, m); }
                    }
                }
                if let Some(s) = g.wait { waits = 1 << (s - 1) }
            }
        }
        for s in (1..=3u8).filter(|s| waits >> (s - 1) & 1 == 1) {
            let to = slots[s as usize - 1];
            pending.retain(|_, c| *c > to);
            open.retain(|o| o.0 != s);
        }
    }
    if !marks.is_empty() || !open.is_empty() || done.len() != outputs as usize { return Err("marks, reciprocals or outputs at the end".into()) }
    Ok(())
}

impl General {
    pub fn check(&self) -> Result<(), String> {
        let top = self.items.iter().filter_map(|i| match i { Item::Group(Group { d: Reg::V(d), kind, .. }) if !matches!(kind, Kind::Less | Kind::Equal | Kind::Greater) => Some(*d + 1), _ => None }).max().unwrap_or(0);
        let fetched = self.fetch.iter().map(|a| a.ao as u8 + a.words).max().unwrap_or(0);
        if top.max(fetched) > self.registers { return Err("registers that are not counted".into()) }
        check(&self.items, self.outputs, fetched, BLOCK_REG..BLOCK_REG + self.block.len() as u8)
    }
}

/// iOS's matrix with up to two scaled coordinates and a half colour, each multiply and each add rounded by itself, as the vendor compiles it when it must not fuse them (learn9 `v9_pp_*`: the
/// six forms, every word; test `kept_apart_is_the_vendors`). Position = ((m1 * y + m0 * x) + m2 * z) + m3 * w per component, coordinate = scale * value + offset.
/// Registers: position V0-V3, the coordinates' values behind them, then the colour's two; the matrix from S(`matrix`) up, the coordinates' {scale, offset} from S(`so`) up.
/// -> the words, and the start's high word.
pub fn apart(coordinates: u8, colour: bool, matrix: u8, so: u8) -> Result<(Vec<u32>, Vec<Item>, u32), Error> {
    use Reg::{I, S, T, V};
    let mut items: Vec<Item> = Vec::new();
    let (mut count, mut mark) = (0u32, 0u8);
    let g = |kind, a, b, c, d| Group { kind, a, b, c, neg_a: false, neg_c: false, abs_c: false, d, mark: None, wait: None, hand_b: false };
    let mul = |s: u8, b: Reg, d: Reg| g(Kind::Mul, Some(S(s)), Some(b), None, d);
    let add = |a: Reg, c: Reg, d: Reg| g(Kind::Add, Some(a), None, Some(c), d);
    // A group whose result goes to output `o`, and that output.
    let mut result = |items: &mut Vec<Item>, x: Group, o: u8| {
        items.push(Item::Group(Group { mark: Some(mark), ..x }));
        count += 1;
        items.push(Item::Move(Move { d: o, from: x.d, slot: ((count - 1) % 3) as u8 + 1, mark: Some(mark), waits: 0, last: false }));
        mark ^= 1;
    };
    let first = 4 + 2 * coordinates;
    // Two registers for the rows' sums: the colour's once it is out, else temporaries.
    let (p, q) = if colour { (V(first), V(first + 1)) } else { (T(0), T(1)) };
    if colour {
        let out = first;
        for (c, d) in [(3u8, T(0)), (2, V(first + 1)), (1, V(first + 1)), (0, V(first))] { result(&mut items, g(Kind::Half { high: c % 2 == 1 }, None, None, Some(V(first + c / 2)), d), out + c) }
    }
    let m = |c: u8, r: u8| matrix + 4 * c + r;
    let sums = [I(1), p, q, V(0)];
    for r in 0..4u8 {
        // m0 * x in the register its sum goes to; row 0's sum is handed on.
        let x = [p, p, q, V(0)][r as usize];
        items.push(Item::Group(mul(m(1, r), V(1), I(0))));
        items.push(Item::Group(mul(m(0, r), V(0), x)));
        items.push(Item::Group(add(x, I(0), sums[r as usize])));
    }
    items.push(Item::Group(Group { hand_b: true, ..mul(m(2, 0), V(2), V(1)) }));
    items.push(Item::Group(add(V(1), I(1), I(1))));
    for (r, from, to) in [(1, p, V(1)), (2, q, p), (3, V(0), V(0))] {
        items.push(Item::Group(mul(m(2, r), if r == 1 { I(0) } else { V(2) }, I(0))));
        items.push(Item::Group(add(I(0), from, to)));
    }
    items.push(Item::Group(Group { hand_b: true, ..mul(m(3, 0), V(3), V(2)) }));
    result(&mut items, add(V(2), I(1), V(2)), 0);
    for (r, from, to) in [(1, V(1), V(1)), (2, p, V(1)), (3, V(0), V(0))] {
        items.push(Item::Group(mul(m(3, r), if r == 1 { I(0) } else { V(3) }, I(0))));
        result(&mut items, add(I(0), from, to), r);
    }
    for u in 0..coordinates {
        for c in 0..2 {
            items.push(Item::Group(mul(so + 4 * u + c, V(4 + 2 * u + c), I(0))));
            result(&mut items, add(S(so + 4 * u + 2 + c), I(0), V(0)), 4 + 2 * u + c);
        }
    }
    wait(&mut items)?;
    let mut words = Vec::new();
    for i in &items { words.extend(i.words()?) }
    words.push(END);
    // One temporary with a colour, two without.
    Ok((words, items, high(2 - colour as u8)))
}

/// [`apart`] for `f`, a function whose fused program `p` is one a capture holds (`doutu_hi`): the words, the start's high word, and the constants from S(first of the three) up.
/// None: `f` states some multiply-add as fused, or adds in another order, so that program would round otherwise.
pub fn apart_of(f: &Func, p: &crate::vertex::VertexProgram) -> Result<Option<(Vec<u32>, u32, u8, Vec<BlockWord>)>, Error> {
    let op = |v: Val| &f.insts[v as usize].op;
    if p.doutu_hi.is_none() || f.insts.iter().any(|i| matches!(i.op, Op::Fma(..))) { return Ok(None) }
    let (m, so) = match &p.shared_dmas[..] { [m] => (m, None), [so, m] => (m, Some(so)), _ => return Ok(None) };
    let coordinates = so.map_or(0, |s| s.words / 4) as u8;
    let colour = p.outputs == 8 + 2 * coordinates;
    if m.words != 16 || p.outputs != 4 + 2 * coordinates + 4 * colour as u8 || p.fetch.first().map(|a| (a.ao, a.words)) != Some((0, 4)) { return Ok(None) }
    // The uniform's byte and the attribute's component of a product.
    let term = |v: Val| -> Option<(u32, u32, u8)> {
        let Op::Bin(BinOp::FMul, a, b) = *op(v) else { return None };
        let one = |a: Val, b: Val| match (op(a), op(b)) {
            (Op::LoadBuf { binding, offset }, Op::Input { input: Input::VertexAttr { .. }, comp }) => match op(*offset) { Op::Const(o) => Some((*binding, o.first().copied()??, *comp)), _ => None },
            _ => None,
        };
        one(a, b).or_else(|| one(b, a))
    };
    let sum = |v: Val| match *op(v) { Op::Bin(BinOp::FAdd, a, b) => Some((a, b)), _ => None };
    for i in &f.insts {
        let Op::Output { output, comp, val } = &i.op else { continue };
        let ok = match output {
            // ((m1 * y + m0 * x) + m2 * z) + m3 * w, each sum either way round
            Output::Position => {
                let want = |c: u32| Some((m.binding, m.offset + 16 * c + 4 * *comp as u32, c as u8));
                let mut v = *val;
                (2..4).rev().all(|c| sum(v).is_some_and(|(a, b)| { let (t, rest) = if term(a) == want(c) { (true, b) } else { (term(b) == want(c), a) }; v = rest; t }))
                    && sum(v).is_some_and(|(a, b)| (term(a), term(b)) == (want(0), want(1)) || (term(a), term(b)) == (want(1), want(0)))
            }
            Output::Varying { .. } if matches!(op(*val), Op::Input { .. }) => true,
            Output::Varying { .. } => sum(*val).is_some_and(|(a, b)| term(a).or(term(b)).is_some()),
            _ => false,
        };
        if !ok { return Ok(None) }
    }
    let first = if coordinates == 0 { 3 } else { 7 };
    let (words, items, hi) = apart(coordinates, colour, first, first + 16)?;
    let fetched = p.fetch.iter().map(|a| a.ao as u8 + a.words).max().unwrap_or(0);
    let block: Vec<BlockWord> = std::iter::once(m).chain(so).flat_map(|d| (0..d.words).map(|i| BlockWord::F32 { binding: d.binding, byte: d.offset + 4 * i })).collect();
    check(&items, p.outputs, fetched, first..first + block.len() as u8).map_err(Error::Encode)?;
    Ok(Some((words, hi, first, block)))
}

/// Puts the waits where they are needed and no earlier: a register an output reads is written again only behind a wait, which the group right before the writer has; a reciprocal's result is read,
/// and its registers are written, only behind a wait for its slot, on the last group or output before that has none. And the end.
fn wait(items: &mut [Item]) -> Result<(), Error> {
    let registers = |i: &Item| -> (Vec<Reg>, Option<Reg>) {
        match i {
            Item::Move(m) => (vec![m.from], None),
            Item::Rcp(r) => (vec![Reg::V(r.a)], Some(Reg::V(r.d))),
            Item::Group(g) => ([g.a, g.b, g.c].into_iter().flatten().collect(), (!matches!(g.kind, Kind::Less | Kind::Equal | Kind::Greater)).then_some(g.d)),
        }
    };
    // Sets the wait for `slot` on the last item of `from..to` that can carry it.
    fn carry(items: &mut [Item], from: usize, to: usize, slot: u8) -> Result<(), Error> {
        for i in (from..to).rev() {
            match &mut items[i] {
                Item::Move(m) => { m.waits |= 1 << (slot - 1); return Ok(()) }
                Item::Group(g) if g.wait.is_none_or(|w| w == slot) => { g.wait = Some(slot); return Ok(()) }
                _ => {}
            }
        }
        Err(no("no group that could wait"))
    }
    let mut pending: Vec<Reg> = Vec::new();
    let (mut slot, mut at) = (0, 0);
    for i in 0..items.len() {
        if let Item::Move(m) = items[i] { pending.push(m.from); (slot, at) = (m.slot, i); continue }
        if registers(&items[i]).1.is_some_and(|d| pending.contains(&d)) { carry(items, at, i, slot)?; pending.clear() }
    }
    for i in 0..items.len() {
        let Item::Rcp(r) = items[i] else { continue };
        let (a, d) = (Reg::V(r.a), Reg::V(r.d));
        let user = (i + 1..items.len()).find(|&j| { let (reads, writes) = registers(&items[j]); reads.contains(&d) || writes.is_some_and(|w| w == a || w == d) }).ok_or_else(|| no("a reciprocal nobody reads"))?;
        carry(items, i + 1, user, r.slot)?;
    }
    match items.last_mut() {
        Some(Item::Move(m)) => { m.last = true; m.waits |= 1 << (m.slot - 1); Ok(()) }
        _ => Err(no("a program that does not end in an output")),
    }
}
