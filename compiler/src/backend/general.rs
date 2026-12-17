//! General back end core: proven-group catalogue, legaliser, register allocation and scheduling for the USC.
//!
//! One entry point, [`compile`]: optimised scalar IR + a [`Target`] -> the groups (words, form, proof of each), the
//! literals the driver must place in shared registers, and the notes on every rewrite. It only ever emits encodings
//! of `catalogue::catalogue()`; anything else is refused by name (`Error::Unsupported("backend: ...")`).
//!
//! Scheduling never relies on result forwarding between groups (TARGET4-NOTES 8.1: forwarding = bits 8/18 on the
//! writer and 34-36 on the reader; an isolated group never uses it). Per stage:
//! - Fragment: one f32 temporary. It is read only by the group right after its writer, by fma C or by the abs move,
//!   exactly as captured (b21, b22). Whether that temporary is a register or a forwarding path is not settled
//!   (ISA-FRAG-NOTES 3.5 uses bits 3/5/8 and 2/36, not the vertex forwarding bits); the schedule never needs more.
//! - Vertex: each computed output component is ONE group (operands: attribute, shared, table constant) into temp
//!   t0/t1, read by its output group. A group reading another group's result exists only as forwarding: refused.
//! - Kernel: registers t, R1-R8; at least one group between a register write and its read, and bit 45 on every
//!   arithmetic group (ALUOWN p04 ran this way); spacers are inserted when no independent group can fill the gap.

#[path = "catalogue.rs"]
pub mod catalogue;
#[path = "kernel.rs"]
pub mod kernel;
#[path = "legal.rs"]
pub mod legal;
#[path = "sim.rs"]
pub mod sim;

use crate::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage as IrStage, V};
use crate::Error;
use catalogue::{encode, Dst, Form, Kind, Op as GOp, Proof, Regs, Stage};
use legal::{pick, pow2, Opd};
use std::collections::BTreeMap;

pub(crate) fn refuse(s: impl Into<String>) -> Error {
    Error::Unsupported(format!("backend: {}", s.into()))
}

/// What the program runs in and where its inputs are.
#[derive(Clone, Debug)]
pub enum Target {
    /// Per-draw fragment program: float k of the uniform vec4 (binding 0) in shared register `ao + k`; literals go
    /// to `literal_base..=7`; at most `max_words` words (rawtri: 15; grown slot: 64, growth not run).
    Fragment {
        ao: u8,
        literal_base: u8,
        max_words: usize,
    },
    /// Vertex ALU groups: (location, component) -> attribute register; uniform float k (binding 0) in shared register
    /// `uniform_base + k`; literals from `literal_base`. The output groups and program frame are vertex.rs's.
    Vertex {
        attrs: Vec<((u32, u8), u8)>,
        uniform_base: u8,
        literal_base: u8,
    },
    /// Integer groups inside the batch 3 shell: the word at byte 4k of binding 0 is in R(k+1) (k < 8); a store to
    /// byte offset o of binding 0 must leave its value in the register given here (0 = t, n = Rn).
    Kernel { outputs: Vec<(u32, u8)> },
}

/// One emitted group.
#[derive(Clone, Debug)]
pub struct Group {
    pub form: &'static Form,
    pub regs: Regs,
    pub dst: u8,
    pub words: Vec<u32>,
}

/// Where a vertex output component comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum VertexOut {
    /// Read temp t (output group bits 16-17 = t + 1, T1) right after the group that wrote it.
    /// Read register `reg` of output temp file `t` (output group bits 16-17 = t + 1, source field = reg) right after `group`.
    Temp { group: usize, t: u8, reg: u8 },
    /// A plain move (vertex.rs): attribute or shared register.
    Move(Kind, u8),
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub groups: Vec<Group>,
    /// (shared register, f32/u32 bits) the driver must DMA.
    pub literals: Vec<(u8, u32)>,
    /// Vertex: (output, component) -> source.
    pub vertex_outputs: Vec<((Output, u8), VertexOut)>,
    /// One line per legaliser rewrite.
    pub notes: Vec<String>,
}

impl Program {
    pub fn words(&self) -> Vec<u32> {
        self.groups
            .iter()
            .flat_map(|g| g.words.iter().copied())
            .collect()
    }
    /// The weakest proof among the emitted groups.
    pub fn weakest(&self) -> Option<Proof> {
        self.groups.iter().map(|g| g.form.proof).min()
    }
}

