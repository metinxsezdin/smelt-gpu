//! Fixed-function-style f16 fragment shaders with a live c0 in-place read: `fixed_frag_lph_cph`.
//!
//! Attachments: `c0` BGRA8Unorm (stored, tile offset 0), `c1` RGBA16Float (memoryless), `c2` R32Float (memoryless)
//! (TARGET4-NOTES, `capios` `ff1_unpremul`/`ff2_cmpsel` and `capff2` `fv1`..`fv4`, INTR-NOTES 11.w / capff2).
//!
//! Decoded from named fields across the 6 captures:
//! - Tile read of `c0`: `isel::tile_read_word(0, 1, 0)` (`0x802008ac`).
//! - f16 `max(x, k)` with inline constant: `0.0625` vs `0.125` in bits `[19, 20, 29]` of word 0 and bit 17 of word 2;
//!   any other constant is refused by name.
//! - f16 reciprocal step (`1 / x`): base `0x0005765a`, 1-word (`bit 31 = 1`) when `max` is present (`ff1`/`fv1`) and
//!   2-word (followed by `0x80000600`) when `max` is absent (`fv2`).
//! - f16 compare against `0.0`: `>` vs `>=` in word 1 bits 12 and 16 (`44` and `48` overall); `>=` compiles as the
//!   inverted compare (`<`) with the two predicated arm blocks swapped (`fv3`). Other comparisons (`<=`, `<`, `==`,
//!   `!=`) and non-zero RHS are refused by name.
//! - Two predicated 3-channel arm blocks (`d.rgb * p.c.a` and `1.0 - d.rgb`): ordered `(true_arm, false_arm)` for `>`
//!   and swapped `(false_arm, true_arm)` for `>=`, placed into the 6 predicated arm slots with word 1 bit 31 set on
//!   the 2-word first-arm slots (ch0, ch2) and cleared before word 2 on the 3-word slots.
//!
//! Unseparated / uncaptured pieces (refused by `encode`):
//! - `fv2` no-max `d.a` multiply (`g03`: seen once, scheduling/slot bits unseparated from `ff1`/`fv1`),
//! - `ff1` `d.rgb` setup and `d.rgb * rcp` multiply ordering (`g06..g10`: unseparated across channels),
//! - `ff2` `d` setup (`g03..g04`), unpredicated channel (`g10`), and post-select merge (`g13`),
//! - general f16 inline constants, `<=`/other comparisons, real control-flow branches, and `Op::LoadHalf`.

use crate::ir::{BinOp, Cmp, Func, Input, Op, Output, Scalar, Stage, V};
use crate::isel::tile_read_word;
use crate::varying::put;
use crate::Error;

/// The one accepted 3-target format set, colour 0..2 (c0 stored, c1/c2 memoryless).
pub const FORMATS: [&str; 3] = ["BGRA8Unorm", "RGBA16Float", "R32Float"];
/// Tile word offset of the BGRA8 colour 0 in that layout.
pub const C0_OFFSET: u32 = 0;

/// Single-group fixed constants, each observed unchanged in 3+ captures:
/// - `START_MARK`: 6/6 (`ff1`, `ff2`, `fv1`..`fv4`) and FLOW-NOTES / `tileread_f32::PRE1`.
/// - `UNPACK_C0`: 6/6 (`ff1`, `ff2`, `fv1`..`fv4`), unorm8 unpack of `c0`.
/// - `FF1_WRITE`: 3/3 (`ff1`, `fv1`, `fv2`) c0 write.
/// - `FF2_WRITE`: 3/3 (`ff2`, `fv3`, `fv4`) c0 write (also `intr.py MIXWRITE`).
/// - `END`: 6/6 (`ff1`, `ff2`, `fv1`..`fv4`) program end.
pub const START_MARK: u32 = 0x8001_01dc;
pub const UNPACK_C0: [u32; 2] = [0x4003_81ca, 0x8073_1210];
pub const FF1_WRITE: u32 = 0x8013_f0aa;
pub const FF2_WRITE: u32 = 0x8052_64ea;
pub const END: u32 = 0x8000_031c;

/// f16 `max(d.a, k)` group with constant bits `[19, 20, 29, 81]` cleared (`ff1`/`fv1`).
pub const MAX_CONST_BASE: [u32; 3] = [0x0083_ac53, 0x0061_1818, 0x8000_8400];
/// Constant-varying bits across `0.0625` (`ff1`) and `0.125` (`fv1`): word 0 bits 19, 20, 29 and word 2 bit 17 (81).
pub const MAX_CONST_BITS: [usize; 4] = [19, 20, 29, 81];

