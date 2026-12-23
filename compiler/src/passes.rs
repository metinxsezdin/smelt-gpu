//! Passes over the straight-line IR: scalarise, constant folding, dead code.

use crate::ir::{BinOp, CastOp, Cmp, Func, Input, Inst, Op, Output, Scalar, Soft, Stage, Ty, V};
use crate::Error;

/// Split every vector value into one value per lane. Vector ops (extract, insert, shuffle)
/// disappear; loads/stores/inputs/outputs become one per component.
pub fn scalarise(f: &Func) -> Result<Func, Error> {
    let mut out = Func {
        name: f.name.clone(),
        stage: f.stage,
        insts: vec![],
    };
    let mut lanes: Vec<Vec<V>> = Vec::with_capacity(f.insts.len());
    let undef = |out: &mut Func, s: Scalar| out.push(Ty::scalar(s), Op::Const(vec![None]));
    for inst in &f.insts {
        let n = inst.ty.lanes as usize;
        let t = inst.ty.lane();
        // Lane `k` of operand `v`; a 1-lane operand used with a vector (select condition) broadcasts.
        let ln = |lanes: &Vec<Vec<V>>, v: V, k: usize| {
            let l = &lanes[v as usize];
            if l.len() == 1 {
                l[0]
            } else {
                l[k]
            }
        };
        let r: Vec<V> = match &inst.op {
            Op::Const(c) => c.iter().map(|x| out.push(t, Op::Const(vec![*x]))).collect(),
            Op::Input { input, comp } => (0..n)
                .map(|k| {
                    out.push(
                        t,
                        Op::Input {
                            input: input.clone(),
                            comp: comp + k as u8,
                        },
                    )
                })
                .collect(),
            Op::LoadBuf { binding, offset } => (0..n)
                .map(|k| {
                    let o = lane_offset(&mut out, lanes[*offset as usize][0], k);
                    out.push(
                        t,
                        Op::LoadBuf {
                            binding: *binding,
                            offset: o,
                        },
                    )
                })
                .collect(),
            Op::LoadHalf { binding, offset } => (0..n)
                .map(|k| {
                    let o = lane_offset_by(&mut out, lanes[*offset as usize][0], k, 2);
                    out.push(
                        t,
                        Op::LoadHalf {
                            binding: *binding,
                            offset: o,
                        },
                    )
                })
                .collect(),
            Op::Soft(what @ Soft::LoadInt { bits, .. }, a) => (0..n)
                .map(|k| {
                    let o = lane_offset_by(&mut out, lanes[a[0] as usize][0], k, *bits as u32 / 8);
                    out.push(t, Op::Soft(*what, vec![o]))
                })
                .collect(),
            Op::Soft(what, a) => (0..n)
                .map(|k| {
                    let a = a.iter().map(|&v| ln(&lanes, v, k)).collect();
                    out.push(t, Op::Soft(*what, a))
                })
                .collect(),
            Op::StoreBuf {
                binding,
                offset,
                val,
            } => {
                for (k, &x) in lanes[*val as usize].clone().iter().enumerate() {
                    let o = lane_offset(&mut out, lanes[*offset as usize][0], k);
                    out.push(
                        Ty::NONE,
                        Op::StoreBuf {
                            binding: *binding,
                            offset: o,
                            val: x,
                        },
                    );
                }
                vec![]
            }
            Op::Output { output, comp, val } => {
                for (k, &x) in lanes[*val as usize].clone().iter().enumerate() {
                    out.push(
                        Ty::NONE,
                        Op::Output {
                            output: output.clone(),
                            comp: comp + k as u8,
                            val: x,
                        },
                    );
                }
                vec![]
            }
            Op::Bin(o, a, b) => (0..n)
                .map(|k| {
                    let (a, b) = (ln(&lanes, *a, k), ln(&lanes, *b, k));
                    out.push(t, Op::Bin(*o, a, b))
                })
                .collect(),
            Op::Cmp(o, a, b) => (0..n)
                .map(|k| {
                    let (a, b) = (ln(&lanes, *a, k), ln(&lanes, *b, k));
                    out.push(t, Op::Cmp(*o, a, b))
                })
                .collect(),
            Op::FNeg(a) => (0..n)
                .map(|k| {
                    let a = ln(&lanes, *a, k);
                    out.push(t, Op::FNeg(a))
                })
                .collect(),
            Op::FAbs(a) => (0..n)
                .map(|k| {
                    let a = ln(&lanes, *a, k);
                    out.push(t, Op::FAbs(a))
                })
                .collect(),
            Op::Cast(o, a) => (0..n)
                .map(|k| {
                    let a = ln(&lanes, *a, k);
                    out.push(t, Op::Cast(*o, a))
                })
                .collect(),
            Op::Fma(a, b, c) => (0..n)
                .map(|k| {
                    let (a, b, c) = (ln(&lanes, *a, k), ln(&lanes, *b, k), ln(&lanes, *c, k));
                    out.push(t, Op::Fma(a, b, c))
                })
                .collect(),
            // scalar already (one op per component, lowering builds the vector with Insert)
            Op::Sample {
                texture,
                sampler,
                coord,
                lod,
                bias,
                offset,
                comp,
            } => vec![out.push(
                t,
                Op::Sample {
                    texture: *texture,
                    sampler: *sampler,
                    coord: [ln(&lanes, coord[0], 0), ln(&lanes, coord[1], 0)],
                    lod: lod.map(|l| ln(&lanes, l, 0)),
                    bias: bias.map(|b| ln(&lanes, b, 0)),
                    offset: *offset,
                    comp: *comp,
                },
            )],
            Op::Select(c, a, b) => (0..n)
                .map(|k| {
                    let (c, a, b) = (ln(&lanes, *c, k), ln(&lanes, *a, k), ln(&lanes, *b, k));
                    out.push(t, Op::Select(c, a, b))
                })
                .collect(),
            Op::Extract(v, k) => vec![lanes[*v as usize][*k as usize]],
            Op::Insert(v, x, k) => {
                let mut l = lanes[*v as usize].clone();
                l[*k as usize] = lanes[*x as usize][0];
                l
            }
            Op::Shuffle(a, b, mask) => {
                let mut both = lanes[*a as usize].clone();
                both.extend(&lanes[*b as usize]);
                mask.iter()
                    .map(|m| match m {
                        Some(i) => both[*i as usize],
                        None => undef(&mut out, t.s),
                    })
                    .collect()
            }
        };
        lanes.push(r);
    }
    Ok(out)
}