/// Compile an optimised scalar function for `t`.
pub fn compile(f: &Func, t: &Target) -> Result<Program, Error> {
    if !f.is_scalar() {
        return Err(Error::Invalid(
            "backend: needs scalar IR (passes::optimise)".into(),
        ));
    }
    match (t, f.stage) {
        (Target::Fragment { .. }, IrStage::Fragment) => Fx::new(f, t).fragment(),
        (Target::Vertex { .. }, IrStage::Vertex) => Fx::new(f, t).vertex(),
        (Target::Kernel { outputs }, IrStage::Kernel) => kernel::compile(f, outputs),
        _ => Err(Error::Invalid(format!(
            "backend: target {t:?} for a {:?} function",
            f.stage
        ))),
    }
}

pub(crate) fn emit(form: &'static Form, regs: Regs, dst: u8) -> Result<Group, Error> {
    let words = encode(form, regs, dst).ok_or_else(|| {
        Error::Encode(format!(
            "backend: {} cannot hold {regs:?} -> {dst}",
            form.id
        ))
    })?;
    Ok(Group {
        form,
        regs,
        dst,
        words,
    })
}

/// A float operation after normalisation: op and operands (semantic order) with negate flags.
#[derive(Clone, Debug)]
struct Norm {
    op: GOp,
    srcs: Vec<(V, bool)>,
}

struct Fx<'a> {
    f: &'a Func,
    t: &'a Target,
    uses: Vec<usize>,
    p: Program,
    binding: Option<u32>,
}

impl<'a> Fx<'a> {
    fn new(f: &'a Func, t: &'a Target) -> Self {
        let mut uses = vec![0; f.insts.len()];
        for i in &f.insts {
            for o in i.op.operands() {
                uses[o as usize] += 1;
            }
        }
        Fx {
            f,
            t,
            uses,
            p: Program::default(),
            binding: None,
        }
    }
    fn op(&self, v: V) -> &Op {
        &self.f.insts[v as usize].op
    }
    fn stage(&self) -> Stage {
        match self.t {
            Target::Fragment { .. } => Stage::Fragment,
            Target::Vertex { .. } => Stage::Vertex,
            Target::Kernel { .. } => Stage::Kernel,
        }
    }

    /// A leaf operand (no group computes it): register or constant, with the negates folded in.
    fn leaf(&mut self, v: V) -> Result<Option<(Opd, bool)>, Error> {
        Ok(Some(match self.op(v).clone() {
            Op::FNeg(x) => match self.leaf(x)? {
                Some((o, n)) => (o, !n),
                None => return Ok(None),
            },
            Op::Const(c) => {
                if self.f.insts[v as usize].ty.s != Scalar::F32 {
                    return Err(refuse("integer constant in a float program"));
                }
                (Opd::K(c[0].ok_or_else(|| refuse("undef constant"))?), false)
            }
            Op::LoadBuf { binding, offset } => {
                if self.f.insts[v as usize].ty.s != Scalar::F32 {
                    return Err(refuse("uniform load that is not f32"));
                }
                if *self.binding.get_or_insert(binding) != binding {
                    return Err(refuse("more than one uniform buffer (one DMA is known)"));
                }
                let Op::Const(o) = self.op(offset) else {
                    return Err(refuse("uniform load at a computed offset"));
                };
                let o = o[0].ok_or_else(|| refuse("undef offset"))?;
                let k = (o / 4) as u8;
                if o % 4 != 0 {
                    return Err(refuse("unaligned uniform load"));
                }
                match *self.t {
                    Target::Fragment { ao, .. } if k < 4 => (Opd::Reg(Kind::Shared, ao + k), false),
                    Target::Fragment { .. } => {
                        return Err(refuse(format!(
                            "uniform float {k}: only the first vec4 is DMA'd"
                        )))
                    }
                    Target::Vertex { uniform_base, .. } => {
                        (Opd::Reg(Kind::Shared, uniform_base + k), false)
                    }
                    _ => unreachable!(),
                }
            }
            Op::Input {
                input: Input::VertexAttr { location },
                comp,
            } => {
                let Target::Vertex { attrs, .. } = self.t else {
                    return Err(refuse("vertex attribute outside a vertex program"));
                };
                let r = attrs
                    .iter()
                    .find(|(k, _)| *k == (location, comp))
                    .ok_or_else(|| {
                        refuse(format!(
                            "attribute {location}.{comp} has no register in the target"
                        ))
                    })?;
                (Opd::Reg(Kind::Attr, r.1), false)
            }
            Op::Input { input, .. } => {
                return Err(refuse(format!("input {input:?}: no proven group reads it")))
            }
            _ => return Ok(None),
        }))
    }