/// f16 reciprocal step base word (`A=3, C=1, dst=3, add=1`; end bit 31 cleared).
pub const RCP_BASE: u32 = 0x0005_765a;
/// Schedule/end word appended to `RCP_BASE` when the `max` group is absent (`fv2`).
pub const RCP_NOMAX_TAIL: u32 = 0x8000_0600;

/// f16 `compare against 0.0` base words (`ff2`/`fv4` `>` form; word 1 bits 12 and 16 cleared).
pub const CMP_BASE: [u32; 2] = [0x0444_17fd, 0x8042_0809];
/// Condition field bits in the compare group: word 1 bits 12 and 16 (overall bits 44 and 48).
pub const CMP_COND_BITS: [usize; 2] = [44, 48];

/// Word 1 bit 31 (overall bit 63): end-of-group bit on 2-word predicated first-arm slots (`0x88..` vs `0x08..`).
pub const ARM_W1_END_BIT: u32 = 1 << 31;

/// Unpredicated common channel group (`g10` between arm slots in `ff2`, `fv3`, `fv4`; seen 3/3).
pub const CMPSEL_MID_GROUP: [u32; 2] = [0x0404_17ad, 0x8040_0809];

/// Captured comparison operators for the f16 compare+select shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
}

impl CmpOp {
    fn from_ir(c: Cmp) -> Option<Self> {
        match c {
            Cmp::F { lt: false, eq: false, gt: true, .. } => Some(Self::Gt),
            Cmp::F { lt: false, eq: true, gt: true, .. } => Some(Self::Ge),
            Cmp::F { lt: true, eq: false, gt: false, .. } => Some(Self::Lt),
            Cmp::F { lt: true, eq: true, gt: false, .. } => Some(Self::Le),
            Cmp::F { lt: false, eq: true, gt: false, .. } => Some(Self::Eq),
            Cmp::F { lt: true, eq: false, gt: true, .. } => Some(Self::Ne),
            _ => None,
        }
    }
}

/// Captured arm expressions for the 3-channel f16 select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmKind {
    /// `d.rgb * p.c.a` (seen 3/3 in `ff2`, `fv3`, `fv4`).
    MulAlpha,
    /// `1.0 - d.rgb` (seen 3/3 in `ff2`, `fv3`, `fv4`).
    OneMinus,
}

impl ArmKind {
    /// Per-channel `(w0, w1_core)` with word 1 bit 31 cleared.
    const fn cores(self) -> [(u32, u32); 3] {
        match self {
            Self::MulAlpha => [
                (0x0400_16c5, 0x0840_0848),
                (0x0400_16c5, 0x0840_080c),
                (0x0400_16d5, 0x0840_080c),
            ],
            Self::OneMinus => [
                (0x0600_ae43, 0x0850_0808),
                (0x0400_ae43, 0x0850_0818),
                (0x0400_ae53, 0x0850_0818),
            ],
        }
    }
}

/// Matched `fixed_frag_lph_cph` shader family.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FixedFragKind {
    /// `d.rgb = d.rgb / max(d.a, k)` (with `max_k = Some(k)`) or `d.rgb = d.rgb / d.a` (`max_k = None`).
    Unpremul { max_k: Option<f32> },
    /// `if (d.a <op> 0.0) o = <true_arm> else o = <false_arm>`.
    CmpSel {
        cmp: CmpOp,
        true_arm: ArmKind,
        false_arm: ArmKind,
    },
}

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

fn op(f: &Func, v: V) -> &Op {
    &f.insts[v as usize].op
}

fn const_f32(f: &Func, v: V) -> Option<f32> {
    match op(f, v) {
        Op::Const(c) if c.len() == 1 => c[0].map(f32::from_bits),
        _ => None,
    }
}

/// Tile read word for `c0` (`isel::tile_read_word(0, 1, 0)` -> `0x802008ac`).
pub fn read_word() -> Result<u32, Error> {
    tile_read_word(C0_OFFSET, 1, 0)
}

/// f16 `max(d.a, k)` group from named constant bits (`MAX_CONST_BITS`).
/// Only `0.0625` (`ff1_unpremul`) and `0.125` (`fv1_max0125`) are captured; any other constant is refused.
pub fn f16_max_const(k: f32) -> Result<[u32; 3], Error> {
    let field = if k.to_bits() == 0.0625_f32.to_bits() {
        0b0011
    } else if k.to_bits() == 0.125_f32.to_bits() {
        0b1100
    } else {
        return Err(unsup(format!(
            "f16 max constant {k}: general f16 inline constants are not decoded (only 0.0625 and 0.125 are captured)"
        )));
    };
    let mut g = MAX_CONST_BASE;
    put(&mut g, &MAX_CONST_BITS, field, "f16 max constant")?;
    Ok(g)
}