fn lane_offset(out: &mut Func, base: V, k: usize) -> V {
    lane_offset_by(out, base, k, 4)
}
fn lane_offset_by(out: &mut Func, base: V, k: usize, size: u32) -> V {
    if k == 0 {
        return base;
    }
    let i = Ty::scalar(Scalar::I32);
    let c = out.push(i, Op::Const(vec![Some(size * k as u32)]));
    out.push(i, Op::Bin(BinOp::Add, base, c))
}

fn konst(f: &Func, v: V) -> Option<u32> {
    match &f.insts[v as usize].op {
        Op::Const(l) if l.len() == 1 => l[0],
        _ => None,
    }
}

/// Subnormal (not zero): its folding would depend on whether the GPU flushes denormals, which is
/// not known, so nothing touching one is folded.
fn subnormal(b: u32) -> bool {
    b & 0x7f80_0000 == 0 && b & 0x007f_ffff != 0
}

/// Constant folding on scalar IR, keeping Metal's float rules:
/// - float add/sub/mul are folded in f32 (round to nearest even, as IEEE and Metal's default),
///   never through f64; not folded when an input or the result is subnormal or the result is NaN;
/// - fdiv is never folded (Metal allows 2.5 ulp for `/` without fast math, so the GPU result may
///   differ from a correctly rounded fold);
/// - fneg is a sign flip; no algebraic identities (x*0, x-x, x+0) on floats;
/// - integer division by zero, signed overflow division and shifts >= 32 are not folded;
/// - float -> int is folded only for in-range, non-NaN inputs;
/// - select with a constant condition forwards the chosen operand.
/// `x` of `x * 1.0`, x a texture sample. Not an identity in general here (the GPU may flush a subnormal, and nothing is said of NaN); a sample of the
/// formats this compiler takes is a unorm or a half widened to f32, which is never subnormal, and a NaN stays one.
fn times_one(f: &Func, v: V) -> Option<V> {
    let Op::Bin(BinOp::FMul, a, b) = f.insts[v as usize].op else { return None };
    let one = |v: V| konst(f, v) == Some(1f32.to_bits());
    let x = if one(b) { a } else if one(a) { b } else { return None };
    matches!(f.insts[x as usize].op, Op::Sample { .. }).then_some(x)
}

/// Constant folding, and selects whose condition is constant or does not matter.
pub fn fold(f: &Func) -> Func {
    let mut g = f.clone();
    let mut alias: Vec<V> = (0..g.insts.len() as V).collect();
    for i in 0..g.insts.len() {
        let mut op = g.insts[i].op.clone();
        op.map_operands(|v| alias[v as usize]);
        let k = |v: V| konst(&g, v);
        let ty = g.insts[i].ty;
        let c = |x: u32| Some(Op::Const(vec![Some(x)]));
        let new = match &op {
            Op::Bin(o, a, b) => match (k(*a), k(*b)) {
                (Some(x), Some(y)) => fold_bin(*o, x, y).and_then(c),
                _ => None,
            },
            Op::FNeg(a) => k(*a).and_then(|x| c(x ^ 0x8000_0000)),
            Op::FAbs(a) => k(*a).and_then(|x| c(x & 0x7fff_ffff)),
            Op::Cmp(p, a, b) => match (k(*a), k(*b)) {
                (Some(x), Some(y)) => fold_cmp(*p, x, y).and_then(|r| c(r as u32)),
                _ => None,
            },
            Op::Cast(o, a) => k(*a).and_then(|x| fold_cast(*o, x)).and_then(c),
            Op::Select(cnd, t, e) => {
                if let Some(x) = k(*cnd) {
                    alias[i] = if x & 1 == 1 { *t } else { *e };
                } else if t == e || times_one(&g, *t) == Some(*e) {
                    // one value whatever the condition
                    alias[i] = *e;
                } else if times_one(&g, *e) == Some(*t) {
                    alias[i] = *t;
                }
                None
            }
            _ => None,
        };
        let _ = ty;
        g.insts[i].op = new.unwrap_or(op);
    }
    g
}

fn fold_bin(o: BinOp, x: u32, y: u32) -> Option<u32> {
    let (fx, fy) = (f32::from_bits(x), f32::from_bits(y));
    let float = |r: f32| {
        let r = r.to_bits();
        if subnormal(x) || subnormal(y) || subnormal(r) || f32::from_bits(r).is_nan() {
            None
        } else {
            Some(r)
        }
    };
    match o {
        BinOp::Add => Some(x.wrapping_add(y)),
        BinOp::Sub => Some(x.wrapping_sub(y)),
        BinOp::Mul => Some(x.wrapping_mul(y)),
        BinOp::And => Some(x & y),
        BinOp::Or => Some(x | y),
        BinOp::Xor => Some(x ^ y),
        BinOp::Shl => (y < 32).then(|| x << y),
        BinOp::LShr => (y < 32).then(|| x >> y),
        BinOp::AShr => (y < 32).then(|| ((x as i32) >> y) as u32),
        BinOp::UDiv => (y != 0).then(|| x / y),
        BinOp::URem => (y != 0).then(|| x % y),
        BinOp::SDiv => (y != 0 && !(x == 0x8000_0000 && y == u32::MAX))
            .then(|| ((x as i32) / (y as i32)) as u32),
        BinOp::SRem => (y != 0 && !(x == 0x8000_0000 && y == u32::MAX))
            .then(|| ((x as i32) % (y as i32)) as u32),
        BinOp::FAdd => float(fx + fy),
        BinOp::FSub => float(fx - fy),
        BinOp::FMul => float(fx * fy),
        BinOp::FDiv => None,
        // exact (one of the inputs); NaN and subnormals are refused by `float`
        BinOp::FMin if !fx.is_nan() && !fy.is_nan() && !(fx == 0.0 && fy == 0.0) => {
            float(fx.min(fy))
        }
        BinOp::FMax if !fx.is_nan() && !fy.is_nan() && !(fx == 0.0 && fy == 0.0) => {
            float(fx.max(fy))
        }
        BinOp::FMin | BinOp::FMax => None,
    }
}

