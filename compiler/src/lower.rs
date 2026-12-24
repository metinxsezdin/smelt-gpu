//! AIR (as canonicalized by metal2vulkan-air) -> our IR. Anything outside the straight-line,
//! 32-bit subset is an `Error::Unsupported` naming the AIR construct; nothing is guessed.

use crate::ir::{BinOp, CastOp, Cmp, Func, Input, Op, Output, Scalar, Soft, Stage, Ty, V};
use crate::Error;
use metal2vulkan_air::abi::{Builtin, Interpolation, OutputRole, ParamRole, Stage as AStage};
use metal2vulkan_air::budget::{Budget, Meter};
use metal2vulkan_air::intrinsics::{AirIntrinsic, Elem, MathFn, NumKind};
use metal2vulkan_air::ir::Callee;
use metal2vulkan_air::ir::{self as air, Const, ConstId, Module, Type, TypeId, Value};
use metal2vulkan_air::ir::{
    BinOp as ABin, CastOp as ACast, FloatPredicate as FP, InstKind, IntPredicate as IP,
};
pub use metal2vulkan_air::Entry;
use metal2vulkan_air::{container, SpecRequest};
use std::collections::HashMap;

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

/// The bitcode of `entry` in a metallib, a wrapped .air, or raw bitcode.
pub fn bitcode_of<'a>(bytes: &'a [u8], entry: &str) -> Result<&'a [u8], Error> {
    match container::parse(bytes).map_err(|e| Error::Air(format!("{e:?}")))? {
        container::Library::Module(m) => Ok(m.stream),
        container::Library::Metallib(lib) => {
            let f = lib.functions.iter().find(|f| f.name == entry);
            let f = f.ok_or_else(|| Error::Air(format!("no function {entry} in the metallib")))?;
            container::bitcode_stream(f.bitcode)
                .map(|(_, s)| s)
                .map_err(|e| Error::Air(format!("{e:?}")))
        }
    }
}

/// Decode and canonicalize one entry point with metal2vulkan-air (no function constants).
pub fn specialize(bytes: &[u8], entry: &str) -> Result<Entry, Error> {
    let bc = bitcode_of(bytes, entry)?;
    let mut m = Meter::new(&Budget::default());
    let d =
        metal2vulkan_air::decode(bc, &mut m).map_err(|e| Error::Air(format!("decode: {e:?}")))?;
    let r = SpecRequest {
        entry: entry.to_owned(),
        ..Default::default()
    };
    metal2vulkan_air::specialize(d, &r, &mut m)
        .map_err(|e| Error::Air(format!("specialize: {e:?}")))
}

/// The Metal slots `[[texture(n)]]` and `[[sampler(n)]]` of the one texture and sampler `f`, lowered from `e`, samples (`Op::Sample` names entry
/// parameters). None: it samples nothing. A sampler of None is made in the shader. Refused: two of either, or a slot that is no plain number.
#[allow(clippy::type_complexity)]
pub fn sample_slots(e: &Entry, f: &Func) -> Result<Option<(u32, Option<u32>)>, Error> {
    let mut one = None;
    for i in &f.insts {
        if let Op::Sample { texture, sampler, .. } = i.op {
            if *one.get_or_insert((texture, sampler)) != (texture, sampler) {
                return Err(unsup("samples of more than one texture or sampler"));
            }
        }
    }
    one.map(|(t, s)| slots_of(e, t, s)).transpose()
}

/// The same for one pair of entry parameters.
pub fn slots_of(e: &Entry, t: u32, s: u32) -> Result<(u32, Option<u32>), Error> {
    let role = |n: u32| e.ep.params.iter().find(|p| p.param == n).map(|p| &p.role);
    let slot = |l: &metal2vulkan_air::abi::Slot| match (&l.index, &l.count) {
        (metal2vulkan_air::abi::AbiInt::Const(i), metal2vulkan_air::abi::AbiInt::Const(1)) => Ok(*i),
        _ => Err(unsup("a texture or sampler slot that is an array or from a function constant")),
    };
    match (role(t), role(s)) {
        (Some(ParamRole::Texture(t)), None) if s == u32::MAX => Ok((slot(&t.location)?, None)),
        (Some(ParamRole::Texture(t)), Some(ParamRole::Sampler { location })) => Ok((slot(&t.location)?, Some(slot(location)?))),
        _ => Err(unsup("a sample through something else than a texture and a sampler parameter")),
    }
}

/// As [`specialize`], with Metal function constants: (index, MTLDataType value, little-endian bytes), as recorded.
pub fn specialize_with(bytes: &[u8], entry: &str, consts: &[(u32, u32, Vec<u8>)]) -> Result<Entry, Error> {
    let bc = bitcode_of(bytes, entry)?;
    let mut m = Meter::new(&Budget::default());
    let d =
        metal2vulkan_air::decode(bc, &mut m).map_err(|e| Error::Air(format!("decode: {e:?}")))?;
    let mut constants = std::collections::BTreeMap::new();
    for (i, t, b) in consts {
        let ty = metal2vulkan_air::metal::DataType::try_from(*t)
            .map_err(|_| Error::Invalid(format!("function constant {i}: MTLDataType {t} unknown")))?;
        constants.insert(*i, metal2vulkan_air::ConstValue { ty, bytes: b.clone().into() });
    }
    let r = SpecRequest {
        entry: entry.to_owned(),
        constants,
        ..Default::default()
    };
    metal2vulkan_air::specialize(d, &r, &mut m)
        .map_err(|e| Error::Air(format!("specialize: {e:?}")))
}

/// Read AIR bytes and lower `entry` to our IR.
pub fn lower_bytes(bytes: &[u8], entry: &str) -> Result<Func, Error> {
    lower(&specialize(bytes, entry)?)
}

/// A lowered AIR value.
#[derive(Clone, Debug)]
enum LV {
    Val(V),
    /// A pointer into buffer `binding`: byte offset `off` plus the I32 value `dyn_off`.
    Ptr {
        binding: u32,
        off: u32,
        dyn_off: Option<V>,
    },
    /// A struct/array value (the returned struct).
    Agg(Vec<Option<LV>>),
    /// An i64 that is the sign/zero extension of an I32 value: only usable as a GEP index.
    Wide(V),
    /// A texture handle (entry parameter number; u32::MAX for `get_null_texture`) or a sampler handle.
    #[allow(dead_code)]
    Tex(u32),
    #[allow(dead_code)]
    Smp(u32),
}

struct Cx<'a> {
    m: &'a Module,
    /// The shader itself reads attribute location MASK_LOCATION (then the vertex mask cannot be added).
    user_mask_loc: bool,
    f: Func,
    vals: HashMap<Value, LV>,
    consts: HashMap<ConstId, LV>,
    /// AIR values of half type (lowered as f32; their memory accesses are refused).
    half_vals: std::collections::HashSet<Value>,
    /// Private (stack) memory: (alloca number | LOCAL, byte offset) -> (scalar or vector value, its AIR type). Stores
    /// are forwarded to later loads on the one path walked; the memory itself never reaches the GPU program.
    locals: HashMap<(u32, u32), (LV, TypeId)>,
    nalloca: u32,
    /// AIR result type of every instruction lowered so far.
    vtys: HashMap<Value, TypeId>,
    /// Texture calls returning {colour, residency} (Metal's sample result struct).
    tex_structs: std::collections::HashSet<Value>,
}

/// Bindings of `alloca`s (private memory); never a real buffer binding.
const LOCAL: u32 = 0xf000_0000;