    /// Normalise `v` to (op, operands): fsub -> add with negate; fmul(x, +-2^n) + y -> fma (legaliser, see legal.rs).
    fn norm(&mut self, v: V) -> Result<Norm, Error> {
        let n = |op, s: Vec<(V, bool)>| Ok(Norm { op, srcs: s });
        match self.op(v).clone() {
            Op::Bin(BinOp::FMul, x, y) => n(GOp::FMul, vec![(x, false), (y, false)]),
            Op::Bin(o @ (BinOp::FAdd | BinOp::FSub), x, y) => {
                let neg_y = o == BinOp::FSub;
                // contraction only when it is exact for EVERY input (no fast-math flags in the IR): k = +-2^n with
                // |k| <= 1 (x*k never overflows and is exact unless subnormal) and the addend a constant |c| >= 2^-100:
                // a subnormal product is then below 1/8 ulp of c, so fused and unfused both give c; otherwise the
                // product is exact and one rounding equals two. (Overflow with |k| > 1 and a small addend are not exact.)
                let big_const = |w: V| match self.op(w) {
                    Op::Const(c) => c[0].is_some_and(|b| {
                        let f = f32::from_bits(b).abs();
                        f.is_finite() && f >= 2f32.powi(-100)
                    }),
                    _ => false,
                };
                for (m, other, neg_m, neg_o) in [(x, y, false, neg_y), (y, x, neg_y, false)] {
                    if let Op::Bin(BinOp::FMul, p, q) = *self.op(m) {
                        if self.uses[m as usize] != 1 {
                            continue;
                        }
                        let k = |w: V| match self.op(w) {
                            Op::Const(c) => c[0].filter(|&b| pow2(b) && f32::from_bits(b).abs() <= 1.0),
                            _ => None,
                        };
                        if (k(p).is_some() || k(q).is_some()) && big_const(other) {
                            self.p.notes.push(format!(
                                "v{v}: fmul by +-2^n (|k| <= 1) then fadd of a constant >= 2^-100 -> fma (exact for every input)"
                            ));
                            return n(GOp::FFma, vec![(p, neg_m), (q, false), (other, neg_o)]);
                        }
                    }
                }
                if neg_y {
                    self.p.notes.push(format!(
                        "v{v}: fsub -> fadd with the negate bit of the subtrahend (exact)"
                    ));
                }
                n(GOp::FAdd, vec![(x, false), (y, neg_y)])
            }
            Op::Bin(BinOp::FMin, x, y) => n(GOp::FMin, vec![(x, false), (y, false)]),
            Op::Bin(BinOp::FMax, x, y) => n(GOp::FMax, vec![(x, false), (y, false)]),
            Op::Fma(x, y, z) => n(GOp::FFma, vec![(x, false), (y, false), (z, false)]),
            Op::FNeg(_) => Err(refuse("lone negate: never captured as a group")),
            other => Err(refuse(format!("{other:?}: no proven group"))),
        }
    }

    /// Resolve operands: leaves to registers/constants (legalising constants), computed values to `Opd::V`.
    fn operands(&mut self, n: &Norm) -> Result<Vec<(Opd, bool)>, Error> {
        let mut out = vec![];
        for &(v, neg) in &n.srcs {
            out.push(match self.leaf(v)? {
                Some((o, n2)) => (o, neg ^ n2),
                None => (Opd::V(v), neg),
            });
        }
        Ok(out)
    }

    fn literal(&mut self, bits: u32) -> Result<u8, Error> {
        if let Some(r) = self.p.literals.iter().find(|l| l.1 == bits) {
            return Ok(r.0);
        }
        let (base, max) = match *self.t {
            Target::Fragment { literal_base, .. } => (literal_base, 7),
            Target::Vertex { literal_base, .. } => (literal_base, 31),
            _ => unreachable!(),
        };
        let r = base + self.p.literals.len() as u8;
        if r > max {
            return Err(refuse(format!(
                "literal {}: no shared register left (S{base}-S{max})",
                f32::from_bits(bits)
            )));
        }
        self.p.literals.push((r, bits));
        Ok(r)
    }