pub fn cmp(p: Cmp, x: u32, y: u32) -> bool {
    let (sx, sy) = (x as i32, y as i32);
    match p {
        Cmp::IEq => x == y,
        Cmp::INe => x != y,
        Cmp::IUgt => x > y,
        Cmp::IUge => x >= y,
        Cmp::IUlt => x < y,
        Cmp::IUle => x <= y,
        Cmp::ISgt => sx > sy,
        Cmp::ISge => sx >= sy,
        Cmp::ISlt => sx < sy,
        Cmp::ISle => sx <= sy,
        Cmp::F {
            lt,
            eq,
            gt,
            unordered,
        } => {
            let (a, b) = (f32::from_bits(x), f32::from_bits(y));
            if a.is_nan() || b.is_nan() {
                unordered
            } else {
                (lt && a < b) || (eq && a == b) || (gt && a > b)
            }
        }
    }
}

fn fold_cmp(p: Cmp, x: u32, y: u32) -> Option<bool> {
    if matches!(p, Cmp::F { .. }) && (subnormal(x) || subnormal(y)) {
        return None;
    }
    Some(cmp(p, x, y))
}

fn fold_cast(o: CastOp, x: u32) -> Option<u32> {
    let f = f32::from_bits(x);
    match o {
        CastOp::ZExtBool => Some(x & 1),
        CastOp::SExtBool => Some(if x & 1 == 1 { u32::MAX } else { 0 }),
        CastOp::TruncBool => Some(x & 1),
        CastOp::SIToF => Some((x as i32 as f32).to_bits()),
        CastOp::UIToF => Some((x as f32).to_bits()),
        CastOp::FToSI => {
            (!subnormal(x) && f > -2147483904.0 && f < 2147483648.0).then_some(f as i32 as u32)
        }
        CastOp::FToUI => (!subnormal(x) && f > -1.0 && f < 4294967296.0).then_some(f as u32),
        CastOp::Bitcast => Some(x),
    }
}

/// The roundings to half of a fragment or vertex function ([`Soft::RoundHalf`]): those of a value that is a half already are none, and one right in front of a colour output
/// goes, for the output rounds to half itself. It goes from a sample, an input, a product, a sum or a difference alone: there rounding the f32 result to half
/// is rounding the exact one. A vertex output keeps its value to the fragments, so every rounding before one stays. Through a minimum, maximum or selection of halves too, which only choose. What is left makes a difference ([`soft`] refuses it).
pub fn rounding(f: &Func) -> Func {
    let round = |i: &Inst| matches!(&i.op, Op::Soft(Soft::RoundHalf, _));
    if f.stage == Stage::Kernel || !f.insts.iter().any(round) {
        return f.clone();
    }
    // what is a half without a rounding of its own
    let mut half = vec![false; f.insts.len()];
    for (k, i) in f.insts.iter().enumerate() {
        half[k] = match &i.op {
            Op::Soft(Soft::RoundHalf | Soft::BitsToHalf, _) | Op::LoadHalf { .. } => true,
            Op::Const(c) => c.iter().all(|x| x.is_some_and(is_half)),
            Op::Bin(BinOp::FMin | BinOp::FMax, a, b) | Op::Select(_, a, b) => half[*a as usize] && half[*b as usize],
            Op::FNeg(a) | Op::FAbs(a) => half[*a as usize],
            _ => false,
        };
    }
    let mut g = Func { name: f.name.clone(), stage: f.stage, insts: vec![] };
    let mut at: Vec<V> = Vec::with_capacity(f.insts.len());
    for i in &f.insts {
        let v = match &i.op {
            Op::Soft(Soft::RoundHalf, a) if half[a[0] as usize] => at[a[0] as usize],
            Op::Output { .. } => V::MAX,
            op => {
                let mut op = op.clone();
                op.map_operands(|v| at[v as usize]);
                g.push(i.ty, op)
            }
        };
        at.push(v);
    }
    // the value as the output needs it: before its last rounding
    fn open(g: &mut Func, v: V, seen: &mut std::collections::HashMap<V, V>) -> V {
        if let Some(&x) = seen.get(&v) {
            return x;
        }
        let (ty, op) = (g.insts[v as usize].ty, g.insts[v as usize].op.clone());
        let x = match op {
            Op::Soft(Soft::RoundHalf, a) => match g.insts[a[0] as usize].op {
                Op::Sample { .. } | Op::Input { .. } | Op::Bin(BinOp::FMul | BinOp::FAdd | BinOp::FSub, ..) => a[0],
                _ => v,
            },
            Op::Bin(o @ (BinOp::FMin | BinOp::FMax), a, b) => {
                let (p, q) = (open(g, a, seen), open(g, b, seen));
                if (p, q) == (a, b) { v } else { g.push(ty, Op::Bin(o, p, q)) }
            }
            Op::Select(c, a, b) => {
                let (p, q) = (open(g, a, seen), open(g, b, seen));
                if (p, q) == (a, b) { v } else { g.push(ty, Op::Select(c, p, q)) }
            }
            _ => v,
        };
        seen.insert(v, x);
        x
    }
    let mut seen = Default::default();
    for i in &f.insts {
        if let Op::Output { output, comp, val } = &i.op {
            let mut val = at[*val as usize];
            if matches!(output, Output::Color { .. }) {
                val = open(&mut g, val, &mut seen);
            }
            g.push(i.ty, Op::Output { output: output.clone(), comp: *comp, val });
        }
    }
    g
}

/// Whether these f32 bits are a half's value.
fn is_half(x: u32) -> bool {
    let (e, m) = (x >> 23 & 0xff, x & 0x7f_ffff);
    match e {
        0 => m == 0,
        0xff => true,
        113..=142 => m & 0x1fff == 0,
        103..=112 => (m | 0x80_0000) & ((1 << (126 - e)) - 1) == 0,
        _ => false,
    }
}

/// The function without its roundings to half: our programs' arithmetic. It is **not** the function's: off by up to one step of an 8-bit target.
pub fn unrounded(f: &Func) -> Result<Func, Error> {
    let mut g = f.clone();
    let mut alias: Vec<V> = (0..g.insts.len() as V).collect();
    for i in 0..g.insts.len() {
        g.insts[i].op.map_operands(|v| alias[v as usize]);
        if let Op::Soft(Soft::RoundHalf, a) = &g.insts[i].op {
            alias[i] = a[0];
        }
    }
    optimise(&g)
}