impl<'a> Cx<'a> {
    fn ty(&self, t: TypeId) -> &'a Type {
        self.m.types().get(t).expect("verified module")
    }

    /// Our type for an AIR first-class value type.
    fn our_ty(&self, t: TypeId) -> Result<Ty, Error> {
        let scalar = |t: &Type| match t {
            Type::Int(1) => Ok(Scalar::Bool),
            Type::Int(32) => Ok(Scalar::I32),
            Type::Float => Ok(Scalar::F32),
            // LOWERED: half is computed as f32 (the f16 ALU forms are not decoded, TARGET4-NOTES 5.3). Each half op
            // rounds to f16 in Metal; our programs round once, at the output (ISA-FRAG 3.1). In fragment and vertex functions every
            // rounding is kept as `Soft::RoundHalf`; `passes::rounding` drops the one in front of the output, and what
            // is left is refused by name (half-rounding: capfac2 measured one unorm8 step). Memory of half type
            // is refused (loads, stores, vertex attributes): its 16-bit layout would be read as f32.
            Type::Half => Ok(Scalar::F32),
            Type::BFloat => Err(unsup(format!("16-bit float type {t:?}"))),
            // LOWERED: i8 / i16 values are kept zero-extended in an I32; every op that could leave the width is
            // masked, signed ops sign-extend their operands first (`narrow`): exact integer semantics. Memory,
            // inputs and outputs of these types are refused (their 8/16-bit layouts are not measured).
            Type::Int(16) | Type::Int(8) => Ok(Scalar::I32),
            other => Err(unsup(format!("type {other:?}"))),
        };
        match self.ty(t) {
            Type::Vector { elem, len } if *len <= 4 => Ok(Ty {
                s: scalar(self.ty(*elem))?,
                lanes: *len as u8,
            }),
            Type::Vector { len, .. } => Err(unsup(format!("vector of {len} lanes"))),
            other => Ok(Ty::scalar(scalar(other)?)),
        }
    }

    /// True if `t` is half or a vector of half.
    /// Width of an i8 / i16 scalar or vector type.
    fn nbits(&self, t: TypeId) -> Option<u32> {
        let w = |t: &Type| match t {
            Type::Int(8) => Some(8),
            Type::Int(16) => Some(16),
            _ => None,
        };
        match self.ty(t) {
            Type::Vector { elem, .. } => w(self.ty(*elem)),
            t => w(t),
        }
    }

    /// `v` masked to `n` bits (n < 32).
    fn mask(&mut self, v: V, n: u32) -> V {
        let ty = self.f.ty(v);
        let m = self.f.push(
            ty,
            Op::Const(vec![Some((1u32 << n) - 1); ty.lanes.max(1) as usize]),
        );
        self.f.push(ty, Op::Bin(BinOp::And, v, m))
    }

    /// `v` (n-bit, zero-extended) sign-extended to 32 bits.
    fn sext(&mut self, v: V, n: u32) -> V {
        let ty = self.f.ty(v);
        let k = self
            .f
            .push(ty, Op::Const(vec![Some(32 - n); ty.lanes.max(1) as usize]));
        let x = self.f.push(ty, Op::Bin(BinOp::Shl, v, k));
        self.f.push(ty, Op::Bin(BinOp::AShr, x, k))
    }

    fn is_half(&self, t: TypeId) -> bool {
        match self.ty(t) {
            Type::Half => true,
            Type::Vector { elem, .. } => matches!(self.ty(*elem), Type::Half),
            _ => false,
        }
    }

    /// Size and alignment in bytes, for GEP offsets (computed from the types, not the data layout).
    fn size_align(&self, t: TypeId) -> Result<(u32, u32), Error> {
        Ok(match self.ty(t) {
            Type::Int(8) => (1, 1),
            Type::Int(16) | Type::Half => (2, 2),
            Type::Int(32) | Type::Float => (4, 4),
            Type::Vector { elem, len } => {
                let (s, _) = self.size_align(*elem)?;
                let n = (s * len).next_power_of_two();
                (n, n)
            }
            Type::Array { elem, len } => {
                let (s, a) = self.size_align(*elem)?;
                (s * *len as u32, a)
            }
            Type::Struct { fields, packed, .. } => {
                let (mut off, mut al) = (0u32, 1u32);
                for fl in fields.iter() {
                    let (s, a) = self.size_align(*fl)?;
                    let a = if *packed { 1 } else { a };
                    off = off.div_ceil(a) * a + s;
                    al = al.max(a);
                }
                (off.div_ceil(al) * al, al)
            }
            other => return Err(unsup(format!("type {other:?} in an address computation"))),
        })
    }

    fn field_offset(&self, fields: &[TypeId], packed: bool, k: usize) -> Result<u32, Error> {
        let mut off = 0u32;
        for (i, fl) in fields.iter().enumerate() {
            let (s, a) = self.size_align(*fl)?;
            let a = if packed { 1 } else { a };
            off = off.div_ceil(a) * a;
            if i == k {
                return Ok(off);
            }
            off += s;
        }
        Err(Error::Invalid("struct field out of range".into()))
    }

    /// Zero of type `t`, members of a struct each.
    fn zero(&mut self, t: TypeId) -> Result<LV, Error> {
        if let Type::Struct { fields, .. } = self.ty(t).clone() {
            return Ok(LV::Agg(fields.iter().map(|f| self.zero(*f).map(Some)).collect::<Result<_, _>>()?));
        }
        let ty = self.our_ty(t)?;
        Ok(LV::Val(self.f.push(ty, Op::Const(vec![Some(0); ty.lanes.max(1) as usize]))))
    }

    fn constant(&mut self, c: ConstId) -> Result<LV, Error> {
        if let Some(lv) = self.consts.get(&c) {
            return Ok(lv.clone());
        }
        let k = self.m.consts().get(c).expect("verified module").clone();
        let lv = match (self.ty(k.ty), &k.value) {
            (Type::Struct { fields, .. }, v) => {
                let elems: Vec<Option<ConstId>> = match v {
                    Const::Aggregate(e) => e.iter().map(|x| Some(*x)).collect(),
                    Const::Undef | Const::Poison => vec![None; fields.len()],
                    Const::Null => {
                        let lv = self.zero(k.ty)?;
                        self.consts.insert(c, lv.clone());
                        return Ok(lv);
                    }
                    other => return Err(unsup(format!("struct constant {other:?}"))),
                };
                let mut out = vec![];
                for e in elems {
                    out.push(match e {
                        Some(e) => Some(self.constant(e)?),
                        None => None,
                    });
                }
                LV::Agg(out)
            }
            _ => {
                let ty = self.our_ty(k.ty)?;
                let half = self.is_half(k.ty);
                let nmask = self.nbits(k.ty).map_or(u32::MAX, |n| (1u32 << n) - 1);
                let fl = |b: u64| {
                    if half {
                        half_to_f32_bits(b as u16)
                    } else {
                        b as u32
                    }
                };
                let n = ty.lanes as usize;
                let lanes: Vec<Option<u32>> = match &k.value {
                    Const::Int(v) => vec![Some(*v as u32 & nmask); n],
                    Const::Float(b) => vec![Some(fl(*b)); n],
                    Const::Null => vec![Some(0); n],
                    Const::Undef | Const::Poison => vec![None; n],
                    Const::Aggregate(e) => {
                        let mut l = vec![];
                        for x in e.iter() {
                            let x = self.m.consts().get(*x).expect("verified");
                            l.push(match x.value {
                                Const::Int(v) => Some(v as u32 & nmask),
                                Const::Float(b) => Some(fl(b)),
                                Const::Null => Some(0),
                                Const::Undef | Const::Poison => None,
                                ref o => return Err(unsup(format!("vector constant lane {o:?}"))),
                            });
                        }
                        l
                    }
                    other => return Err(unsup(format!("constant {other:?}"))),
                };
                LV::Val(self.f.push(ty, Op::Const(lanes)))
            }
        };
        self.consts.insert(c, lv.clone());
        Ok(lv)
    }

    fn lv(&mut self, v: Value) -> Result<LV, Error> {
        match v {
            Value::Const(c) => self.constant(c),
            _ => self
                .vals
                .get(&v)
                .cloned()
                .ok_or_else(|| unsup(format!("use of an unlowered value {v:?}"))),
        }
    }

    /// True if IR value `x` is a varying input or lanes taken from one (shuffles, extracts, inserts into undef).
    /// Record a store of `v` (AIR type `t`) at private (binding, off), member by member and lane by lane.
    fn local_store(&mut self, b: u32, off: u32, v: LV, t: TypeId) -> Result<(), Error> {
        match (self.ty(t).clone(), v) {
            (Type::Struct { fields, packed, .. }, LV::Agg(a)) => {
                for (k, f) in fields.iter().enumerate() {
                    let o = off + self.field_offset(&fields, packed, k)?;
                    match a.get(k).cloned().flatten() {
                        Some(x) => self.local_store(b, o, x, *f)?,
                        None => self.local_clear(b, o, *f)?,
                    }
                }
            }
            (Type::Array { elem, len }, LV::Agg(a)) => {
                let (sz, _) = self.size_align(elem)?;
                for k in 0..len as u32 {
                    match a.get(k as usize).cloned().flatten() {
                        Some(x) => self.local_store(b, off + k * sz, x, elem)?,
                        None => self.local_clear(b, off + k * sz, elem)?,
                    }
                }
            }
            (Type::Vector { elem, len }, LV::Val(x)) => {
                let (sz, _) = self.size_align(elem)?;
                let et = self.our_ty(elem)?;
                self.locals.insert((b, off), (LV::Val(x), t));
                for k in 0..len {
                    let e = self.f.push(et, Op::Extract(x, k as u8));
                    self.locals.insert((b, off + k * sz), (LV::Val(e), elem));
                }
                // the whole-vector entry at `off` replaces lane 0's; a lane load checks the type
                self.locals.insert((b, off), (LV::Val(x), t));
            }
            (_, x) => {
                self.locals.insert((b, off), (x, t));
            }
        }
        Ok(())
    }

    fn local_clear(&mut self, b: u32, off: u32, t: TypeId) -> Result<(), Error> {
        let (sz, _) = self.size_align(t)?;
        self.locals
            .retain(|(bb, o), _| !(*bb == b && *o >= off && *o < off + sz));
        Ok(())
    }

    /// A load of AIR type `t` from private (binding, off): the value stored there with the same type, a lane of a
    /// stored vector, a vector rebuilt from stored lanes, or a struct/array rebuilt member by member.
    fn local_load(&mut self, b: u32, off: u32, t: TypeId) -> Result<LV, Error> {
        if let Some((x, st)) = self.locals.get(&(b, off)).cloned() {
            if st == t || self.ty(st) == self.ty(t) {
                return Ok(x);
            }
        }
        match self.ty(t).clone() {
            Type::Vector { elem, len } => {
                let (sz, _) = self.size_align(elem)?;
                let ty = self.our_ty(t)?;
                let mut v = self.f.push(ty, Op::Const(vec![None; len as usize]));
                for k in 0..len {
                    let LV::Val(e) = self.local_load(b, off + k * sz, elem)? else {
                        return Err(unsup("private vector lane that is not a value"));
                    };
                    v = self.f.push(ty, Op::Insert(v, e, k as u8));
                }
                Ok(LV::Val(v))
            }
            Type::Struct { fields, packed, .. } => {
                let mut a = vec![];
                for (k, f) in fields.iter().enumerate() {
                    let o = off + self.field_offset(&fields, packed, k)?;
                    a.push(Some(self.local_load(b, o, *f)?));
                }
                Ok(LV::Agg(a))
            }
            Type::Array { elem, len } => {
                let (sz, _) = self.size_align(elem)?;
                let mut a = vec![];
                for k in 0..len as u32 {
                    a.push(Some(self.local_load(b, off + k * sz, elem)?));
                }
                Ok(LV::Agg(a))
            }
            _ => Err(unsup(
                "load of private memory never stored on the path, or stored with another shape",
            )),
        }
    }

    /// Number of members of an aggregate type (struct fields or array elements).
    /// Refuses a sampler made in the shader that needs more than its device sampler: one in pixels (the translator divides by the texture's size), a
    /// bicubic one (it fetches), one that compares; and a sampler that is chosen at run time.
    fn made_sampler(&self, v: Option<Value>) -> Result<(), Error> {
        use metal2vulkan_air::abi::{CompareFunction, Coordinates, Filter, SamplerState};
        let word = |c: ConstId| match self.m.consts().get(c).map(|c| &c.value) {
            Some(Const::Int(w)) => Some(*w),
            Some(Const::Null) => Some(0),
            _ => None,
        };
        let state = (|| {
            let Some(Value::Const(c)) = v else { return None };
            let Const::GlobalAddr(g) = self.m.consts().get(c)?.value else { return None };
            let init = self.m.global(g)?.init?;
            let w = match &self.m.consts().get(init)?.value {
                Const::Aggregate(e) => [word(*e.first()?)?, e.get(1).map_or(Some(0), |e| word(*e))?],
                _ => [word(init)?, 0],
            };
            SamplerState::from_words([w[0] & !(1 << 63), w[1]])
        })()
        .ok_or_else(|| unsup("texture form: a sampler chosen at run time, or one whose state is not read"))?;
        if state.coordinates != Coordinates::Normalized {
            return Err(unsup("texture form: a sampler in the shader with pixel coordinates"));
        }
        if [state.mag_filter, state.min_filter].contains(&Filter::Bicubic) || !matches!(state.compare, CompareFunction::None | CompareFunction::Never) {
            return Err(unsup("texture form: a sampler in the shader that is bicubic or compares"));
        }
        Ok(())
    }

    fn agg_len(&self, t: TypeId) -> Option<(usize, Vec<TypeId>)> {
        match self.ty(t) {
            Type::Struct { fields, .. } => Some((fields.len(), fields.to_vec())),
            Type::Array { elem, len } => Some((*len as usize, vec![*elem; *len as usize])),
            _ => None,
        }
    }

    fn value_ty(&self, v: Value) -> Result<TypeId, Error> {
        self.vtys
            .get(&v)
            .copied()
            .ok_or_else(|| unsup("store to private memory of a parameter value"))
    }

    fn depends_on_undef(&self, x: V) -> bool {
        undef_lanes(&self.f, x) != 0
    }


    #[allow(clippy::wrong_self_convention)]
    fn from_varying(&self, x: V) -> bool {
        match &self.f.insts[x as usize].op {
            Op::Input {
                input: Input::Varying { .. },
                ..
            } => true,
            Op::Shuffle(a, _, _) | Op::Extract(a, _) => self.from_varying(*a),
            _ => false,
        }
    }

    fn val(&mut self, v: Value) -> Result<V, Error> {
        match self.lv(v)? {
            LV::Val(x) => Ok(x),
            other => Err(unsup(format!("{other:?} used as a plain value"))),
        }
    }

    fn i32_const(&mut self, k: u32) -> V {
        self.f
            .push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(k)]))
    }

    /// The byte offset of a pointer as one I32 value.
    fn offset_value(&mut self, off: u32, dyn_off: Option<V>) -> V {
        let k = self.i32_const(off);
        match dyn_off {
            None => k,
            Some(d) if off == 0 => d,
            Some(d) => self
                .f
                .push(Ty::scalar(Scalar::I32), Op::Bin(BinOp::Add, d, k)),
        }
    }

    /// `base + idx * stride` into the dynamic offset.
    fn add_index(
        &mut self,
        dyn_off: Option<V>,
        off: &mut u32,
        idx: Value,
        stride: u32,
    ) -> Result<Option<V>, Error> {
        if let Value::Const(c) = idx {
            if let Some(Const::Int(k)) = self.m.consts().get(c).map(|k| &k.value) {
                *off = off.wrapping_add((*k as u32).wrapping_mul(stride));
                return Ok(dyn_off);
            }
        }
        let i = match self.lv(idx)? {
            LV::Wide(v) | LV::Val(v) => v,
            other => return Err(unsup(format!("GEP index {other:?}"))),
        };
        if self.f.ty(i) != Ty::scalar(Scalar::I32) {
            return Err(unsup("GEP index that is not a 32-bit integer"));
        }
        let s = self.i32_const(stride);
        let scaled = self
            .f
            .push(Ty::scalar(Scalar::I32), Op::Bin(BinOp::Mul, i, s));
        Ok(Some(match dyn_off {
            None => scaled,
            Some(d) => self
                .f
                .push(Ty::scalar(Scalar::I32), Op::Bin(BinOp::Add, d, scaled)),
        }))
    }
}

fn bin(op: ABin) -> BinOp {
    match op {
        ABin::Add => BinOp::Add,
        ABin::Sub => BinOp::Sub,
        ABin::Mul => BinOp::Mul,
        ABin::UDiv => BinOp::UDiv,
        ABin::SDiv => BinOp::SDiv,
        ABin::URem => BinOp::URem,
        ABin::SRem => BinOp::SRem,
        ABin::Shl => BinOp::Shl,
        ABin::LShr => BinOp::LShr,
        ABin::AShr => BinOp::AShr,
        ABin::And => BinOp::And,
        ABin::Or => BinOp::Or,
        ABin::Xor => BinOp::Xor,
        ABin::FAdd => BinOp::FAdd,
        ABin::FSub => BinOp::FSub,
        ABin::FMul => BinOp::FMul,
        ABin::FDiv => BinOp::FDiv,
        ABin::FRem => BinOp::FDiv, // never reached: refused before
    }
}

fn fcmp(p: FP) -> Option<Cmp> {
    let c = |lt, eq, gt, unordered| {
        Some(Cmp::F {
            lt,
            eq,
            gt,
            unordered,
        })
    };
    match p {
        FP::Oeq => c(false, true, false, false),
        FP::Ogt => c(false, false, true, false),
        FP::Oge => c(false, true, true, false),
        FP::Olt => c(true, false, false, false),
        FP::Ole => c(true, true, false, false),
        FP::One => c(true, false, true, false),
        FP::Ueq => c(false, true, false, true),
        FP::Ugt => c(false, false, true, true),
        FP::Uge => c(false, true, true, true),
        FP::Ult => c(true, false, false, true),
        FP::Ule => c(true, true, false, true),
        FP::Une => c(true, false, true, true),
        _ => None,
    }
}

fn icmp(p: IP) -> Cmp {
    match p {
        IP::Eq => Cmp::IEq,
        IP::Ne => Cmp::INe,
        IP::Ugt => Cmp::IUgt,
        IP::Uge => Cmp::IUge,
        IP::Ult => Cmp::IUlt,
        IP::Ule => Cmp::IUle,
        IP::Sgt => Cmp::ISgt,
        IP::Sge => Cmp::ISge,
        IP::Slt => Cmp::ISlt,
        IP::Sle => Cmp::ISle,
    }
}

fn key(k: &[u8]) -> String {
    String::from_utf8_lossy(k).into_owned()
}

