//! The legaliser: turns one IR operation into a catalogue form, rewriting operands whose kinds have no proven form.
//!
//! Rewrites (each one says what it does to rounding):
//! - `a - b` -> `a + (-b)` with the negate bit of b's slot: exact (negation is a sign flip).
//! - `-k` for a table constant k -> `k` with the negate bit of its slot: exact.
//! - commutative operands swapped (mul, add, min, max, the two fma factors): exact for mul/add/fma; for min/max the
//!   result is the same except possibly the sign of a zero result when the inputs are +0 and -0 (Metal leaves that
//!   unspecified; the GPU's choice is not measured).
//! - a constant with no proven form in that slot -> a shared register holding it (a literal the driver puts in the
//!   DMA'd block, as vertex.rs does for vertex literals from S2): exact, costs one shared register.
//! - `x * k + y` (an fmul with one use, then an fadd/fsub) -> `fma(x, k, y)` only when k = +-2^n: the product is then
//!   exact, so one rounding equals two, EXCEPT when x*k is subnormal (or overflows): then the separate multiply rounds
//!   (or flushes, if the GPU flushes denormals: not measured) and the fma does not. No other contraction is done.
//! - `fma(x, k, y)` -> `x * k` then `+ y` (the split) under the same condition. No proven form lets a float add read a
//!   computed value today (fragment: only fma C and moves read the temporary; vertex: only forwarding), so the split
//!   is never chosen; `split_is_exact` is the rule a later form can use.

use super::catalogue::{catalogue, Dst, Form, Kind, Op, Proof, Regs, Slot, Stage};

/// An operand as the selector sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opd {
    /// A register of a known kind and number (shared, attribute).
    Reg(Kind, u8),
    /// A constant (f32 bits).
    K(u32),
    /// A value computed by an earlier group (lives in a temporary).
    V(u32),
}

/// True if `bits` is +-2^n as a normal f32 (so x * k is exact unless the product leaves the normal range).
pub fn pow2(bits: u32) -> bool {
    let e = (bits >> 23) & 0xff;
    bits & 0x7f_ffff == 0 && e != 0 && e != 0xff
}

/// True if fma(x, k, y) may be split into a multiply and an add with the same result (normal product).
pub fn split_is_exact(k: u32) -> bool {
    pow2(k)
}

fn fits(s: &Option<Slot>, o: Option<Opd>, temp_reg: Option<u8>) -> Option<Option<u8>> {
    match (s, o) {
        (None, None) => Some(None),
        (
            Some(Slot {
                kind: Kind::Table(b),
                ..
            }),
            Some(Opd::K(k)),
        ) if *b == k => Some(None),
        (Some(Slot { kind, regs }), Some(Opd::Reg(k, r)))
            if kind == &k && r < 64 && (regs >> r) & 1 == 1 =>
        {
            Some(Some(r))
        }
        (
            Some(Slot {
                kind: Kind::Temp,
                regs,
            }),
            Some(Opd::V(_)),
        ) => {
            let r = temp_reg.unwrap_or(regs.trailing_zeros() as u8);
            ((regs >> r) & 1 == 1).then_some(Some(r))
        }
        _ => None,
    }
}

/// A chosen form and its source registers (A, B, C).
#[derive(Clone, Copy, Debug)]
pub struct Pick {
    pub form: &'static Form,
    pub regs: Regs,
}

/// Find a form for `op` with operands `srcs` (semantic order, each with a negate flag) writing a destination of the
/// same variant as `dst`. Tries the slot orders the operation allows. Preference: the vendor's (A = the higher shared
/// register), then the stronger proof.
pub fn pick(stage: Stage, op: Op, srcs: &[(Opd, bool)], dst: Dst) -> Option<Pick> {
    // candidate placements: (A, B, C) operand indices and negate of A / C
    let mut places: Vec<[Option<usize>; 3]> = vec![];
    match (op, srcs.len()) {
        (Op::FMul, 2) => places.extend([[Some(0), Some(1), None], [Some(1), Some(0), None]]),
        (Op::FAdd | Op::FMin | Op::FMax, 2) => {
            places.extend([[Some(0), None, Some(1)], [Some(1), None, Some(0)]])
        }
        (Op::FFma, 3) => places.extend([[Some(0), Some(1), Some(2)], [Some(1), Some(0), Some(2)]]),
        (Op::FMov, 1) => places.push([None, None, Some(0)]),
        _ => return None,
    }
    let mut best: Option<(Pick, (bool, Proof))> = None;
    for f in catalogue().iter().filter(|f| {
        f.stage == stage
            && f.op == op
            && std::mem::discriminant(&f.dst) == std::mem::discriminant(&dst)
    }) {
        for p in &places {
            // negates: on A / C as the row has them; a negated factor of mul or of fma's B has no row
            let neg = |i: Option<usize>| i.map_or(false, |i| srcs[i].1);
            if neg(p[0]) != f.neg_a || neg(p[2]) != f.neg_c || neg(p[1]) {
                continue;
            }
            if f.abs {
                continue;
            }
            let o = |i: Option<usize>| i.map(|i| srcs[i].0);
            let (Some(a), Some(b), Some(c)) = (
                fits(&f.slots[0], o(p[0]), None),
                fits(&f.slots[1], o(p[1]), None),
                fits(&f.slots[2], o(p[2]), None),
            ) else {
                continue;
            };
            let regs = [a, b, c];
            // vendor order: A holds the higher shared register (b00, flt 5.2)
            let shared = |i: Option<usize>| match i.map(|i| srcs[i].0) {
                Some(Opd::Reg(Kind::Shared | Kind::Attr, r)) => Some(r),
                _ => None,
            };
            let others = [shared(p[1]), shared(p[2])];
            let vendor = shared(p[0]).map_or(true, |ra| others.iter().flatten().all(|&r| ra >= r));
            let key = (vendor, f.proof);
            if best.as_ref().map_or(true, |(_, k)| key > *k) {
                best = Some((Pick { form: f, regs }, key));
            }
        }
    }
    best.map(|b| b.0)
}

/// Words in a group list.
pub fn words_of(g: &[Vec<u32>]) -> usize {
    g.iter().map(|x| x.len()).sum()
}