/// Refuses, by name, a function with a live operation that has no measured hardware form ([`Op::Soft`]).
pub fn soft(f: &Func) -> Result<(), Error> {
    match f.insts.iter().find_map(|i| match i.op {
        Op::Soft(what, _) => Some(what),
        _ => None,
    }) {
        Some(what) => Err(Error::Unsupported(what.refusal().into())),
        None => Ok(()),
    }
}

/// One instruction for each value: a later instruction with the same operation and operands is the earlier one. Loads too: a shader's buffers do not
/// change under it but by its own stores, and a function with a store is left as it is.
pub fn cse(f: &Func) -> Func {
    if f.insts.iter().any(|i| matches!(i.op, Op::StoreBuf { .. })) {
        return f.clone();
    }
    let mut g = f.clone();
    let mut alias: Vec<V> = (0..g.insts.len() as V).collect();
    let mut seen: std::collections::HashMap<String, V> = Default::default();
    for i in 0..g.insts.len() {
        g.insts[i].op.map_operands(|v| alias[v as usize]);
        let undef = matches!(&g.insts[i].op, Op::Const(c) if c.contains(&None));
        if g.insts[i].op.has_effect() || undef {
            continue;
        }
        alias[i] = *seen.entry(format!("{:?}{:?}", g.insts[i].ty, g.insts[i].op)).or_insert(i as V);
    }
    g
}

/// Remove instructions whose result nothing needs; renumber the rest.
pub fn dce(f: &Func) -> Func {
    let n = f.insts.len();
    let mut live = vec![false; n];
    for i in (0..n).rev() {
        if f.insts[i].op.has_effect() {
            live[i] = true;
        }
        if live[i] {
            for v in f.insts[i].op.operands() {
                live[v as usize] = true;
            }
        }
    }
    let mut map = vec![u32::MAX; n];
    let mut out = Func {
        name: f.name.clone(),
        stage: f.stage,
        insts: vec![],
    };
    for i in 0..n {
        if live[i] {
            let mut inst = f.insts[i].clone();
            inst.op.map_operands(|v| map[v as usize]);
            map[i] = out.insts.len() as V;
            out.insts.push(inst);
        }
    }
    out
}

/// `(x & c1) & c2` -> `x & (c1 & c2)` on scalar integers, constants in either operand position. Exact for every x
/// (and is associative and commutative). Removes e.g. the 0xffff mask of a 16-bit vertex id before `& 1`.
pub fn fold_and(f: &Func) -> Func {
    let mut out = Func {
        name: f.name.clone(),
        stage: f.stage,
        insts: vec![],
    };
    let mut map: Vec<V> = vec![];
    // (non-constant operand, constant) of an `and` with exactly one constant operand
    let split = |g: &Func, op: &Op| -> Option<(V, u32)> {
        match op {
            Op::Bin(BinOp::And, a, b) => match (konst(g, *a), konst(g, *b)) {
                (None, Some(c)) => Some((*a, c)),
                (Some(c), None) => Some((*b, c)),
                _ => None,
            },
            _ => None,
        }
    };
    for inst in &f.insts {
        let mut inst = inst.clone();
        inst.op.map_operands(|v| map[v as usize]);
        if let Some((y, c2)) = split(&out, &inst.op) {
            let inner = out.insts[y as usize].op.clone();
            if let Some((x, c1)) = split(&out, &inner) {
                let k = out.push(inst.ty, Op::Const(vec![Some(c1 & c2)]));
                inst.op = Op::Bin(BinOp::And, x, k);
            }
        }
        map.push(out.insts.len() as V);
        out.insts.push(inst);
    }
    out
}

/// A per-instance attribute made from a buffer read indexed by the instance id (see [`instance_loads`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceAttr {
    /// The buffer index the shader reads.
    pub binding: u32,
    /// The record size in bytes (the per-instance stride).
    pub stride: u32,
    /// Byte offset of the attribute in the record (16-byte aligned for f32, 8 for half).
    pub offset: u32,
    /// half4 (`R16G16B16A16_SFLOAT`) when true, else float4.
    pub half: bool,
}

/// Attribute locations made by [`instance_loads`]: bit 31 set (Metal has 31 locations, so none collides).
pub fn instance_location(a: InstanceAttr) -> u32 {
    0x8000_0000 | (a.half as u32) << 30 | (a.binding & 0x3f) << 24 | (a.stride / 4 & 0xfff) << 12 | (a.offset / 4 & 0xfff)
}

/// The inverse of [`instance_location`]; None for an ordinary location.
pub fn instance_attr(location: u32) -> Option<InstanceAttr> {
    (location & 0x8000_0000 != 0).then(|| InstanceAttr {
        binding: location >> 24 & 0x3f,
        stride: (location >> 12 & 0xfff) * 4,
        offset: (location & 0xfff) * 4,
        half: location >> 30 & 1 == 1,
    })
}