/// Lower a canonicalized entry point.
pub fn lower(e: &Entry) -> Result<Func, Error> {
    lower_inner(e, None, None)
}

/// What must hold of a draw's buffers: the integer of `bits` bits at byte `byte` of buffer `binding`, and-ed with `mask`, is `value`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Condition {
    pub binding: u32,
    pub byte: u32,
    pub bits: u8,
    pub mask: u32,
    pub value: u32,
}

impl Condition {
    /// Whether it holds for the buffer that is bound, from its first byte on. None: the buffer ends before it, which holds nothing.
    pub fn holds(&self, buffer: &[u8]) -> Option<bool> {
        let b = buffer.get(self.byte as usize..)?.get(..self.bits as usize / 8)?;
        Some(b.iter().rev().fold(0u32, |x, &b| x << 8 | b as u32) & self.mask == self.value)
    }
}

/// Something that is right only where conditions hold. It is had together with them or not at all.
#[derive(Clone, Debug, PartialEq)]
#[must_use]
pub struct When<T> {
    conditions: Vec<Condition>,
    then: T,
}

impl<T> When<T> {
    pub fn parts(self) -> (Vec<Condition>, T) {
        (self.conditions, self.then)
    }
    pub fn conditions(&self) -> &[Condition] {
        &self.conditions
    }
    pub fn and_then<U>(self, f: impl FnOnce(T) -> Result<U, Error>) -> Result<When<U>, Error> {
        Ok(When { conditions: self.conditions, then: f(self.then)? })
    }
}

/// [`lower`] for draws that leave a function's extras off: where a branch asks for bits of a uniform integer and its arm cannot be lowered, the way with those bits clear is taken, and the result
/// says so. [`lower`] refuses such a function. With no condition in the result it is [`lower`]'s.
pub fn lower_when(e: &Entry) -> Result<When<Func>, Error> {
    let mut conditions = vec![];
    let then = lower_inner(e, None, Some(&mut conditions))?;
    conditions.sort();
    conditions.dedup();
    Ok(When { conditions, then })
}

/// The condition under which `v` is false, if `v` is the question whether bits of a uniform integer at a constant place are set.
fn clear_bits(f: &Func, v: V) -> Option<Condition> {
    let f = crate::passes::fold(f);
    let op = |v: V| &f.insts[v as usize].op;
    let k = |v: V| match op(v) { Op::Const(c) => c.first().copied().flatten(), _ => None };
    let Op::Cmp(Cmp::INe, a, zero) = *op(v) else { return None };
    let Op::Bin(BinOp::And, x, m) = *op(a) else { return None };
    let Op::Soft(Soft::LoadInt { binding, bits }, at) = op(x) else { return None };
    let (mask, byte) = (k(m)?, k(*at.first()?)?);
    (k(zero)? == 0 && mask != 0 && mask >> *bits == 0).then_some(Condition { binding: *binding, byte, bits: *bits, mask, value: 0 })
}

/// Census mode: lower as far as possible, collecting every instruction-level refusal (each refused instruction's
/// result becomes an undefined f32 so lowering continues). The Func is only for counting further refusals; it is not
/// a correct program when the list is not empty.
pub fn lower_collect(e: &Entry) -> (Result<Func, Error>, Vec<String>) {
    let mut v = vec![];
    let r = lower_inner(e, Some(&mut v), None);
    (r, v)
}

/// The vertex attributes the shader declares as halves: a vertex format of floats would be rounded on the way in.
pub fn half_inputs(e: &Entry) -> Vec<u32> {
    let m = &e.module;
    let Some(func) = m.func(e.func) else { return vec![] };
    let Some(Type::Function { params, .. }) = m.types().get(func.ty).cloned() else { return vec![] };
    let half = |t: TypeId| match m.types().get(t) { Some(Type::Half) => true, Some(Type::Vector { elem, .. }) => matches!(m.types().get(*elem), Some(Type::Half)), _ => false };
    e.ep.params.iter().filter_map(|p| match (&p.role, params.get(p.param as usize)) {
        (ParamRole::VertexInput { location } | ParamRole::StageIn { location }, Some(t)) if half(*t) => match location.index { metal2vulkan_air::abi::AbiInt::Const(k) => Some(k), _ => None },
        _ => None,
    }).collect()
}

