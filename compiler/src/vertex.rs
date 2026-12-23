//! Vertex programs that only move values: attribute components and literals to gl_Position and varyings
//! (pvr/VERTEX-NOTES.md sections 10 and 11; the vertex fetch rules of pvr/tools/vtx.py).
//!
//! What is emitted: the USC vertex program (one-word output groups and the end word) and a description of the state it
//! needs: where the fetch puts each attribute (unified-store register ao), how many words, the literal block for the
//! shared registers and the output slot layout. The PDS programs themselves are built by `pvr/tools/vtx.py` from this
//! description.
//!
//! Output group word (bit n of the 32-bit word) [VERTEX-NOTES 10.1, 11.2]:
//! - dst slot = bit 7 | bits 8-9 << 1 | bit 19 << 3 | bit 28 << 4 [fit on v00 v01 v06 v22 v24 v25 o07 o17 o21, held out
//!   on the other cap3/cap4/cap5 captures; slots 0-3 also ran on the GPU (R5-R7)];
//! - source = bits 12-13 | bit 15 << 2 | bit 26 << 3 | bit 29 << 4; bank bit 18 (and bit 14) = unified-store R, else
//!   shared S [same evidence];
//! - bits 24 / 25 = not last / last group [meas, every capture];
//! - bits 10-11 = 1, 2, 3, 1, ... along the groups, and bits 20-23 = 4 on non-last groups, on the last group 2 / 1 / 8
//!   for counter 1 / 2 / 3 [fit: read off all move-only captures; meaning UNKNOWN; R7 ran with bits 10-11 = 0];
//! - bits 1, 3, 4, 5, 31 always set [meas constant, meaning UNKNOWN];
//! - group order: R-source groups by slot descending, then S-source groups by register ascending, ties by slot
//!   descending [fit: read off all move-only captures, nothing held out];
//! - end word `8000031c` [meas constant].
//!
//! Literals: one shared register per distinct 32-bit value, from S2 up, in the order the output stores first use them
//! (store order = the order of the Output instructions; for Metal, the output struct's field order) [fit, same
//! captures]. Only programs without uniforms: with push constants the vendor puts the literals elsewhere (v15-v17).
//!
//! Refused by name: ALU on values (pvr/TARGET4-NOTES.md / pvr/tools/valu.py, ALU on temporaries in vertex programs,
//! had not landed on 2026-12-17), uniform/buffer access, builtins (vertex_id ...), outputs other than position and
//! varyings, undefined components, slots or registers >= 32.

use crate::ir::{Func, Input, Op, Output, Stage};
use crate::Error;

/// The refusal for any computed value in a vertex program.
pub const ALU_REFUSAL: &str =
    "vertex ALU on temporaries: not decoded (pvr/TARGET4-NOTES.md and pvr/tools/valu.py \
had not landed); only attribute components and literals can be written to outputs";

/// The vertex input layout of the pipeline (Metal: the vertex descriptor) and the varying interpolation (Metal: the
/// fragment side's `[[flat]]`).
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// (location, 32-bit words fetched per vertex), any order. Locations read by the shader must be here.
    pub attr_words: Vec<(u32, u8)>,
    /// Varying keys that are flat.
    pub flat: Vec<String>,
    /// Varying keys in location order; empty = the order of their first store.
    pub varying_order: Vec<String>,
    /// Locations whose vertex format is half (Metal `MTLVertexFormatHalf4`): fetched packed, two halves per register
    /// (TARGET4-NOTES 7, H1); give their words in `attr_words` (half4 = 2).
    pub half_attrs: Vec<u32>,
    /// Shared buffers as the vendor lays out uniform buffers (cap23 s_mt, s_same): one DMA per buffer of its used word
    /// range, buffers in order of (words, binding) from S(4 * buffers) on [fit s_mt, s_push; held out s_same, s_off*;
    /// what S0..S(4n-1) hold is not known]. false: one buffer, its byte o at S(o / 4) (push-constant form).
    pub ubo: bool,
}

/// One shared-register DMA of a uniform buffer: `words` words from byte `offset` of `binding` to S`dst`
/// (ctrl = last << 31 | 1 << 28 | dst << 13 | words [meas cap23]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedDma {
    pub binding: u32,
    pub offset: u32,
    pub words: u32,
    pub dst: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    /// Unified-store register (attribute word ao + component).
    R(u8),
    /// Shared register (literal).
    S(u8),
}

/// Where the vertex fetch puts one attribute [VERTEX-NOTES 10.3, 11.3].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttrFetch {
    pub location: u32,
    /// First unified-store register.
    pub ao: u16,
    pub words: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaryingSlot {
    pub key: String,
    pub first_slot: u8,
    pub comps: u8,
    pub flat: bool,
}

/// How the draw side must provide one fetched attribute in [`VertexProgram::fetch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrKind {
    /// User vertex attribute at Metal `location` (`half` = packed f16 words, else f32 words).
    Vertex { location: u32, half: bool },
    /// Driver-supplied `vertex_id` bit-mask at `lower::MASK_LOCATION` (float4, stride 16, `lower::vertex_mask(i)`).
    VertexMask,
    /// Buffer load lowered from `instance_id * stride + offset` (`passes::instance_loads`): per-instance rate.
    Instance(crate::passes::InstanceAttr),
}

/// Draw-side binding requirement for one entry of [`VertexProgram::fetch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttrBinding {
    pub kind: AttrKind,
    /// First unified-store register (`R[ao .. ao + words]`).
    pub ao: u16,
    pub words: u8,
}

/// A compiled vertex program and the state it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexProgram {
    /// USC words (groups then the end word).
    pub words: Vec<u32>,
    /// Source of each output slot (0-3 position x y z w, then varyings).
    pub slots: Vec<Src>,
    pub fetch: Vec<AttrFetch>,
    /// Draw-side binding kind (user vertex, `vertex_id` mask, or per-instance buffer) for each entry of `fetch`.
    pub attr_bindings: Vec<AttrBinding>,
    /// Words the fetch writes per vertex (all attributes packed from ao 0).
    pub input_words: u32,
    /// VDM w23 bits 22+ = ceil(input words / 2) [fit, VERTEX-NOTES 10.3].
    pub vdm_w23_inputs: u32,
    /// Literal words for shared registers S2.. (the driver writes them at const buffer +0x100).
    pub literals: Vec<u32>,
    /// DMA control of the literal block: last | ao 2 << 13 | count, with bit 28 [meas constant, meaning UNKNOWN].
    pub literal_dma: Option<u32>,
    pub varyings: Vec<VaryingSlot>,
    /// Output slot count.
    pub outputs: u8,
    /// Uniform words the shared PDS program copies to S0.. (binding, byte offset, words) for a matrix transform
    /// (`90000010` = 16 words to ao 0 in m_uq / m_qu) [meas].
    pub uniform_dma: Option<(u32, u32, u32)>,
    /// The buffer DMAs the program's shared-register reads assume (empty without buffer reads).
    pub shared_dmas: Vec<SharedDma>,
    /// Uniform-buffer records (ubo layout): one {address lo, address hi, size in bytes, 0} per buffer in binding order,
    /// written by the driver and DMA'd as 4n - 1 words to S0 as the last DMA (ctrl 1 << 31 | 1 << 28 | 4n - 1)
    /// [meas ci40, cap23; TARGET4-NOTES 11]. The bindings, in order; empty without buffers.
    pub buffer_records: Vec<u32>,
    /// High word of the program's start (DOUTU), for a program that a capture holds whole ([`captured_start`]). None: no such capture, and no
    /// rule gives it (s_mt has 2, s_order, the same work in another order, 0).
    pub doutu_hi: Option<u32>,
}

impl VertexProgram {
    /// DMA control of the record block (none without buffers).
    pub fn record_dma(&self) -> Option<u32> {
        let n = self.buffer_records.len() as u32;
        (n > 0).then(|| 0x9000_0000 | (4 * n - 1))
    }
}

/// A computed output component (TARGET4-NOTES 7).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// One row of `uniform mat4 * vec4 attribute`; `a[c]` = shared register multiplied by attribute component c (M1).
    Mat { a: [u8; 4], b0: u16 },
    /// A half attribute component moved to a varying: register, high half (rule H1).
    Half { reg: u8, high: bool },
    /// `attribute R(b) * S(a) + S(c)` (one fma group, iOS's uv = q * so.xy + so.zw) [fit cap23 s_mt, s_push, s_order].
    Fma { a: u8, b: u8, c: u8 },
}

/// Fma group with A, B, C and the temp cleared: A on A_BITS, C on FMA_C, B on FMA_B, temp on bit 41, bit 24 when the
/// fma groups come before the matrix rows [fit cap23 s_mt, s_push, s_order; held out s_same, s_off16/48, xs_off32].
const FMA_T: [u32; 2] = [0x0480_062b, 0x8040_0000];
const FMA_C: [usize; 5] = [14, 21, 25, 27, 37];
const FMA_B: [usize; 3] = [22, 32, 38];