/// Vertex stage: a load from buffer b at byte iid * S + c (iid = instance_id, or instance_id & 0xffff for a 16-bit
/// id) becomes a per-instance attribute: the draw side binds buffer b as a vertex buffer with stride S and the
/// instance step rate (pds.rs `inst`, measured on v13 only), and declares a float4 (or half4 for 16-bit loads) at
/// [`instance_attr`]'s offset. The fetch index is baseInstance + instance, as Metal's instance_id, so a draw with
/// baseInstance != 0 is fine; with the 16-bit mask the draw side must refuse baseInstance + instanceCount > 65536.
/// Loads of one buffer with different strides, or not of this form, are left as they are (and refused later).
pub fn instance_loads(f: &Func) -> Func {
    if f.stage != Stage::Vertex {
        return f.clone();
    }
    let op = |v: V| &f.insts[v as usize].op;
    let k = |v: V| konst(f, v);
    let is_iid = |v: V| {
        let id = |v: V| matches!(op(v), Op::Input { input: Input::Builtin(n), .. } if n == "instance_id");
        id(v) || matches!(op(v), Op::Bin(BinOp::And, a, b) if (id(*a) && k(*b) == Some(0xffff)) || (id(*b) && k(*a) == Some(0xffff)))
    };
    // offset -> (stride, constant)
    fn split(f: &Func, v: V, is_iid: &dyn Fn(V) -> bool, depth: u32) -> Option<(u32, u32)> {
        if depth > 8 {
            return None;
        }
        match &f.insts[v as usize].op {
            Op::Bin(BinOp::Mul, a, b) => match (konst(f, *a), konst(f, *b)) {
                (None, Some(s)) if is_iid(*a) => Some((s, 0)),
                (Some(s), None) if is_iid(*b) => Some((s, 0)),
                _ => None,
            },
            Op::Bin(BinOp::Add, a, b) => match (konst(f, *a), konst(f, *b)) {
                (None, Some(c)) => split(f, *a, is_iid, depth + 1).map(|(s, d)| (s, d.wrapping_add(c))),
                (Some(c), None) => split(f, *b, is_iid, depth + 1).map(|(s, d)| (s, d.wrapping_add(c))),
                _ => None,
            },
            _ => None,
        }
    }
    let mut found: Vec<(usize, u32, u32, u32, bool)> = vec![];
    let mut stride: std::collections::BTreeMap<u32, Option<u32>> = Default::default();
    for (i, inst) in f.insts.iter().enumerate() {
        let (binding, offset, half) = match &inst.op {
            Op::LoadBuf { binding, offset } if inst.ty == Ty::scalar(Scalar::F32) => (*binding, *offset, false),
            Op::LoadHalf { binding, offset } if inst.ty == Ty::scalar(Scalar::F32) => (*binding, *offset, true),
            _ => continue,
        };
        let Some((s, c)) = split(f, offset, &is_iid, 0) else { continue };
        let e = stride.entry(binding).or_insert(Some(s));
        if *e != Some(s) {
            *e = None;
        }
        found.push((i, binding, s, c, half));
    }
    let mut g = f.clone();
    for (i, binding, s, c, half) in found {
        let (unit, lanes) = if half { (2, 4) } else { (4, 4) };
        let ok = stride.get(&binding) == Some(&Some(s)) && s % 4 == 0 && s / 4 <= 0xfff && c % unit == 0 && c < s;
        if !ok {
            continue;
        }
        let group = unit * lanes;
        let a = InstanceAttr { binding, stride: s, offset: c / group * group, half };
        g.insts[i].op = Op::Input { input: Input::VertexAttr { location: instance_location(a) }, comp: ((c % group) / unit) as u8 };
    }
    g
}

/// Attribute locations made by [`path_steps`]: a record every [`STEP`] instances (bit 30, bit 31 clear; the fields of [`instance_location`]) ..
const STEPPED: u32 = 0x4000_0000;
/// .. and the two parameters of an instance, `n / 8` and `(n + 1) / 8` with n its number modulo 8 ([`path_params`]).
pub const PARAM_LOCATION: u32 = 0x2000_0000;
/// Instances that share a record.
pub const STEP: u32 = 8;

/// The record of a location made by [`path_steps`].
pub fn step_attr(location: u32) -> Option<InstanceAttr> {
    (location >> 30 == 1).then(|| InstanceAttr { half: false, ..instance_attr(location | 0x8000_0000).unwrap() })
}

/// A record of a location made by [`path_steps`] of a load by the vertex number (bit 29 alone of the top three; never [`PARAM_LOCATION`], whose stride is 0).
pub fn vertex_attr(location: u32) -> Option<InstanceAttr> {
    let a = InstanceAttr { binding: location >> 24 & 0x1f, stride: (location >> 12 & 0xfff) * 4, offset: (location & 0xfff) * 4, half: false };
    (location >> 29 == 1 && a.stride != 0).then_some(a)
}

/// What the attribute [`PARAM_LOCATION`] holds for an instance.
pub fn path_params(instance: u32) -> [f32; 2] {
    let n = instance % STEP;
    [n as f32 / 8.0, (n + 1) as f32 / 8.0]
}

