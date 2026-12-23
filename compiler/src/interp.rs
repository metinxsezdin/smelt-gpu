//! Interpreter for scalar IR, in SSA form or with the register allocation applied.

use crate::ir::{BinOp, CastOp, Func, Input, Op, Output, Scalar};
use crate::passes::cmp;
use crate::regalloc::Allocation;
use crate::Error;
use std::collections::BTreeMap;

/// Inputs of one invocation: input components and buffer words.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub inputs: BTreeMap<(Input, u8), u32>,
    pub buffers: BTreeMap<u32, Vec<u32>>,
    /// Textures by entry parameter number: level 0 only, sampled nearest with clamp to edge.
    pub textures: BTreeMap<u32, Texture>,
}

/// A level-0 texture for the interpreter: `width` x `height` texels of f32 rgba, row major.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub texels: Vec<[f32; 4]>,
}

impl Texture {
    /// Nearest texel at normalised (x, y) plus a texel offset, clamped to the edge.
    pub fn nearest(&self, x: f32, y: f32, off: [i32; 2]) -> [f32; 4] {
        let c = |v: f32, n: u32, o: i32| {
            ((v * n as f32).floor() as i64 + o as i64).clamp(0, n as i64 - 1) as u32
        };
        self.texels[(c(y, self.height, off[1]) * self.width + c(x, self.width, off[0])) as usize]
    }
}