/// M1 group templates (A and bit 41 cleared; B = R4 + c built in) [fit cap8 m_uq, m_qu, m_lit 48/48; blind xb_maff 12/12
/// for c = 1..3]. Word 2 of the c = 2 group per row (W2) is measured, not explained.
const M1_T: [&[u32]; 4] = [
    &[0x0404_07af, 0x8040_0048],
    &[0x0444_072b, 0x8040_0058],
    &[0x0404_072b, 0x0040_0059, 0],
    &[0x04c0_062b, 0x8040_0059],
];
const M1_W2: [u32; 4] = [0x8000_0402, 0x8000_0410, 0x8000_0420, 0x8000_0402];
/// Word 2 of the c = 2 group by the row's output-group index n: [n % 3] [fit: m_uq, m_qu rows n = 4..7; b_mvp, p_pfirst,
/// p_out2 rows 1-2 (cap15/cap18)]. For M1 it reproduces M1_W2.
const W2_BY_N: [u32; 3] = [0x8000_0420, 0x8000_0402, 0x8000_0410];
/// A field with the F1 weights (1, 2, 4, 8, 16).
const A_BITS: [usize; 5] = [6, 12, 20, 19, 29];
/// H1 convert-move of a half register to a temp: high half (odd component, temp 0) / low half (even, temp 1); C field
/// (14, 21, 25) = the register [fit cap8 h_q16; xb_hq is the same program].
const H1_HIGH: [u32; 3] = [0x0082_8e2f, 0x0040_0800, 0x8000_8400];
const H1_LOW: [u32; 2] = [0x0082_8e2f, 0x8040_0a00];
const C_BITS: [usize; 3] = [14, 21, 25];
/// The half moves' register, with weight 8 on bit 27 as in FMA_C: R8 and R9 in learn3 w_p_a_b_c and w_a_b_p_c, none above.
const H1_REG: [usize; 4] = [14, 21, 25, 27];

/// Vertex fmin / fmax group, A = shared register, C = attribute register, result to temp t [fit valu4 w_min, w_max,
/// w_miny, w_minzc, w_minwc, w_minz, w_minw (2026-12-18)]. Template = FMA_T + the fragment min bits 13, 17, 44, 53
/// (max: + 48, as ISA-FRAG / FLT-NOTES 5.2) + bit 43 (no B operand, as the fragment) + bit 2 (C is a register).
/// A on A_BITS, C on C_BITS, temp on bit 41 (T1). Other operand kinds (both shared: v_minmax sets other bits) refused.
const MINMAX_T: [u32; 2] = [0x0482_262f, 0x8060_1800];

pub fn minmax_group(max: bool, a_shared: u8, c_reg: u8, temp: u8) -> Result<Vec<u32>, Error> {
    if temp > 1 {
        return Err(unsup("vertex ALU temp > 1: not decoded"));
    }
    let mut g = MINMAX_T.to_vec();
    put_field(&mut g, &A_BITS, a_shared as u32)?;
    put_field(&mut g, &C_BITS, c_reg as u32)?;
    if max {
        g[1] |= 1 << 16; // bit 48
    }
    g[1] |= (temp as u32) << 9; // bit 41
    Ok(g)
}

/// valu4 w_min family program: position moved from R0..R3, a vec4 varying with one fmin/fmax component and the other
/// components shared registers. Order [fit w_min, w_max, w_miny, w_minzc, w_minwc]: the R moves in descending slot
/// order (last one + bit 21, as H1), the ALU group, the output group reading temp 0, then the shared-register moves in
/// descending slot order; the output counter runs on. Used by tests only until the literal placement next to a uniform
/// DMA (S6 in these captures) is decoded: `select_vertex` still refuses those programs.
pub fn program_minmax(slots: &[Src], k: usize, alu: &[u32]) -> Result<Vec<u32>, Error> {
    let r: Vec<usize> = (0..slots.len()).filter(|&i| i != k && matches!(slots[i], Src::R(_))).collect();
    let s: Vec<usize> = (0..slots.len()).filter(|&i| i != k && matches!(slots[i], Src::S(_))).collect();
    if r != [0, 1, 2, 3] || slots.len() != 8 || !(4..8).contains(&k) {
        return Err(unsup("vertex min/max program other than position moved + one vec4 varying (valu4)"));
    }
    let mut w = vec![];
    let mut n = 0u8;
    for &i in r.iter().rev() {
        w.push(group(i as u8, slots[i], n % 3 + 1, false)?);
        n += 1;
    }
    *w.last_mut().unwrap() |= 1 << 21;
    w.extend_from_slice(alu);
    w.push(group(k as u8, Src::R(0), n % 3 + 1, false)? | 1 << 16);
    n += 1;
    for (j, &i) in s.iter().rev().enumerate() {
        w.push(group(i as u8, slots[i], n % 3 + 1, j + 1 == s.len())?);
        n += 1;
    }
    w.push(END);
    Ok(w)
}

fn put_field(w: &mut [u32], bits: &[usize], v: u32) -> Result<(), Error> {
    if v >> bits.len() != 0 {
        return Err(Error::Encode(format!(
            "field value {v} wider than {} bits",
            bits.len()
        )));
    }
    for (i, &b) in bits.iter().enumerate() {
        if v >> i & 1 == 1 {
            *w.get_mut(b / 32)
                .ok_or_else(|| Error::Encode(format!("bit {b} outside the group")))? |=
                1 << (b % 32);
        }
    }
    Ok(())
}

/// First shared register for literals when the program has no push constants [meas: v00, v18, v22, o00-o22].
pub const LITERAL_BASE: u8 = 2;
/// First literal register next to a matrix-to-position (P1) uniform DMA [meas b_mvp, p_base, p_out2: moves read S18..].
pub const P1_LITERAL_BASE: u8 = 18;
pub const END: u32 = 0x8000_031c;

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

/// One output group.
pub fn group(dst: u8, src: Src, counter: u8, last: bool) -> Result<u32, Error> {
    let (bank, r) = match src {
        Src::R(r) => (1, r),
        Src::S(r) => (0, r),
    };
    if dst >= 32 || r >= 32 || !(1..=3).contains(&counter) {
        return Err(Error::Encode(format!(
            "vertex output group dst {dst} src {src:?} counter {counter}"
        )));
    }
    let (d, r, c) = (dst as u32, r as u32, counter as u32);
    let mut w = 0x8000_003a; // bits 1, 3, 4, 5, 31 [meas constant]
    w |= if last { 1 << 25 } else { 1 << 24 };
    w |= if last { [2, 1, 8][c as usize - 1] } else { 4 } << 20;
    w |= bank << 18 | bank << 14;
    w |= c << 10;
    w |= (d & 1) << 7 | (d >> 1 & 3) << 8 | (d >> 3 & 1) << 19 | (d >> 4 & 1) << 28;
    w |= (r & 3) << 12 | (r >> 2 & 1) << 15 | (r >> 3 & 1) << 26 | (r >> 4 & 1) << 29;
    Ok(w)
}

/// The program for slot sources (group order and counter as the vendor's) [fit].
pub fn program(slots: &[Src]) -> Result<Vec<u32>, Error> {
    let mut order: Vec<usize> = (0..slots.len())
        .filter(|&k| matches!(slots[k], Src::R(_)))
        .collect();
    order.sort_by(|a, b| b.cmp(a));
    let mut s: Vec<usize> = (0..slots.len())
        .filter(|&k| matches!(slots[k], Src::S(_)))
        .collect();
    s.sort_by_key(|&k| {
        (
            match slots[k] {
                Src::S(r) => r,
                Src::R(_) => 0,
            },
            std::cmp::Reverse(k),
        )
    });
    order.extend(s);
    let mut w = vec![];
    for (i, &k) in order.iter().enumerate() {
        w.push(group(
            k as u8,
            slots[k],
            (i % 3) as u8 + 1,
            i + 1 == order.len(),
        )?);
    }
    w.push(END);
    Ok(w)
}

/// Products of a sum tree (fadd / fmul / fma), or None if the tree has another node.
fn products(f: &Func, v: u32, out: &mut Vec<(u32, u32)>) -> bool {
    match f.insts[v as usize].op {
        Op::Bin(crate::ir::BinOp::FAdd, x, y) => products(f, x, out) && products(f, y, out),
        Op::Bin(crate::ir::BinOp::FMul, x, y) => {
            out.push((x, y));
            true
        }
        Op::Fma(x, y, z) => {
            out.push((x, y));
            products(f, z, out)
        }
        _ => false,
    }
}