/// iOS's path cubic (`path_cubic_vert_1_lph`) without the instance number and without bits of floats; any other vertex function comes back as it is.
/// - A load at `(id >> 3) * S + c`, id = the instance number or its low 16 bits, is an attribute of a record that steps every 8 instances.
/// - A load at `vertex number * S + c` is an attribute of a record per vertex ([`vertex_attr`]): iOS's `displayPresentVertex`.
/// - `float(id & 7) * 0.125` and `(float(id & 7) + 1.0) * 0.125` are attributes of the instance: eighths, exact.
/// - `asfloat(asuint(x) & 0x80000000 | 0x3f800000)` is `x < 0 ? -1 : 1` where x cannot be -0 (a NaN aside, whose sign means nothing).
///
/// -> the function, and the uniforms {buffer, byte} that must be 1.0 at least for that proof: the draw's side checks them.
pub fn path_steps(f: &Func) -> (Func, Vec<(u32, u32)>) {
    if f.stage != Stage::Vertex || !f.is_scalar() { return (f.clone(), vec![]) }
    let op = |v: V| &f.insts[v as usize].op;
    let k = |v: V| konst(f, v);
    // The other operand of a commutative operation with the constant c.
    let with = |v: V, o: BinOp, c: u32| match op(v) {
        Op::Bin(x, a, b) if *x == o && k(*b) == Some(c) => Some(*a),
        Op::Bin(x, a, b) if *x == o && k(*a) == Some(c) => Some(*b),
        _ => None,
    };
    let low = |v: V| with(v, BinOp::And, 0xffff).unwrap_or(v);
    let id = |v: V| matches!(op(low(v)), Op::Input { input: Input::Builtin(n), .. } if n == "instance_id");
    let eighth = |v: V| matches!(op(low(v)), Op::Bin(BinOp::LShr, a, b) if k(*b) == Some(3) && id(*a));
    let vertex = |v: V| matches!(op(v), Op::Input { input: Input::Builtin(n), .. } if n == "vertex_id");
    // offset -> stride, constant, and whether it goes by the vertex number
    let place = |mut v: V| {
        let mut c = 0u32;
        for _ in 0..8 {
            match op(v) {
                Op::Bin(BinOp::Add, a, b) => match (k(*a), k(*b)) { (None, Some(x)) => { c = c.wrapping_add(x); v = *a } (Some(x), None) => { c = c.wrapping_add(x); v = *b } _ => return None },
                Op::Bin(BinOp::Mul, a, b) => return match (k(*a), k(*b)) { (None, Some(s)) if eighth(*a) || vertex(*a) => Some((s, c, vertex(*a))), (Some(s), None) if eighth(*b) || vertex(*b) => Some((s, c, vertex(*b))), _ => None },
                Op::Bin(BinOp::Shl, a, b) if vertex(*a) => return k(*b).filter(|n| *n < 16).map(|n| (1 << n, c, true)),
                _ => return None,
            }
        }
        None
    };
    let n = |v: V| matches!(op(v), Op::Cast(CastOp::SIToF | CastOp::UIToF, x) if with(*x, BinOp::And, 7).is_some_and(id));
    let one = 1f32.to_bits();
    let mut least: Vec<(u32, u32)> = vec![];
    // Buffers whose stepped loads do not agree on the record are left alone, and so refused later.
    let mut strides: std::collections::BTreeMap<u32, Option<(u32, bool)>> = Default::default();
    for i in &f.insts {
        if let Op::LoadBuf { binding, offset } = &i.op { if let Some((s, _, r)) = place(*offset) { let e = strides.entry(*binding).or_insert(Some((s, r))); if *e != Some((s, r)) { *e = None } } }
    }
    let mut g = Func { name: f.name.clone(), stage: f.stage, insts: vec![] };
    let mut at: Vec<V> = Vec::with_capacity(f.insts.len());
    for (v, i) in f.insts.iter().enumerate() {
        let v = v as V;
        let new = match &i.op {
            Op::LoadBuf { binding, offset } if i.ty == Ty::scalar(Scalar::F32) => place(*offset).filter(|(s, c, r)| strides[binding] == Some((*s, *r)) && *binding < 32 && s % 4 == 0 && s / 4 <= 0xfff && c % 4 == 0 && c + 4 <= *s).map(|(s, c, r)| {
                let a = InstanceAttr { binding: *binding, stride: s, offset: c / 16 * 16, half: false };
                Op::Input { input: Input::VertexAttr { location: instance_location(a) & 0x1fff_ffff | if r { PARAM_LOCATION } else { STEPPED } }, comp: (c % 16 / 4) as u8 }
            }),
            Op::Bin(BinOp::FMul, ..) => with(v, BinOp::FMul, 0.125f32.to_bits()).and_then(|x| if n(x) { Some(0) } else { with(x, BinOp::FAdd, one).filter(|y| n(*y)).map(|_| 1) })
                .map(|comp| Op::Input { input: Input::VertexAttr { location: PARAM_LOCATION }, comp }),
            Op::Cast(CastOp::Bitcast, x) if i.ty == Ty::scalar(Scalar::F32) => with(*x, BinOp::Or, one).and_then(|y| with(y, BinOp::And, 1 << 31)).and_then(|y| match op(y) { Op::Cast(CastOp::Bitcast, z) => Some(*z), _ => None })
                .and_then(|z| { let mut l = vec![]; never_minus_zero(f, z, &mut l, 0).then(|| { least.append(&mut l); z }) })
                .map(|z| {
                    let c = |g: &mut Func, x: f32| g.push(Ty::scalar(Scalar::F32), Op::Const(vec![Some(x.to_bits())]));
                    let (zero, minus, plus) = (c(&mut g, 0.0), c(&mut g, -1.0), c(&mut g, 1.0));
                    let p = g.push(Ty::scalar(Scalar::Bool), Op::Cmp(Cmp::F { lt: true, eq: false, gt: false, unordered: false }, at[z as usize], zero));
                    Op::Select(p, minus, plus)
                }),
            _ => None,
        };
        let new = new.unwrap_or_else(|| { let mut o = i.op.clone(); o.map_operands(|x| at[x as usize]); o });
        at.push(g.push(i.ty, new));
    }
    least.sort();
    least.dedup();
    (dce(&g), least)
}

/// Attribute locations made by [`attributes`]: up to four floats that depend on the vertex number alone ..
pub const TABLE_LOCATION: u32 = 0x2000_0001;
/// .. and up to eight that are an instance's integers as floats, four a location.
pub const RECORD_LOCATION: u32 = 0x2000_0002;
/// Vertices a table has.
pub const TABLE: u32 = 256;

/// An integer of an instance's record that the shader reads as a float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub binding: u32,
    pub stride: u32,
    pub offset: u32,
    /// Signed 16 bits, else signed 32.
    pub short: bool,
}

/// A vertex function without the vertex and instance numbers, and what its attributes hold in their place.
#[derive(Clone, Debug)]
pub struct Attributes {
    pub f: Func,
    /// Uniforms {buffer, byte} that must be 1.0 at least ([`path_steps`]).
    pub least: Vec<(u32, u32)>,
    /// [`TABLE_LOCATION`], for vertices 0 up.
    pub table: Option<Vec<[f32; 4]>>,
    /// The components of [`RECORD_LOCATION`] and the location behind it.
    pub record: Vec<Field>,
}