/// f16 reciprocal step (`1 / x`): 1-word when `max` is present (`ff1`/`fv1`), 2-word when `max` is absent (`fv2`).
pub fn f16_rcp_group(with_max: bool) -> Vec<u32> {
    if with_max {
        vec![RCP_BASE | (1 << 31)]
    } else {
        vec![RCP_BASE, RCP_NOMAX_TAIL]
    }
}

/// f16 compare against `0.0`: `>` (`ff2`/`fv4`) sets word 1 bits 12 and 16 to 0; `>=` (`fv3`) sets both to 1
/// (inverted `<`, requiring swapped arm blocks). All other comparisons (e.g. `<=`) are refused by name.
pub fn f16_cmp_zero(cmp: CmpOp) -> Result<[u32; 2], Error> {
    let cond_bits = match cmp {
        CmpOp::Gt => 0b00,
        CmpOp::Ge => 0b11,
        other => {
            return Err(unsup(format!(
                "f16 compare {other:?} against 0.0: only > and >= are captured in fixed_frag (<= and other comparisons are not verified)"
            )));
        }
    };
    let mut g = CMP_BASE;
    put(&mut g, &CMP_COND_BITS, cond_bits, "cmp condition")?;
    Ok(g)
}

/// Whether `cmp` inverts the predicate in `f16_cmp_zero` and therefore swaps the two predicated arm blocks.
pub fn cmp_swaps_arms(cmp: CmpOp) -> Result<bool, Error> {
    match cmp {
        CmpOp::Gt => Ok(false),
        CmpOp::Ge => Ok(true),
        other => Err(unsup(format!(
            "f16 compare {other:?} against 0.0: only > and >= are captured in fixed_frag (<= and other comparisons are not verified)"
        ))),
    }
}

/// Encode the 6 predicated arm groups `[g06, g07, g08, g09, g11, g12]` for `if (d.a <cmp> 0.0) true_arm else false_arm`.
///
/// For `>`, `(first, second) = (true_arm, false_arm)`; for `>=` (inverted `<` in `g05`), the arm blocks swap
/// `(first, second) = (false_arm, true_arm)` (`fv3`). Active first-arm ch0/ch2 slots (`g06`, `g11`) are 2-word
/// groups with word 1 bit 31 set (`ARM_W1_END_BIT`); all other slots (`g07`, `g08`, `g09`, `g12`) clear word 1 bit 31
/// and carry their slot word 2.
pub fn select_arm_groups(
    cmp: CmpOp,
    true_arm: ArmKind,
    false_arm: ArmKind,
) -> Result<[Vec<u32>; 6], Error> {
    if true_arm == false_arm {
        return Err(unsup(
            "select with identical true and false arms: never captured",
        ));
    }
    let swapped = cmp_swaps_arms(cmp)?;
    let (first, second) = if swapped {
        (false_arm.cores(), true_arm.cores())
    } else {
        (true_arm.cores(), false_arm.cores())
    };
    let two = |(w0, w1): (u32, u32)| vec![w0, w1 | ARM_W1_END_BIT];
    let three = |(w0, w1): (u32, u32), w2: u32| vec![w0, w1, w2];
    Ok([
        two(first[0]),                // g06: active first arm ch0 (word 1 bit 31 = 1)
        three(first[1], 0x8000_0500), // g07: active first arm ch1
        three(second[0], 0x8000_0000),// g08: second arm ch0
        three(second[1], 0x8000_0100),// g09: second arm ch1
        two(first[2]),                // g11: active first arm ch2 (word 1 bit 31 = 1)
        three(second[2], 0x8000_0000),// g12: second arm ch2
    ])
}

/// Assemble the compare + predicated select block `[g05..=g12]` (`g05` compare, `g06..g09` arms, `g10` mid, `g11..g12` arms).
pub fn cmp_select_block(
    cmp: CmpOp,
    true_arm: ArmKind,
    false_arm: ArmKind,
) -> Result<Vec<Vec<u32>>, Error> {
    let cmp_g = f16_cmp_zero(cmp)?;
    let arms = select_arm_groups(cmp, true_arm, false_arm)?;
    Ok(vec![
        cmp_g.to_vec(),
        arms[0].clone(),
        arms[1].clone(),
        arms[2].clone(),
        arms[3].clone(),
        CMPSEL_MID_GROUP.to_vec(),
        arms[4].clone(),
        arms[5].clone(),
    ])
}

/// Check that `v` is `a * b` in either order, returning the other operand when `pred` matches one side.
fn fmul_with(f: &Func, v: V, pred: impl Fn(V) -> bool) -> Option<V> {
    match op(f, v) {
        Op::Bin(BinOp::FMul, a, b) if pred(*a) => Some(*b),
        Op::Bin(BinOp::FMul, a, b) if pred(*b) => Some(*a),
        _ => None,
    }
}

