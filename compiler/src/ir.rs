//! Our IR: one straight-line function in SSA form. Value `v` is the result of instruction `v`;
//! operands always name earlier instructions. Before `scalarise` values may be small vectors
//! (1-4 lanes); after it every value has one lane.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scalar {
    Bool,
    I32,
    F32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ty {
    pub s: Scalar,
    pub lanes: u8,
}

impl Ty {
    pub const NONE: Ty = Ty {
        s: Scalar::I32,
        lanes: 0,
    };
    pub fn scalar(s: Scalar) -> Ty {
        Ty { s, lanes: 1 }
    }
    pub fn lane(self) -> Ty {
        Ty {
            s: self.s,
            lanes: 1,
        }
    }
}

pub type V = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Fragment,
    Kernel,
}

/// Where an input comes from. `comp` is the first component the value holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Input {
    VertexAttr {
        location: u32,
    },
    /// `persp`: perspective-correct interpolation (Metal `[[center_perspective]]`, the default); false for
    /// `[[center_no_perspective]]`. Ignored (true) when `flat`.
    Varying {
        key: String,
        flat: bool,
        persp: bool,
    },
    Builtin(String),
    /// In-place read of colour attachment `target` (Metal `[[color(n)]]` input, framebuffer fetch).
    ColorIn {
        target: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Output {
    Position,
    /// `[[point_size]]`, a statement about points: no selector takes it, and a pass without points may drop it (`vertex::without_point_size`).
    PointSize,
    Varying { key: String },
    Color { target: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    UDiv,
    SDiv,
    URem,
    SRem,
    Shl,
    LShr,
    AShr,
    And,
    Or,
    Xor,
    FAdd,
    FSub,
    FMul,
    FDiv,
    /// Metal `fmin`/`fmax` (`air.fmin`/`air.fmax`): a NaN operand gives the other operand.
    FMin,
    FMax,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CastOp {
    /// i1 -> i32, 0/1.
    ZExtBool,
    /// i1 -> i32, 0/-1.
    SExtBool,
    /// i32 -> i1, low bit.
    TruncBool,
    SIToF,
    UIToF,
    FToSI,
    FToUI,
    /// i32 <-> f32, same bits.
    Bitcast,
}

/// Comparison predicates. Float ones follow LLVM's ordered/unordered meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmp {
    IEq,
    INe,
    IUgt,
    IUge,
    IUlt,
    IUle,
    ISgt,
    ISge,
    ISlt,
    ISle,
    /// Float predicate as LLVM's: (ordered?, unordered?, lt, eq, gt) bits.
    F {
        lt: bool,
        eq: bool,
        gt: bool,
        unordered: bool,
    },
}

/// What an [`Op::Soft`] computes, from scalar operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Soft {
    /// An 8- or 16-bit integer of buffer `binding` at byte offset a0, zero-extended in an I32.
    LoadInt { binding: u32, bits: u8 },
    Sqrt,
    RSqrt,
    /// `|dfdx| + |dfdy|`, and the two alone.
    Fwidth,
    Dfdx,
    Dfdy,
    /// Dot product of halves: a0..an with an..a2n.
    DotHalf,
    /// The 16 bits of a half that is computed as f32, zero-extended; and back.
    HalfToBits,
    BitsToHalf,
    /// a0 rounded to half: what a fragment or vertex function's operation on halves does to its result, half being computed as f32.
    RoundHalf,
}

impl Soft {
    /// The refusal of every selector.
    pub fn refusal(self) -> &'static str {
        match self {
            Soft::LoadInt { .. } => "load of 8/16-bit integers: their memory layout is not measured",
            Soft::Sqrt => "call to air.sqrt: sqrt of a computed value has no measured hardware form",
            Soft::RSqrt => "call to air.rsqrt: no measured hardware form",
            Soft::Fwidth => "call to air.fwidth: fwidth of a computed value has no measured hardware form",
            Soft::Dfdx | Soft::Dfdy => "call to air.dfdx: a derivative has no measured hardware form",
            Soft::DotHalf => "call to air.dot of halves: its f16 rounding is not matched",
            Soft::HalfToBits | Soft::BitsToHalf => "8/16-bit integer cast bitcast",
            Soft::RoundHalf => "half-rounding: a value is rounded to half before another operation, our programs round once at the end: off by up to one step",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A value whose meaning is known and whose hardware form is not measured: every selector refuses a live one by name
    /// ([`crate::passes::soft`]); one that nothing needs goes with the dead code.
    Soft(Soft, Vec<V>),
    /// One entry per lane: the lane's 32 bits, `None` for undef/poison.
    Const(Vec<Option<u32>>),
    Input {
        input: Input,
        comp: u8,
    },
    /// Load the value's lanes from buffer `binding` at byte `offset` (an I32 value).
    LoadBuf {
        binding: u32,
        offset: V,
    },
    /// A 16-bit float (Metal `half`) loaded from buffer `binding` at byte `offset` and widened to f32 (the value is
    /// F32 after the half lowering). The machine form (16-bit uniform storage) is not measured: selection refuses it.
    LoadHalf {
        binding: u32,
        offset: V,
    },
    StoreBuf {
        binding: u32,
        offset: V,
        val: V,
    },
    Bin(BinOp, V, V),
    /// `a * b + c` with one rounding (`air.fma`).
    Fma(V, V, V),
    FNeg(V),
    /// `air.fabs`: clear the sign bit.
    FAbs(V),
    Cmp(Cmp, V, V),
    Select(V, V, V),
    Cast(CastOp, V),
    Extract(V, u8),
    Insert(V, V, u8),
    /// Lanes of `a` then `b`; `None` = undef.
    Shuffle(V, V, Vec<Option<u8>>),
    Output {
        output: Output,
        comp: u8,
        val: V,
    },
    /// Component `comp` of a 2D texture sample: texture / sampler = entry parameter numbers, `coord` (f32 x, y),
    /// explicit `lod` or `bias` (f32, at most one), constant texel `offset`. Scalar f32 result; the back end merges
    /// the components of one sample (same operands).
    Sample {
        texture: u32,
        sampler: u32,
        coord: [V; 2],
        lod: Option<V>,
        bias: Option<V>,
        offset: Option<[i32; 2]>,
        comp: u8,
    },
}

impl Op {
    pub fn operands(&self) -> Vec<V> {
        match self {
            Op::Const(_) | Op::Input { .. } => vec![],
            Op::Soft(_, a) => a.clone(),
            Op::LoadBuf { offset, .. } | Op::LoadHalf { offset, .. } => vec![*offset],
            Op::StoreBuf { offset, val, .. } => vec![*offset, *val],
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Shuffle(a, b, _) | Op::Insert(a, b, _) => {
                vec![*a, *b]
            }
            Op::FNeg(a) | Op::FAbs(a) | Op::Cast(_, a) | Op::Extract(a, _) => vec![*a],
            Op::Select(c, t, f) | Op::Fma(c, t, f) => vec![*c, *t, *f],
            Op::Output { val, .. } => vec![*val],
            Op::Sample {
                coord, lod, bias, ..
            } => {
                let mut v = coord.to_vec();
                v.extend(lod.iter().chain(bias.iter()).copied());
                v
            }
        }
    }
    pub fn map_operands(&mut self, f: impl Fn(V) -> V) {
        match self {
            Op::Const(_) | Op::Input { .. } => {}
            Op::Soft(_, a) => a.iter_mut().for_each(|v| *v = f(*v)),
            Op::LoadBuf { offset, .. } | Op::LoadHalf { offset, .. } => *offset = f(*offset),
            Op::StoreBuf { offset, val, .. } => {
                *offset = f(*offset);
                *val = f(*val)
            }
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Shuffle(a, b, _) | Op::Insert(a, b, _) => {
                *a = f(*a);
                *b = f(*b)
            }
            Op::FNeg(a) | Op::FAbs(a) | Op::Cast(_, a) | Op::Extract(a, _) => *a = f(*a),
            Op::Select(c, t, e) | Op::Fma(c, t, e) => {
                *c = f(*c);
                *t = f(*t);
                *e = f(*e)
            }
            Op::Output { val, .. } => *val = f(*val),
            Op::Sample {
                coord, lod, bias, ..
            } => {
                coord[0] = f(coord[0]);
                coord[1] = f(coord[1]);
                if let Some(l) = lod {
                    *l = f(*l);
                }
                if let Some(b) = bias {
                    *b = f(*b);
                }
            }
        }
    }
    /// Instructions that must be kept even when nothing reads them.
    pub fn has_effect(&self) -> bool {
        matches!(self, Op::StoreBuf { .. } | Op::Output { .. })
    }
    /// Whether the instruction defines a value (needs a register).
    pub fn defines(&self) -> bool {
        !self.has_effect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inst {
    pub ty: Ty,
    pub op: Op,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    pub name: String,
    pub stage: Stage,
    pub insts: Vec<Inst>,
}

impl Func {
    pub fn push(&mut self, ty: Ty, op: Op) -> V {
        self.insts.push(Inst { ty, op });
        (self.insts.len() - 1) as V
    }
    pub fn ty(&self, v: V) -> Ty {
        self.insts[v as usize].ty
    }
    pub fn is_scalar(&self) -> bool {
        self.insts.iter().all(|i| i.ty.lanes <= 1)
    }
}

impl fmt::Display for Func {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{:?} {}", self.stage, self.name)?;
        for (i, inst) in self.insts.iter().enumerate() {
            if inst.op.defines() {
                let t = format!("{:?}", inst.ty.s).to_lowercase();
                let t = if inst.ty.lanes == 1 {
                    t
                } else {
                    format!("{t}x{}", inst.ty.lanes)
                };
                write!(f, "  v{i}: {t} = ")?;
            } else {
                write!(f, "  ")?;
            }
            match &inst.op {
                Op::Const(l) => {
                    let s: Vec<String> = l
                        .iter()
                        .map(|x| x.map_or("undef".into(), |b| format!("{b:#x}")))
                        .collect();
                    writeln!(f, "const {}", s.join(", "))?
                }
                op => writeln!(f, "{op:?}")?,
            }
        }
        Ok(())
    }
}