/// `attr.c * u.scale + u.offset` with both factors loaded from one buffer at constant offsets (iOS's main vertex
/// shape, texcoord = uv * st.xy + st.zw). Returns (location, comp, binding, scale offset, offset offset).
pub fn scale_offset(f: &Func, v: u32) -> Option<(u32, u8, u32, u32, u32)> {
    let (x, y, z) = match f.insts[v as usize].op {
        Op::Fma(x, y, z) => (x, y, z),
        Op::Bin(crate::ir::BinOp::FAdd, a, b) => {
            let mul = |m: u32| match f.insts[m as usize].op {
                Op::Bin(crate::ir::BinOp::FMul, x, y) => Some((x, y)),
                _ => None,
            };
            if let Some((x, y)) = mul(a) {
                (x, y, b)
            } else {
                let (x, y) = mul(b)?;
                (x, y, a)
            }
        }
        _ => return None,
    };
    let ld = |m: u32| match &f.insts[m as usize].op {
        Op::LoadBuf { binding, offset } => match &f.insts[*offset as usize].op {
            Op::Const(o) => Some((*binding, o[0]?)),
            _ => None,
        },
        _ => None,
    };
    let at = |q: u32| match &f.insts[q as usize].op {
        Op::Input {
            input: Input::VertexAttr { location },
            comp,
        } => Some((*location, *comp)),
        _ => None,
    };
    let ((loc, comp), (b, so)) = match (at(x), ld(y)) {
        (Some(a), Some(l)) => (a, l),
        _ => (at(y)?, ld(x)?),
    };
    let (b2, oo) = ld(z)?;
    (b == b2).then_some((loc, comp, b, so, oo))
}

/// Every instruction a value depends on.
fn deps(f: &Func, v: u32, set: &mut std::collections::BTreeSet<u32>) {
    if set.insert(v) {
        for o in f.insts[v as usize].op.operands() {
            deps(f, o, set);
        }
    }
}

/// Compile an optimised scalar vertex function that only moves attribute components and literals to its outputs.
/// Link-time rule: drop the varyings the fragment stage never reads (`live` = the keys it reads), then the code that
/// only fed them (dead code). A vertex output nobody reads needs no slot: fewer outputs, fewer uniforms and attributes.
pub fn drop_dead_varyings(f: &Func, live: &[String]) -> Func {
    let mut g = f.clone();
    for i in &mut g.insts {
        if let Op::Output {
            output: Output::Varying { key },
            ..
        } = &i.op
        {
            if !live.iter().any(|k| k == key) {
                i.op = Op::Const(vec![None]);
            }
        }
    }
    crate::passes::dce(&g)
}

/// The function without the point size it states: for draws of triangles and lines, where it says nothing. The caller holds its draws to that.
pub fn without_point_size(f: &Func) -> Func {
    let mut g = f.clone();
    for i in &mut g.insts { if matches!(i.op, Op::Output { output: Output::PointSize, .. }) { i.op = Op::Const(vec![None]) } }
    crate::passes::dce(&g)
}

/// The function with the last component alone of a varying that hands on a half4 attribute (a colour's alpha, where the fragments read no more), if it has one, and that is all its use of the
/// attribute: the varying has one component then, and the attribute is its second word alone. -> function, layout, the attribute.
pub fn alpha_alone(f: &Func, l: &Layout) -> Option<(Func, Layout, u32)> {
    let half = |v: u32| match &f.insts[v as usize].op {
        Op::Input { input: Input::VertexAttr { location }, comp } if l.half_attrs.contains(location) && l.attr_words.contains(&(*location, 2)) => Some((*location, *comp)),
        _ => None,
    };
    let of = |i: &crate::ir::Inst| match &i.op { Op::Output { output: Output::Varying { key }, comp, val } => half(*val).map(|(a, c)| (key.clone(), *comp, a, c)), _ => None };
    let (key, _, location, _) = f.insts.iter().find_map(of)?;
    let mut moved: Vec<(u8, u8)> = f.insts.iter().filter_map(of).filter(|x| x.0 == key && x.2 == location).map(|x| (x.1, x.3)).collect();
    moved.sort();
    // The four of them as they are, and no other output or operation that reads the attribute.
    if moved != [(0, 0), (1, 1), (2, 2), (3, 3)] { return None }
    let of_it: Vec<u32> = (0..f.insts.len() as u32).filter(|v| half(*v).is_some_and(|x| x.0 == location)).collect();
    if f.insts.iter().filter(|i| i.op.operands().iter().any(|v| of_it.contains(v))).count() != 4 { return None }
    let mut g = f.clone();
    for i in &mut g.insts {
        match &mut i.op {
            Op::Output { output: Output::Varying { key: k }, comp, .. } if *k == key => if *comp == 3 { *comp = 0 } else { i.op = Op::Const(vec![None]) },
            Op::Input { input: Input::VertexAttr { location: a }, comp } if *a == location && *comp == 3 => *comp = 1,
            _ => {}
        }
    }
    let mut m = l.clone();
    for w in &mut m.attr_words { if w.0 == location { w.1 = 1 } }
    Some((crate::passes::dce(&g), m, location))
}

