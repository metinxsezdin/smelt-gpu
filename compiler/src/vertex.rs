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
pub const ALU_REFUSAL: &str = "vertex ALU on temporaries: not decoded (pvr/TARGET4-NOTES.md and pvr/tools/valu.py \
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

/// A compiled vertex program and the state it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexProgram {
    /// USC words (groups then the end word).
    pub words: Vec<u32>,
    /// Source of each output slot (0-3 position x y z w, then varyings).
    pub slots: Vec<Src>,
    pub fetch: Vec<AttrFetch>,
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
}

/// First shared register for literals when the program has no push constants [meas: v00, v18, v22, o00-o22].
pub const LITERAL_BASE: u8 = 2;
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
        return Err(Error::Encode(format!("vertex output group dst {dst} src {src:?} counter {counter}")));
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
    let mut order: Vec<usize> = (0..slots.len()).filter(|&k| matches!(slots[k], Src::R(_))).collect();
    order.sort_by(|a, b| b.cmp(a));
    let mut s: Vec<usize> = (0..slots.len()).filter(|&k| matches!(slots[k], Src::S(_))).collect();
    s.sort_by_key(|&k| (match slots[k] { Src::S(r) => r, Src::R(_) => 0 }, std::cmp::Reverse(k)));
    order.extend(s);
    let mut w = vec![];
    for (i, &k) in order.iter().enumerate() {
        w.push(group(k as u8, slots[k], (i % 3) as u8 + 1, i + 1 == order.len())?);
    }
    w.push(END);
    Ok(w)
}

/// Compile an optimised scalar vertex function that only moves attribute components and literals to its outputs.
pub fn select_vertex(f: &Func, l: &Layout) -> Result<VertexProgram, Error> {
    if f.stage != Stage::Vertex || !f.is_scalar() {
        return Err(Error::Invalid("select_vertex needs an optimised scalar vertex function".into()));
    }
    // attribute layout: packed from ao 0 in location order [VERTEX-NOTES 10.3, 11.3: o16 vec3 + vec2 -> ao 3]
    let mut attrs = l.attr_words.clone();
    attrs.sort();
    let mut fetch = vec![];
    let mut ao = 0u16;
    for &(location, words) in &attrs {
        if !(1..=4).contains(&words) {
            return Err(unsup(format!("attribute {location} of {words} words")));
        }
        fetch.push(AttrFetch { location, ao, words });
        ao += words as u16;
    }
    // what each value is
    let src_of = |v: u32| -> Result<Result<Src, u32>, Error> {
        let i = &f.insts[v as usize];
        match &i.op {
            Op::Input { input: Input::VertexAttr { location }, comp } => {
                let a = fetch
                    .iter()
                    .find(|a| a.location == *location)
                    .ok_or_else(|| unsup(format!("attribute {location} not in the vertex layout")))?;
                if *comp >= a.words {
                    return Err(unsup(format!("attribute {location} component {comp}: only {} words fetched", a.words)));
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
            Op::Input { input: Input::Builtin(b), .. } => Err(unsup(format!("builtin {b} in a vertex program: not decoded"))),
            Op::Input { input, .. } => Err(unsup(format!("input {input:?} in a vertex program"))),
            Op::LoadBuf { .. } => Err(unsup("buffer/uniform load in a vertex program: not decoded")),
            _ => Err(unsup(ALU_REFUSAL)),
        }
    };
    // outputs in store order
    let mut pos: [Option<u32>; 4] = [None; 4];
    let mut var: Vec<(String, Vec<Option<u32>>)> = vec![];
    let mut stores = vec![]; // (key or None for position, comp, value)
    for inst in &f.insts {
        match &inst.op {
            Op::Output { output: Output::Position, comp, val } if *comp < 4 => {
                pos[*comp as usize] = Some(*val);
                stores.push((None, *comp, *val));
            }
            Op::Output { output: Output::Varying { key }, comp, val } => {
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
    // a computed value anywhere is refused even if unused by an output (it would have been removed by the passes)
    for (i, inst) in f.insts.iter().enumerate() {
        if inst.op.defines() {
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
            return Err(unsup(format!("varying {k}: a component below the highest written one is not written")));
        }
        varyings.push(VaryingSlot { key: k.clone(), first_slot: slot_val.len() as u8, comps: comps.len() as u8, flat: is_flat(k) });
        slot_val.extend(comps.iter().map(|c| c.unwrap()));
    }
    if slot_val.len() > 32 {
        return Err(unsup(format!("{} output slots: dst >= 32 not decoded", slot_val.len())));
    }
    // literals in store order of first use
    let mut literals: Vec<u32> = vec![];
    for (_, _, v) in &stores {
        if let Err(b) = src_of(*v)? {
            if !literals.contains(&b) {
                literals.push(b);
            }
        }
    }
    if LITERAL_BASE as usize + literals.len() > 32 {
        return Err(unsup(format!("{} literals: shared registers >= 32 not decoded", literals.len())));
    }
    let mut slots = vec![];
    for v in &slot_val {
        slots.push(match src_of(*v)? {
            Ok(s) => s,
            Err(b) => Src::S(LITERAL_BASE + literals.iter().position(|x| *x == b).unwrap() as u8),
        });
    }
    let words = program(&slots)?;
    let n = literals.len() as u32;
    Ok(VertexProgram {
        words,
        outputs: slots.len() as u8,
        slots,
        input_words: ao as u32,
        vdm_w23_inputs: (ao as u32).div_ceil(2),
        literal_dma: (n > 0).then_some(0x9000_0000 | (LITERAL_BASE as u32) << 13 | n),
        literals,
        fetch,
        varyings,
    })
}