fn lower_inner(e: &Entry, mut collect: Option<&mut Vec<String>>, mut when: Option<&mut Vec<Condition>>) -> Result<Func, Error> {
    let m = &e.module;
    let func = m
        .func(e.func)
        .ok_or_else(|| Error::Invalid("entry function missing".into()))?;
    let body = func
        .body
        .as_ref()
        .ok_or_else(|| Error::Invalid("entry has no body".into()))?;
    let stage = match e.ep.stage {
        AStage::Vertex { patch: None } => Stage::Vertex,
        AStage::Fragment { .. } => Stage::Fragment,
        AStage::Kernel { .. } => Stage::Kernel,
        ref s => return Err(unsup(format!("stage {s:?}"))),
    };
    // Control flow: the blocks are walked from the entry along the branches taken. Branch conditions must fold to
    // constants (function constants specialised, SCCP'd by metal2vulkan-air, then our fold); blocks never reached are
    // not lowered; a phi takes the value of the edge walked. A branch on a computed value, a loop or `unreachable` on
    // the path is refused by name.
    let name = String::from_utf8_lossy(m.symbols().get(func.name).unwrap_or(b"?")).into_owned();
    let mut cx = Cx {
        m,
        f: Func {
            name,
            stage,
            insts: vec![],
        },
        vals: HashMap::new(),
        consts: HashMap::new(),
        half_vals: Default::default(),
        locals: HashMap::new(),
        nalloca: 0,
        user_mask_loc: false,
        vtys: HashMap::new(),
        tex_structs: Default::default(),
    };
    let Type::Function { params, .. } = cx.ty(func.ty).clone() else {
        return Err(Error::Invalid("entry type is not a function".into()));
    };

    // Parameters.
    for pb in &e.ep.params {
        let i = pb.param as usize;
        let pty = *params
            .get(i)
            .ok_or_else(|| Error::Invalid("parameter index".into()))?;
        // LOWERED: a 16-bit vertex_id / instance_id is the 32-bit id AND 0xffff (exact truncation, zero-extended
        // like every i16 value).
        let narrow_vid = matches!(
            pb.role,
            ParamRole::Builtin(Builtin::VertexId | Builtin::InstanceId)
        ) && cx.nbits(pty) == Some(16);
        if cx.nbits(pty).is_some() && !narrow_vid {
            return Err(unsup(
                "8/16-bit integer input: its register layout is not measured",
            ));
        }
        let lv = match &pb.role {
            ParamRole::VertexInput { location } | ParamRole::StageIn { location } => {
                // A half attribute is lowered as f32 like every half value; its packed fetch and conversion come from
                // the pipeline's vertex format (vertex::Layout::half_attrs, TARGET4-NOTES 7 H1).
                let loc = match location.index {
                    metal2vulkan_air::abi::AbiInt::Const(k) => k,
                    _ => return Err(unsup("vertex input location from a function constant")),
                };
                cx.user_mask_loc |= loc == MASK_LOCATION;
                let ty = cx.our_ty(pty)?;
                LV::Val(cx.f.push(
                    ty,
                    Op::Input {
                        input: Input::VertexAttr { location: loc },
                        comp: 0,
                    },
                ))
            }
            ParamRole::FragmentInput(v) => {
                // LOWERED: a half varying is iterated and computed as f32 (see `our_ty`). The vertex side writes f32
                // varyings whatever the precision (TARGET4-NOTES 2), so only the iteration precision differs.
                let ty = cx.our_ty(pty)?;
                let flat = matches!(v.interpolation, Interpolation::Flat) || ty.s != Scalar::F32;
                let mut persp = true;
                if let Interpolation::Smooth {
                    sampling,
                    perspective,
                } = v.interpolation
                {
                    if !matches!(sampling, metal2vulkan_air::abi::Sampling::Center) {
                        return Err(unsup(format!("varying sampling {sampling:?}")));
                    }
                    persp = perspective;
                }
                let v = cx.f.push(
                    ty,
                    Op::Input {
                        input: Input::Varying {
                            key: key(&v.key.0),
                            flat,
                            persp: persp || flat,
                        },
                        comp: 0,
                    },
                );
                // the shader sees it rounded
                LV::Val(if cx.is_half(pty) { cx.f.push(ty, Op::Soft(Soft::RoundHalf, vec![v])) } else { v })
            }
            ParamRole::Builtin(b) => {
                let name = match b {
                    Builtin::Position(_) => "position",
                    Builtin::VertexId => "vertex_id",
                    Builtin::InstanceId => "instance_id",
                    Builtin::ThreadPositionInGrid => "thread_position_in_grid",
                    other => return Err(unsup(format!("builtin input {other:?}"))),
                };
                if pb.unused {
                    continue;
                }
                let ty = cx.our_ty(pty)?;
                let v = cx.f.push(
                    ty,
                    Op::Input {
                        input: Input::Builtin(name.into()),
                        comp: 0,
                    },
                );
                LV::Val(if narrow_vid { cx.mask(v, 16) } else { v })
            }
            ParamRole::ColorInput {
                index,
                raster_order_group,
            } => {
                let target =
                    match index {
                        metal2vulkan_air::abi::AbiInt::Const(k) => *k,
                        _ => return Err(unsup(
                            "in-place read of a colour attachment chosen by a function constant",
                        )),
                    };
                if raster_order_group.is_some() {
                    return Err(unsup("in-place read in a raster order group: not captured"));
                }
                let ty = cx.our_ty(pty)?;
                LV::Val(cx.f.push(
                    ty,
                    Op::Input {
                        input: Input::ColorIn { target },
                        comp: 0,
                    },
                ))
            }
            ParamRole::Buffer(b) => {
                let binding = match b.location.index {
                    metal2vulkan_air::abi::AbiInt::Const(k) => k,
                    _ => return Err(unsup("buffer index from a function constant")),
                };
                LV::Ptr {
                    binding,
                    off: 0,
                    dyn_off: None,
                }
            }
            // handles: every use (sample, read, query) is refused below by its form (TEXTURE-NOTES 13 not in selection yet)
            ParamRole::Texture(_) => LV::Tex(pb.param),
            ParamRole::Sampler { .. } => LV::Smp(pb.param),
            other => {
                let s = format!("{other:?}");
                return Err(unsup(format!(
                    "parameter role {}",
                    s.split(['(', ' ', '{']).next().unwrap_or(&s)
                )));
            }
        };
        if cx.is_half(pty) {
            cx.half_vals.insert(Value::Arg(air::ArgIdx::new(pb.param)));
        }
        cx.vtys.insert(Value::Arg(air::ArgIdx::new(pb.param)), pty);
        cx.vals.insert(Value::Arg(air::ArgIdx::new(pb.param)), lv);
    }

    // Outputs: by struct field (or field 0 for a non-struct return).
    let mut outs: HashMap<u32, Output> = HashMap::new();
    for ob in &e.ep.outputs {
        let o = match &ob.role {
            OutputRole::Position { .. } => Output::Position,
            OutputRole::PointSize => Output::PointSize,
            OutputRole::VertexOutput(k) => Output::Varying { key: key(&k.0) },
            OutputRole::RenderTarget {
                attachment,
                index: 0,
                ..
            } => match attachment {
                metal2vulkan_air::abi::AbiInt::Const(k) => Output::Color { target: *k },
                _ => return Err(unsup("render target index from a function constant")),
            },
            other => return Err(unsup(format!("output role {other:?}"))),
        };
        outs.insert(ob.field, o);
    }

    let nblocks = body.blocks.iter().count();
    let mut cur = body
        .blocks
        .iter()
        .next()
        .map(|(id, _)| id)
        .ok_or_else(|| Error::Invalid("no blocks".into()))?;
    let mut pred = None;
    let mut seen = std::collections::HashSet::new();
    // If-conversion of branches on computed conditions (see `if_region`), innermost last: (condition, join block, the
    // block each edge into the join comes from (true, false), the arm being walked, the false arm still to walk).
    type Blk = metal2vulkan_air::ir::BlockId;
    let mut ifs: Vec<(V, Blk, [Arm; 2], usize, Option<Blk>)> = vec![];
    'walk: loop {
        if !seen.insert(cur) {
            return Err(unsup(format!(
                "control flow: a loop ({nblocks} basic blocks)"
            )));
        }
        let blk = body
            .blocks
            .get(cur)
            .ok_or_else(|| Error::Invalid("branch to a missing block".into()))?;
        let (bs, be) = (blk.start, blk.end);
        for (id, inst) in body.insts.iter().filter(|(id, _)| *id >= bs && *id < be) {
            let text = || metal2vulkan_air::ir::print::print_inst(m, id, inst);
            cx.vtys.insert(Value::Inst(id), inst.ty);
            let branch = |cx: &mut Cx, c: Value| -> Result<Option<u32>, Error> {
                let v = cx.val(c)?;
                let g = crate::passes::fold(&cx.f);
                Ok(match &g.insts[v as usize].op {
                    Op::Const(k) => k[0],
                    // lanes of vectors fold only after scalarising (e.g. `any` of a constant compare)
                    _ => const_lanes(&cx.f, v).and_then(|l| l.first().copied()),
                })
            };
            match &inst.kind {
                InstKind::Br { dest, .. } => {
                    if ifs.last().is_some_and(|x| x.1 == cur) {
                        ifs.pop(); // leaving a join
                    }
                    // an arm reaching its join: record its edge; an inner branch sharing the join becomes a node of
                    // the outer one once both its arms are in
                    let mut edge = Arm::Blk(cur);
                    while let Some((_, join, preds, arm, next)) = ifs.last_mut() {
                        if *dest != *join {
                            break;
                        }
                        preds[*arm] = edge;
                        if let Some(n) = next.take() {
                            *arm = 1;
                            cur = n;
                            continue 'walk;
                        }
                        let below = ifs.len() >= 2 && ifs[ifs.len() - 2].1 == *dest;
                        if !below {
                            break;
                        }
                        let (c, _, [p0, p1], _, _) = ifs.pop().unwrap();
                        edge = Arm::Node(c, Box::new(p0), Box::new(p1));
                    }
                    pred = Some(cur);
                    cur = *dest;
                    continue 'walk;
                }
                InstKind::CondBr { c, t, f, .. } => {
                    if ifs.last().is_some_and(|x| x.1 == cur) {
                        ifs.pop();
                    }
                    let k = branch(&mut cx, *c)?;
                    if k.is_none() {
                        if let Ok(join) = if_region(m, stage, body, cur, *t, *f) {
                            let cv = cx.val(*c)?;
                            if cx.f.ty(cv).lanes == 1 && !cx.depends_on_undef(cv) {
                                // an empty arm: its edge comes from the branch block
                                let preds = [Arm::Blk(cur), Arm::Blk(cur)];
                                let (first, arm, second) = if *t != join {
                                    (*t, 0, (*f != join).then_some(*f))
                                } else {
                                    (*f, 1, None)
                                };
                                ifs.push((cv, join, preds, arm, second));
                                pred = Some(cur);
                                cur = first;
                                continue 'walk;
                            }
                        }
                    }
                    // The caller takes conditions: the way with the bits clear.
                    let k = match (k, when.as_mut()) {
                        (None, Some(l)) => {
                            let v = cx.val(*c)?;
                            clear_bits(&cx.f, v).map(|c| { l.push(c); 0 })
                        }
                        (k, _) => k,
                    };
                    let Some(k) = k else {
                        let v = cx.val(*c)?;
                        let msg = if cx.depends_on_undef(v) {
                            "control flow: a branch on a value refused above".to_string()
                        } else {
                            format!(
                                "control flow: a branch on a computed condition ({nblocks} basic blocks; {})",
                                if_region(m, stage, body, cur, *t, *f).err().unwrap_or("condition not scalar, or join shared with an outer branch")
                            )
                        };
                        if let Some(col) = collect.as_mut() {
                            col.push(msg);
                            return Ok(cx.f);
                        }
                        return Err(unsup(msg));
                    };
                    pred = Some(cur);
                    cur = if k & 1 == 1 { *t } else { *f };
                    continue 'walk;
                }
                InstKind::Switch {
                    v, default, cases, ..
                } => {
                    let Some(k) = branch(&mut cx, *v)? else {
                        let x = cx.val(*v)?;
                        let msg = if cx.depends_on_undef(x) {
                            "control flow: a branch on a value refused above".to_string()
                        } else {
                            format!("control flow: a switch on a computed value ({nblocks} basic blocks)")
                        };
                        if let Some(col) = collect.as_mut() {
                            col.push(msg);
                            return Ok(cx.f);
                        }
                        return Err(unsup(msg));
                    };
                    pred = Some(cur);
                    cur = cases
                        .iter()
                        .find(|(x, _)| *x as u32 == k)
                        .map_or(*default, |(_, b)| *b);
                    continue 'walk;
                }
                InstKind::Unreachable => {
                    return Err(unsup("control flow: `unreachable` on the path taken"))
                }
                _ => {}
            }
            let r = (|| -> Result<Option<LV>, Error> {
                Ok(Some(match &inst.kind {
                    InstKind::BinOp { op: ABin::FRem, .. } => return Err(unsup("frem")),
                    InstKind::BinOp { op, a, b, .. } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let (mut a, mut b) = (cx.val(*a)?, cx.val(*b)?);
                        let o = bin(*op);
                        match cx.nbits(inst.ty) {
                            None => LV::Val(cx.f.push(ty, Op::Bin(o, a, b))),
                            Some(n) => {
                                if matches!(o, BinOp::AShr | BinOp::SDiv | BinOp::SRem) {
                                    a = cx.sext(a, n);
                                    if o != BinOp::AShr {
                                        b = cx.sext(b, n);
                                    }
                                }
                                let r = cx.f.push(ty, Op::Bin(o, a, b));
                                LV::Val(cx.mask(r, n))
                            }
                        }
                    }
                    InstKind::FNeg { v, .. } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let v = cx.val(*v)?;
                        LV::Val(cx.f.push(ty, Op::FNeg(v)))
                    }
                    InstKind::Cast {
                        op: ACast::SExt | ACast::ZExt,
                        v,
                    } if cx.ty(inst.ty) == &Type::Int(64) => {
                        let v = cx.val(*v)?;
                        if cx.f.ty(v) != Ty::scalar(Scalar::I32) {
                            return Err(unsup("64-bit integer type"));
                        }
                        LV::Wide(v)
                    }
                    InstKind::Cast { op, v: av } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let mut v = cx.val(*av)?;
                        let from = cx.f.ty(v).s;
                        let src_t = cx.vtys.get(av).copied().or_else(|| match av {
                            Value::Const(k) => cx.m.consts().get(*k).map(|c| c.ty),
                            _ => None,
                        });
                        let (nf, nt) = (src_t.and_then(|t| cx.nbits(t)), cx.nbits(inst.ty));
                        if nf.is_some() || nt.is_some() {
                            // narrow integers (zero-extended in an I32)
                            match (op, from, ty.s) {
                                (ACast::ZExt, Scalar::I32, Scalar::I32) => {
                                    return Ok(Some(LV::Val(v)))
                                }
                                (ACast::SExt, Scalar::I32, Scalar::I32) => {
                                    let x = cx.sext(v, nf.unwrap_or(32));
                                    return Ok(Some(LV::Val(match nt {
                                        Some(n) => cx.mask(x, n),
                                        None => x,
                                    })));
                                }
                                (ACast::Trunc, Scalar::I32, Scalar::I32) => {
                                    return Ok(Some(LV::Val(cx.mask(v, nt.unwrap_or(32)))))
                                }
                                (ACast::SIToFP, Scalar::I32, Scalar::F32) => {
                                    v = cx.sext(v, nf.unwrap_or(32));
                                }
                                (ACast::ZExt | ACast::SExt | ACast::Trunc, Scalar::Bool, _)
                                | (ACast::Trunc, _, Scalar::Bool)
                                | (ACast::UIToFP | ACast::FPToSI | ACast::FPToUI, _, _) => {}
                                // a half and its bits
                                (ACast::Bitcast, Scalar::F32, Scalar::I32) if nt == Some(16) => {
                                    return Ok(Some(LV::Val(cx.f.push(ty, Op::Soft(Soft::HalfToBits, vec![v])))))
                                }
                                (ACast::Bitcast, Scalar::I32, Scalar::F32) if nf == Some(16) => {
                                    return Ok(Some(LV::Val(cx.f.push(ty, Op::Soft(Soft::BitsToHalf, vec![v])))))
                                }
                                _ => {
                                    return Err(unsup(format!(
                                        "8/16-bit integer cast {}",
                                        op.mnemonic()
                                    )))
                                }
                            }
                        }
                        let c = match (op, from, ty.s) {
                            (ACast::ZExt, Scalar::Bool, Scalar::I32) => CastOp::ZExtBool,
                            (ACast::SExt, Scalar::Bool, Scalar::I32) => CastOp::SExtBool,
                            (ACast::Trunc, Scalar::I32, Scalar::Bool) => CastOp::TruncBool,
                            (ACast::SIToFP, Scalar::I32, Scalar::F32) => CastOp::SIToF,
                            (ACast::UIToFP, Scalar::I32, Scalar::F32) => CastOp::UIToF,
                            (ACast::FPToSI, Scalar::F32, Scalar::I32) => CastOp::FToSI,
                            (ACast::FPToUI, Scalar::F32, Scalar::I32) => CastOp::FToUI,
                            (ACast::Bitcast, Scalar::I32, Scalar::F32)
                            | (ACast::Bitcast, Scalar::F32, Scalar::I32) => CastOp::Bitcast,
                            (ACast::Bitcast, a, b) if a == b => return Ok(Some(LV::Val(v))),
                            // LOWERED: half <-> float is the identity, half being computed as f32 (see `our_ty`); double
                            // is refused by `our_ty`, so an fpext/fptrunc between two f32 values is a half conversion
                            (ACast::FPExt | ACast::FPTrunc, Scalar::F32, Scalar::F32) => {
                                return Ok(Some(LV::Val(v)))
                            }
                            _ => {
                                return Err(unsup(format!(
                                    "cast {} from {from:?} to {:?}",
                                    op.mnemonic(),
                                    ty.s
                                )))
                            }
                        };
                        let r = cx.f.push(ty, Op::Cast(c, v));
                        LV::Val(match nt {
                            Some(n) => cx.mask(r, n),
                            None => r,
                        })
                    }
                    InstKind::ICmp { pred, a: aa, b } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let (mut a, mut b) = (cx.val(*aa)?, cx.val(*b)?);
                        let at = cx.vtys.get(aa).copied().or_else(|| match aa {
                            Value::Const(k) => cx.m.consts().get(*k).map(|c| c.ty),
                            _ => None,
                        });
                        if let Some(n) = at.and_then(|t| cx.nbits(t)) {
                            if matches!(pred, IP::Sgt | IP::Sge | IP::Slt | IP::Sle) {
                                a = cx.sext(a, n);
                                b = cx.sext(b, n);
                            }
                        }
                        LV::Val(cx.f.push(ty, Op::Cmp(icmp(*pred), a, b)))
                    }
                    InstKind::FCmp { pred, a, b, .. } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let p = fcmp(*pred)
                            .ok_or_else(|| unsup(format!("fcmp {}", pred.mnemonic())))?;
                        let (a, b) = (cx.val(*a)?, cx.val(*b)?);
                        LV::Val(cx.f.push(ty, Op::Cmp(p, a, b)))
                    }
                    InstKind::Select { c, t, f, fmf } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let (c, t, f) = (cx.val(*c)?, cx.val(*t)?, cx.val(*f)?);
                        let fast = fmf.contains(air::FastMath::NNAN.union(air::FastMath::NINF).union(air::FastMath::NSZ));
                        if fast && ty == Ty::scalar(Scalar::F32) && cx.f.stage == Stage::Vertex {
                            if let Some((comp, bit_clear)) = id_bit_test(&cx.f, c) {
                                if cx.user_mask_loc {
                                    return Err(unsup("vertex id bit select: attribute location 30 (the vertex mask) is used by the shader"));
                                }
                                return Ok(Some(LV::Val(mask_select(&mut cx.f, comp, bit_clear, t, f))));
                            }
                        }
                        if cx.f.ty(c).lanes != 1 && cx.f.ty(c).lanes != ty.lanes {
                            return Err(Error::Invalid("select lanes".into()));
                        }
                        LV::Val(cx.f.push(ty, Op::Select(c, t, f)))
                    }
                    InstKind::ExtractElement { vec, idx } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let k = const_index(m, *idx)
                            .ok_or_else(|| unsup("extractelement with a dynamic lane"))?;
                        let v = cx.val(*vec)?;
                        LV::Val(cx.f.push(ty, Op::Extract(v, k)))
                    }
                    InstKind::InsertElement { vec, elt, idx } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let k = const_index(m, *idx)
                            .ok_or_else(|| unsup("insertelement with a dynamic lane"))?;
                        let (v, x) = (cx.val(*vec)?, cx.val(*elt)?);
                        LV::Val(cx.f.push(ty, Op::Insert(v, x, k)))
                    }
                    InstKind::ShuffleVector { a, b, mask } => {
                        let ty = cx.our_ty(inst.ty)?;
                        let (a, b) = (cx.val(*a)?, cx.val(*b)?);
                        let mask = mask.iter().map(|x| x.map(|k| k as u8)).collect();
                        LV::Val(cx.f.push(ty, Op::Shuffle(a, b, mask)))
                    }
                    InstKind::InsertValue { agg, val, indices } => {
                        // any depth: members along the path are created (undef) as the types say
                        fn put(
                            cx: &Cx,
                            a: &mut Vec<Option<LV>>,
                            t: TypeId,
                            idx: &[u32],
                            v: LV,
                        ) -> Result<(), Error> {
                            let (n, tys) = cx
                                .agg_len(t)
                                .ok_or_else(|| unsup("insertvalue into a non-aggregate"))?;
                            if a.len() < n {
                                a.resize(n, None);
                            }
                            let k = idx[0] as usize;
                            if k >= n {
                                return Err(Error::Invalid("insertvalue index".into()));
                            }
                            if idx.len() == 1 {
                                a[k] = Some(v);
                                return Ok(());
                            }
                            let mut inner = match a[k].take() {
                                Some(LV::Agg(x)) => x,
                                None => vec![],
                                Some(other) => {
                                    return Err(unsup(format!("insertvalue into member {other:?}")))
                                }
                            };
                            put(cx, &mut inner, tys[k], &idx[1..], v)?;
                            a[k] = Some(LV::Agg(inner));
                            Ok(())
                        }
                        let mut a = match cx.lv(*agg)? {
                            LV::Agg(a) => a,
                            other => return Err(unsup(format!("insertvalue into {other:?}"))),
                        };
                        let v = cx.lv(*val)?;
                        put(&cx, &mut a, inst.ty, indices, v)?;
                        LV::Agg(a)
                    }
                    InstKind::ExtractValue { agg, indices } => {
                        if cx.tex_structs.contains(agg) && indices.first() != Some(&0) {
                            return Err(unsup("texture residency member used (sparse textures): no hardware form known"));
                        }
                        let mut cur = cx.lv(*agg)?;
                        for &k in indices.iter() {
                            cur = match cur {
                                LV::Agg(a) => a
                                    .get(k as usize)
                                    .cloned()
                                    .flatten()
                                    .ok_or_else(|| unsup("extractvalue of an undef member"))?,
                                other => return Err(unsup(format!("extractvalue from {other:?}"))),
                            };
                        }
                        cur
                    }
                    InstKind::Alloca { ty, count, .. } => {
                        if !matches!(count, Value::Const(_)) {
                            return Err(unsup("alloca of a computed size"));
                        }
                        let _ = ty;
                        cx.nalloca += 1;
                        LV::Ptr {
                            binding: LOCAL + cx.nalloca,
                            off: 0,
                            dyn_off: None,
                        }
                    }
                    InstKind::Gep {
                        src_ty,
                        base,
                        indices,
                        ..
                    } => {
                        let LV::Ptr {
                            binding,
                            mut off,
                            mut dyn_off,
                        } = cx.lv(*base)?
                        else {
                            return Err(unsup(
                                "getelementptr on a pointer that is not a buffer parameter",
                            ));
                        };
                        let mut t = *src_ty;
                        for (n, idx) in indices.iter().enumerate() {
                            if n == 0 {
                                let (s, _) = cx.size_align(t)?;
                                dyn_off = cx.add_index(dyn_off, &mut off, *idx, s)?;
                                continue;
                            }
                            match cx.ty(t).clone() {
                                Type::Struct { fields, packed, .. } => {
                                    let k = const_index(m, *idx)
                                        .ok_or_else(|| Error::Invalid("struct index".into()))?
                                        as usize;
                                    off += cx.field_offset(&fields, packed, k)?;
                                    t = fields[k];
                                }
                                Type::Array { elem, .. } | Type::Vector { elem, .. } => {
                                    let (s, _) = cx.size_align(elem)?;
                                    dyn_off = cx.add_index(dyn_off, &mut off, *idx, s)?;
                                    t = elem;
                                }
                                other => {
                                    return Err(unsup(format!("getelementptr into {other:?}")))
                                }
                            }
                        }
                        LV::Ptr {
                            binding,
                            off,
                            dyn_off,
                        }
                    }
                    InstKind::Load {
                        ptr,
                        volatile: false,
                        atomic: None,
                        ..
                    } => {
                        let LV::Ptr {
                            binding,
                            off,
                            dyn_off,
                        } = cx.lv(*ptr)?
                        else {
                            return Err(unsup(
                                "load from a pointer that is not a buffer parameter",
                            ));
                        };
                        if binding >= LOCAL {
                            if dyn_off.is_some() {
                                return Err(unsup("private memory at a computed index"));
                            }
                            return Ok(Some(cx.local_load(binding, off, inst.ty)?));
                        }
                        let ty = cx.our_ty(inst.ty)?;
                        if cx.is_half(inst.ty) {
                            // 16-bit storage in the IR; every selector refuses it until its words are measured
                            let o = cx.offset_value(off, dyn_off);
                            return Ok(Some(LV::Val(
                                cx.f.push(ty, Op::LoadHalf { binding, offset: o }),
                            )));
                        }
                        if ty.s == Scalar::Bool {
                            return Err(unsup("load of a bool"));
                        }
                        let o = cx.offset_value(off, dyn_off);
                        if let Some(bits) = cx.nbits(inst.ty) {
                            let what = Soft::LoadInt { binding, bits: bits as u8 };
                            return Ok(Some(LV::Val(cx.f.push(ty, Op::Soft(what, vec![o])))));
                        }
                        LV::Val(cx.f.push(ty, Op::LoadBuf { binding, offset: o }))
                    }
                    InstKind::Store { val, .. }
                        if cx.vtys.get(val).is_some_and(|t| cx.nbits(*t).is_some()) =>
                    {
                        return Err(unsup(
                            "store of 8/16-bit integers: their memory layout is not measured",
                        ))
                    }
                    InstKind::Store {
                        val,
                        ptr,
                        volatile: false,
                        atomic: None,
                        ..
                    } => {
                        let LV::Ptr {
                            binding,
                            off,
                            dyn_off,
                        } = cx.lv(*ptr)?
                        else {
                            return Err(unsup("store to a pointer that is not a buffer parameter"));
                        };
                        if binding >= LOCAL {
                            if dyn_off.is_some() {
                                return Err(unsup("private memory at a computed index"));
                            }
                            let t = match val {
                                Value::Const(c) => cx.m.consts().get(*c).expect("verified").ty,
                                v => cx.value_ty(*v)?,
                            };
                            let x = cx.lv(*val)?;
                            cx.local_store(binding, off, x, t)?;
                            return Ok(None);
                        }
                        let half = match val {
                            Value::Const(c) => {
                                cx.is_half(cx.m.consts().get(*c).expect("verified").ty)
                            }
                            v => cx.half_vals.contains(v),
                        };
                        if half {
                            return Err(unsup(
                                "store of half to a buffer: 16-bit memory is not decoded",
                            ));
                        }
                        let v = cx.val(*val)?;
                        if cx.f.ty(v).s == Scalar::Bool {
                            return Err(unsup("store of a bool"));
                        }
                        let o = cx.offset_value(off, dyn_off);
                        cx.f.push(
                            Ty::NONE,
                            Op::StoreBuf {
                                binding,
                                offset: o,
                                val: v,
                            },
                        );
                        return Ok(None);
                    }
                    InstKind::Ret(None) => return Ok(None),
                    InstKind::Phi { incoming, .. } if ifs.last().is_some_and(|x| x.1 == cur) => {
                        let (c, _, [p0, p1], _, _) = ifs.last().unwrap();
                        let ty = cx.our_ty(inst.ty)?;
                        let tree = Arm::Node(*c, Box::new(p0.clone()), Box::new(p1.clone()));
                        fn eval(
                            cx: &mut Cx,
                            a: &Arm,
                            incoming: &[(Value, metal2vulkan_air::ir::BlockId)],
                            ty: Ty,
                        ) -> Result<V, Error> {
                            match a {
                                Arm::Blk(b) => {
                                    let v = incoming.iter().find(|(_, x)| x == b).map(|x| x.0).ok_or_else(|| {
                                        unsup("phi without an incoming value for an if-converted edge")
                                    })?;
                                    match cx.lv(v)? {
                                        LV::Val(v) => Ok(v),
                                        _ => Err(unsup(
                                            "control flow: if-converted phi of an aggregate",
                                        )),
                                    }
                                }
                                Arm::Node(c, x, y) => {
                                    let (x, y) =
                                        (eval(cx, x, incoming, ty)?, eval(cx, y, incoming, ty)?);
                                    Ok(cx.f.push(ty, Op::Select(*c, x, y)))
                                }
                            }
                        }
                        LV::Val(eval(&mut cx, &tree, incoming, ty)?)
                    }
                    InstKind::Phi { incoming, .. } => {
                        let v = incoming
                            .iter()
                            .find(|(_, b)| Some(*b) == pred)
                            .ok_or_else(|| {
                                unsup("phi without an incoming value for the edge taken")
                            })?
                            .0;
                        cx.lv(v)?
                    }
                    InstKind::Ret(Some(v)) => {
                        let parts: Vec<(u32, Option<LV>)> = match cx.lv(*v)? {
                            LV::Agg(a) => a
                                .into_iter()
                                .enumerate()
                                .map(|(i, x)| (i as u32, x))
                                .collect(),
                            x => vec![(0, Some(x))],
                        };
                        for (field, x) in parts {
                            let Some(o) = outs.get(&field).cloned() else {
                                continue;
                            };
                            let x = match x {
                                Some(LV::Val(x)) => x,
                                // A field a vertex function leaves out: undefined components, which a selector refuses unless nobody reads them and they are dropped.
                                None if cx.f.stage == Stage::Vertex => {
                                    let Type::Function { ret, .. } = cx.ty(func.ty) else { return Err(Error::Invalid("entry type is not a function".into())) };
                                    let ty = match cx.ty(*ret) { Type::Struct { fields, .. } => *fields.get(field as usize).ok_or_else(|| Error::Invalid("output field".into()))?, _ => *ret };
                                    let ty = cx.our_ty(ty)?;
                                    cx.f.push(ty, Op::Const(vec![None; ty.lanes.max(1) as usize]))
                                }
                                _ => return Err(unsup(format!("output field {field} is undef or not a plain value"))),
                            };
                            cx.f.push(
                                Ty::NONE,
                                Op::Output {
                                    output: o,
                                    comp: 0,
                                    val: x,
                                },
                            );
                        }
                        return Ok(None);
                    }
                    InstKind::Call(c)
                        if matches!(
                            c.callee,
                            Callee::Air {
                                op: AirIntrinsic::Texture(_),
                                ..
                            }
                        ) =>
                    {
                        let Callee::Air {
                            op: AirIntrinsic::Texture(t),
                            ..
                        } = &c.callee
                        else {
                            unreachable!()
                        };
                        use metal2vulkan_air::intrinsics::{TexOp, TexRole};
                        if matches!(t.op, TexOp::GetNull) {
                            return Ok(Some(LV::Tex(u32::MAX)));
                        }
                        if matches!(t.op, TexOp::IsNull) {
                            // a null handle folds; a bound texture's nullness is the pipeline's binding, not the shader's
                            if let Some(LV::Tex(u32::MAX)) =
                                c.args.first().map(|a| cx.lv(*a)).transpose()?
                            {
                                return Ok(Some(LV::Val(
                                    cx.f.push(Ty::scalar(Scalar::Bool), Op::Const(vec![Some(1)])),
                                )));
                            }
                            return Err(unsup("texture form: is_null_texture of a bound texture (needs the pipeline's bindings)"));
                        }
                        let lay = t.layout();
                        let arg = |r: TexRole| lay.index(r).and_then(|i| c.args.get(i).copied());
                        // 2D sample with an explicit LOD or a bias (and a constant offset): Op::Sample per component
                        if let TexOp::Sample {
                            compare: false,
                            lod: lm,
                            ..
                        } = &t.op
                        {
                            let im = t.image;
                            if format!("{:?}", im.dim) == "D2" && !im.array && !im.depth && !im.ms {
                                if let (Some(tv), Some(cv)) =
                                    (arg(TexRole::Texture), arg(TexRole::Coord))
                                {
                                    let texture = match cx.lv(tv)? {
                                        LV::Tex(p) if p != u32::MAX => p,
                                        _ => return Err(unsup("texture form: sample of a null or computed texture handle")),
                                    };
                                    let sampler = match arg(TexRole::Sampler).map(|v| cx.lv(v)) {
                                        Some(Ok(LV::Smp(p))) => p,
                                        _ => {
                                            // a sampler made in the shader (constexpr): its state is the pipeline's
                                            cx.made_sampler(arg(TexRole::Sampler))?;
                                            u32::MAX
                                        }
                                    };
                                    let LV::Val(cvec) = cx.lv(cv)? else {
                                        return Err(unsup(
                                            "texture form: coordinate that is not a value",
                                        ));
                                    };
                                    let f32t = Ty::scalar(Scalar::F32);
                                    let coord = [
                                        cx.f.push(f32t, Op::Extract(cvec, 0)),
                                        cx.f.push(f32t, Op::Extract(cvec, 1)),
                                    ];
                                    let offset = match arg(TexRole::Offset) {
                                        None => None,
                                        Some(Value::Const(k)) => {
                                            match cx.m.consts().get(k).map(|c| &c.value) {
                                                Some(Const::Null) => None,
                                                Some(Const::Aggregate(e)) if e.len() == 2 => {
                                                    let g = |k: ConstId| match cx
                                                        .m
                                                        .consts()
                                                        .get(k)
                                                        .map(|c| &c.value)
                                                    {
                                                        Some(Const::Int(x)) => Some(*x as i32),
                                                        Some(Const::Null) => Some(0),
                                                        _ => None,
                                                    };
                                                    match (g(e[0]), g(e[1])) {
                                                    (Some(0), Some(0)) => None,
                                                    (Some(x), Some(y)) => Some([x, y]),
                                                    _ => return Err(unsup("texture form: sample offset not a constant")),
                                                }
                                                }
                                                _ => return Err(unsup(
                                                    "texture form: sample offset not a constant",
                                                )),
                                            }
                                        }
                                        Some(_) => {
                                            return Err(unsup(
                                                "texture form: sample offset not a constant",
                                            ))
                                        }
                                    };
                                    let lv =
                                        arg(TexRole::LodValue).map(|v| cx.val(v)).transpose()?;
                                    let level =
                                        matches!(lm, metal2vulkan_air::intrinsics::LodMode::Level);
                                    let (lod, bias) = if level { (lv, None) } else { (None, lv) };
                                    let v4 = Ty {
                                        s: Scalar::F32,
                                        lanes: 4,
                                    };
                                    let mut acc = cx.f.push(v4, Op::Const(vec![None; 4]));
                                    for comp in 0..4u8 {
                                        let x = cx.f.push(
                                            f32t,
                                            Op::Sample {
                                                texture,
                                                sampler,
                                                coord,
                                                lod,
                                                bias,
                                                offset,
                                                comp,
                                            },
                                        );
                                        acc = cx.f.push(v4, Op::Insert(acc, x, comp));
                                    }
                                    // Metal's result struct {colour, residency}: the residency member is refused on use
                                    if let Type::Struct { fields, .. } = cx.ty(inst.ty).clone() {
                                        let mut a = vec![Some(LV::Val(acc))];
                                        a.resize(fields.len(), None);
                                        cx.tex_structs.insert(Value::Inst(id));
                                        return Ok(Some(LV::Agg(a)));
                                    }
                                    return Ok(Some(LV::Val(acc)));
                                }
                            }
                        }
                        let coord = match arg(TexRole::Coord) {
                            Some(v) => match cx.lv(v) {
                                Ok(LV::Val(x)) if cx.from_varying(x) => "coord from a varying",
                                _ => "computed coord",
                            },
                            None => "no coord",
                        };
                        let lod = match (&t.op, arg(TexRole::LodValue)) {
                            (
                                TexOp::Sample {
                                    lod: metal2vulkan_air::intrinsics::LodMode::Level,
                                    ..
                                },
                                _,
                            ) => "level",
                            (TexOp::Sample { .. }, Some(Value::Const(k)))
                                if matches!(
                                    cx.m.consts().get(k).map(|c| &c.value),
                                    Some(Const::Float(_)) | Some(Const::Null)
                                ) =>
                            {
                                "bias const"
                            }
                            (TexOp::Sample { .. }, _) => "bias",
                            _ => "-",
                        };
                        let op = match &t.op {
                            TexOp::Sample {
                                compare, offset, ..
                            } => format!(
                                "sample{}{}",
                                if *compare { " compare" } else { "" },
                                if *offset { " offset" } else { "" }
                            ),
                            TexOp::SampleGrad { .. } => "sample grad".into(),
                            TexOp::Gather { .. } => "gather".into(),
                            TexOp::Read => "read".into(),
                            TexOp::Write => "write".into(),
                            TexOp::Query(_) => "query".into(),
                            other => format!("{other:?}")
                                .split([' ', '{', '('])
                                .next()
                                .unwrap_or("?")
                                .to_lowercase(),
                        };
                        let im = t.image;
                        return Err(unsup(format!(
                        "texture form: {op}, {:?}{}{}{}, lod {lod}, {coord} (TEXTURE-NOTES 13: not in selection yet)",
                        im.dim, if im.array { " array" } else { "" }, if im.depth { " depth" } else { "" }, if im.ms { " ms" } else { "" }
                    )));
                    }
                    InstKind::Call(c)
                        if matches!(
                            c.callee,
                            Callee::Air {
                                op: AirIntrinsic::Convert(_),
                                ..
                            }
                        ) =>
                    {
                        let Callee::Air {
                            op: AirIntrinsic::Convert(cv),
                            ..
                        } = &c.callee
                        else {
                            unreachable!()
                        };
                        let plain = cv.src_fp8.is_none() && cv.rounding.is_none() && !cv.saturate;
                        if !plain || c.args.len() != 1 {
                            return Err(unsup(format!(
                                "conversion with rounding/saturation/fp8 {cv:?}"
                            )));
                        }
                        let ty = cx.our_ty(inst.ty)?;
                        let mut v = cx.val(c.args[0])?;
                        let op = match (cv.src.elem, cv.src_kind, cv.dst.elem, cv.dst_kind) {
                            // half is computed as f32 (see `our_ty`): between the two nothing is left to do
                            (Elem::F32 | Elem::F16, NumKind::Float, Elem::F32 | Elem::F16, NumKind::Float) => {
                                return Ok(Some(LV::Val(v)))
                            }
                            // 8- and 16-bit integers are kept zero-extended in an I32
                            (Elem::I8 | Elem::I16 | Elem::I32, NumKind::Unsigned, Elem::F32 | Elem::F16, NumKind::Float) => {
                                CastOp::UIToF
                            }
                            (Elem::I8 | Elem::I16, NumKind::Signed, Elem::F32 | Elem::F16, NumKind::Float) => {
                                v = cx.sext(v, if cv.src.elem == Elem::I8 { 8 } else { 16 });
                                CastOp::SIToF
                            }
                            // bool(x) is x != 0, true for NaN
                            (Elem::F32 | Elem::F16, NumKind::Float, Elem::I1, _) => {
                                let from = cx.f.ty(v);
                                let z = cx.f.push(from, Op::Const(vec![Some(0); from.lanes.max(1) as usize]));
                                let ne = Cmp::F { lt: true, eq: false, gt: true, unordered: true };
                                return Ok(Some(LV::Val(cx.f.push(ty, Op::Cmp(ne, v, z)))));
                            }
                            (Elem::I32, NumKind::Signed, Elem::F32, NumKind::Float) => {
                                CastOp::SIToF
                            }
                            (Elem::I32, NumKind::Unsigned, Elem::F32, NumKind::Float) => {
                                CastOp::UIToF
                            }
                            (Elem::F32, NumKind::Float, Elem::I32, NumKind::Signed) => {
                                CastOp::FToSI
                            }
                            (Elem::F32, NumKind::Float, Elem::I32, NumKind::Unsigned) => {
                                CastOp::FToUI
                            }
                            _ => return Err(unsup(format!("conversion {cv:?}"))),
                        };
                        LV::Val(cx.f.push(ty, Op::Cast(op, v)))
                    }
                    // f16 fma / fabs / fmin / fmax on half lowered as the f32 op (half is computed as f32, see `our_ty`).
                    // fabs/fmin/fmax are exact. fma: f32 fma then the later f16 rounding rounds twice; for fma the
                    // double-rounding guarantee of two-operand ops (f32 >= 2 x 11 + 2 bits) does not hold, so a true
                    // f16 fma can differ in the last f16 bit (known difference; the hardware group's own rounding,
                    // INTR-NOTES 7 h_fma / B_h_fma, is matched on pictures only, not on the last bit).
                    InstKind::Call(c)
                        if matches!(&c.callee, Callee::Air { op: AirIntrinsic::Math(mm), .. }
                        if (mm.ty.elem == Elem::F32 && matches!(mm.f, MathFn::FMin | MathFn::FMax | MathFn::Fma | MathFn::Fabs))
                            || (mm.ty.elem == Elem::F16 && matches!(mm.f, MathFn::Fma | MathFn::Fabs | MathFn::FMin | MathFn::FMax))) =>
                    {
                        // air.fmin / air.fmax / air.fma on f32 (scalar or vector); `fast_` spellings are the same here
                        let Callee::Air {
                            op: AirIntrinsic::Math(mm),
                            ..
                        } = &c.callee
                        else {
                            unreachable!()
                        };
                        let ty = cx.our_ty(inst.ty)?;
                        let a: Vec<V> = c
                            .args
                            .iter()
                            .map(|x| cx.val(*x))
                            .collect::<Result<_, _>>()?;
                        let op = match (mm.f, a.len()) {
                            (MathFn::FMin, 2) => Op::Bin(BinOp::FMin, a[0], a[1]),
                            (MathFn::FMax, 2) => Op::Bin(BinOp::FMax, a[0], a[1]),
                            (MathFn::Fma, 3) => Op::Fma(a[0], a[1], a[2]),
                            (MathFn::Fabs, 1) => Op::FAbs(a[0]),
                            _ => {
                                return Err(unsup(format!(
                                    "math call {mm:?} with {} arguments",
                                    a.len()
                                )))
                            }
                        };
                        LV::Val(cx.f.push(ty, op))
                    }
                    InstKind::Call(c) => {
                        let name = c
                            .callee
                            .func()
                            .and_then(|f| m.func(f))
                            .and_then(|f| m.symbols().get(f.name));
                        let name = name
                            .map(|n| String::from_utf8_lossy(n).into_owned())
                            .unwrap_or_else(|| "indirect call".into());
                        if let Some(lv) = fold_intrinsic(&mut cx, &name, &c.args, inst.ty)? {
                            return Ok(Some(lv));
                        }
                        return Err(unsup(format!("call to {name}")));
                    }
                    k => return Err(unsup(format!("instruction {:?}", k.opcode()))),
                }))
            })();
            match r {
                Ok(Some(mut lv)) => {
                    if cx.is_half(inst.ty) {
                        cx.half_vals.insert(Value::Inst(id));
                        if let (LV::Val(v), true) = (&lv, cx.f.stage != Stage::Kernel && rounds(m, &inst.kind)) {
                            let ty = cx.f.insts[*v as usize].ty;
                            lv = LV::Val(cx.f.push(ty, Op::Soft(Soft::RoundHalf, vec![*v])));
                        }
                    }
                    cx.vals.insert(Value::Inst(id), lv);
                }
                Ok(None) => {}
                Err(Error::Unsupported(s))
                    if collect.is_some() && !matches!(inst.kind, InstKind::Ret(_)) =>
                {
                    let texture = s.starts_with("texture form:");
                    collect.as_mut().unwrap().push(s);
                    // a refused texture call returning {colour, residency}: a placeholder colour member, the residency
                    // member left out (its use is refused by name below)
                    if let (true, Type::Struct { fields, .. }) = (texture, cx.ty(inst.ty).clone()) {
                        let ty = cx.our_ty(fields[0]).unwrap_or(Ty::scalar(Scalar::F32));
                        let u =
                            cx.f.push(ty, Op::Const(vec![None; ty.lanes.max(1) as usize]));
                        let mut a = vec![Some(LV::Val(u))];
                        a.resize(fields.len(), None);
                        cx.tex_structs.insert(Value::Inst(id));
                        cx.vals.insert(Value::Inst(id), LV::Agg(a));
                        continue;
                    }
                    let ty = cx.our_ty(inst.ty).unwrap_or(Ty::scalar(Scalar::F32));
                    let u =
                        cx.f.push(ty, Op::Const(vec![None; ty.lanes.max(1) as usize]));
                    cx.vals.insert(Value::Inst(id), LV::Val(u));
                }
                Err(Error::Unsupported(s)) => {
                    return Err(Error::Unsupported(format!("{s}: `{}`", text())))
                }
                Err(e) => return Err(e),
            }
            if matches!(inst.kind, InstKind::Ret(_)) {
                break 'walk;
            }
        }
        return Err(Error::Invalid("block without a terminator".into()));
    }
    Ok(cx.f)
}

