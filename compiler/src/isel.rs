//! Instruction selection for the two program shapes the notes can encode today, and the pixel model.
//!
//! 1. Per-draw fragment program (rawtri slot, ISA-FRAG-NOTES 3-4): `colour = f(uniform vec4, constants)`,
//!    one group per output channel, in channel order, then the pack group G4 and the end word. Each
//!    channel is a move of one uniform float, or ONE float ALU group: mul, add/sub, fma, min, max over
//!    uniform floats and hardware-table constants, with the negates the captures show. Anything that needs
//!    a temporary (a second op on a channel, shared subexpressions, abs, dot), a lone negate, a constant-only
//!    channel, or fewer than four channels is refused.
//! 2. Integer kernel in the batch 3 shell (ALUOWN-NOTES): the shell loads `v[tid + 32k]` into R1..R8,
//!    runs our groups, multiplies each R(k+1) in place by `0x1001 + 34k`, and stores t to `v[256 + tid]`
//!    and R(k+1) to `v[288 + 32k + tid]`. The kernel must store `v[256 + tid] = v[tid+32] - v[tid+64]`
//!    (t, as every shell program so far) and one `v[256 + 32d + tid] = e * (0x1001 + 34(d-1))`, d in 5..8,
//!    where e is `x op y` (add, sub, mul) or `x * y + z` of loaded words. The multiply is the shell's and is
//!    checked, not emitted.

use crate::backend::{FOp, FSrc, IOp, MachineOp, Reg};
use crate::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage, V};
use crate::Error;

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

// ---------------------------------------------------------------- pixel model (ISA-FRAG-NOTES 3.1)

/// f32 -> nearest f16 value (round to nearest even, overflow to infinity), returned as f64 (exact).
pub fn f16_round(x: f32) -> f64 {
    let x = x as f64;
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let e = x.abs().log2().floor().max(-14.0) as i32;
    // guard against log2 rounding at powers of two
    let e = if x.abs() < 2f64.powi(e) { e - 1 } else if x.abs() >= 2f64.powi(e + 1) { e + 1 } else { e }.max(-14);
    let ulp = 2f64.powi(e - 10);
    let q = x / ulp;
    let y = q.round_ties_even() * ulp;
    if y.abs() > 65504.0 {
        x.signum() * f64::INFINITY
    } else {
        y
    }
}