/// [`path_steps`], then what iOS's `plane__vertex` and `mask__vertex` need: floats that follow from the vertex number alone come from a table, worked out by the interpreter for each vertex; so
/// does a constant that is multiplied with a uniform, which no group takes two of; and an instance's integers that are only made floats come as floats. The arithmetic on them stays the GPU's.
pub fn attributes(f: &Func) -> Result<Attributes, Error> {
    let (f, least) = path_steps(f);
    if f.stage != Stage::Vertex || !f.is_scalar() { return Ok(Attributes { f, least, table: None, record: vec![] }) }
    let ft = Ty::scalar(Scalar::F32);
    // The records.
    let op = |v: V| &f.insts[v as usize].op;
    let k = |v: V| konst(&f, v);
    let id = |v: V| matches!(op(v), Op::Bin(BinOp::And, a, b) if k(*b) == Some(0xffff) && matches!(op(*a), Op::Input { input: Input::Builtin(n), .. } if n == "instance_id"));
    let place = |mut v: V| {
        let mut c = 0u32;
        for _ in 0..8 {
            match op(v) {
                Op::Bin(BinOp::Add, a, b) => { c = c.wrapping_add(k(*b)?); v = *a }
                Op::Bin(BinOp::Mul, a, b) if id(*a) => return k(*b).map(|s| (s, c)),
                _ => return None,
            }
        }
        None
    };
    let field = |v: V| -> Option<Field> {
        let Op::Cast(CastOp::SIToF, x) = op(v) else { return None };
        let (binding, offset, short) = match op(*x) {
            Op::LoadBuf { binding, offset } => (*binding, *offset, false),
            Op::Bin(BinOp::AShr, a, b) if k(*b) == Some(16) => match op(*a) {
                Op::Bin(BinOp::Shl, c, d) if k(*d) == Some(16) => match op(*c) { Op::Soft(Soft::LoadInt { binding, bits: 16 }, o) => (*binding, o[0], true), _ => return None },
                _ => return None,
            },
            _ => return None,
        };
        let (stride, offset) = place(offset)?;
        let size = if short { 2 } else { 4 };
        (offset % size == 0 && offset + size <= stride && stride % 2 == 0).then_some(Field { binding, stride, offset, short })
    };
    let mut record: Vec<Field> = vec![];
    let mut g = f.clone();
    for v in 0..f.insts.len() {
        let Some(x) = field(v as V) else { continue };
        let i = record.iter().position(|y| *y == x).unwrap_or_else(|| { record.push(x); record.len() - 1 });
        g.insts[v].op = Op::Input { input: Input::VertexAttr { location: RECORD_LOCATION + i as u32 / 4 }, comp: (i % 4) as u8 };
    }
    if record.len() > 8 || record.windows(2).any(|w| (w[0].binding, w[0].stride) != (w[1].binding, w[1].stride)) { (g, record) = (f.clone(), vec![]) }
    let mut g = dce(&g);
    // The table: what follows from the vertex number and constants, where something else uses it.
    let mut pure = vec![false; g.insts.len()];
    let mut by_vertex = pure.clone();
    for (v, i) in g.insts.iter().enumerate() {
        let from = i.op.operands();
        by_vertex[v] = matches!(&i.op, Op::Input { input: Input::Builtin(n), .. } if n == "vertex_id") || from.iter().any(|x| by_vertex[*x as usize]);
        pure[v] = match &i.op {
            Op::Input { input: Input::Builtin(n), .. } => n == "vertex_id",
            Op::Const(_) => true,
            Op::Bin(..) | Op::Fma(..) | Op::Cmp(..) | Op::Select(..) | Op::Cast(..) | Op::FNeg(_) | Op::FAbs(_) => from.iter().all(|x| pure[*x as usize]),
            _ => false,
        };
    }
    let mut want: Vec<V> = vec![];
    let mut scaled: Vec<(usize, V)> = vec![];
    for (v, i) in g.insts.iter().enumerate() {
        if pure[v] { continue }
        for x in i.op.operands() { if by_vertex[x as usize] && pure[x as usize] && !want.contains(&x) { want.push(x) } }
        // A uniform times a constant: the constant from the table, in the place no uniform can take.
        if let Op::Bin(BinOp::FMul, a, b) = &i.op {
            let uniform = |x: V| matches!(g.insts[x as usize].op, Op::LoadBuf { .. });
            let c = if uniform(*a) && konst(&g, *b).is_some() { *b } else if uniform(*b) && konst(&g, *a).is_some() { *a } else { continue };
            scaled.push((v, c));
        }
    }
    if want.is_empty() || want.iter().any(|v| g.insts[*v as usize].ty != ft) { return Ok(Attributes { f: g, least, table: None, record }) }
    for (_, c) in &scaled { if !want.iter().any(|w| konst(&g, *w).is_some() && konst(&g, *w) == konst(&g, *c)) { want.push(*c) } }
    if want.len() > 4 { return Ok(Attributes { f: g, least, table: None, record }) }
    let mut e = Func { insts: g.insts.iter().filter(|i| !matches!(i.op, Op::Output { .. })).cloned().collect(), ..g.clone() };
    if e.insts.len() != g.insts.iter().position(|i| matches!(i.op, Op::Output { .. })).unwrap_or(g.insts.len()) { return Ok(Attributes { f: g, least, table: None, record }) }
    for (c, v) in want.iter().enumerate() { e.insts.push(Inst { ty: Ty::NONE, op: Op::Output { output: Output::Varying { key: "table".into() }, comp: c as u8, val: *v } }) }
    let e = dce(&e);
    let table = (0..TABLE).map(|vertex| {
        let mut env = crate::interp::Env::default();
        env.set(Input::Builtin("vertex_id".into()), &[vertex]);
        let r = crate::interp::run(&e, &env, None)?;
        Ok(std::array::from_fn(|c| r.outputs.get(&(Output::Varying { key: "table".into() }, c as u8)).map_or(0.0, |x| f32::from_bits(*x))))
    }).collect::<Result<Vec<[f32; 4]>, Error>>()?;
    // The inputs in front of everything, then the uses.
    let n = want.len() as V;
    let slot = |x: V| want.iter().position(|w| *w == x || konst(&g, *w).is_some() && konst(&g, *w) == konst(&g, x)).map(|c| c as V);
    let mut h = Func { insts: vec![], ..g.clone() };
    for c in 0..n { h.push(ft, Op::Input { input: Input::VertexAttr { location: TABLE_LOCATION }, comp: c as u8 }); }
    for (v, i) in g.insts.iter().enumerate() {
        let from_table = |x: V| !pure[v] && by_vertex[x as usize] && pure[x as usize] || scaled.contains(&(v, x));
        let mut o = i.op.clone();
        o.map_operands(|x| if from_table(x) { slot(x).expect("a component of the table") } else { x + n });
        h.insts.push(Inst { ty: i.ty, op: o });
    }
    Ok(Attributes { f: dce(&h), least, table: Some(table), record })
}