    /// Pick a form, legalising constants: as is, then a negative constant as |k| with a negate, then constants
    /// moved to shared literal registers.
    fn select(
        &mut self,
        v: V,
        op: GOp,
        srcs: Vec<(Opd, bool)>,
        dst: Dst,
    ) -> Result<legal::Pick, Error> {
        let st = self.stage();
        if let Some(p) = pick(st, op, &srcs, dst) {
            return Ok(p);
        }
        let flip: Vec<(Opd, bool)> = srcs
            .iter()
            .map(|&(o, n)| match o {
                Opd::K(b) if b >> 31 == 1 => (Opd::K(b & 0x7fff_ffff), !n),
                x => (x, n),
            })
            .collect();
        if flip != srcs {
            if let Some(p) = pick(st, op, &flip, dst) {
                self.p.notes.push(format!(
                    "v{v}: negative constant -> table constant with the negate bit (exact)"
                ));
                return Ok(p);
            }
        }
        // constants to shared literals, one at a time then all (negates stay as written: a literal holds the value)
        let ks: Vec<usize> = (0..srcs.len())
            .filter(|&i| matches!(srcs[i].0, Opd::K(_)))
            .collect();
        let saved = self.p.literals.clone();
        for set in (1..1u32 << ks.len()).map(|m| {
            ks.iter()
                .enumerate()
                .filter(|(j, _)| m >> j & 1 == 1)
                .map(|(_, &i)| i)
                .collect::<Vec<_>>()
        }) {
            self.p.literals = saved.clone();
            let mut s = srcs.clone();
            let mut ok = true;
            for &i in &set {
                let (Opd::K(b), n) = s[i] else { unreachable!() };
                let bits = if n { b ^ 0x8000_0000 } else { b };
                match self.literal(bits) {
                    Ok(r) => s[i] = (Opd::Reg(Kind::Shared, r), false),
                    Err(_) => ok = false,
                }
            }
            if ok {
                if let Some(p) = pick(st, op, &s, dst) {
                    for &i in &set {
                        let Opd::Reg(_, r) = s[i].0 else {
                            unreachable!()
                        };
                        self.p.notes.push(format!("v{v}: constant with no proven form in its slot -> shared literal S{r} (exact)"));
                    }
                    return Ok(p);
                }
            }
        }
        self.p.literals = saved;
        let kinds: Vec<String> = srcs
            .iter()
            .map(|(o, n)| format!("{}{}", if *n { "-" } else { "" }, kind_name(o)))
            .collect();
        Err(refuse(format!(
            "{op:?}({}) into {}: no proven form (and no legal rewrite)",
            kinds.join(", "),
            dst_name(dst)
        )))
    }

    // ------------------------------------------------------------ fragment
    fn fragment(mut self) -> Result<Program, Error> {
        let Target::Fragment { max_words, .. } = *self.t else {
            unreachable!()
        };
        let mut out = [None; 4];
        for inst in &self.f.insts {
            match &inst.op {
                Op::Output {
                    output: Output::Color { target: 0 },
                    comp,
                    val,
                } if *comp < 4 => out[*comp as usize] = Some(*val),
                Op::Output { output, .. } => return Err(refuse(format!("output {output:?}"))),
                Op::StoreBuf { .. } => return Err(refuse("buffer store in a fragment program")),
                _ => {}
            }
        }
        for (ch, v) in out.iter().enumerate() {
            let v = v.ok_or_else(|| {
                refuse(format!(
                    "colour channel {ch} not written: G4 is proven only after four one-byte groups"
                ))
            })?;
            self.channel(ch as u8, v)?;
        }
        let cat = catalogue::catalogue();
        for id in ["frag.G4", "frag.end"] {
            let f = cat.iter().find(|f| f.id == id).unwrap();
            self.p.groups.push(emit(f, [None; 3], 0)?);
        }
        let n = self.p.words().len();
        if n > max_words {
            return Err(refuse(format!(
                "program of {n} words does not fit the {max_words}-word slot"
            )));
        }
        Ok(self.p)
    }