pub fn select_vertex(f: &Func, l: &Layout) -> Result<VertexProgram, Error> {
    crate::passes::soft(f)?;
    if f.stage != Stage::Vertex || !f.is_scalar() {
        return Err(Error::Invalid(
            "select_vertex needs an optimised scalar vertex function".into(),
        ));
    }
    // attribute layout: packed from ao 0 in location order [VERTEX-NOTES 10.3, 11.3: o16 vec3 + vec2 -> ao 3]
    let mut attrs = l.attr_words.clone();
    attrs.sort();
    for w in attrs.windows(2) {
        if w[0].0 == w[1].0 {
            return Err(unsup(format!(
                "duplicate attribute location {} in vertex layout",
                w[0].0
            )));
        }
    }
    let mut used_max_comp: std::collections::BTreeMap<u32, u8> = Default::default();
    for inst in &f.insts {
        if let Op::Input {
            input: Input::VertexAttr { location },
            comp,
        } = &inst.op
        {
            used_max_comp
                .entry(*location)
                .and_modify(|m| *m = (*m).max(*comp))
                .or_insert(*comp);
        }
    }
    let mut mask_synthesized = false;
    for (&location, &max_comp) in &used_max_comp {
        if let Some(ia) = crate::passes::instance_attr(location) {
            if ia.stride == 0 || ia.stride % 4 != 0 || ia.offset % 4 != 0 {
                return Err(unsup(format!(
                    "instance attribute (binding {} stride {} offset {}): unaligned or zero stride",
                    ia.binding, ia.stride, ia.offset
                )));
            }
            let min_words = if ia.half {
                max_comp / 2 + 1
            } else {
                max_comp + 1
            };
            if let Some((_, words)) = attrs.iter().find(|&&(loc, _)| loc == location) {
                if *words < min_words || !(1..=4).contains(words) {
                    return Err(unsup(format!(
                        "instance attribute {location}: layout words {words} invalid for components 0..={max_comp}"
                    )));
                }
                if ia.offset + 4 * (*words as u32) > ia.stride {
                    return Err(unsup(format!(
                        "instance attribute (binding {} offset {} words {}): exceeds stride {}",
                        ia.binding, ia.offset, words, ia.stride
                    )));
                }
            } else {
                if ia.offset + 4 * (min_words as u32) > ia.stride {
                    return Err(unsup(format!(
                        "instance attribute (binding {} offset {} words {}): exceeds stride {}",
                        ia.binding, ia.offset, min_words, ia.stride
                    )));
                }
                attrs.push((location, min_words));
            }
        } else if location == crate::lower::MASK_LOCATION
            && !attrs.iter().any(|&(loc, _)| loc == location)
        {
            if l.half_attrs.contains(&location) {
                return Err(unsup(
                    "vertex mask at location 30 cannot be a half attribute",
                ));
            }
            attrs.push((location, 4));
            mask_synthesized = true;
        }
    }
    attrs.sort();
    let mut fetch = vec![];
    let mut ao = 0u16;
    for &(location, words) in &attrs {
        if !(1..=4).contains(&words) {
            return Err(unsup(format!("attribute {location} of {words} words")));
        }
        fetch.push(AttrFetch {
            location,
            ao,
            words,
        });
        ao += words as u16;
    }
    // what each value is
    let src_of = |v: u32| -> Result<Result<Src, u32>, Error> {
        let i = &f.insts[v as usize];
        match &i.op {
            Op::Input {
                input: Input::VertexAttr { location },
                comp,
            } => {
                let a = fetch
                    .iter()
                    .find(|a| a.location == *location)
                    .ok_or_else(|| {
                        unsup(format!("attribute {location} not in the vertex layout"))
                    })?;
                if *comp >= a.words {
                    return Err(unsup(format!(
                        "attribute {location} component {comp}: only {} words fetched",
                        a.words
                    )));
                }
                let r = a.ao + *comp as u16;
                if r >= 32 {
                    return Err(unsup(format!("attribute register R{r}: >= 32 not decoded")));
                }
                Ok(Ok(Src::R(r as u8)))
            }
            Op::Const(lanes) => match lanes.as_slice() {
                [Some(b)] => Ok(Err(*b)),
                _ => Err(unsup("undefined output component")),
            },
            Op::Input {
                input: Input::Builtin(b),
                ..
            } => Err(unsup(format!(
                "builtin {b} in a vertex program: not decoded"
            ))),
            Op::Input { input, .. } => Err(unsup(format!("input {input:?} in a vertex program"))),
            Op::LoadBuf { .. } => Err(unsup(
                "buffer/uniform load in a vertex program: not decoded",
            )),
            _ => Err(unsup(ALU_REFUSAL)),
        }
    };
    // outputs in store order
    let mut pos: [Option<u32>; 4] = [None; 4];
    let mut var: Vec<(String, Vec<Option<u32>>)> = vec![];
    let mut stores = vec![]; // (key or None for position, comp, value)
    for inst in &f.insts {
        match &inst.op {
            Op::Output {
                output: Output::Position,
                comp,
                val,
            } if *comp < 4 => {
                pos[*comp as usize] = Some(*val);
                stores.push((None, *comp, *val));
            }
            Op::Output {
                output: Output::Varying { key },
                comp,
                val,
            } => {
                let e = match var.iter_mut().position(|v| &v.0 == key) {
                    Some(i) => &mut var[i],
                    None => {
                        var.push((key.clone(), vec![]));
                        var.last_mut().unwrap()
                    }
                };
                let c = *comp as usize;
                if c >= 4 {
                    return Err(unsup(format!("varying {key} component {c}")));
                }
                if e.1.len() <= c {
                    e.1.resize(c + 1, None);
                }
                e.1[c] = Some(*val);
                stores.push((Some(key.clone()), *comp, *val));
            }
            Op::Output { output, .. } => return Err(unsup(format!("vertex output {output:?}"))),
            Op::StoreBuf { .. } => return Err(unsup("buffer store in a vertex program")),
            _ => {}
        }
    }
    // computed output components of the measured shapes (TARGET4-NOTES 7): matrix rows (M1) and half attribute moves (H1)
    let is_half = |loc: u32| {
        l.half_attrs.contains(&loc)
            || crate::passes::instance_attr(loc).is_some_and(|a| a.half)
    };
    let mut uni: Option<u32> = None;
    // shared registers of the buffer words read at constant offsets
    let mut ranges: std::collections::BTreeMap<u32, (u32, u32)> = Default::default();
    for inst in &f.insts {
        if let Op::LoadBuf { binding, offset } = &inst.op {
            if let Op::Const(o) = &f.insts[*offset as usize].op {
                if let Some(o) = o[0] {
                    let e = ranges.entry(*binding).or_insert((o, o));
                    e.0 = e.0.min(o);
                    e.1 = e.1.max(o);
                }
            }
        }
    }
    let mut shared_dmas = vec![];
    if l.ubo {
        let mut bs: Vec<(u32, u32, u32)> = ranges
            .iter()
            .map(|(&b, &(lo, hi))| ((hi - lo) / 4 + 1, b, lo))
            .collect();
        bs.sort();
        // first buffer register [meas]: one buffer at S3 = S(4n-1), right after the 3 record words (ci40 u_b, u_so,
        // u_soz, u_mso; HM1), but at S4 when the program has an fma (cap23 s_same: so.xy / so.zw as fma operands; why
        // is open); two buffers at S8 = S(4n) (cap23 s_mt, s_full, s_fu2, s_off*, s_order, s_tex). Three or more: never
        // captured, refused.
        if bs.len() > 2 {
            return Err(unsup(
                "three or more uniform buffers: their register placement was never captured",
            ));
        }
        let has_fma = f.insts.iter().any(|i| matches!(i.op, Op::Fma(..)));
        let mut dst = match bs.len() {
            1 if !has_fma => 3,
            n => 4 * n as u32,
        };
        for (words, binding, offset) in bs {
            if offset % 4 != 0 {
                return Err(unsup("buffer word at an unaligned offset"));
            }
            shared_dmas.push(SharedDma {
                binding,
                offset,
                words,
                dst,
            });
            dst += words;
        }
    } else if let Some((&binding, &(_, hi))) = ranges.iter().next() {
        shared_dmas.push(SharedDma {
            binding,
            offset: 0,
            words: hi / 4 + 1,
            dst: 0,
        });
    }
    let sreg = |binding: u32, o: u32| -> Result<u8, Error> {
        let d = shared_dmas
            .iter()
            .find(|d| d.binding == binding)
            .ok_or_else(|| {
                unsup(format!(
                    "buffer {binding} read in more than one block (push form)"
                ))
            })?;
        if o % 4 != 0 || o < d.offset {
            return Err(unsup("buffer word at an unaligned offset"));
        }
        let r = d.dst + (o - d.offset) / 4;
        if r >= 32 {
            return Err(unsup(format!(
                "buffer word at S{r}: shared registers >= 32 not decoded"
            )));
        }
        Ok(r as u8)
    };
    let classify = |v: u32, uni: &mut Option<u32>| -> Result<Option<Kind>, Error> {
        if let Op::Input {
            input: Input::VertexAttr { location },
            comp,
        } = &f.insts[v as usize].op
        {
            if !is_half(*location) {
                return Ok(None);
            }
            let a = fetch
                .iter()
                .find(|a| a.location == *location)
                .ok_or_else(|| unsup(format!("attribute {location} not in the vertex layout")))?;
            return Ok(Some(Kind::Half {
                reg: (a.ao + *comp as u16 / 2) as u8,
                high: comp % 2 == 1,
            }));
        }
        if let Some((loc, c, b, so, oo)) = scale_offset(f, v) {
            let at = fetch
                .iter()
                .find(|a| a.location == loc)
                .ok_or_else(|| unsup(format!("attribute {loc} not in the vertex layout")))?;
            if is_half(loc) || c as u16 >= at.words as u16 {
                return Err(unsup(
                    "attribute * scale + offset of a half attribute: not captured",
                ));
            }
            return Ok(Some(Kind::Fma {
                a: sreg(b, so)?,
                b: (at.ao + c as u16) as u8,
                c: sreg(b, oo)?,
            }));
        }
        let mut pr = vec![];
        if !products(f, v, &mut pr) {
            return Ok(None);
        }
        let mut a = [None; 4];
        let mut loc = None;
        for (x, y) in pr {
            let (m, q) = match (&f.insts[x as usize].op, &f.insts[y as usize].op) {
                (Op::LoadBuf { .. }, Op::Input { .. }) => (x, y),
                (Op::Input { .. }, Op::LoadBuf { .. }) => (y, x),
                _ => return Err(unsup("vertex ALU other than a uniform mat4 * vec4 attribute row (M1, TARGET4-NOTES 7): the general bank/length rule is not decoded")),
            };
            let Op::Input {
                input: Input::VertexAttr { location },
                comp,
            } = &f.insts[q as usize].op
            else {
                return Err(unsup("matrix operand that is not a vertex attribute"));
            };
            let Op::LoadBuf { binding, offset } = &f.insts[m as usize].op else {
                unreachable!()
            };
            let Op::Const(o) = &f.insts[*offset as usize].op else {
                return Err(unsup("matrix entry at a computed offset"));
            };
            let o = o[0].ok_or_else(|| unsup("undef offset"))?;
            if *uni.get_or_insert(*binding) != *binding {
                return Err(unsup("matrix entries from two buffers"));
            }
            if *loc.get_or_insert(*location) != *location || is_half(*location) {
                return Err(unsup(
                    "matrix row over two attributes or a half attribute: not captured",
                ));
            }
            let c = *comp as usize;
            if c >= 4 || a[c].is_some() || o % 4 != 0 {
                return Err(unsup(
                    "matrix row with a repeated or out-of-range component",
                ));
            }
            // a mat4 at buffer offset 0, DMA'd to S0..S15: the entry at byte o is S(o / 4) (A = 4c + r for `m * q`,
            // 4r + c for `q * m`, both measured)
            if o >= 64 {
                return Err(unsup(
                    "matrix entry outside a mat4 at buffer offset 0 (the measured 16-word DMA)",
                ));
            }
            a[c] = Some(sreg(*binding, o)?);
        }
        if a.iter().any(|x| x.is_none()) {
            return Err(unsup("matrix row of fewer than 4 terms (the affine first group, xb_maff, is not decoded)"));
        }
        let at = fetch
            .iter()
            .find(|x| Some(x.location) == loc)
            .ok_or_else(|| unsup("matrix attribute not in the layout"))?;
        if !(at.ao == 4 || at.ao == 0) || at.words != 4 {
            return Err(unsup(format!(
                "matrix operand attribute at R{}: only R0-R3 (P1) and R4-R7 (M1) were captured",
                at.ao
            )));
        }
        Ok(Some(Kind::Mat {
            a: a.map(|x| x.unwrap()),
            b0: at.ao,
        }))
    };
    let mut kinds: Vec<Option<Kind>> = vec![];
    let mut covered = std::collections::BTreeSet::new();
    {
        let mut all: Vec<u32> = pos.iter().map(|p| p.unwrap()).collect();
        for (_, comps) in &var {
            all.extend(comps.iter().flatten().copied());
        }
        for v in all {
            let k = classify(v, &mut uni)?;
            if k.is_some() {
                deps(f, v, &mut covered);
            }
            kinds.push(k);
        }
    }
    // a computed value anywhere else is refused even if unused by an output (it would have been removed by the passes)
    for (i, inst) in f.insts.iter().enumerate() {
        if inst.op.defines() && !covered.contains(&(i as u32)) {
            // a buffer word at a constant offset is a shared register of the measured DMA (cap23, ubo layout): the
            // refusal belongs to the value using it (census 2026-12-18: path blit, 12,638 binds, stopped here)
            if let Op::LoadBuf { offset, .. } = &inst.op {
                if matches!(&f.insts[*offset as usize].op, Op::Const(o) if o.first().is_some_and(|x| x.is_some())) {
                    continue;
                }
            }
            let _ = src_of(i as u32)?;
        }
    }
    if pos.iter().any(|p| p.is_none()) {
        return Err(unsup("gl_Position not fully written"));
    }
    // varying order: location order given, else first store; smooth before flat [11.2: o21]
    if !l.varying_order.is_empty() {
        for (k, _) in &var {
            if !l.varying_order.contains(k) {
                return Err(unsup(format!("varying {k} not in the given order")));
            }
        }
        var.sort_by_key(|(k, _)| l.varying_order.iter().position(|x| x == k));
    }
    let is_flat = |k: &str| l.flat.iter().any(|x| x == k);
    var.sort_by_key(|(k, _)| is_flat(k)); // stable: location order kept within each class
    let mut slot_val: Vec<u32> = pos.iter().map(|p| p.unwrap()).collect();
    let mut varyings = vec![];
    for (k, comps) in &var {
        if comps.iter().any(|c| c.is_none()) {
            return Err(unsup(format!(
                "varying {k}: a component below the highest written one is not written"
            )));
        }
        varyings.push(VaryingSlot {
            key: k.clone(),
            first_slot: slot_val.len() as u8,
            comps: comps.len() as u8,
            flat: is_flat(k),
        });
        slot_val.extend(comps.iter().map(|c| c.unwrap()));
    }
    if slot_val.len() > 32 {
        return Err(unsup(format!(
            "{} output slots: dst >= 32 not decoded",
            slot_val.len()
        )));
    }
    // literals in store order of first use
    let mut literals: Vec<u32> = vec![];
    for (_, _, v) in &stores {
        if covered.contains(v) {
            continue;
        }
        if let Err(b) = src_of(*v)? {
            if !literals.contains(&b) {
                literals.push(b);
            }
        }
    }
    if LITERAL_BASE as usize + literals.len() > 32 {
        return Err(unsup(format!(
            "{} literals: shared registers >= 32 not decoded",
            literals.len()
        )));
    }
    // P1 (matrix to position): the literals follow the 16-word matrix at S18 [meas b_mvp, p_base, p_out2]
    let p1_pre = slot_val
        .first()
        .map(|v| classify(*v, &mut uni))
        .transpose()?
        .flatten();
    let lit_base = if matches!(p1_pre, Some(Kind::Mat { b0: 0, .. })) {
        P1_LITERAL_BASE
    } else {
        LITERAL_BASE
    };
    let mut slots = vec![];
    for v in &slot_val {
        if covered.contains(v) {
            slots.push(Src::R(0)); // placeholder: a computed slot
            continue;
        }
        slots.push(match src_of(*v)? {
            Ok(s) => s,
            Err(b) => Src::S(lit_base + literals.iter().position(|x| *x == b).unwrap() as u8),
        });
    }
    // kinds are in slot order (position then varyings) only if the varying order was not changed; recompute by value
    let kind_of: Vec<Option<Kind>> = slot_val
        .iter()
        .map(|v| classify(*v, &mut uni))
        .collect::<Result<_, _>>()?;
    let pos_first = matches!(stores.first(), Some((None, ..)));
    // Buffer data is placed by us at S(4n) upward, after the 4n-1 record words at S0: no overlap, every DMA 1-40 words,
    // nothing above S41 (TARGET4-NOTES 10-11 and the placement limits read off every capture; the vendor's own choice,
    // S(4n - 1) or S(4n), is not needed). Registers >= 32 are still refused by `sreg` (encoding not decoded).
    if shared_dmas
        .iter()
        .any(|d| d.words == 0 || d.words > 40 || d.dst + d.words > 42)
    {
        return Err(unsup(
            "buffer data outside the proven placement limits (1-40 words per DMA, up to S41)",
        ));
    }
    let words = if kind_of.iter().all(|k| k.is_none()) {
        program(&slots)?
    } else {
        program_alu(&slots, &kind_of, pos_first)?
    };
    let p1 = matches!(kind_of.first(), Some(Some(Kind::Mat { b0: 0, .. })));
    let doutu_hi = if l.ubo && pos_first { captured_start(&kind_of, &shared_dmas) } else { None };
    if l.ubo && !literals.is_empty() {
        return Err(unsup(
            "literals next to uniform-buffer DMAs: the literal DMA's target is not decoded (cap23 90000003)",
        ));
    }
    if uni.is_some() && !literals.is_empty() && !p1 {
        return Err(unsup(
            "literals next to a uniform buffer: the vendor moves them (v15-v17), not modelled",
        ));
    }
    drop(kinds);
    let n = literals.len() as u32;
    let attr_bindings = fetch
        .iter()
        .map(|a| {
            let kind = if let Some(ia) = crate::passes::instance_attr(a.location) {
                AttrKind::Instance(ia)
            } else if mask_synthesized && a.location == crate::lower::MASK_LOCATION {
                AttrKind::VertexMask
            } else {
                AttrKind::Vertex {
                    location: a.location,
                    half: is_half(a.location),
                }
            };
            AttrBinding {
                kind,
                ao: a.ao,
                words: a.words,
            }
        })
        .collect();
    Ok(VertexProgram {
        words,
        outputs: slots.len() as u8,
        slots,
        input_words: ao as u32,
        vdm_w23_inputs: (ao as u32).div_ceil(2),
        literal_dma: (n > 0).then_some(0x9000_0000 | (lit_base as u32) << 13 | n),
        literals,
        fetch,
        attr_bindings,
        varyings,
        uniform_dma: uni.map(|b| (b, 0, 16)),
        buffer_records: if l.ubo {
            shared_dmas
                .iter()
                .map(|d| d.binding)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            vec![]
        },
        shared_dmas,
        doutu_hi,
    })
}