impl Env {
    pub fn set(&mut self, input: Input, vals: &[u32]) -> &mut Self {
        for (k, v) in vals.iter().enumerate() {
            self.inputs.insert((input.clone(), k as u8), *v);
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Result_ {
    pub outputs: BTreeMap<(Output, u8), u32>,
    pub buffers: BTreeMap<u32, Vec<u32>>,
}

fn bin(o: BinOp, x: u32, y: u32) -> Result<u32, Error> {
    let (fx, fy) = (f32::from_bits(x), f32::from_bits(y));
    let ub = |what: &str| Err(Error::Interp(format!("undefined behaviour: {what}")));
    Ok(match o {
        BinOp::Add => x.wrapping_add(y),
        BinOp::Sub => x.wrapping_sub(y),
        BinOp::Mul => x.wrapping_mul(y),
        BinOp::UDiv | BinOp::URem | BinOp::SDiv | BinOp::SRem if y == 0 => {
            return ub("division by zero")
        }
        BinOp::UDiv => x / y,
        BinOp::URem => x % y,
        BinOp::SDiv => (x as i32).wrapping_div(y as i32) as u32,
        BinOp::SRem => (x as i32).wrapping_rem(y as i32) as u32,
        BinOp::Shl | BinOp::LShr | BinOp::AShr if y >= 32 => return ub("shift >= 32"),
        BinOp::Shl => x << y,
        BinOp::LShr => x >> y,
        BinOp::AShr => ((x as i32) >> y) as u32,
        BinOp::And => x & y,
        BinOp::Or => x | y,
        BinOp::Xor => x ^ y,
        BinOp::FAdd => (fx + fy).to_bits(),
        BinOp::FSub => (fx - fy).to_bits(),
        BinOp::FMul => (fx * fy).to_bits(),
        BinOp::FDiv => (fx / fy).to_bits(),
        BinOp::FMin => fx.min(fy).to_bits(),
        BinOp::FMax => fx.max(fy).to_bits(),
    })
}

fn cast(o: CastOp, x: u32) -> u32 {
    let f = f32::from_bits(x);
    match o {
        CastOp::ZExtBool | CastOp::TruncBool => x & 1,
        CastOp::SExtBool => (x & 1).wrapping_neg(),
        CastOp::SIToF => (x as i32 as f32).to_bits(),
        CastOp::UIToF => (x as f32).to_bits(),
        // Out of range is poison in LLVM; the interpreter chooses to saturate (NaN -> 0), as Rust's `as`.
        // The folder never folds those cases.
        CastOp::FToSI => f as i32 as u32,
        CastOp::FToUI => f as u32,
        CastOp::Bitcast => x,
    }
}

/// Run scalar IR. With `alloc`, every value lives in its physical register of a register file
/// of `alloc.num_regs` and is read back from there, so a wrong allocation changes the result.
pub fn run(f: &Func, env: &Env, alloc: Option<&Allocation>) -> Result<Result_, Error> {
    if !f.is_scalar() {
        return Err(Error::Interp(
            "the interpreter runs scalar IR (run scalarise first)".into(),
        ));
    }
    let n = f.insts.len();
    let mut ssa: Vec<Option<u32>> = vec![None; n];
    let mut regs: Vec<Option<u32>> = vec![None; alloc.map_or(0, |a| a.num_regs as usize)];
    let mut buffers = env.buffers.clone();
    let mut outputs = BTreeMap::new();
    for (i, inst) in f.insts.iter().enumerate() {
        let get = |v: u32, ssa: &Vec<Option<u32>>, regs: &Vec<Option<u32>>| -> Result<u32, Error> {
            let x = match alloc {
                Some(a) => regs[a.reg[v as usize].expect("allocated") as usize],
                None => ssa[v as usize],
            };
            x.ok_or_else(|| Error::Interp(format!("v{i} reads undef v{v}")))
        };
        let r: Option<u32> = match &inst.op {
            Op::Const(l) => l[0],
            Op::Input { input, comp } => Some(
                *env.inputs
                    .get(&(input.clone(), *comp))
                    .ok_or_else(|| Error::Interp(format!("input {input:?}.{comp} not given")))?,
            ),
            Op::LoadBuf { binding, offset } => {
                let o = get(*offset, &ssa, &regs)?;
                let b = buffers
                    .get(binding)
                    .ok_or_else(|| Error::Interp(format!("buffer {binding} not given")))?;
                if o % 4 != 0 || (o / 4) as usize >= b.len() {
                    return Err(Error::Interp(format!(
                        "load out of buffer {binding} at {o}"
                    )));
                }
                Some(b[(o / 4) as usize])
            }
            Op::LoadHalf { binding, offset } => {
                let o = get(*offset, &ssa, &regs)?;
                let b = buffers
                    .get(binding)
                    .ok_or_else(|| Error::Interp(format!("buffer {binding} not given")))?;
                if o % 2 != 0 || (o / 4) as usize >= b.len() {
                    return Err(Error::Interp(format!(
                        "half load out of buffer {binding} at {o}"
                    )));
                }
                Some(half_to_f32(b[(o / 4) as usize] >> (8 * (o % 4)) & 0xffff))
            }
            Op::Soft(crate::ir::Soft::RoundHalf, a) => Some(round_half(get(a[0], &ssa, &regs)?)),
            Op::Soft(what, _) => return Err(Error::Interp(what.refusal().into())),
            Op::StoreBuf {
                binding,
                offset,
                val,
            } => {
                let (o, x) = (get(*offset, &ssa, &regs)?, get(*val, &ssa, &regs)?);
                let b = buffers
                    .get_mut(binding)
                    .ok_or_else(|| Error::Interp(format!("buffer {binding} not given")))?;
                if o % 4 != 0 || (o / 4) as usize >= b.len() {
                    return Err(Error::Interp(format!(
                        "store out of buffer {binding} at {o}"
                    )));
                }
                b[(o / 4) as usize] = x;
                None
            }
            Op::Output { output, comp, val } => {
                outputs.insert((output.clone(), *comp), get(*val, &ssa, &regs)?);
                None
            }
            Op::Bin(o, a, b) => Some(bin(*o, get(*a, &ssa, &regs)?, get(*b, &ssa, &regs)?)?),
            Op::FNeg(a) => Some(get(*a, &ssa, &regs)? ^ 0x8000_0000),
            Op::FAbs(a) => Some(get(*a, &ssa, &regs)? & 0x7fff_ffff),
            Op::Sample {
                texture,
                coord,
                lod,
                bias,
                offset,
                comp,
                ..
            } => {
                // level 0 only: an explicit LOD must be 0, a bias is refused (no mip chain here)
                if let Some(l) = lod {
                    if f32::from_bits(get(*l, &ssa, &regs)?) != 0.0 {
                        return Err(Error::Interp(
                            "sample at a LOD other than 0: level 0 only".into(),
                        ));
                    }
                }
                if bias.is_some() {
                    return Err(Error::Interp(
                        "sample with a LOD bias: no mip chain in the interpreter".into(),
                    ));
                }
                let t = env
                    .textures
                    .get(texture)
                    .ok_or_else(|| Error::Interp(format!("texture {texture} not given")))?;
                let (x, y) = (
                    f32::from_bits(get(coord[0], &ssa, &regs)?),
                    f32::from_bits(get(coord[1], &ssa, &regs)?),
                );
                Some(t.nearest(x, y, offset.unwrap_or([0, 0]))[*comp as usize & 3].to_bits())
            }
            Op::Fma(a, b, c) => {
                let (a, b, c) = (
                    get(*a, &ssa, &regs)?,
                    get(*b, &ssa, &regs)?,
                    get(*c, &ssa, &regs)?,
                );
                Some(
                    f32::from_bits(a)
                        .mul_add(f32::from_bits(b), f32::from_bits(c))
                        .to_bits(),
                )
            }
            Op::Cmp(p, a, b) => Some(cmp(*p, get(*a, &ssa, &regs)?, get(*b, &ssa, &regs)?) as u32),
            Op::Cast(o, a) => Some(cast(*o, get(*a, &ssa, &regs)?)),
            Op::Select(c, t, e) => {
                let c = get(*c, &ssa, &regs)?;
                Some(get(if c & 1 == 1 { *t } else { *e }, &ssa, &regs)?)
            }
            Op::Extract(..) | Op::Insert(..) | Op::Shuffle(..) => unreachable!("scalar IR"),
        };
        let r = match (r, inst.ty.s) {
            (Some(x), Scalar::Bool) => Some(x & 1),
            (r, _) => r,
        };
        if inst.op.defines() {
            match alloc {
                Some(a) => regs[a.reg[i].expect("allocated") as usize] = r,
                None => ssa[i] = r,
            }
        }
    }
    Ok(Result_ { outputs, buffers })
}

/// f32 bits rounded to the nearest half (ties to even), as f32 bits.
pub fn round_half(x: u32) -> u32 {
    let v = f32::from_bits(x);
    let a = v.abs();
    if !v.is_finite() || a == 0.0 {
        return x;
    }
    // the step of the halves around it: 2^-24 at least, else 2^-10 of its power of two
    let e = ((a.to_bits() >> 23) as i32 - 127).max(-14);
    let step = 2f32.powi(e - 10);
    let r = (a / step).round_ties_even() * step;
    (if r >= 65520.0 { f32::INFINITY } else { r }).copysign(v).to_bits()
}

/// IEEE half bits to f32 bits (exact).
fn half_to_f32(h: u32) -> u32 {
    let (s, e, m) = (h >> 15 & 1, h >> 10 & 31, h & 0x3ff);
    let v = match (e, m) {
        (0, 0) => 0.0,
        (0, _) => m as f32 * 2f32.powi(-24),
        (31, 0) => f32::INFINITY,
        (31, _) => f32::NAN,
        _ => (1.0 + m as f32 / 1024.0) * 2f32.powi(e as i32 - 15),
    };
    (if s == 1 { -v } else { v }).to_bits()
}