/// Match `d[c] = ColorIn{0}.c * u[c]` for `c in 0..4` from a single non-half uniform buffer `binding`.
/// Refuses `Op::LoadHalf` by name.
fn match_d_vec(f: &Func) -> Result<([V; 4], V), Error> {
    let mut binding: Option<u32> = None;
    let mut base_off: Option<u32> = None;
    let mut d = [None; 4];
    let mut u_alpha = None;

    for (idx, inst) in f.insts.iter().enumerate() {
        let Op::Bin(BinOp::FMul, a, b) = inst.op else { continue };
        let mut try_pair = |in_v: V, u_v: V| -> Result<Option<(usize, V)>, Error> {
            let Op::Input { input: Input::ColorIn { target }, comp } = *op(f, in_v) else {
                return Ok(None);
            };
            if target != 0 || comp >= 4 {
                return Err(unsup(format!(
                    "tile read of c{target}.{comp}: only c0.rgba is captured in fixed_frag"
                )));
            }
            let Op::LoadBuf { binding: bnd, offset } = *op(f, u_v) else {
                return Ok(None);
            };
            if f.insts[u_v as usize].ty.s != Scalar::F32 {
                return Err(unsup("non-f32 uniform buffer load in fixed_frag"));
            }
            let Op::Const(oc) = op(f, offset) else {
                return Err(unsup("uniform buffer load at computed offset in fixed_frag"));
            };
            let off = oc[0].ok_or_else(|| unsup("undef uniform offset in fixed_frag"))?;
            if *binding.get_or_insert(bnd) != bnd {
                return Err(unsup("more than one uniform buffer in fixed_frag"));
            }
            if off < 4 * comp as u32 {
                return Ok(None);
            }
            let candidate_base = off - 4 * comp as u32;
            if *base_off.get_or_insert(candidate_base) != candidate_base {
                return Ok(None);
            }
            Ok(Some((comp as usize, u_v)))
        };
        let matched = match try_pair(a, b)? {
            Some(x) => Some(x),
            None => try_pair(b, a)?,
        };
        if let Some((c, uv)) = matched {
            d[c] = Some(idx as V);
            if c == 3 {
                u_alpha = Some(uv);
            }
        }
    }

    let d = [
        d[0].ok_or_else(|| unsup("fixed_frag: missing d.r = c0.r * uniform.r"))?,
        d[1].ok_or_else(|| unsup("fixed_frag: missing d.g = c0.g * uniform.g"))?,
        d[2].ok_or_else(|| unsup("fixed_frag: missing d.b = c0.b * uniform.b"))?,
        d[3].ok_or_else(|| unsup("fixed_frag: missing d.a = c0.a * uniform.a"))?,
    ];
    Ok((d, u_alpha.unwrap()))
}