/// The start's high word of a program that a capture holds whole: position = matrix (column-major, one buffer) * R0..R3, stored first, then up to two
/// `R * so.xy + so.zw` from the second buffer, then at most one half4 moved whole. learn3 `w_p`, `w_p_c`, `w_p_a_c`, `w_p_a_b`, `w_p_a_b_c` and cap23 `s_mt`
/// (test `ios_shapes_are_whole_captures`): 2 in all of them. Any other register or order is another program.
fn captured_start(kinds: &[Option<Kind>], dmas: &[SharedDma]) -> Option<u32> {
    let uvs = kinds.iter().filter(|k| matches!(k, Some(Kind::Fma { .. }))).count() / 2;
    let halves = kinds.iter().filter(|k| matches!(k, Some(Kind::Half { .. }))).count();
    if uvs > 2 || !(halves == 0 || halves == 4) {
        return None;
    }
    let so = 4 * uvs as u32;
    let matrix = if uvs == 0 { 3 } else { 8 + so };
    let mut want: Vec<Option<Kind>> = (0..4u32).map(|r| Some(Kind::Mat { a: [0, 1, 2, 3].map(|c| (matrix + 4 * c + r) as u8), b0: 0 })).collect();
    for u in 0..uvs as u8 {
        want.extend((0..2).map(|c| Some(Kind::Fma { a: 8 + 4 * u + c, b: 4 + 2 * u + c, c: 10 + 4 * u + c })));
    }
    want.extend((0..halves as u8).map(|c| Some(Kind::Half { reg: 4 + 2 * uvs as u8 + c / 2, high: c % 2 == 1 })));
    let blocks: Vec<(u32, u32, u32)> = dmas.iter().map(|d| (d.offset, d.words, d.dst)).collect();
    let want_blocks = if uvs == 0 { vec![(0, 16, 3)] } else { vec![(0, so, 8), (0, 16, 8 + so)] };
    (kinds == want && blocks == want_blocks).then_some(2)
}