/// unorm8 of an ALU result: one f16 rounding (nearest even), clamp to [0, 1], x255, round half up
/// [fit 180/180 bytes]. NaN gives None (not measured).
pub fn unorm8_alu(x: f32) -> Option<u8> {
    let y = f16_round(x);
    if y.is_nan() {
        return None;
    }
    Some((y.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

/// unorm8 of a moved input (f00-f03, b24: exact): x255 rounded to nearest.
pub fn unorm8_move(x: f32) -> Option<u8> {
    if x.is_nan() {
        return None;
    }
    Some(((x as f64).clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

/// The uniform the rawtri/captri runs push for colour word `abgr`: byte k / 255 as f32.
pub fn colour_floats(abgr: u32) -> [f32; 4] {
    std::array::from_fn(|k| ((abgr >> (8 * k)) & 255) as f32 / 255.0)
}

// ---------------------------------------------------------------- fragment

/// Where the uniform floats live: float k of the vec4 in shared register `ao + k` (the PDS DMA target).
/// rawtri's slot: ao = 1. Vendor b00-b03, b13, b16, b17: ao = 4.
/// `max_words`: the slot's length. rawtri's base program is 15 words (2+3+2+3 + G4 4 + end 1); `rawtri --patch`
/// accepts any word of the prepared USC buffer (0xe000246000..0xe00024a000, the 608 words after 0xe000249680 hold
/// the program and zeros) if the old words match, at most 64 records of at most 16 words. A longer program grows into
/// those zero words: allowed by the patch, never run (no PDS word holds the length, GFX-NOTES).
#[derive(Clone, Copy, Debug)]
pub struct FragTarget {
    pub ao: u8,
    pub max_words: usize,
}

impl FragTarget {
    /// The rawtri slot: colour at sh1-4, the base program's 15 words.
    pub const RAWTRI: FragTarget = FragTarget { ao: 1, max_words: 15 };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaf {
    Sh(u8),
    K(u32),
}

struct Fx<'a> {
    f: &'a Func,
    t: FragTarget,
    binding: Option<u32>,
}

impl Fx<'_> {
    fn op(&self, v: V) -> &Op {
        &self.f.insts[v as usize].op
    }
    /// A uniform float or a constant, with an optional negate.
    fn term(&mut self, v: V) -> Result<(Leaf, bool), Error> {
        match self.op(v).clone() {
            Op::FNeg(x) => {
                let (l, n) = self.term(x)?;
                Ok((l, !n))
            }
            Op::Const(c) => {
                let b = c[0].ok_or_else(|| unsup("undef constant in a colour"))?;
                // a negative constant is the positive table entry with the negate bit
                Ok((Leaf::K(b & 0x7fff_ffff), b >> 31 == 1))
            }
            Op::LoadBuf { binding, offset } => {
                if self.f.insts[v as usize].ty.s != Scalar::F32 {
                    return Err(unsup("uniform load that is not f32"));
                }
                if *self.binding.get_or_insert(binding) != binding {
                    return Err(unsup("more than one uniform buffer (one PDS DMA is known)"));
                }
                let Op::Const(o) = self.op(offset) else {
                    return Err(unsup("uniform load at a computed offset"));
                };
                let o = o[0].ok_or_else(|| unsup("undef offset"))?;
                if o % 4 != 0 || o / 4 > 3 {
                    return Err(unsup(format!("uniform load at byte {o}: only the first vec4 is DMA'd")));
                }
                Ok((Leaf::Sh(self.t.ao + (o / 4) as u8), false))
            }
            other => Err(unsup(format!("colour operand {other:?} needs a temporary (one group per channel)"))),
        }
    }
    fn pos(&mut self, v: V, what: &str) -> Result<Leaf, Error> {
        match self.term(v)? {
            (l, false) => Ok(l),
            (_, true) => Err(unsup(format!("negated {what} operand: never captured"))),
        }
    }
    fn channel(&mut self, ch: u8, v: V) -> Result<MachineOp, Error> {
        let src = |l: Leaf| match l {
            Leaf::Sh(r) => FSrc::Sh(r),
            Leaf::K(k) => FSrc::K(k),
        };
        let reg = |l: Leaf| match l {
            Leaf::Sh(r) => Some(r),
            Leaf::K(_) => None,
        };
        match self.op(v).clone() {
            Op::LoadBuf { .. } => {
                let Leaf::Sh(r) = self.pos(v, "moved")? else { unreachable!() };
                Ok(MachineOp::Fcvt { channel: ch, src: Reg::Sh(r) })
            }
            Op::Const(_) => Err(unsup("constant colour channel: the vendor packs it differently (f06-f08), not decoded")),
            Op::FNeg(_) => Err(unsup("lone negate: never captured")),
            Op::Bin(BinOp::FMul, x, y) => {
                let (x, y) = (self.pos(x, "mul")?, self.pos(y, "mul")?);
                // A = the higher register (vendor b00), a constant goes to B
                let (a, b) = match (reg(x), reg(y)) {
                    (Some(p), Some(q)) => (p.max(q), Leaf::Sh(p.min(q))),
                    (Some(p), None) => (p, y),
                    (None, Some(q)) => (q, x),
                    _ => return Err(unsup("constant * constant (not folded)")),
                };
                Ok(MachineOp::FAlu { op: FOp::Mul, channel: ch, a, b: Some(src(b)), c: None, neg_a: false, neg_c: false })
            }
            Op::Bin(o @ (BinOp::FAdd | BinOp::FSub | BinOp::FMin | BinOp::FMax), x, y) => {
                let (fop, minmax) = match o {
                    BinOp::FMin => (FOp::Min, true),
                    BinOp::FMax => (FOp::Max, true),
                    _ => (FOp::Add, false),
                };
                let (x, mut y) = if minmax { ((self.pos(x, "min/max")?, false), (self.pos(y, "min/max")?, false)) } else { (self.term(x)?, self.term(y)?) };
                if o == BinOp::FSub {
                    y.1 = !y.1;
                }
                // A = the higher register; C = the other register or the constant
                let ((a, na), (c, nc)) = match (reg(x.0), reg(y.0)) {
                    (Some(p), Some(q)) if p >= q => ((p, x.1), y),
                    (Some(_), Some(q)) => ((q, y.1), x),
                    (Some(p), None) => ((p, x.1), y),
                    (None, Some(q)) => ((q, y.1), x),
                    _ => return Err(unsup("constant op constant (not folded)")),
                };
                Ok(MachineOp::FAlu { op: fop, channel: ch, a, b: None, c: Some(src(c)), neg_a: na, neg_c: nc })
            }
            Op::Fma(x, y, z) => {
                let (x, y) = (self.pos(x, "fma multiplicand")?, self.pos(y, "fma multiplicand")?);
                let (c, nc) = self.term(z)?;
                let (a, b) = match (reg(x), reg(y)) {
                    (Some(p), Some(q)) => (p.max(q), Leaf::Sh(p.min(q))),
                    (Some(p), None) => (p, y),
                    (None, Some(q)) => (q, x),
                    _ => return Err(unsup("fma of two constants (not folded)")),
                };
                Ok(MachineOp::FAlu { op: FOp::Fma, channel: ch, a, b: Some(src(b)), c: Some(src(c)), neg_a: false, neg_c: nc })
            }
            other => Err(unsup(format!("colour channel {ch}: {other:?} has no decoded group"))),
        }
    }
}

/// Machine operations of the per-draw fragment program for an optimised scalar fragment function.
pub fn select_fragment(f: &Func, t: FragTarget) -> Result<Vec<MachineOp>, Error> {
    if f.stage != Stage::Fragment || !f.is_scalar() {
        return Err(Error::Invalid("select_fragment needs an optimised scalar fragment function".into()));
    }
    let mut out = [None; 4];
    for inst in &f.insts {
        match &inst.op {
            Op::Output { output: Output::Color { target: 0 }, comp, val } if *comp < 4 => out[*comp as usize] = Some(*val),
            Op::Output { output, .. } => return Err(unsup(format!("output {output:?}"))),
            Op::StoreBuf { .. } => return Err(unsup("buffer store in a fragment shader")),
            Op::Input { input: Input::Varying { .. }, .. } => return Err(unsup("varying input: per-pixel program start and DOUTI not encodable")),
            Op::Input { input, .. } => return Err(unsup(format!("input {input:?}"))),
            _ => {}
        }
    }
    let mut cx = Fx { f, t, binding: None };
    let mut ops = vec![];
    for (ch, v) in out.iter().enumerate() {
        let v = v.ok_or_else(|| unsup(format!("colour channel {ch} not written: G4 for fewer channels is not decoded")))?;
        ops.push(cx.channel(ch as u8, v)?);
    }
    ops.push(MachineOp::FragPack);
    ops.push(MachineOp::FragEnd);
    let p = crate::backend::Pvr;
    let n: usize = ops.iter().map(|m| p.encode_tagged(m).map(|t| t.0.len() / 4)).sum::<Result<_, _>>()?;
    if n > t.max_words {
        return Err(unsup(format!("program of {n} words does not fit the {}-word slot", t.max_words)));
    }
    Ok(ops)
}

// ---------------------------------------------------------------- integer kernel in the batch 3 shell

/// The shell's in-place multiplier of R(k+1).
pub fn shell_mul(k: u32) -> u32 {
    0x1001 + 34 * k
}

/// t = R2 - R3, the first group of every shell program (and the spacer of the a*b+c chain).
pub const SHELL_T0: MachineOp = MachineOp::IAlu { op: IOp::Sub, dst: Reg::T, a: Reg::R(2), b: Reg::R(3), wait: false };

struct Kx<'a> {
    f: &'a Func,
}

impl Kx<'_> {
    fn op(&self, v: V) -> &Op {
        &self.f.insts[v as usize].op
    }
    /// offset = s * tid + c, or None.
    fn affine(&self, v: V) -> Option<(u32, u32)> {
        Some(match self.op(v) {
            Op::Const(c) => (0, c[0]?),
            Op::Input { input: Input::Builtin(b), comp: 0 } if b == "thread_position_in_grid" => (1, 0),
            Op::Bin(BinOp::Add, a, b) => {
                let (a, b) = (self.affine(*a)?, self.affine(*b)?);
                (a.0.wrapping_add(b.0), a.1.wrapping_add(b.1))
            }
            Op::Bin(BinOp::Mul, a, b) => match (self.affine(*a)?, self.affine(*b)?) {
                ((0, k), (s, c)) | ((s, c), (0, k)) => (s.wrapping_mul(k), c.wrapping_mul(k)),
                _ => return None,
            },
            Op::Bin(BinOp::Shl, a, b) => match (self.affine(*a)?, self.affine(*b)?) {
                ((s, c), (0, k)) if k < 32 => (s << k, c << k),
                _ => return None,
            },
            _ => return None,
        })
    }
    /// A loaded word v[tid + 32k] -> R(k+1).
    fn reg(&self, v: V) -> Result<u8, Error> {
        match self.op(v) {
            Op::LoadBuf { binding: 0, offset } => match self.affine(*offset) {
                Some((4, c)) if c % 128 == 0 && c / 128 < 8 => Ok((c / 128 + 1) as u8),
                o => Err(unsup(format!("load at {o:?}: the shell loads only v[tid + 32k], k < 8"))),
            },
            other => Err(unsup(format!("kernel operand {other:?}: only loaded words (no temporaries yet)"))),
        }
    }
}

fn sorted(a: u8, b: u8) -> (Reg, Reg) {
    (Reg::R(a.min(b)), Reg::R(a.max(b)))
}

/// Our groups for the batch 3 shell (T0 first), for an optimised scalar kernel of the form above.
pub fn select_shell_kernel(f: &Func) -> Result<Vec<MachineOp>, Error> {
    if f.stage != Stage::Kernel || !f.is_scalar() {
        return Err(Error::Invalid("select_shell_kernel needs an optimised scalar kernel".into()));
    }
    let k = Kx { f };
    let (mut t_ok, mut res) = (false, None);
    for inst in &f.insts {
        let Op::StoreBuf { binding, offset, val } = &inst.op else { continue };
        if *binding != 0 {
            return Err(unsup("store to a buffer other than 0 (the shell has one)"));
        }
        match k.affine(*offset) {
            Some((4, 1024)) => {
                // t must be R2 - R3, as the shell programs that ran
                let Op::Bin(BinOp::Sub, x, y) = k.op(*val) else { return Err(unsup("v[256 + tid] must be v[tid+32] - v[tid+64] (t)")) };
                if (k.reg(*x)?, k.reg(*y)?) != (2, 3) {
                    return Err(unsup("v[256 + tid] must be v[tid+32] - v[tid+64] (t)"));
                }
                t_ok = true;
            }
            Some((4, c)) if c >= 1024 + 128 * 5 && c <= 1024 + 128 * 8 && c % 128 == 0 => {
                if res.is_some() {
                    return Err(unsup("more than one result store"));
                }
                let d = ((c - 1024) / 128) as u8;
                // the shell's multiply by 0x1001 + 34(d-1)
                let Op::Bin(BinOp::Mul, e, m) = k.op(*val) else { return Err(unsup("result store without the shell multiply")) };
                let (e, m) = match (k.op(*e), k.op(*m)) {
                    (_, Op::Const(c)) => (*e, c[0]),
                    (Op::Const(c), _) => (*m, c[0]),
                    _ => return Err(unsup("result store without the shell multiply")),
                };
                if m != Some(shell_mul(d as u32 - 1)) {
                    return Err(unsup(format!("result multiplier {m:?} is not the shell's {:#x}", shell_mul(d as u32 - 1))));
                }
                res = Some((d, e));
            }
            o => return Err(unsup(format!("store at {o:?}: the shell stores t and R1..R8 only; results go to R5-R8"))),
        }
    }
    if !t_ok {
        return Err(unsup("no t store: every shell program writes t = R2 - R3"));
    }
    let (d, e) = res.ok_or_else(|| unsup("no result store"))?;
    let dst = Reg::R(d);
    let mut ops = vec![SHELL_T0];
    match k.op(e).clone() {
        Op::Bin(BinOp::Add, x, y) => {
            // a*b + c: mul, spacer, add, all with bit 45 (ALUOWN p04, ran)
            let mulside = |v: V| matches!(k.op(v), Op::Bin(BinOp::Mul, ..));
            let (m, z) = if mulside(x) { (Some(x), y) } else if mulside(y) { (Some(y), x) } else { (None, y) };
            if let Some(m) = m {
                let Op::Bin(BinOp::Mul, p, q) = k.op(m).clone() else { unreachable!() };
                let (p, q, z) = (k.reg(p)?, k.reg(q)?, k.reg(z)?);
                if z == d {
                    return Err(unsup("a*b + c with c in the destination register (overwritten by the multiply)"));
                }
                let (a, b) = sorted(p, q);
                let (a2, b2) = sorted(d, z);
                ops.push(MachineOp::IAlu { op: IOp::Mul, dst, a, b, wait: true });
                ops.push(MachineOp::IAlu { op: IOp::Sub, dst: Reg::T, a: Reg::R(2), b: Reg::R(3), wait: true });
                ops.push(MachineOp::IAlu { op: IOp::Add, dst, a: a2, b: b2, wait: true });
            } else {
                let (a, b) = sorted(k.reg(x)?, k.reg(y)?);
                ops.push(MachineOp::IAlu { op: IOp::Add, dst, a, b, wait: true });
            }
        }
        Op::Bin(BinOp::Sub, x, y) => {
            let (x, y) = (k.reg(x)?, k.reg(y)?);
            let op = if x <= y { IOp::Sub } else { IOp::RSub };
            let (a, b) = sorted(x, y);
            ops.push(MachineOp::IAlu { op, dst, a, b, wait: false });
        }
        Op::Bin(BinOp::Mul, x, y) => {
            let (a, b) = sorted(k.reg(x)?, k.reg(y)?);
            ops.push(MachineOp::IAlu { op: IOp::Mul, dst, a, b, wait: false });
        }
        other => return Err(unsup(format!("kernel expression {other:?}: only add, sub, mul and a*b+c of loaded words"))),
    }
    Ok(ops)
}