/// The lanes of `v` if they fold to constants (function constants only: buffers and inputs never fold): the
/// function is scalarised and folded with the passes' own rules, so the rounding is the GPU type's.
fn const_lanes(f: &Func, v: V) -> Option<Vec<u32>> {
    let n = f.insts[v as usize].ty.lanes.max(1);
    let mut g = f.clone();
    for k in 0..n {
        let x = if n == 1 {
            v
        } else {
            g.push(Ty::scalar(f.insts[v as usize].ty.s), Op::Extract(v, k))
        };
        g.push(
            Ty::scalar(Scalar::I32),
            Op::Output {
                output: crate::ir::Output::Varying {
                    key: "__fold".into(),
                },
                comp: k,
                val: x,
            },
        );
    }
    let g = crate::passes::fold(&crate::passes::scalarise(&g).ok()?);
    let mut out = vec![None; n as usize];
    for i in &g.insts {
        if let Op::Output {
            output: crate::ir::Output::Varying { key },
            comp,
            val,
        } = &i.op
        {
            if key == "__fold" {
                if let Op::Const(c) = &g.insts[*val as usize].op {
                    out[*comp as usize] = c[0];
                }
            }
        }
    }
    out.into_iter().collect()
}

/// f32 bits rounded to the nearest f16 value (ties to even), back as f32 bits.
fn round_f16(b: u32) -> u32 {
    let x = f32::from_bits(b);
    if !x.is_finite() || x == 0.0 {
        return b;
    }
    let e = x.abs().log2().floor().max(-14.0);
    let q = 2f32.powi(e as i32 - 10);
    let r = (x / q).round_ties_even() * q;
    if r.abs() > 65504.0 {
        return f32::copysign(f32::INFINITY, x).to_bits();
    }
    r.to_bits()
}