/// P1: `uniform mat4 * vec4 position attribute` (R0-R3) to gl_Position, the other outputs moved from shared registers
/// (literals). Rows = the M1 groups with B = R0+c (word 1 bit 38 clear) and word 0 bit 5 of c = 3 clear; word 2 of
/// c = 2 only in rows 1 and 2, value by the row's output-group index (W2_BY_N), word 1 bit 31 set when it is absent;
/// bit 41 of c = 3 and the output group's temp = row & 1. Order: moved outputs first (b_mvp, p_base, p_out2), or the
/// matrix first when gl_Position is stored first (p_pfirst). [fit b_mvp, p_base, p_base2, p_pfirst, p_out2, p_order]
/// Refused: a moved output from an attribute register (xp_mvq: bits 5/24 change, not captured as a rule).
fn program_p1(
    slots: &[Src],
    kinds: &[Option<Kind>],
    moved: &[usize],
    fma: &[usize],
    pos_first: bool,
) -> Result<Vec<u32>, Error> {
    if !fma.is_empty() && !moved.is_empty() {
        return Err(unsup(
            "attribute * scale + offset or half moves next to moved outputs and a matrix: not captured",
        ));
    }
    if moved.iter().any(|&k| matches!(slots[k], Src::R(_))) {
        return Err(unsup("matrix to position next to an attribute moved to a varying: the c = 3 bits 5/24 change (xp_mvq), not a rule yet"));
    }
    let mut sh: Vec<usize> = moved.to_vec();
    sh.sort_by_key(|&k| {
        (
            match slots[k] {
                Src::S(r) => r,
                Src::R(_) => 0,
            },
            std::cmp::Reverse(k),
        )
    });
    let mut w = vec![];
    let mut n = 0u8;
    let total = slots.len();
    let emit_moved = |w: &mut Vec<u32>, n: &mut u8| -> Result<(), Error> {
        for &k in &sh {
            w.push(group(
                k as u8,
                slots[k],
                *n % 3 + 1,
                *n as usize + 1 == total,
            )?);
            *n += 1;
        }
        Ok(())
    };
    if !pos_first {
        emit_moved(&mut w, &mut n)?;
    }
    // Computed outputs: the half moves (H1, descending slot) first, then the matrix rows and the fma groups in
    // statement order. Each result goes to the lowest attribute register no later group reads (its own reads
    // included), else to the temp bank (TARGET4-NOTES 10, register reuse): dst bits 0/1/2 = word-0 bits 4/16/24 and
    // bit 5 = register bank, the output group reads that register (bank bit 14 clear and register 0 for the temp
    // bank); the temp parity (word-1 bit 41, output bits 16-17) is the item index & 1.
    // [fit s_mt, s_order, s_full, s_fullpush, p_h4, P1 captures; held out xs_fullord]
    let mut hs: Vec<usize> = fma
        .iter()
        .copied()
        .filter(|&k| matches!(kinds[k], Some(Kind::Half { .. })))
        .collect();
    hs.sort_by(|a, b| b.cmp(a));
    let fm: Vec<usize> = fma
        .iter()
        .copied()
        .filter(|&k| matches!(kinds[k], Some(Kind::Fma { .. })))
        .collect();
    let fma_first = !pos_first && !fm.is_empty();
    let rows: Vec<usize> = (0..4).collect();
    let order: Vec<usize> = if fma_first {
        [&hs[..], &fm[..], &rows[..]].concat()
    } else {
        [&hs[..], &rows[..], &fm[..]].concat()
    };
    let reads = |k: usize| -> Vec<u8> {
        match kinds[k] {
            Some(Kind::Mat { .. }) => vec![0, 1, 2, 3],
            Some(Kind::Fma { b, .. }) => vec![b],
            Some(Kind::Half { reg, .. }) => vec![reg],
            None => vec![],
        }
    };
    let last_read = |r: u8| order.iter().rposition(|&k| reads(k).contains(&r));
    let regs: std::collections::BTreeSet<u8> = order.iter().flat_map(|&k| reads(k)).collect();
    let mut out_at: Vec<usize> = vec![];
    for (idx, &k) in order.iter().enumerate() {
        let t = idx as u32 & 1;
        let dst = regs
            .iter()
            .copied()
            .find(|&r| last_read(r).is_some_and(|l| l <= idx));
        // The VDM block size field (vdm_w23_inputs) is ceil(fetched words / 2). A result register here is always one
        // of `regs`, the attribute registers this program reads (fetched by construction), never a register beyond
        // the inputs: those would have to be counted too (14 integer captures, i00_mul_RR ..., fetch 6 words and have
        // 4). Programs from other generators that write beyond the inputs must be refused until that rule is checked.
        debug_assert!(dst.map_or(true, |d| regs.contains(&d)));
        if dst.is_some_and(|d| d > 9) {
            return Err(unsup("result register above R9: none was captured"));
        }
        let set_dst = |g: &mut Vec<u32>| {
            g[0] &= !(1 << 4 | 1 << 5 | 1 << 16 | 1 << 24);
            if let Some(d) = dst {
                let d = d as u32;
                g[0] |= 1 << 5 | (d & 1) << 4 | (d >> 1 & 1) << 16 | (d >> 2 & 1) << 24;
                g[1] |= (d >> 3 & 1) << 1; // R8 and R9 in moves and in matrix rows, learn3 w_p_a_b_c and w_a_b_p_c
            }
        };
        match kinds[k] {
            Some(Kind::Fma { a, b, c }) => {
                let mut g = FMA_T.to_vec();
                put_field(&mut g, &A_BITS, a as u32)?;
                put_field(&mut g, &FMA_B, b as u32)?;
                put_field(&mut g, &FMA_C, c as u32)?;
                g[1] |= t << 9;
                set_dst(&mut g);
                w.extend(g);
            }
            Some(Kind::Half { reg, high }) => {
                if high != (t == 0) {
                    return Err(unsup("half components in another order than the measured ones (h_q16, p_h4, s_full)"));
                }
                let mut g = if high {
                    H1_HIGH.to_vec()
                } else {
                    H1_LOW.to_vec()
                };
                if reg > 9 {
                    return Err(unsup("half attribute above R9: none was captured"));
                }
                put_field(&mut g, &H1_REG, reg as u32)?;
                set_dst(&mut g);
                w.extend(g);
            }
            Some(Kind::Mat { a, .. }) => {
                let row = k;
                for c in 0..4 {
                    let mut g = M1_T[c].to_vec();
                    g[1] &= !0x40; // B = R0 + c
                    if c == 3 {
                        set_dst(&mut g);
                        g[1] |= t << 9;
                    }
                    put_field(&mut g, &A_BITS, a[c] as u32)?;
                    if c == 2 {
                        // word 2 in rows 0-2 once an ALU output came before [fit s_order, P1 captures]
                        if row < 3 && (row > 0 || idx > 0) {
                            g[2] = W2_BY_N[n as usize % 3];
                        } else {
                            g.truncate(2);
                            g[1] |= 1 << 31;
                        }
                    }
                    w.extend(g);
                }
            }
            None => unreachable!(),
        }
        let mut o = group(
            k as u8,
            Src::R(dst.unwrap_or(0)),
            n % 3 + 1,
            n as usize + 1 == total,
        )? | (t + 1) << 16;
        if dst.is_none() {
            o &= !(1 << 14);
        }
        out_at.push(w.len());
        w.push(o);
        n += 1;
    }
    // an output group followed by an fma group: bits 20-23 = 4 | [2, 1, 8][counter - 1] (s_mt, w_p_a_c, w_p_a_b, w_p_a_b_c), but 4 behind a half's
    // output (xs_fullord with counter 3, w_c_a_p with 1). Seen, not understood.
    for (i, &p) in out_at.iter().enumerate() {
        if order
            .get(i + 1)
            .is_some_and(|&k| matches!(kinds[k], Some(Kind::Fma { .. })))
        {
            let c = (w[p] >> 10) & 3;
            if !matches!(kinds[order[i]], Some(Kind::Half { .. })) {
                w[p] |= [2u32, 1, 8][c as usize - 1] << 20;
            }
        }
    }
    // A whole half4 moved next to a matrix (four half outputs): the second half output group (after the first
    // low-half move) has bit 20 [meas: set in all 8 captures of the form, 0382ce3f 80400a00 8156db3a: p_h4, p_h4b,
    // p_h4o, p_pair, p_pairo, HM1; never in the 3-move s_full]. Meaning NOT decoded (probably a wait count, as the
    // fma rule above and the H1 bits 20-23); the vendor's value is copied in this one position.
    let halves: Vec<usize> = (0..out_at.len())
        .filter(|&i| matches!(kinds[order[i]], Some(Kind::Half { .. })))
        .collect();
    if halves.len() == 4
        && order
            .iter()
            .any(|&k| matches!(kinds[k], Some(Kind::Mat { .. })))
    {
        w[out_at[halves[1]]] |= 1 << 20;
    }
    if pos_first {
        emit_moved(&mut w, &mut n)?;
    }
    w.push(END);
    Ok(w)
}