    fn channel(&mut self, ch: u8, v: V) -> Result<(), Error> {
        let cat = catalogue::catalogue();
        if let Some((o, neg)) = self.leaf(v)? {
            return match (o, neg) {
                (Opd::Reg(Kind::Shared, r), false) => {
                    let f = cat.iter().find(|f| f.id == "frag.FMov.sh").unwrap();
                    self.p
                        .groups
                        .push(emit(f, [None, None, Some(r)], ch).map_err(|_| {
                            refuse(format!("move of S{r}: fcvt is proven for sh1-4 only"))
                        })?);
                    Ok(())
                }
                _ => Err(refuse(format!(
                    "channel {ch}: a constant or negated operand alone (f04-f08 forms not decoded)"
                ))),
            };
        }
        if let Op::FAbs(x) = *self.op(v) {
            if self.leaf(x)?.is_some() {
                return Err(refuse(
                    "abs of an operand: only abs of a computed value was captured (b21)",
                ));
            }
            self.temp(x)?;
            let f = cat.iter().find(|f| f.id == "frag.FMov.T.abs").unwrap();
            self.p.groups.push(emit(f, [None, None, Some(0)], ch)?);
            return Ok(());
        }
        self.group(v, Dst::Byte(1 << ch), ch)
    }

    /// Groups leaving `v` in the f32 temporary; the next group emitted must be its reader.
    fn temp(&mut self, v: V) -> Result<(), Error> {
        self.group(v, Dst::Temp(1), 0)
    }

    /// One group computing `v` into `dst`, preceded by the group of its computed operand (if any) into the temporary.
    fn group(&mut self, v: V, dst: Dst, d: u8) -> Result<(), Error> {
        let n = self.norm(v)?;
        let srcs = self.operands(&n)?;
        let computed: Vec<V> = srcs
            .iter()
            .filter_map(|(o, _)| if let Opd::V(x) = o { Some(*x) } else { None })
            .collect();
        if computed.len() > 1 {
            return Err(refuse(format!(
                "v{v}: two computed operands; one f32 temporary, read only by the next group"
            )));
        }
        let p = self.select(v, n.op, srcs, dst)?;
        if let Some(&x) = computed.first() {
            if matches!(self.op(x), Op::FAbs(_)) {
                return Err(refuse(
                    "abs inside an expression: only abs of a whole channel was captured (b21)",
                ));
            }
            self.temp(x)?;
        }
        self.p.groups.push(emit(p.form, p.regs, d)?);
        Ok(())
    }