/// Whether x is never -0, rounding to nearest, if each uniform put into `least` is 1.0 or more. A sum or difference is -0 only if both its terms are zeros of that sign, so one with a constant
/// that is not zero never is; times a number of 1 or more it stays so (such a sum is 0 or at least 2^-25 of the constant's size, so nothing underflows).
fn never_minus_zero(f: &Func, v: V, least: &mut Vec<(u32, u32)>, depth: u32) -> bool {
    if depth > 8 { return false }
    let near = |v: V| konst(f, v).is_some_and(|x| (0.5..=2.0).contains(&f32::from_bits(x).abs()));
    let sum = |v: V| matches!(&f.insts[v as usize].op, Op::Bin(BinOp::FAdd | BinOp::FSub, a, b) if near(*a) || near(*b));
    let uniform = |v: V| match &f.insts[v as usize].op { Op::LoadBuf { binding, offset } => konst(f, *offset).map(|o| (*binding, o)), _ => None };
    match &f.insts[v as usize].op {
        // a - b = -0 only if a = -0 (and b = +0)
        Op::Bin(BinOp::FSub, a, _) => sum(v) || never_minus_zero(f, *a, least, depth + 1),
        Op::Bin(BinOp::FAdd, a, b) => sum(v) || never_minus_zero(f, *a, least, depth + 1) || never_minus_zero(f, *b, least, depth + 1),
        Op::Select(_, a, b) => never_minus_zero(f, *a, least, depth + 1) && never_minus_zero(f, *b, least, depth + 1),
        Op::Bin(BinOp::FMul, a, b) => match (sum(*a), uniform(*b), sum(*b), uniform(*a)) { (true, Some(u), ..) | (.., true, Some(u)) => { least.push(u); true } _ => false },
        _ => false,
    }
}

/// The standard pipeline: scalarise, fold, and-of-and, per-instance loads, dead code.
pub fn optimise(f: &Func) -> Result<Func, Error> {
    let s = fold(&scalarise(f)?);
    // the fragment shapes are matched on values, so equal ones are one; the other stages keep the order their programs were captured in
    let s = match f.stage { Stage::Fragment => fold(&cse(&rounding(&s))), Stage::Vertex => rounding(&s), Stage::Kernel => s };
    Ok(dce(&instance_loads(&fold_and(&s))))
}

#[cfg(test)]
mod half_rounding {
    use super::*;

    /// Every half is one, its neighbours in f32 are none.
    #[test]
    fn every_half_is_known() {
        for h in 0..=u16::MAX {
            let (e, m) = (h >> 10 & 31, (h & 0x3ff) as f32);
            if e == 31 { continue }
            let v = if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15) };
            let x = v.to_bits() | (h as u32 >> 15) << 31;
            assert!(is_half(x), "{h:04x}");
            assert!(!is_half(x + 1), "{h:04x} + 1");
            assert_eq!(crate::interp::round_half(x), x);
            assert_eq!(crate::interp::round_half(x + 1), if h & 0x7fff == 0 { x & 1 << 31 } else { x });
        }
    }

    fn func(build: impl Fn(&mut Func, &dyn Fn(&mut Func, V) -> V) -> [V; 4]) -> Func {
        let mut f = Func { name: "half".into(), stage: Stage::Fragment, insts: vec![] };
        let round = |f: &mut Func, v: V| f.push(Ty::scalar(Scalar::F32), Op::Soft(Soft::RoundHalf, vec![v]));
        for (k, val) in build(&mut f, &round).into_iter().enumerate() {
            f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: k as u8, val });
        }
        optimise(&f).unwrap()
    }
    fn input(f: &mut Func, key: &str, comp: u8) -> V {
        f.push(Ty::scalar(Scalar::F32), Op::Input { input: Input::Varying { key: key.into(), flat: false, persp: false }, comp })
    }
    fn sample(f: &mut Func, comp: u8) -> V {
        let coord = [input(f, "a_uv", 0), input(f, "a_uv", 1)];
        let at = f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(0)]));
        let bias = f.push(Ty::scalar(Scalar::F32), Op::LoadBuf { binding: 2, offset: at });
        f.push(Ty::scalar(Scalar::F32), Op::Sample { texture: 0, sampler: 0, coord, lod: None, bias: Some(bias), offset: None, comp })
    }
    fn says(f: &Func) -> Option<String> {
        let c = crate::isel::ColourState { format: "BGRA8Unorm", blend: None, write_mask: 0xf, tile_word: 0 };
        crate::varying::select_pixel_for(f, &c).err().map(|e| e.to_string())
    }

    /// The rounding in front of the output is the output's own; every other one is iOS's and ours is without it.
    #[test]
    fn only_the_last_rounding_is_ours() {
        let bin = |f: &mut Func, o, a, b| f.push(Ty::scalar(Scalar::F32), Op::Bin(o, a, b));
        let factor = |f: &mut Func| {
            let at = f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(148)]));
            f.push(Ty::scalar(Scalar::F32), Op::LoadHalf { binding: 1, offset: at })
        };
        // s.rgba and a moved colour, rounded: the programs of the same without
        let plain = func(|f, _| [0, 1, 2, 3].map(|k| sample(f, k)));
        assert_eq!(func(|f, r| [0, 1, 2, 3].map(|k| { let s = sample(f, k); r(f, s) })), plain);
        assert_eq!(says(&plain), None);
        let moved = func(|f, r| [0, 1, 2, 3].map(|k| { let c = input(f, "col", k); r(f, c) }));
        assert_eq!(says(&moved), None);
        // clamped to 0 and 1, which are halves
        let clamped = func(|f, r| [0, 1, 2, 3].map(|k| {
            let s = sample(f, k);
            let s = r(f, s);
            let (lo, hi) = (f.push(Ty::scalar(Scalar::F32), Op::Const(vec![Some(0)])), f.push(Ty::scalar(Scalar::F32), Op::Const(vec![Some(1f32.to_bits())])));
            let m = bin(f, BinOp::FMax, s, lo);
            bin(f, BinOp::FMin, m, hi)
        }));
        assert!(!clamped.insts.iter().any(|i| matches!(i.op, Op::Soft(..))));
        // the factor times the rounded texel; colour x sample, without a factor
        let scaled = func(|f, r| [0, 1, 2, 3].map(|k| {
            let s = sample(f, k);
            let s = r(f, s);
            if k == 3 { return s }
            let h = factor(f);
            let m = bin(f, BinOp::FMul, h, s);
            r(f, m)
        }));
        let tinted = func(|f, r| [0, 1, 2, 3].map(|k| {
            let (c, s) = (input(f, "b_col", k), sample(f, k));
            let (c, s) = (r(f, c), r(f, s));
            let m = bin(f, BinOp::FMul, c, s);
            r(f, m)
        }));
        for f in [&scaled, &tinted] {
            assert!(says(f).is_some_and(|e| e.contains("half-rounding")));
            // without the roundings, for measuring
            assert!(!unrounded(f).unwrap().insts.iter().any(|i| matches!(i.op, Op::Soft(..))));
        }
        assert_eq!(says(&unrounded(&scaled).unwrap()), None);
    }
}