/// Program with computed slots, in the measured orders: the moved slots as `program` does (without its end), then
/// either the matrix rows in row order (m_uq: 4 M1 groups, then the output group reading the row's temp r & 1), or the
/// half components in descending slot order (h_q16: convert-move to temp, then the output group reading it). The
/// output-group counter runs on over all output groups. Other mixes: refused.
fn program_alu(slots: &[Src], kinds: &[Option<Kind>], pos_first: bool) -> Result<Vec<u32>, Error> {
    let moved: Vec<usize> = (0..slots.len()).filter(|&k| kinds[k].is_none()).collect();
    let comp: Vec<usize> = (0..slots.len()).filter(|&k| kinds[k].is_some()).collect();
    if comp.len() >= 4
        && comp[..4] == [0, 1, 2, 3]
        && comp[..4]
            .iter()
            .all(|&k| matches!(kinds[k], Some(Kind::Mat { b0: 0, .. })))
        && comp[4..]
            .iter()
            .all(|&k| matches!(kinds[k], Some(Kind::Fma { .. }) | Some(Kind::Half { .. })))
    {
        return program_p1(slots, kinds, &moved, &comp[4..], pos_first);
    }
    if comp
        .iter()
        .any(|&k| matches!(kinds[k], Some(Kind::Fma { .. })))
    {
        return Err(unsup("attribute * scale + offset without a matrix to position before or after it: not captured"));
    }
    if moved.iter().any(|&k| k >= 4) || moved.len() != 4 || comp.len() != 4 || comp != [4, 5, 6, 7]
    {
        return Err(unsup(
            "computed outputs other than one vec4 varying after a moved position: not captured",
        ));
    }
    let mut order: Vec<usize> = moved
        .iter()
        .copied()
        .filter(|&k| matches!(slots[k], Src::R(_)))
        .collect();
    order.sort_by(|a, b| b.cmp(a));
    let mut sh: Vec<usize> = moved
        .iter()
        .copied()
        .filter(|&k| matches!(slots[k], Src::S(_)))
        .collect();
    sh.sort_by_key(|&k| {
        (
            match slots[k] {
                Src::S(r) => r,
                Src::R(_) => 0,
            },
            std::cmp::Reverse(k),
        )
    });
    order.extend(sh);
    let mut w = vec![];
    let mut n = 0u8;
    for &k in &order {
        w.push(group(k as u8, slots[k], n % 3 + 1, false)?);
        n += 1;
    }
    let out_t =
        |w: &mut Vec<u32>, n: &mut u8, dst: usize, t: u32, last: bool| -> Result<(), Error> {
            w.push(group(dst as u8, Src::R(0), *n % 3 + 1, last)? | (t + 1) << 16);
            *n += 1;
            Ok(())
        };
    match kinds[4] {
        Some(Kind::Fma { .. }) => unreachable!("refused above"),
        Some(Kind::Mat { .. }) => {
            for (i, &k) in comp.iter().enumerate() {
                let Some(Kind::Mat { a, .. }) = kinds[k] else {
                    return Err(unsup("matrix rows mixed with other computed outputs"));
                };
                let row = i as u8;
                for c in 0..4 {
                    let mut g = M1_T[c].to_vec();
                    put_field(&mut g, &A_BITS, a[c] as u32)?;
                    if c == 2 {
                        g[2] = M1_W2[i];
                    }
                    if c == 3 {
                        g[1] |= (row as u32 & 1) << 9; // bit 41 = temp r & 1 (T1)
                    }
                    w.extend(g);
                }
                out_t(&mut w, &mut n, k, row as u32 & 1, i == 3)?;
            }
        }
        Some(Kind::Half { .. }) => {
            // Output-group bits 20-23 in the H1 program [lookup, fit h_q16 only (xb_hq = the same shader); NOT decoded,
            // probably wait/dependency counts]: the last moved group +bit 21, the half output groups +bit 20, +23, +21.
            const H1_WAIT: [u32; 4] = [1 << 20, 1 << 23, 1 << 21, 0];
            *w.last_mut().unwrap() |= 1 << 21;
            for (i, &k) in comp.iter().rev().enumerate() {
                let Some(Kind::Half { reg, high }) = kinds[k] else {
                    return Err(unsup("half moves mixed with other computed outputs"));
                };
                let t = (i % 2) as u32;
                if reg < 4 || high != (t == 0) || k - 4 != (reg as usize - 4) * 2 + high as usize {
                    return Err(unsup(
                        "half attribute components in another order than the measured vec4 (h_q16)",
                    ));
                }
                let mut g = if high {
                    H1_HIGH.to_vec()
                } else {
                    H1_LOW.to_vec()
                };
                put_field(&mut g, &C_BITS, reg as u32)?;
                w.extend(g);
                out_t(&mut w, &mut n, k, t, i == 3)?;
                *w.last_mut().unwrap() |= H1_WAIT[i];
            }
        }
        None => unreachable!(),
    }
    w.push(END);
    Ok(w)
}

/// The IR and layout [`from_air`] compiles (for checking the program against the interpreter).
pub fn air_func(
    blob: &[u8],
    entry: &str,
    consts: &[(u32, u32, Vec<u8>)],
    formats: &[(u32, u32)],
    live: Option<&[String]>,
) -> Result<(Func, Layout), Error> {
    let e = crate::lower::specialize_with(blob, entry, consts)?;
    // Half2 25, Half4 27: a half that comes as one is only moved.
    if let Some(k) = crate::lower::half_inputs(&e).into_iter().find(|k| formats.iter().any(|f| f.0 == *k && !matches!(f.1, 25 | 27))) {
        return Err(unsup(format!("half-rounding: attribute {k} is a half in the shader and not in the vertex format")));
    }
    let (f, refused) = crate::lower::lower_collect(&e);
    let f = f?;
    if let Some(r) = refused.first() {
        return Err(unsup(r.clone()));
    }
    if f.stage != Stage::Vertex {
        return Err(Error::Invalid(format!("{entry} is not a vertex function")));
    }
    let f = crate::passes::optimise(&f)?;
    // unread varyings dropped first: the attributes only they read are then not fetched (vendor HM1 does the same)
    let f = match live {
        Some(k) => drop_dead_varyings(&f, k),
        None => f,
    };
    let mut locs: Vec<u32> = f
        .insts
        .iter()
        .filter_map(|i| match &i.op {
            Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location),
            _ => None,
        })
        .collect();
    locs.sort();
    locs.dedup();
    let fm: std::collections::BTreeMap<u32, u32> = formats.iter().copied().collect();
    let (mut attr_words, mut half_attrs) = (vec![], vec![]);
    for k in locs {
        // per-instance loads and the vertex_id mask are bound by select_vertex itself (as census.rs)
        if crate::passes::instance_attr(k).is_some()
            || (k == crate::lower::MASK_LOCATION && !fm.contains_key(&k))
        {
            continue;
        }
        // MTLVertexFormat: Float 28, Float2 29, Float3 30, Float4 31, Half2 25, Half4 27 [measured set, census.rs]
        let w = match fm.get(&k) {
            None => return Err(unsup(format!("attribute {k} not in the vertex descriptor"))),
            Some(28) => 1,
            Some(29) => 2,
            Some(30) => 3,
            Some(31) => 4,
            Some(25) => { half_attrs.push(k); 1 }
            Some(27) => { half_attrs.push(k); 2 }
            Some(x) => return Err(unsup(format!("vertex format {x}: not measured"))),
        };
        attr_words.push((k, w));
    }
    let l = Layout { attr_words, half_attrs, ubo: true, ..Default::default() };
    Ok((f, l))
}