fn match_arm(f: &Func, val: V, dc: V, u_alpha: V) -> Option<ArmKind> {
    if fmul_with(f, val, |x| x == dc) == Some(u_alpha) {
        return Some(ArmKind::MulAlpha);
    }
    match *op(f, val) {
        Op::Bin(BinOp::FSub, one, x) if x == dc && const_f32(f, one).is_some_and(|v| v == 1.0) => {
            Some(ArmKind::OneMinus)
        }
        Op::Bin(BinOp::FAdd, a, b) => {
            let is_one = |v| const_f32(f, v).is_some_and(|x| x == 1.0);
            let is_neg_dc = |v| matches!(*op(f, v), Op::FNeg(x) if x == dc);
            if (is_one(a) && is_neg_dc(b)) || (is_one(b) && is_neg_dc(a)) {
                Some(ArmKind::OneMinus)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Match `ff1_unpremul` / `fv1` / `fv2` (`d.rgb / max(d.a, k)` or `d.rgb / d.a`) or `ff2_cmpsel` / `fv3` / `fv4`
/// (`if (d.a >|>= 0) T else E`) on scalar IR, refusing anything outside the captured shapes by name.
pub fn match_fixed_frag(f: &Func, formats: &[&str]) -> Result<FixedFragKind, Error> {
    if formats != FORMATS {
        return Err(unsup(format!(
            "fixed_frag: format set {formats:?} is not the captured BGRA8 + RGBA16F + R32F"
        )));
    }
    if f.stage != Stage::Fragment || !f.is_scalar() {
        return Err(unsup("fixed_frag: requires scalarised fragment IR"));
    }

    let mut outs: [Option<V>; 4] = Default::default();
    for inst in &f.insts {
        match &inst.op {
            Op::LoadHalf { .. } => {
                return Err(unsup(
                    "half uniform buffer load (Op::LoadHalf): 16-bit uniform buffer storage is not captured in fixed_frag",
                ));
            }
            Op::Sample { .. } | Op::StoreBuf { .. } => {
                return Err(unsup("fixed_frag: sample or buffer store is not in the shape"));
            }
            Op::Input { input: Input::ColorIn { target }, comp } if *target != 0 || *comp >= 4 => {
                return Err(unsup(format!(
                    "fixed_frag: reads c{target}.{comp}; only c0.rgba is captured"
                )));
            }
            Op::Output { output: Output::Color { target: 0 }, comp, val } if *comp < 4 => {
                outs[*comp as usize] = Some(*val);
            }
            Op::Output { output, comp, .. } => {
                return Err(unsup(format!(
                    "fixed_frag: output {output:?}.{comp} is not c0.rgba"
                )));
            }
            _ => {}
        }
    }
    let outs = [
        outs[0].ok_or_else(|| unsup("fixed_frag: c0.r not written"))?,
        outs[1].ok_or_else(|| unsup("fixed_frag: c0.g not written"))?,
        outs[2].ok_or_else(|| unsup("fixed_frag: c0.b not written"))?,
        outs[3].ok_or_else(|| unsup("fixed_frag: c0.a not written"))?,
    ];

    let (d, u_alpha) = match_d_vec(f)?;
    if outs[3] != d[3] {
        return Err(unsup("fixed_frag: c0.a output is not d.a"));
    }

    // Try unpremul: c0.rgb = d.rgb / denom, where denom is d.a or max(d.a, k)
    let mut denoms = [None; 3];
    for c in 0..3 {
        if let Op::Bin(BinOp::FDiv, num, den) = *op(f, outs[c]) {
            if num == d[c] {
                denoms[c] = Some(den);
            }
        }
    }
    if let [Some(d0), Some(d1), Some(d2)] = denoms {
        if d0 == d1 && d1 == d2 {
            if d0 == d[3] {
                return Ok(FixedFragKind::Unpremul { max_k: None });
            }
            if let Op::Bin(BinOp::FMax, a, b) = *op(f, d0) {
                let k = if a == d[3] {
                    const_f32(f, b)
                } else if b == d[3] {
                    const_f32(f, a)
                } else {
                    None
                };
                if let Some(k) = k {
                    // Validate constant immediately so unsupported constants fail by name.
                    let _ = f16_max_const(k)?;
                    return Ok(FixedFragKind::Unpremul { max_k: Some(k) });
                }
                return Err(unsup("fixed_frag unpremul: f16 max operand is not (d.a, constant)"));
            }
            return Err(unsup("fixed_frag unpremul: divisor is neither d.a nor max(d.a, k)"));
        }
    }

    // Try compare + select: c0.rgb = select(cmp(d.a, 0.0), T, E)
    let mut sel_cond = None;
    let mut t_arm = None;
    let mut e_arm = None;
    for c in 0..3 {
        let Op::Select(cond, tv, ev) = *op(f, outs[c]) else {
            return Err(unsup(
                "fixed_frag: c0.rgb is neither unpremul divide nor predicated select (real control-flow branches or other ops are not captured)",
            ));
        };
        if *sel_cond.get_or_insert(cond) != cond {
            return Err(unsup("fixed_frag select: channels do not share one compare condition"));
        }
        let tk = match_arm(f, tv, d[c], u_alpha).ok_or_else(|| {
            unsup("fixed_frag select: true arm is not d.rgb * p.c.a or 1.0 - d.rgb")
        })?;
        let ek = match_arm(f, ev, d[c], u_alpha).ok_or_else(|| {
            unsup("fixed_frag select: false arm is not d.rgb * p.c.a or 1.0 - d.rgb")
        })?;
        if *t_arm.get_or_insert(tk) != tk || *e_arm.get_or_insert(ek) != ek {
            return Err(unsup("fixed_frag select: arm expression differs across rgb channels"));
        }
    }
    let cond = sel_cond.unwrap();
    let Op::Cmp(cmp_pred, lhs, rhs) = *op(f, cond) else {
        return Err(unsup("fixed_frag select: condition is not an Op::Cmp"));
    };
    if lhs != d[3] {
        return Err(unsup("fixed_frag compare: LHS is not d.a"));
    }
    match const_f32(f, rhs) {
        Some(v) if v == 0.0 => {}
        Some(v) => {
            return Err(unsup(format!(
                "fixed_frag compare against {v}: only 0.0 is captured"
            )));
        }
        None => return Err(unsup("fixed_frag compare: RHS is not constant 0.0")),
    }
    let cmp = CmpOp::from_ir(cmp_pred)
        .ok_or_else(|| unsup(format!("fixed_frag compare: non-float predicate {cmp_pred:?}")))?;
    // Validate cmp and arm pair through the field rules so unsupported ops (e.g. <=) fail by name.
    let true_arm = t_arm.unwrap();
    let false_arm = e_arm.unwrap();
    let _ = cmp_select_block(cmp, true_arm, false_arm)?;
    Ok(FixedFragKind::CmpSel {
        cmp,
        true_arm,
        false_arm,
    })
}

/// Shared prologue of `fixed_frag_lph_cph`: `[START_MARK, read_word(), UNPACK_C0]`.
pub fn prologue_groups() -> Result<Vec<Vec<u32>>, Error> {
    Ok(vec![
        vec![START_MARK],
        vec![read_word()?],
        UNPACK_C0.to_vec(),
    ])
}

/// Encode `fixed_frag_lph_cph` from named fields, or refuse at unseparated pieces by name.
///
/// Validates all decoded field rules (`read_word`, `f16_max_const`, `f16_rcp_group`, `f16_cmp_zero`,
/// `select_arm_groups`), then returns `Err(Error::Encode(..))` naming the unseparated groups rather
/// than emitting an unseparated vendor program copy.
pub fn encode(f: &Func, formats: &[&str]) -> Result<Vec<Vec<u32>>, Error> {
    let kind = match_fixed_frag(f, formats)?;
    let _ = prologue_groups()?;
    match kind {
        FixedFragKind::Unpremul { max_k: Some(k) } => {
            let _ = f16_max_const(k)?;
            let _ = f16_rcp_group(true);
            Err(Error::Encode(
                "fixed_frag unpremul: decoded read_word, f16_max_const, and f16_rcp_group(true); \
                 unseparated groups remain (d.a setup g03 and d.rgb * rcp multiply groups g06..g10)"
                    .into(),
            ))
        }
        FixedFragKind::Unpremul { max_k: None } => {
            let _ = f16_rcp_group(false);
            Err(Error::Encode(
                "fixed_frag unpremul (no-max): decoded read_word and f16_rcp_group(false); \
                 unseparated groups remain (fv2 g03 seen once and d.rgb * rcp multiply groups g05..g09)"
                    .into(),
            ))
        }
        FixedFragKind::CmpSel { cmp, true_arm, false_arm } => {
            let _ = cmp_select_block(cmp, true_arm, false_arm)?;
            Err(Error::Encode(
                "fixed_frag cmp+select: decoded read_word, f16_cmp_zero, and select_arm_groups; \
                 unseparated groups remain (d setup g03..g04 and post-select merge g13)"
                    .into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::Ty;

    const F: Ty = Ty { s: Scalar::F32, lanes: 1 };

    fn build_d_base(f: &mut Func, use_half_uniform: bool) -> ([V; 4], V) {
        let mut d = [0; 4];
        let mut u_alpha = 0;
        for c in 0..4u8 {
            let ip = f.push(F, Op::Input { input: Input::ColorIn { target: 0 }, comp: c });
            let off = f.push(
                Ty::scalar(Scalar::I32),
                Op::Const(vec![Some(32 + 4 * c as u32)]),
            );
            let u = if use_half_uniform {
                f.push(F, Op::LoadHalf { binding: 0, offset: off })
            } else {
                f.push(F, Op::LoadBuf { binding: 0, offset: off })
            };
            if c == 3 {
                u_alpha = u;
            }
            d[c as usize] = f.push(F, Op::Bin(BinOp::FMul, ip, u));
        }
        (d, u_alpha)
    }

    fn ir_unpremul(max_k: Option<f32>, use_half_uniform: bool) -> Func {
        let mut f = Func {
            name: "fixed_frag_lph_cph".into(),
            stage: Stage::Fragment,
            insts: vec![],
        };
        let (d, _) = build_d_base(&mut f, use_half_uniform);
        let denom = match max_k {
            Some(k) => {
                let kv = f.push(F, Op::Const(vec![Some(k.to_bits())]));
                f.push(F, Op::Bin(BinOp::FMax, d[3], kv))
            }
            None => d[3],
        };
        for c in 0..3 {
            let div = f.push(F, Op::Bin(BinOp::FDiv, d[c], denom));
            f.push(
                Ty::NONE,
                Op::Output { output: Output::Color { target: 0 }, comp: c as u8, val: div },
            );
        }
        f.push(
            Ty::NONE,
            Op::Output { output: Output::Color { target: 0 }, comp: 3, val: d[3] },
        );
        f
    }

    fn ir_cmpsel(pred: Cmp, rhs: f32, swap_arms: bool) -> Func {
        let mut f = Func {
            name: "fixed_frag_lph_cph".into(),
            stage: Stage::Fragment,
            insts: vec![],
        };
        let (d, u_alpha) = build_d_base(&mut f, false);
        let zero = f.push(F, Op::Const(vec![Some(rhs.to_bits())]));
        let cond = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(pred, d[3], zero));
        let one = f.push(F, Op::Const(vec![Some(1.0_f32.to_bits())]));
        for c in 0..3 {
            let mul_a = f.push(F, Op::Bin(BinOp::FMul, d[c], u_alpha));
            let one_minus = f.push(F, Op::Bin(BinOp::FSub, one, d[c]));
            let (tv, ev) = if swap_arms { (one_minus, mul_a) } else { (mul_a, one_minus) };
            let sel = f.push(F, Op::Select(cond, tv, ev));
            f.push(
                Ty::NONE,
                Op::Output { output: Output::Color { target: 0 }, comp: c as u8, val: sel },
            );
        }
        f.push(
            Ty::NONE,
            Op::Output { output: Output::Color { target: 0 }, comp: 3, val: d[3] },
        );
        f
    }

    fn cmp_pred(lt: bool, eq: bool, gt: bool) -> Cmp {
        Cmp::F { lt, eq, gt, unordered: false }
    }

    #[test]
    fn max_const_field_rule() {
        let g_00625 = f16_max_const(0.0625).unwrap();
        let g_0125 = f16_max_const(0.125).unwrap();
        assert_eq!(g_00625, [0x009b_ac53, 0x0061_1818, 0x8000_8400]);
        assert_eq!(g_0125, [0x2083_ac53, 0x0061_1818, 0x8002_8400]);
        // Only bits 19, 20, 29 of word 0 and bit 17 of word 2 differ.
        assert_eq!(g_00625[0] ^ g_0125[0], (1 << 19) | (1 << 20) | (1 << 29));
        assert_eq!(g_00625[1], g_0125[1]);
        assert_eq!(g_00625[2] ^ g_0125[2], 1 << 17);

        for bad in [0.0_f32, 0.03125, 0.25, 0.5, 1.0, f32::NAN] {
            match f16_max_const(bad) {
                Err(Error::Unsupported(s)) => assert!(s.contains("only 0.0625 and 0.125"), "{s}"),
                r => panic!("expected Unsupported for {bad}, got {r:?}"),
            }
        }
    }

    #[test]
    fn rcp_forms_match_with_and_without_max() {
        let g_max = f16_rcp_group(true);
        let g_nomax = f16_rcp_group(false);
        assert_eq!(g_max, vec![0x8005_765a]);
        assert_eq!(g_nomax, vec![0x0005_765a, 0x8000_0600]);
        assert_eq!(g_max[0] ^ g_nomax[0], 1 << 31);
    }

    #[test]
    fn cmp_and_select_variations_ff2_fv3_fv4() {
        let c_gt = f16_cmp_zero(CmpOp::Gt).unwrap();
        let c_ge = f16_cmp_zero(CmpOp::Ge).unwrap();
        assert_eq!(c_gt, [0x0444_17fd, 0x8042_0809]);
        assert_eq!(c_ge, [0x0444_17fd, 0x8043_1809]);
        assert_eq!(c_gt[0], c_ge[0]);
        assert_eq!(c_gt[1] ^ c_ge[1], (1 << 12) | (1 << 16));

        let ff2 = cmp_select_block(CmpOp::Gt, ArmKind::MulAlpha, ArmKind::OneMinus).unwrap();
        let fv3 = cmp_select_block(CmpOp::Ge, ArmKind::MulAlpha, ArmKind::OneMinus).unwrap();
        let fv4 = cmp_select_block(CmpOp::Gt, ArmKind::OneMinus, ArmKind::MulAlpha).unwrap();

        // fv3 and fv4 differ ONLY in the compare group (g05): fv3 inverts >= to < and swaps the arms identically to fv4.
        assert_eq!(fv3[0], c_ge);
        assert_eq!(fv4[0], c_gt);
        assert_eq!(fv3[1..], fv4[1..]);

        // Active first-arm ch0 (g06) and ch2 (g11) carry word 1 bit 31 (2-word group); ch1 (g07) and second arm clear it.
        assert_ne!(ff2[1][1] & ARM_W1_END_BIT, 0);
        assert_eq!(ff2[2][1] & ARM_W1_END_BIT, 0);
        assert_eq!(ff2[3][1] & ARM_W1_END_BIT, 0);
        assert_eq!(ff2[4][1] & ARM_W1_END_BIT, 0);
        assert_eq!(ff2[5], CMPSEL_MID_GROUP);
        assert_ne!(ff2[6][1] & ARM_W1_END_BIT, 0);
        assert_eq!(ff2[7][1] & ARM_W1_END_BIT, 0);

        // ff2 vs fv4 swaps the two arm blocks across slots g06..g09 and g11..g12.
        assert_eq!(ff2[1][0], fv4[3][0]);
        assert_eq!(ff2[3][0], fv4[1][0]);
        assert_eq!(ff2[6][0], fv4[7][0]);
        assert_eq!(ff2[7][0], fv4[6][0]);
    }

    #[test]
    fn match_and_encode_variants() {
        for (k, needle) in [
            (Some(0.0625), "f16_max_const"),
            (Some(0.125), "f16_max_const"),
            (None, "no-max"),
        ] {
            let f = ir_unpremul(k, false);
            assert_eq!(match_fixed_frag(&f, &FORMATS).unwrap(), FixedFragKind::Unpremul { max_k: k });
            match encode(&f, &FORMATS) {
                Err(Error::Encode(s)) => assert!(s.contains(needle), "{s}"),
                r => panic!("expected Encode refusal, got {r:?}"),
            }
        }

        let cases = [
            (cmp_pred(false, false, true), false, CmpOp::Gt, ArmKind::MulAlpha, ArmKind::OneMinus),
            (cmp_pred(false, true, true), false, CmpOp::Ge, ArmKind::MulAlpha, ArmKind::OneMinus),
            (cmp_pred(false, false, true), true, CmpOp::Gt, ArmKind::OneMinus, ArmKind::MulAlpha),
        ];
        for (pred, swap, cmp, t, e) in cases {
            let f = ir_cmpsel(pred, 0.0, swap);
            assert_eq!(
                match_fixed_frag(&f, &FORMATS).unwrap(),
                FixedFragKind::CmpSel { cmp, true_arm: t, false_arm: e }
            );
            match encode(&f, &FORMATS) {
                Err(Error::Encode(s)) => assert!(s.contains("select_arm_groups"), "{s}"),
                r => panic!("expected Encode refusal, got {r:?}"),
            }
        }
    }

    fn expect_unsup(res: Result<FixedFragKind, Error>, needle: &str) {
        match res {
            Err(Error::Unsupported(s)) => assert!(s.contains(needle), "expected '{needle}' in '{s}'"),
            r => panic!("expected Unsupported('{needle}'), got {r:?}"),
        }
    }

    #[test]
    fn named_refusals() {
        // Wrong format set
        let f = ir_unpremul(Some(0.0625), false);
        expect_unsup(match_fixed_frag(&f, &["BGRA8Unorm", "RGBA16Float", "RGBA8Unorm"]), "format set");

        // General float max constant
        let f_badk = ir_unpremul(Some(0.25), false);
        expect_unsup(match_fixed_frag(&f_badk, &FORMATS), "only 0.0625 and 0.125");

        // Half uniform buffer load (Op::LoadHalf)
        let f_half = ir_unpremul(Some(0.0625), true);
        expect_unsup(match_fixed_frag(&f_half, &FORMATS), "Op::LoadHalf");

        // Other comparison ops (<=, <, ==, !=) and non-zero RHS
        for pred in [
            cmp_pred(true, true, false),  // <=
            cmp_pred(true, false, false), // <
            cmp_pred(false, true, false), // ==
            cmp_pred(true, false, true),  // !=
        ] {
            let f_cmp = ir_cmpsel(pred, 0.0, false);
            expect_unsup(match_fixed_frag(&f_cmp, &FORMATS), "only > and >=");
        }
        let f_nz = ir_cmpsel(cmp_pred(false, false, true), 0.5, false);
        expect_unsup(match_fixed_frag(&f_nz, &FORMATS), "only 0.0 is captured");

        // Degenerate select with identical arms
        expect_unsup(
            select_arm_groups(CmpOp::Gt, ArmKind::MulAlpha, ArmKind::MulAlpha).map(|_| FixedFragKind::Unpremul { max_k: None }),
            "identical true and false arms",
        );

        // Non-captured op / real control-flow placeholder (c0.rgb not divide or select)
        let mut f_other = ir_unpremul(None, false);
        let idx = f_other.insts.iter().position(|i| matches!(i.op, Op::Output { output: Output::Color { target: 0 }, comp: 0, .. })).unwrap();
        let sum = f_other.push(F, Op::Bin(BinOp::FAdd, 2, 5));
        f_other.insts[idx].op = Op::Output { output: Output::Color { target: 0 }, comp: 0, val: sum };
        expect_unsup(match_fixed_frag(&f_other, &FORMATS), "real control-flow branches");
    }
}