/// Attribute location of the driver-supplied vertex mask (float4 per vertex, indexed like any attribute by the
/// vertex index): x = ((i & 1) == 0 ? 1 : 0), y = ((i & 2) == 0 ? 1 : 0), z = 1 - x, w = 1 - y. A vertex function
/// that reads it needs the draw side to bind that buffer (stride 16, entries for every index the draw uses).
pub const MASK_LOCATION: u32 = 30;

/// `c` = ((vertex_id [& 0xffff]) & K) ==/!= 0 with K = 1 or 2 -> (mask component of K, c is true when the bit is clear).
fn id_bit_test(f: &Func, c: V) -> Option<(u8, bool)> {
    let op = |v: V| &f.insts[v as usize].op;
    let konst = |v: V| match op(v) {
        Op::Const(l) if l.len() == 1 => l[0],
        _ => None,
    };
    let (p, a, b) = match op(c) {
        Op::Cmp(p @ (Cmp::IEq | Cmp::INe), a, b) => (*p, *a, *b),
        _ => return None,
    };
    let x = match (konst(a), konst(b)) {
        (None, Some(0)) => a,
        (Some(0), None) => b,
        _ => return None,
    };
    let and_k = |v: V| match op(v) {
        Op::Bin(BinOp::And, y, z) => match (konst(*y), konst(*z)) {
            (None, Some(k)) => Some((*y, k)),
            (Some(k), None) => Some((*z, k)),
            _ => None,
        },
        _ => None,
    };
    let (mut y, k) = and_k(x)?;
    if let Some((z, 0xffff)) = and_k(y) {
        y = z;
    }
    if !matches!(op(y), Op::Input { input: Input::Builtin(n), .. } if n == "vertex_id") {
        return None;
    }
    let comp = match k {
        1 => 0,
        2 => 1,
        _ => return None,
    };
    Some((comp, p == Cmp::IEq))
}