/// Our vertex program for a recorded Metal vertex function: AIR library `blob`, `entry`, its function constants
/// (index, MTLDataType, bytes), the pipeline's vertex descriptor (location, MTLVertexFormat), and the varying keys the
/// paired fragment reads (`pair::live_varyings`; `None` keeps every output). The same path census.rs measures.
pub fn from_air(
    blob: &[u8],
    entry: &str,
    consts: &[(u32, u32, Vec<u8>)],
    formats: &[(u32, u32)],
    live: Option<&[String]>,
) -> Result<VertexProgram, Error> {
    let (f, l) = air_func(blob, entry, consts, formats, live)?;
    select_vertex(&f, &l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{BinOp, Func, Inst, Scalar, Ty};
    use crate::passes;

    fn scalar_fn() -> Func {
        Func {
            name: "vtest".into(),
            stage: Stage::Vertex,
            insts: vec![],
        }
    }

    #[test]
    fn instance_loads_bind_automatically_f32_and_half4() {
        // Position from user attr 0 (float4, R0..R3) + per-instance f32 & half4 from buffer 1.
        let mut f = scalar_fn();
        let it = Ty::scalar(Scalar::I32);
        let ft = Ty::scalar(Scalar::F32);
        for c in 0..4 {
            let p = f.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
            f.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: p });
        }
        let iid = f.push(it, Op::Input { input: Input::Builtin("instance_id".into()), comp: 0 });
        let m = f.push(it, Op::Const(vec![Some(0xffff)]));
        let x = f.push(it, Op::Bin(BinOp::And, iid, m));
        let stride = f.push(it, Op::Const(vec![Some(48)]));
        let base = f.push(it, Op::Bin(BinOp::Mul, x, stride));
        // half4 at byte 32 (4 components -> R4..R5) + f32 at byte 20 (comp 1 of offset 16 -> R6..R7)
        for k in 0..4u32 {
            let off_k = f.push(it, Op::Const(vec![Some(32 + 2 * k)]));
            let addr = f.push(it, Op::Bin(BinOp::Add, base, off_k));
            let v = f.push(ft, Op::LoadHalf { binding: 1, offset: addr });
            f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "col".into() }, comp: k as u8, val: v });
        }
        let off_f = f.push(it, Op::Const(vec![Some(20)]));
        let addr_f = f.push(it, Op::Bin(BinOp::Add, base, off_f));
        let fv = f.push(ft, Op::LoadBuf { binding: 1, offset: addr_f });
        f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "extra".into() }, comp: 0, val: fv });

        // First test f32 instance attr alone (move-only, no half4-with-moved mix).
        let mut f_move = scalar_fn();
        for c in 0..4 {
            let p = f_move.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
            f_move.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: p });
        }
        let iid2 = f_move.push(it, Op::Input { input: Input::Builtin("instance_id".into()), comp: 0 });
        let s2 = f_move.push(it, Op::Const(vec![Some(48)]));
        let b2 = f_move.push(it, Op::Bin(BinOp::Mul, iid2, s2));
        let o2 = f_move.push(it, Op::Const(vec![Some(20)]));
        let a2 = f_move.push(it, Op::Bin(BinOp::Add, b2, o2));
        let fv2 = f_move.push(ft, Op::LoadBuf { binding: 1, offset: a2 });
        f_move.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: 0, val: fv2 });

        let opt_move = passes::optimise(&f_move).unwrap();
        let l = Layout { attr_words: vec![(0, 4)], ..Default::default() };
        let vp = select_vertex(&opt_move, &l).unwrap();
        assert_eq!(vp.attr_bindings.len(), 2);
        assert_eq!(vp.attr_bindings[0], AttrBinding { kind: AttrKind::Vertex { location: 0, half: false }, ao: 0, words: 4 });
        assert_eq!(vp.attr_bindings[1], AttrBinding {
            kind: AttrKind::Instance(passes::InstanceAttr { binding: 1, stride: 48, offset: 16, half: false }),
            ao: 4,
            words: 2,
        });
        assert_eq!(vp.input_words, 6);
        assert_eq!(vp.vdm_w23_inputs, 3);

        // Now test half4 instance attr (H1 form: pos + half4 varying, no extra moved varying).
        let mut f_half = scalar_fn();
        for c in 0..4 {
            let p = f_half.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
            f_half.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: p });
        }
        let iid3 = f_half.push(it, Op::Input { input: Input::Builtin("instance_id".into()), comp: 0 });
        let s3 = f_half.push(it, Op::Const(vec![Some(48)]));
        let b3 = f_half.push(it, Op::Bin(BinOp::Mul, iid3, s3));
        for k in 0..4u32 {
            let off_k = f_half.push(it, Op::Const(vec![Some(32 + 2 * k)]));
            let addr = f_half.push(it, Op::Bin(BinOp::Add, b3, off_k));
            let v = f_half.push(ft, Op::LoadHalf { binding: 1, offset: addr });
            f_half.push(Ty::NONE, Op::Output { output: Output::Varying { key: "col".into() }, comp: k as u8, val: v });
        }
        let opt_half = passes::optimise(&f_half).unwrap();
        let vp_half = select_vertex(&opt_half, &l).unwrap();
        assert_eq!(vp_half.attr_bindings[1], AttrBinding {
            kind: AttrKind::Instance(passes::InstanceAttr { binding: 1, stride: 48, offset: 32, half: true }),
            ao: 4,
            words: 2,
        });
        assert_eq!(vp_half.input_words, 6);
    }

    #[test]
    fn vertex_mask_binds_automatically_and_refusals() {
        let mut f = scalar_fn();
        let ft = Ty::scalar(Scalar::F32);
        for c in 0..4 {
            let p = f.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
            f.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: p });
        }
        let m0 = f.push(ft, Op::Input { input: Input::VertexAttr { location: crate::lower::MASK_LOCATION }, comp: 0 });
        f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "m".into() }, comp: 0, val: m0 });

        let l = Layout { attr_words: vec![(0, 4)], ..Default::default() };
        let vp = select_vertex(&f, &l).unwrap();
        assert_eq!(vp.attr_bindings, vec![
            AttrBinding { kind: AttrKind::Vertex { location: 0, half: false }, ao: 0, words: 4 },
            AttrBinding { kind: AttrKind::VertexMask, ao: 4, words: 4 },
        ]);
        assert_eq!(vp.input_words, 8);
        assert_eq!(vp.vdm_w23_inputs, 4);

        // Refusal: vertex mask marked half_attrs
        let bad_mask = Layout { attr_words: vec![(0, 4)], half_attrs: vec![crate::lower::MASK_LOCATION], ..Default::default() };
        assert!(select_vertex(&f, &bad_mask).unwrap_err().to_string().contains("location 30"));

        // Refusal: duplicate location in attr_words
        let dup = Layout { attr_words: vec![(0, 2), (0, 4)], ..Default::default() };
        assert!(select_vertex(&f, &dup).unwrap_err().to_string().contains("duplicate"));

        // Refusal: unaligned stride on bit-31 instance location
        let bad_inst_loc = passes::instance_location(passes::InstanceAttr { binding: 1, stride: 16, offset: 8, half: false });
        let mut fi = scalar_fn();
        for c in 0..4 {
            let p = fi.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
            fi.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: p });
        }
        // comp 2 at offset 8 with stride 16 needs 3 words -> 8 + 12 = 20 > stride 16!
        let iv = fi.push(ft, Op::Input { input: Input::VertexAttr { location: bad_inst_loc }, comp: 2 });
        fi.push(Ty::NONE, Op::Output { output: Output::Varying { key: "i".into() }, comp: 0, val: iv });
        let err = select_vertex(&fi, &l).unwrap_err().to_string();
        assert!(err.contains("exceeds stride"), "{err}");
        let _ = Inst { ty: Ty::NONE, op: Op::Const(vec![]) };
    }

    /// A uniform word at a constant offset that feeds ALU is refused as the ALU (census path blit, 2026-12-18); a
    /// uniform word written straight to an output keeps the buffer refusal.
    #[test]
    fn constant_buffer_word_refused_at_its_alu_user() {
        let it = Ty::scalar(Scalar::I32);
        let ft = Ty::scalar(Scalar::F32);
        let l = Layout { attr_words: vec![(0, 4)], ..Default::default() };
        for alu in [true, false] {
            let mut f = scalar_fn();
            let mut p = vec![];
            for c in 0..4 {
                let v = f.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c });
                f.push(Ty::NONE, Op::Output { output: Output::Position, comp: c, val: v });
                p.push(v);
            }
            let o = f.push(it, Op::Const(vec![Some(4)]));
            let u = f.push(ft, Op::LoadBuf { binding: 2, offset: o });
            let val = if alu { f.push(ft, Op::Bin(BinOp::FAdd, p[0], u)) } else { u };
            f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: 0, val });
            let e = select_vertex(&f, &l).unwrap_err().to_string();
            assert_eq!(e.contains("vertex ALU"), alu, "{e}");
            assert_eq!(e.contains("buffer/uniform load"), !alu, "{e}");
        }
    }

    /// valu4 captures (2026-12-18), whole vertex programs byte for byte: fmin/fmax(pos.z = R2, u.a.y = S3) to v.k,
    /// 0.25 (S6) elsewhere.
    #[test]
    fn valu4_minmax_programs() {
        let head = [0x814475ba, 0x8144693a, 0x81445cba, 0x8164443a];
        let cases: [(bool, usize, [u32; 4]); 5] = [
            (false, 4, [0x81454a3a, 0x8140afba, 0x8140a73a, 0x8210aaba]),
            (true, 4, [0x81454a3a, 0x8140afba, 0x8140a73a, 0x8210aaba]),
            (false, 5, [0x81454aba, 0x8140afba, 0x8140a73a, 0x8210aa3a]),
            (false, 6, [0x81454b3a, 0x8140afba, 0x8140a6ba, 0x8210aa3a]),
            (false, 7, [0x81454bba, 0x8140af3a, 0x8140a6ba, 0x8210aa3a]),
        ];
        for (max, k, tail) in cases {
            let g = minmax_group(max, 3, 2, 0).unwrap();
            assert_eq!(g, [0x04a2366f, if max { 0x80611800 } else { 0x80601800 }]);
            let mut slots: Vec<Src> = (0..4).map(Src::R).collect();
            slots.extend([Src::S(6); 4]);
            slots[k] = Src::R(0);
            let mut want = head.to_vec();
            want.extend(&g);
            want.extend(tail);
            want.push(END);
            assert_eq!(program_minmax(&slots, k, &g).unwrap(), want, "k {k} max {max}");
        }
    }
}