    // ------------------------------------------------------------ vertex
    fn vertex(mut self) -> Result<Program, Error> {
        let mut t = 0u8;
        let outs: Vec<(Output, u8, V)> = self
            .f
            .insts
            .iter()
            .filter_map(|i| match &i.op {
                Op::Output { output, comp, val } => Some((output.clone(), *comp, *val)),
                _ => None,
            })
            .collect();
        if self
            .f
            .insts
            .iter()
            .any(|i| matches!(i.op, Op::StoreBuf { .. }))
        {
            return Err(refuse("buffer store in a vertex program"));
        }
        // uses of every value by the outputs (for freeing a kept value)
        let mut left: BTreeMap<V, usize> = BTreeMap::new();
        for (_, _, v) in &outs {
            if let Op::Bin(_, x, y) | Op::Fma(x, y, _) = self.op(*v).clone() {
                for z in [x, y] {
                    *left.entry(z).or_default() += 1;
                }
            }
            if let Op::Fma(_, _, z) = self.op(*v).clone() {
                *left.entry(z).or_default() += 1;
            }
        }
        // attribute registers R4/R5 that no input of the function uses may hold an ALU result (bit 24)
        let Target::Vertex { attrs, .. } = self.t else { unreachable!() };
        let used: Vec<u8> = self
            .f
            .insts
            .iter()
            .filter_map(|i| match &i.op {
                Op::Input { input: Input::VertexAttr { location }, comp } => attrs.iter().find(|(k, _)| *k == (*location, *comp)).map(|x| x.1),
                _ => None,
            })
            .collect();
        // Only registers inside the fetched words: the vendor counts a register written beyond them in the vertex
        // size field (14 integer captures: 6 words fetched, field 4), which the target does not carry here.
        let fetched = |r: u8| attrs.iter().any(|x| x.1 == r);
        let mut free_r: Vec<u8> = [4u8, 5].into_iter().filter(|r| !used.contains(r) && fetched(*r)).collect();
        let mut free_i: Vec<u8> = vec![0, 1];
        let mut kept: BTreeMap<V, Opd> = BTreeMap::new();
        for (o, comp, v) in outs {
            if let Some((op, neg)) = self.leaf(v)? {
                let src = match (op, neg) {
                    (Opd::Reg(k, r), false) => VertexOut::Move(k, r),
                    (Opd::K(b), _) => {
                        let b = if neg { b ^ 0x8000_0000 } else { b };
                        VertexOut::Move(Kind::Shared, self.literal(b)?)
                    }
                    _ => return Err(refuse("negated attribute/uniform moved to an output: no proven move with negate")),
                };
                self.p.vertex_outputs.push(((o, comp), src));
                continue;
            }
            let n = self.norm(v)?;
            let mut srcs = self.operands(&n)?;
            for s in srcs.iter_mut() {
                let Opd::V(x) = s.0 else { continue };
                if let Some(k) = kept.get(&x) {
                    s.0 = *k;
                    continue;
                }
                // keep x in R4/R5 (dead attribute registers) or I0/I1: one group of leaf operands
                let xn = self.norm(x)?;
                let xs = self.operands(&xn)?;
                if xs.iter().any(|(o, _)| matches!(o, Opd::V(_))) {
                    return Err(refuse(format!("v{x}: a kept vertex value computed from another kept value: not seen (only one level)")));
                }
                let mut placed = None;
                for (dst, pool) in [(Dst::Reg(0), &mut free_r), (Dst::Internal(0), &mut free_i)] {
                    let Some(&r) = pool.first() else { continue };
                    let dm = match dst {
                        Dst::Reg(_) => Dst::Reg(1 << r),
                        _ => Dst::Internal(1 << r),
                    };
                    if let Some(p) = legal::pick(Stage::Vertex, xn.op, &xs, dm) {
                        self.p.groups.push(emit(p.form, p.regs, r)?);
                        pool.remove(0);
                        placed = Some(match dst {
                            Dst::Reg(_) => Opd::Reg(Kind::Attr, r),
                            _ => Opd::Reg(Kind::Temp, r),
                        });
                        break;
                    }
                }
                let k = placed.ok_or_else(|| refuse(format!("v{x}: no free R4/R5/I0/I1 with a proven writer form for it (only mul S*R is seen)")))?;
                kept.insert(x, k);
                s.0 = k;
            }
            // the group into an output temp: alternate t0/t1 as the vendor does, D as the form allows
            let p = self.select(v, n.op, srcs.clone(), Dst::Temp(0xffff))?;
            let Dst::Temp(m) = p.form.dst else { unreachable!() };
            let d = (0..16u8).filter(|d| (m >> d) & 1 == 1).min_by_key(|d| (d >> 3 != t) as u8).unwrap();
            self.p.groups.push(emit(p.form, p.regs, d)?);
            self.p.vertex_outputs.push(((o, comp), VertexOut::Temp { group: self.p.groups.len() - 1, t: d >> 3, reg: d & 7 }));
            t = (d >> 3) ^ 1;
            // free kept values with no uses left
            for (x, _) in srcs.iter().filter_map(|(o, _)| Some(*o)).zip(0..) {
                let _ = x;
            }
            for &(x, _) in &n.srcs {
                if let Some(c) = left.get_mut(&x) {
                    *c -= 1;
                    if *c == 0 {
                        if let Some(k) = kept.remove(&x) {
                            match k {
                                Opd::Reg(Kind::Attr, r) => free_r.push(r),
                                Opd::Reg(Kind::Temp, r) => free_i.push(r),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        Ok(self.p)
    }
}

fn kind_name(o: &Opd) -> String {
    match o {
        Opd::Reg(Kind::Shared, r) => format!("S{r}"),
        Opd::Reg(Kind::Attr, r) => format!("R{r}"),
        Opd::Reg(k, r) => format!("{k:?}{r}"),
        Opd::K(b) => format!("{}", f32::from_bits(*b)),
        Opd::V(v) => format!("temp(v{v})"),
    }
}
fn dst_name(d: Dst) -> &'static str {
    match d {
        Dst::Byte(_) => "a pixel byte",
        Dst::ByteKeep(_) => "a pixel byte + half",
        Dst::Temp(_) => "a temporary",
        Dst::Reg(_) => "a register",
        Dst::Internal(_) => "an internal register",
        Dst::None => "nothing",
    }
}

/// The catalogue as text (one line per form), for the notes and for review.
pub fn catalogue_table() -> String {
    let mut s = String::new();
    let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
    for f in catalogue::catalogue() {
        *by.entry((format!("{:?}", f.stage), format!("{:?}", f.proof)))
            .or_default() += 1;
        s += &format!("{:<40} {:?} {:?} {:?}\n", f.id, f.stage, f.proof, f.dst);
    }
    for ((st, p), n) in by {
        s += &format!("# {st} {p}: {n}\n");
    }
    s
}