/// select(c, t, f) = t * m + f * (1 - m), m = 1 where c holds (from the vertex mask attribute). Only for a select
/// with nnan, ninf and nsz: its own flags make an inf/NaN arm poison and the sign of a zero insignificant, so the
/// product of the unchosen arm with 0 and the zero sign of the sum are allowed.
fn mask_select(fun: &mut Func, comp: u8, bit_clear: bool, t: V, f: V) -> V {
    let st = Ty::scalar(Scalar::F32);
    let (mt, mf) = if bit_clear { (comp, comp + 2) } else { (comp + 2, comp) };
    let attr = |fun: &mut Func, k: u8| {
        fun.push(st, Op::Input { input: Input::VertexAttr { location: MASK_LOCATION }, comp: k })
    };
    let (m, n) = (attr(fun, mt), attr(fun, mf));
    let fb = fun.push(st, Op::Bin(BinOp::FMul, f, n));
    fun.push(st, Op::Fma(t, m, fb))
}

/// The vertex mask attribute for vertex index `i` (the id the fetch uses: firstVertex + i, or index + vertexOffset).
pub fn vertex_mask(i: u32) -> [f32; 4] {
    let x = if i & 1 == 0 { 1.0 } else { 0.0 };
    let y = if i & 2 == 0 { 1.0 } else { 0.0 };
    [x, y, 1.0 - x, 1.0 - y]
}

/// Lanes of `x` that may depend on an undefined value (a source undef/poison or a census placeholder). Lane-aware
/// through extract/insert/shuffle and lane-wise ops, so a defined lane taken out of a partly undefined vector
/// (e.g. `insertelement undef, x, 0` then lane 0) is not counted as undefined.
fn undef_lanes(f: &Func, x: V) -> u64 {
    undef_lanes_m(f, x, &mut HashMap::new())
}

fn undef_lanes_m(f: &Func, x: V, memo: &mut HashMap<V, u64>) -> u64 {
    if let Some(&m) = memo.get(&x) {
        return m;
    }
    let inst = &f.insts[x as usize];
    let n = inst.ty.lanes.clamp(1, 64) as u32;
    let all = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
    let lane = |m: u64, i: u32| (m >> i) & 1;
    let m = match &inst.op {
        Op::Const(k) => k
            .iter()
            .enumerate()
            .filter(|(i, l)| l.is_none() && *i < 64)
            .fold(0, |a, (i, _)| a | 1 << i),
        Op::Input { .. } => 0,
        Op::Extract(a, i) => {
            if lane(undef_lanes_m(f, *a, memo), *i as u32) != 0 { all } else { 0 }
        }
        Op::Insert(a, b, i) => {
            let ma = undef_lanes_m(f, *a, memo) & !(1u64 << *i);
            ma | (undef_lanes_m(f, *b, memo) & 1) << *i
        }
        Op::Shuffle(a, b, mask) => {
            let na = f.ty(*a).lanes.max(1) as u8;
            let (ma, mb) = (undef_lanes_m(f, *a, memo), undef_lanes_m(f, *b, memo));
            mask.iter().enumerate().take(64).fold(0, |acc, (i, s)| {
                let u = match s {
                    None => 1,
                    Some(s) if *s < na => lane(ma, *s as u32),
                    Some(s) => lane(mb, (*s - na) as u32),
                };
                acc | u << i
            })
        }
        Op::Bin(..) | Op::Fma(..) | Op::FNeg(_) | Op::FAbs(_) | Op::Cmp(..) | Op::Select(..) | Op::Cast(..) => {
            // lane-wise: a scalar operand feeds every lane; a vector operand of the same width feeds lane i
            inst.op.operands().iter().fold(0, |acc, &o| {
                let mo = undef_lanes_m(f, o, memo);
                let no = f.ty(o).lanes.max(1) as u32;
                acc | if mo == 0 {
                    0
                } else if no == n {
                    mo
                } else {
                    all
                }
            })
        }
        _ => {
            if inst.op.operands().iter().any(|&o| undef_lanes_m(f, o, memo) != 0) { all } else { 0 }
        }
    };
    memo.insert(x, m);
    m
}

#[cfg(test)]
mod mask_tests {
    use super::*;
    use crate::interp;

    // select((id [& 0xffff] & K) ==/!= 0, t, f) and its mask form agree for ids 0..7 and around 0xffff, with arms
    // +-0, large finite and ordinary values (zero sign ignored: nsz).
    #[test]
    fn mask_select_equals_select() {
        let arms = [0.0f32, -0.0, 3.0e38, -3.0e38, 1.5, -0.25];
        for k in [1u32, 2] {
            for (p, masked) in [(Cmp::IEq, false), (Cmp::INe, true)] {
                for &a in &arms {
                    for &b in &arms {
                        let st = Ty::scalar(Scalar::F32);
                        let it = Ty::scalar(Scalar::I32);
                        let mut f = Func { name: "t".into(), stage: Stage::Vertex, insts: vec![] };
                        let id = f.push(it, Op::Input { input: Input::Builtin("vertex_id".into()), comp: 0 });
                        let mut x = id;
                        if masked {
                            let m = f.push(it, Op::Const(vec![Some(0xffff)]));
                            x = f.push(it, Op::Bin(BinOp::And, id, m));
                        }
                        let kk = f.push(it, Op::Const(vec![Some(k)]));
                        let z = f.push(it, Op::Const(vec![Some(0)]));
                        let y = f.push(it, Op::Bin(BinOp::And, x, kk));
                        let c = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(p, y, z));
                        let ta = f.push(st, Op::Const(vec![Some(a.to_bits())]));
                        let tb = f.push(st, Op::Const(vec![Some(b.to_bits())]));
                        let (comp, clear) = id_bit_test(&f, c).expect("pattern");
                        let mut g = f.clone();
                        let r1 = f.push(st, Op::Select(c, ta, tb));
                        let r2 = mask_select(&mut g, comp, clear, ta, tb);
                        for (fun, r) in [(&mut f, r1), (&mut g, r2)] {
                            fun.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: 0, val: r });
                        }
                        for i in (0u32..8).chain(0xfffc..0x10004) {
                            let mut env = interp::Env::default();
                            env.set(Input::Builtin("vertex_id".into()), &[i]);
                            env.set(Input::VertexAttr { location: MASK_LOCATION }, &vertex_mask(i).map(f32::to_bits));
                            let (u, v) = (interp::run(&f, &env, None).unwrap(), interp::run(&g, &env, None).unwrap());
                            let (u, v) = (format!("{u:?}"), format!("{v:?}"));
                            let norm = |s: &str| s.replace(&format!("{}", (-0.0f32).to_bits()), &format!("{}", 0u32));
                            assert_eq!(norm(&u), norm(&v), "k {k} {p:?} a {a} b {b} id {i}");
                        }
                    }
                }
            }
        }
    }
}

/// Whether an instruction whose result is a half rounds it: every one but those that hand on a half as it is, or one of their operands.
fn rounds(m: &Module, k: &InstKind) -> bool {
    match k {
        InstKind::BinOp { .. } | InstKind::Cast { .. } | InstKind::ExtractValue { .. } => true,
        InstKind::Call(c) => {
            let name = c.callee.func().and_then(|f| m.func(f)).and_then(|f| m.symbols().get(f.name)).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
            !["fabs", "fmin", "fmax", "clamp", "saturate"].iter().any(|x| name.contains(x))
        }
        _ => false,
    }
}

/// Intrinsics lowered exactly or folded when their operands are function constants (INTR-NOTES): `any` / `all`
/// (an or / and of the lanes, exact for any operand), `sqrt` / `fast_sqrt` and `fwidth` of constants (fwidth of a
/// constant is 0), `fmax` / `fmin` on half (exact: the result is one of the operands). None: not handled here.
fn fold_intrinsic(
    cx: &mut Cx,
    name: &str,
    args: &[Value],
    ty: TypeId,
) -> Result<Option<LV>, Error> {
    let base = name.split('.').take(2).collect::<Vec<_>>().join(".");
    let half = cx.is_half(ty);
    let rty = cx.our_ty(ty)?;
    let konst = |cx: &mut Cx, b: Vec<u32>| -> LV {
        LV::Val(cx.f.push(rty, Op::Const(b.into_iter().map(Some).collect())))
    };
    match base.as_str() {
        "air.any" | "air.all" => {
            let v = cx.val(args[0])?;
            let n = cx.f.insts[v as usize].ty.lanes.max(1);
            let bt = Ty::scalar(Scalar::Bool);
            let op = if base == "air.any" {
                BinOp::Or
            } else {
                BinOp::And
            };
            let mut acc = if n == 1 {
                v
            } else {
                cx.f.push(bt, Op::Extract(v, 0))
            };
            for k in 1..n {
                let x = cx.f.push(bt, Op::Extract(v, k));
                acc = cx.f.push(bt, Op::Bin(op, acc, x));
            }
            Ok(Some(LV::Val(acc)))
        }
        // dot(a, b) = a0*b0, then fma(ai, bi, t) for i = 1.. in lane order: the vendor's vertex order (matrix rows
        // M1, k06/k07 dot4/dot3: mul c = 0, then fma c = 1..3). Each step rounds once (f32).
        // Fragment: mul of lane 1, fma lane 0, then fma lanes 2, 3 (b22: dot3 starts at lane 1, then x, then z;
        // capintr2 s_dotord PASS: lane 2 is added after lanes 0 and 1; capintr i_dot: dot2/dot3/dot4 are prefixes of
        // one chain, so lane 3 comes last). Half dot is refused (its f16 rounding is not matched).
        "air.dot" | "air.fast_dot" if !half => {
            let a = cx.val(args[0])?;
            let b = cx.val(args[1])?;
            let n = cx.f.insts[a as usize].ty.lanes.max(1);
            let st = Ty::scalar(Scalar::F32);
            let lane = |cx: &mut Cx, v: V, k: u8| if n == 1 { v } else { cx.f.push(st, Op::Extract(v, k)) };
            let order: Vec<u8> = if cx.f.stage != Stage::Vertex && n >= 2 {
                [1u8, 0].into_iter().chain(2..n).collect()
            } else {
                (0..n).collect()
            };
            let (a0, b0) = (lane(cx, a, order[0]), lane(cx, b, order[0]));
            let mut acc = cx.f.push(st, Op::Bin(BinOp::FMul, a0, b0));
            for &k in &order[1..] {
                let (ak, bk) = (lane(cx, a, k), lane(cx, b, k));
                acc = cx.f.push(st, Op::Fma(ak, bk, acc));
            }
            Ok(Some(LV::Val(acc)))
        }
        "air.sqrt" | "air.fast_sqrt" => {
            let v = cx.val(args[0])?;
            let Some(l) = const_lanes(&cx.f, v) else {
                return Ok(Some(LV::Val(cx.f.push(rty, Op::Soft(Soft::Sqrt, vec![v])))));
            };
            let r: Vec<u32> = l
                .iter()
                .map(|&b| {
                    let y = f32::from_bits(b).sqrt().to_bits();
                    if half {
                        round_f16(y)
                    } else {
                        y
                    }
                })
                .collect();
            Ok(Some(konst(cx, r)))
        }
        "air.fwidth" => {
            let v = cx.val(args[0])?;
            if const_lanes(&cx.f, v).is_none() {
                return Ok(Some(LV::Val(cx.f.push(rty, Op::Soft(Soft::Fwidth, vec![v])))));
            }
            let n = rty.lanes.max(1) as usize;
            Ok(Some(konst(cx, vec![0; n])))
        }
        "air.rsqrt" | "air.fast_rsqrt" | "air.dfdx" | "air.dfdy" => {
            let v = cx.val(args[0])?;
            let what = match base.as_str() { "air.dfdx" => Soft::Dfdx, "air.dfdy" => Soft::Dfdy, _ => Soft::RSqrt };
            Ok(Some(LV::Val(cx.f.push(rty, Op::Soft(what, vec![v])))))
        }
        "air.dot" | "air.fast_dot" => {
            let (a, b) = (cx.val(args[0])?, cx.val(args[1])?);
            let n = cx.f.insts[a as usize].ty.lanes.max(1);
            let mut l = vec![];
            for v in [a, b] {
                for k in 0..n {
                    l.push(if n == 1 { v } else { cx.f.push(rty, Op::Extract(v, k)) });
                }
            }
            Ok(Some(LV::Val(cx.f.push(rty, Op::Soft(Soft::DotHalf, l)))))
        }
        // clamp = max then min (INTR-NOTES 7: the measured max group then min group); saturate = clamp(x, 0, 1).
        // NaN: the IR's fmax gives the other operand, so a NaN input gives lo (0 for saturate); the GPU's NaN
        // behaviour for these groups is NOT measured.
        "air.saturate" | "air.fast_saturate" | "air.clamp" | "air.fast_clamp" => {
            let x = cx.val(args[0])?;
            let lanes = rty.lanes.max(1) as usize;
            let (lo, hi) = if base.ends_with("saturate") {
                let z = cx.f.push(rty, Op::Const(vec![Some(0); lanes]));
                let o = cx.f.push(rty, Op::Const(vec![Some(1f32.to_bits()); lanes]));
                (z, o)
            } else {
                if args.len() != 3 {
                    return Err(unsup(format!("call to {name}: {} arguments", args.len())));
                }
                (cx.val(args[1])?, cx.val(args[2])?)
            };
            let m = cx.f.push(rty, Op::Bin(BinOp::FMax, x, lo));
            Ok(Some(LV::Val(cx.f.push(rty, Op::Bin(BinOp::FMin, m, hi)))))
        }
        // mix(a, b, t) = fma(t, b - a, a): the measured fsub (add with negate, backend FSub) and fma groups
        // (ISA-FRAG-NOTES 3.3 fit 52/52; FLOW-NOTES 4.2 shows the vendor's compute mix as sub then fma-like).
        // Half: computed as f32 like air.fma on half (same last-bit caveat).
        "air.mix" | "air.fast_mix" if args.len() == 3 => {
            let (a, b, t) = (cx.val(args[0])?, cx.val(args[1])?, cx.val(args[2])?);
            let mut d = cx.f.push(rty, Op::Bin(BinOp::FSub, b, a));
            if half && cx.f.stage != Stage::Kernel {
                d = cx.f.push(rty, Op::Soft(Soft::RoundHalf, vec![d]));
            }
            Ok(Some(LV::Val(cx.f.push(rty, Op::Fma(t, d, a)))))
        }
        // llvm.fmuladd may be fused or not: the measured fma group (one rounding), as `a*b+c` contracts on this GPU
        // (ISA-ALU-NOTES: fmac = fma, identical words).
        "llvm.fmuladd" if args.len() == 3 => {
            let (a, b, c) = (cx.val(args[0])?, cx.val(args[1])?, cx.val(args[2])?);
            Ok(Some(LV::Val(cx.f.push(rty, Op::Fma(a, b, c)))))
        }
        "air.fmax" | "air.fmin" | "air.fast_fmax" | "air.fast_fmin" if half && args.len() == 2 => {
            let (a, b) = (cx.val(args[0])?, cx.val(args[1])?);
            let op = if base.ends_with("max") {
                BinOp::FMax
            } else {
                BinOp::FMin
            };
            Ok(Some(LV::Val(cx.f.push(rty, Op::Bin(op, a, b)))))
        }
        _ => Ok(None),
    }
}

fn const_index(m: &Module, v: Value) -> Option<u8> {
    match v {
        Value::Const(c) => match m.consts().get(c)?.value {
            Const::Int(k) => u8::try_from(k).ok(),
            _ => None,
        },
        _ => None,
    }
}

/// IEEE half bits -> f32 bits (exact).
fn half_to_f32_bits(h: u16) -> u32 {
    let (s, e, m) = (
        (h >> 15) as u32,
        ((h >> 10) & 0x1f) as u32,
        (h & 0x3ff) as u32,
    );
    let mag = match (e, m) {
        (0, 0) => 0,
        (0, _) => (m as f32 * 2f32.powi(-24)).to_bits(),
        (31, 0) => 0x7f80_0000,
        (31, _) => 0x7fc0_0000 | m << 13,
        _ => (e + 112) << 23 | m << 13,
    };
    s << 31 | mag
}

/// Largest number of instructions in the arms of one if-converted branch (both arms always run).
pub const IF_LIMIT: usize = 96;

/// Whether a load may run though its arm is not taken: in a fragment function only, and at a constant offset of a parameter only. Such a word is read by the
/// CPU for the draw's constant block, which refuses a buffer too short for it; any other load is the GPU's own and could leave its buffer.
fn hoistable(m: &Module, body: &metal2vulkan_air::ir::Body, stage: Stage, k: &metal2vulkan_air::ir::InstKind) -> bool {
    use metal2vulkan_air::ir::InstKind;
    let InstKind::Load { ptr, volatile: false, atomic: None, .. } = k else { return false };
    let mut p = *ptr;
    while let Value::Inst(id) = p {
        match body.insts.iter().find(|(i, _)| *i == id).map(|x| &x.1.kind) {
            Some(InstKind::Gep { base, indices, .. }) if indices.iter().all(|i| matches!(i, Value::Const(c) if matches!(m.consts().get(*c).map(|c| &c.value), Some(Const::Int(_) | Const::Null)))) => p = *base,
            _ => return false,
        }
    }
    stage == Stage::Fragment && matches!(p, Value::Arg(_))
}

fn pure_inst(k: &metal2vulkan_air::ir::InstKind) -> bool {
    use metal2vulkan_air::intrinsics::AirIntrinsic as A;
    use metal2vulkan_air::ir::{BinOp as ABin, Callee, InstKind};
    match k {
        InstKind::BinOp {
            op: ABin::UDiv | ABin::SDiv | ABin::URem | ABin::SRem,
            ..
        } => false,
        InstKind::BinOp { .. }
        | InstKind::FNeg { .. }
        | InstKind::Cast { .. }
        | InstKind::ICmp { .. }
        | InstKind::FCmp { .. }
        | InstKind::Select { .. }
        | InstKind::Freeze(_)
        | InstKind::ExtractElement { .. }
        | InstKind::InsertElement { .. }
        | InstKind::ShuffleVector { .. }
        | InstKind::Phi { .. }
        | InstKind::Gep { .. }
        | InstKind::Br { .. }
        | InstKind::CondBr { .. } => true,
        InstKind::Call(c) => matches!(
            &c.callee,
            Callee::Air {
                op: A::Math(_) | A::Convert(_) | A::Pack(_) | A::BoolReduce(_) | A::Derivative(_),
                ..
            }
        ),
        _ => false,
    }
}

/// A branch from `cur` on a computed condition that can become selects exactly: the blocks between the branch and
/// its join (arms of any number of blocks, nested branches included, converted inside out by the walk) only compute
/// (no memory access but the loads of [`hoistable`], no call but pure math/convert/pack/bool-reduce intrinsics, no integer division), hold at most
/// IF_LIMIT instructions, have no loop and leave only through the join. Returns the join, or None (refused as before).
fn if_region(
    m: &Module,
    stage: Stage,
    body: &metal2vulkan_air::ir::Body,
    cur: metal2vulkan_air::ir::BlockId,
    t: metal2vulkan_air::ir::BlockId,
    f: metal2vulkan_air::ir::BlockId,
) -> Result<metal2vulkan_air::ir::BlockId, &'static str> {
    use metal2vulkan_air::ir::{BlockId, InstKind};
    let succ = |b: BlockId| -> Vec<BlockId> {
        let Some(blk) = body.blocks.get(b) else {
            return vec![];
        };
        match body
            .insts
            .iter()
            .filter(|(id, _)| *id >= blk.start && *id < blk.end)
            .last()
            .map(|x| &x.1.kind)
        {
            Some(InstKind::Br { dest, .. }) => vec![*dest],
            Some(InstKind::CondBr { t, f, .. }) => vec![*t, *f],
            _ => vec![],
        }
    };
    // blocks reachable from b, in breadth-first order
    let reach = |b: BlockId| -> Vec<BlockId> {
        let (mut out, mut q) = (vec![b], std::collections::VecDeque::from([b]));
        while let Some(x) = q.pop_front() {
            for y in succ(x) {
                if !out.contains(&y) && out.len() < 512 {
                    out.push(y);
                    q.push_back(y);
                }
            }
        }
        out
    };
    let (rt, rf) = (reach(t), reach(f));
    if rt.contains(&cur) || rf.contains(&cur) {
        return Err("cyclic");
    }
    // the join: the first block reachable from both arms that every path of the region reaches
    let join = *rt.iter().find(|b| rf.contains(b)).ok_or("no join")?;
    // the region: blocks reachable from either arm without passing the join
    let mut region: Vec<BlockId> = vec![];
    let mut q: Vec<BlockId> = [t, f].into_iter().filter(|b| *b != join).collect();
    while let Some(x) = q.pop() {
        if region.contains(&x) {
            continue;
        }
        region.push(x);
        let s = succ(x);
        if s.is_empty() {
            return Err("arm leaving other than through the join (return, switch, unreachable)");
        }
        q.extend(s.into_iter().filter(|y| *y != join));
    }
    if region.contains(&join) || region.len() > 64 {
        return Err("no single join");
    }
    let mut n = 0;
    for b in &region {
        let blk = body.blocks.get(*b).ok_or("missing block")?;
        for (_, inst) in body
            .insts
            .iter()
            .filter(|(id, _)| *id >= blk.start && *id < blk.end)
        {
            if !pure_inst(&inst.kind) && !hoistable(m, body, stage, &inst.kind) {
                return Err(impure_kind(&inst.kind));
            }
            n += 1;
        }
    }
    if n <= IF_LIMIT {
        Ok(join)
    } else {
        Err("arms over the instruction limit")
    }
}

fn impure_kind(k: &metal2vulkan_air::ir::InstKind) -> &'static str {
    use metal2vulkan_air::intrinsics::AirIntrinsic as A;
    use metal2vulkan_air::ir::{Callee, InstKind};
    match k {
        InstKind::Call(c) => match &c.callee {
            Callee::Air {
                op: A::Texture(_), ..
            } => "arm with a texture sample",
            Callee::Air {
                op: A::Fragment(_), ..
            } => "arm with discard",
            Callee::Air {
                op: A::Derivative(_),
                ..
            } => "arm with a derivative",
            _ => "arm with another call",
        },
        InstKind::Load { .. }
        | InstKind::Store { .. }
        | InstKind::Gep { .. }
        | InstKind::Alloca { .. } => "arm with memory access",
        InstKind::BinOp { .. } => "arm with integer division",
        _ => "arm with another instruction",
    }
}

/// An edge into an if-converted join: the block it comes from, or an inner branch sharing the join (its condition
/// and its two arms).
#[derive(Clone, Debug)]
enum Arm {
    Blk(metal2vulkan_air::ir::BlockId),
    Node(V, Box<Arm>, Box<Arm>),
}

#[cfg(test)]
mod undef_tests {
    use super::*;

    // a branch condition from the defined lane of a partly undefined vector is not "refused above"; an undefined
    // lane, a census placeholder, and anything combining them still are.
    #[test]
    fn undef_lanes_follow_lanes() {
        let mut f = Func { name: "t".into(), stage: Stage::Fragment, insts: vec![] };
        let (s, v2) = (Ty::scalar(Scalar::F32), Ty { s: Scalar::F32, lanes: 2 });
        let x = f.push(s, Op::Input { input: Input::VertexAttr { location: 0 }, comp: 0 });
        let u = f.push(v2, Op::Const(vec![None, None]));
        let ins = f.push(v2, Op::Insert(u, x, 0));
        let l0 = f.push(s, Op::Extract(ins, 0));
        let l1 = f.push(s, Op::Extract(ins, 1));
        let sh = f.push(v2, Op::Shuffle(ins, ins, vec![Some(0), Some(2)]));
        let sh1 = f.push(v2, Op::Shuffle(ins, ins, vec![Some(0), Some(1)]));
        let c0 = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(Cmp::IEq, l0, x));
        let c1 = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(Cmp::IEq, l1, x));
        let add = f.push(v2, Op::Bin(BinOp::FAdd, sh1, sh));
        assert_eq!(undef_lanes(&f, ins), 0b10);
        assert_eq!(undef_lanes(&f, c0), 0);
        assert_eq!(undef_lanes(&f, c1), 1);
        assert_eq!(undef_lanes(&f, sh), 0);
        assert_eq!(undef_lanes(&f, add), 0b10);
        let p = f.push(s, Op::Const(vec![None]));
        let c2 = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(Cmp::IEq, p, x));
        assert_eq!(undef_lanes(&f, c2), 1);
    }
}
