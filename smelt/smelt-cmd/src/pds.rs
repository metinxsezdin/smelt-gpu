//! PDS assembler and the PDS programs and data blocks of the triangle render, built from named instructions
//! (pvr/PDS-NOTES.md, VERTEX-NOTES.md, OWNGEN-NOTES.md, OWNBYTES-NOTES.md). Port of the Python builders
//! pvr/tools/vtx.py (`dout`, `vfetch`, `Slots`, `dma_program`, the draw's code and data area) and mkown.py
//! (USC-start descriptors, context programs, copy program). No vendor words: every word is assembled here.
//!
//! Encoding (Mesa `pdsc_isa_pack.h` Volcanic DOUT_EXT where the captures fit it) [meas]:
//! DOUT = 0xf << 28 | cc << 27 | end << 26 | src2 << 18 | src1 << 10 | src0 << 3 | dst, where src0 is a 64-bit
//! data register (q, = words 2q, 2q+1), src1 is **2 x the 32-bit data word index** (the one measured difference
//! from Mesa), dst 0 = D (DMA to registers), 1 = W (write registers), 2 = U (start a USC task).

use crate::desc::Layout;
use crate::Kind::{self, Measured, Unknown};
use crate::{Block, Placed};

pub const PDS_HEAP: u64 = 0xda_0000_0000;
pub const USC_HEAP: u64 = 0xe0_0000_0000;

/// DOUT destinations (the three seen in captures).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dst {
    /// DMA from memory into USC registers (DOUTD).
    D = 0,
    /// Write a data word into registers (DOUTW).
    W = 1,
    /// Start a USC task (DOUTU).
    U = 2,
}

/// One PDS instruction of the forms we understand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `dout.<dst> q<src0>, word <word>`; `end` stops the program; `cc` = run if the condition flag is set.
    Dout { dst: Dst, src0: u8, word: u8, end: bool, cc: bool },
    /// Vertex fetch (VERTEX-NOTES 10.3): stride in data word `stride_word`, base address q`base`, DMA control
    /// q`ctrl`, `inst` = per-instance rate. Bits 4-6 = 1 [unknown meaning, constant].
    Fetch { stride_word: u8, base: u8, ctrl: u8, inst: bool },
    /// GUESS, not decoded: `d2800000`, the last word of programs that do not end with `dout ... end` (halt?).
    /// Only for decoding and tests: no block this crate submits contains it.
    Halt,
    /// GUESS, not decoded: `dcb4000n`, a conditional jump to instruction n? Only for decoding and tests: no
    /// block this crate submits contains it.
    Jump(u8),
}

impl Op {
    pub fn encode(self) -> u32 {
        match self {
            Op::Dout { dst, src0, word, end, cc } => {
                0xf << 28 | (cc as u32) << 27 | (end as u32) << 26 | (2 * word as u32) << 10 | (src0 as u32) << 3 | dst as u32
            }
            Op::Fetch { stride_word, base, ctrl, inst } => {
                (stride_word as u32) << 20 | (inst as u32) << 15 | (base as u32) << 7 | 1 << 4 | ctrl as u32
            }
            Op::Halt => 0xd280_0000,
            Op::Jump(n) => 0xdcb4_0000 | (n as u32 & 3),
        }
    }

    /// The inverse of `encode` for the forms above; None for anything else.
    pub fn decode(w: u32) -> Option<Op> {
        if w >> 28 == 0xf {
            let dst = match w & 7 {
                0 => Dst::D,
                1 => Dst::W,
                2 => Dst::U,
                _ => return None,
            };
            let src1 = (w >> 10) & 0xff;
            if (w >> 18) & 0x7f != 0 || src1 & 1 != 0 {
                return None;
            }
            let op = Op::Dout { dst, src0: ((w >> 3) & 0x7f) as u8, word: (src1 / 2) as u8, end: w >> 26 & 1 == 1, cc: w >> 27 & 1 == 1 };
            return (op.encode() == w).then_some(op);
        }
        if w == 0xd280_0000 {
            return Some(Op::Halt);
        }
        if w & !3 == 0xdcb4_0000 {
            return Some(Op::Jump((w & 3) as u8));
        }
        if w >> 30 == 0 && (w >> 4) & 7 == 1 {
            let op = Op::Fetch { stride_word: ((w >> 20) & 0x7f) as u8, base: ((w >> 7) & 0xf) as u8, ctrl: (w & 0xf) as u8, inst: w >> 15 & 1 == 1 };
            return (op.encode() == w).then_some(op);
        }
        None
    }
}

/// Shorthand: a DOUT without condition.
pub fn dout(dst: Dst, src0: u8, word: u8, end: bool) -> u32 {
    Op::Dout { dst, src0, word, end, cc: false }.encode()
}

/// DOUTD control word (Mesa pdsc_doutd_src1): last 31, store_dest (common store) 28, ao 13-25, bsize 0-11 [meas].
pub fn dma_ctrl(ao: u32, n: u32, last: bool) -> u32 {
    (last as u32) << 31 | 1 << 28 | (ao & 0x1fff) << 13 | (n & 0xfff)
}

/// USC start operand: the program's word address relative to the USC heap.
pub fn usc_exe(usc: u64) -> u32 {
    ((usc - USC_HEAP) >> 2) as u32
}

/// First-fit allocation of 32/64-bit operands in a PDS data segment, 64-bit on even words [inf: reproduces every
/// block of every capture, VERTEX-NOTES 4]. `preload` words before the segment are taken (the vertex PDS sees 4).
pub struct Slots {
    w: Vec<Option<u32>>,
    preload: usize,
}

impl Slots {
    pub fn new(preload: usize) -> Slots {
        Slots { w: vec![Some(0); preload], preload }
    }
    /// Places 1 or 2 words; returns the index of the first.
    pub fn put(&mut self, vals: &[u32]) -> usize {
        let n = vals.len();
        let free = |s: &Slots, i: usize| s.w.get(i).is_none_or(|x| x.is_none());
        let mut i = 0;
        while (0..n).any(|k| !free(self, i + k)) || (n == 2 && i % 2 == 1) {
            i += 1;
        }
        if self.w.len() < i + n {
            self.w.resize(i + n, None);
        }
        for (k, &v) in vals.iter().enumerate() {
            self.w[i + k] = Some(v);
        }
        i
    }
    /// The segment's words after the preload (holes are 0).
    pub fn words(&self) -> Vec<u32> {
        self.w[self.preload..].iter().map(|x| x.unwrap_or(0)).collect()
    }
}

/// One vertex buffer binding and one fetch of it (VERTEX-NOTES 10.3, 11.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub stride: u32,
    pub addr: u64,
    pub size: u32,
    pub inst: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr {
    pub binding: usize,
    /// Byte offset in the vertex (an extra base operand when non-zero).
    pub off: u64,
    /// Destination register offset and word count of the DMA.
    pub ao: u32,
    pub n: u32,
}

/// A program: DOUTW (ptemp field, written word), vertex fetches, DOUTD list, then DOUTU, as the vendor's compiler
/// orders them [fit VERTEX-NOTES 4: 6/6 fit, 16/16 held out]. Returns (code, data after the preload).
#[derive(Clone, Debug, Default)]
pub struct DmaProgram {
    pub preload: usize,
    pub write: Option<(u8, u32)>,
    pub fetch: Option<(Vec<Binding>, Vec<Attr>)>,
    /// (source address, destination register offset, word count)
    pub dmas: Vec<(u64, u32, u32)>,
    /// (USC program address, high word of the start operand)
    pub usc: Option<(u64, u32)>,
}

/// Validate a vertex fetch binding/attribute list against measured PDS fetch rules (VERTEX-NOTES 10.3, 11.3;
/// TARGET4-NOTES 14). Refuses unmeasured layouts by name.
pub fn validate_fetch(bs: &[Binding], ats: &[Attr]) -> Result<(), String> {
    if bs.is_empty() || bs.len() > 2 {
        return Err(format!(
            "{} vertex bindings: only 1 or 2 bindings were captured (VERTEX-NOTES 10.3, 11.3)",
            bs.len()
        ));
    }
    if ats.is_empty() {
        return Err("vertex fetch with 0 attributes: use DOUTW/DOUTU without fetch".into());
    }
    for (bi, b) in bs.iter().enumerate() {
        if b.stride == 0 || b.stride % 4 != 0 {
            return Err(format!(
                "vertex binding {bi} stride {}: only non-zero 4-byte aligned strides were captured",
                b.stride
            ));
        }
        if b.size < b.stride {
            return Err(format!(
                "vertex binding {bi} size {} smaller than stride {}",
                b.size, b.stride
            ));
        }
        if !ats.iter().any(|a| a.binding == bi) {
            return Err(format!(
                "vertex binding {bi} has no attributes (unused binding was never captured)"
            ));
        }
    }
    let mut used_regs = 0u32;
    for (ai, a) in ats.iter().enumerate() {
        if a.binding >= bs.len() {
            return Err(format!(
                "vertex attr {ai} references binding {}, only {} bindings",
                a.binding,
                bs.len()
            ));
        }
        let b = bs[a.binding];
        if a.n == 0 || a.n > 8 {
            return Err(format!(
                "vertex attr {ai} word count {}: only 1..=8 measured",
                a.n
            ));
        }
        if a.ao + a.n > 32 {
            return Err(format!(
                "vertex attr {ai} registers R{}..R{}: R >= 32 not decoded",
                a.ao,
                a.ao + a.n
            ));
        }
        let mask = ((1u32 << a.n) - 1) << a.ao;
        if used_regs & mask != 0 {
            return Err(format!(
                "vertex attr {ai} registers R{}..R{} overlap an earlier attribute",
                a.ao,
                a.ao + a.n
            ));
        }
        used_regs |= mask;
        if a.off % 4 != 0 {
            return Err(format!(
                "vertex attr {ai} byte offset {}: only 4-byte aligned offsets were captured",
                a.off
            ));
        }
        let end = a
            .off
            .checked_add(4 * a.n as u64)
            .ok_or_else(|| format!("vertex attr {ai} offset overflow"))?;
        if end > b.stride as u64 {
            return Err(format!(
                "vertex attr {ai} bytes {}..{end} exceed binding {} stride {}",
                a.off, a.binding, b.stride
            ));
        }
        if b.addr.checked_add(a.off).is_none() {
            return Err(format!("vertex attr {ai} address overflow"));
        }
    }
    Ok(())
}

impl DmaProgram {
    pub fn try_assemble(&self) -> Result<(Vec<u32>, Vec<u32>), String> {
        let mut s = Slots::new(self.preload);
        let mut ops: Vec<Op> = Vec::new();
        if let Some((field, v)) = self.write {
            if field > 127 {
                return Err(format!("DOUTW ptemp field {field} > 127"));
            }
            let c = s.put(&[v]);
            if c > 127 {
                return Err(format!("DOUTW word index {c} > 127"));
            }
            ops.push(Op::Dout { dst: Dst::W, src0: field, word: c as u8, end: false, cc: false });
        }
        if let Some((bs, ats)) = &self.fetch {
            validate_fetch(bs, ats)?;
            let st: Vec<usize> = bs.iter().map(|b| s.put(&[b.stride])).collect();
            let total_fetches = ats.len();
            let mut emitted = 0usize;
            for (bi, b) in bs.iter().enumerate() {
                if st[bi] > 127 {
                    return Err(format!("vertex fetch stride word {} > 127", st[bi]));
                }
                let dq = s.put(&[b.addr as u32, (b.addr >> 32) as u32]) / 2;
                s.put(&[b.size, 0]);
                for at in ats.iter().filter(|a| a.binding == bi) {
                    let mut bq = dq;
                    if at.off != 0 {
                        let a = b.addr + at.off;
                        bq = s.put(&[a as u32, (a >> 32) as u32]) / 2;
                    }
                    emitted += 1;
                    let c = dma_ctrl(at.ao, at.n, emitted == total_fetches) & !(1 << 28);
                    let cq = s.put(&[c, (dq as u32) << 1 | 1]) / 2;
                    if bq > 15 || cq > 15 {
                        return Err(format!(
                            "vertex fetch 64-bit register index overflow (base q{bq}, ctrl q{cq}; 4-bit field)"
                        ));
                    }
                    ops.push(Op::Fetch {
                        stride_word: st[bi] as u8,
                        base: bq as u8,
                        ctrl: cq as u8,
                        inst: b.inst,
                    });
                }
            }
        }
        for (i, &(addr, ao, n)) in self.dmas.iter().enumerate() {
            let a = s.put(&[addr as u32, (addr >> 32) as u32]);
            let c = s.put(&[dma_ctrl(ao, n, i == self.dmas.len() - 1)]);
            if a / 2 > 127 || c > 127 {
                return Err(format!("DOUTD operand index overflow (q{}, word {c})", a / 2));
            }
            ops.push(Op::Dout { dst: Dst::D, src0: (a / 2) as u8, word: c as u8, end: false, cc: false });
        }
        if let Some((usc, hi)) = self.usc {
            let u = s.put(&[usc_exe(usc), hi]);
            let c = s.put(&[0]);
            if u / 2 > 127 || c > 127 {
                return Err(format!("DOUTU operand index overflow (q{}, word {c})", u / 2));
            }
            ops.push(Op::Dout { dst: Dst::U, src0: (u / 2) as u8, word: c as u8, end: false, cc: self.preload > 0 });
        }
        let n = ops.len();
        let code = ops.into_iter().enumerate().map(|(j, op)| match op {
            Op::Dout { dst, src0, word, cc, .. } => Op::Dout { dst, src0, word, cc, end: j == n - 1 }.encode(),
            o => o.encode(),
        }).collect();
        Ok((code, s.words()))
    }

    pub fn assemble(&self) -> (Vec<u32>, Vec<u32>) {
        self.try_assemble().expect("DmaProgram::assemble")
    }
}

/// Measured raw vertex attribute formats for PDS DMA fetch (no USC format conversion; TARGET4-NOTES 7, 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrFormat {
    F32,
    F32x2,
    F32x3,
    F32x4,
    F16x2,
    F16x4,
    /// Any format requiring USC 0x4a conversion (e.g. unorm8, snorm8, uint, rg16Unorm) or not captured.
    Unmeasured(&'static str),
}

impl AttrFormat {
    pub fn words(self) -> Result<u32, String> {
        match self {
            Self::F32 | Self::F16x2 => Ok(1),
            Self::F32x2 | Self::F16x4 => Ok(2),
            Self::F32x3 => Ok(3),
            Self::F32x4 => Ok(4),
            Self::Unmeasured(name) => Err(format!(
                "vertex attribute format {name}: requires USC conversion or was never captured"
            )),
        }
    }

    pub fn is_half(self) -> bool {
        matches!(self, Self::F16x2 | Self::F16x4)
    }
}

/// One attribute required by the compiled vertex shader (mirrors `compiler::vertex::AttrBinding`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexAttrReq {
    /// User vertex attribute at Metal `location`, fetched into `R[ao .. ao + words]`.
    Vertex { location: u32, ao: u32, words: u32, half: bool },
    /// Driver-supplied `vertex_id` bit-mask at location 30 (float4, stride 16, [`vertex_mask_words`]).
    VertexMask { ao: u32, words: u32 },
    /// Per-instance attribute lowered from `instance_id * stride + offset` (`passes::instance_attr`).
    Instance {
        buffer_binding: u32,
        stride: u32,
        offset: u32,
        half: bool,
        ao: u32,
        words: u32,
        /// True when `instance_id` was masked to 16 bits (`first_instance + instance_count <= 65536`).
        bit16_id: bool,
    },
}

/// Pipeline vertex attribute descriptor entry (`MTLVertexAttributeDescriptor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexAttrDesc {
    pub location: u32,
    pub buffer_index: u32,
    pub offset: u64,
    pub format: AttrFormat,
}

/// Pipeline vertex buffer layout (`MTLVertexBufferLayoutDescriptor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexBufferLayout {
    pub buffer_index: u32,
    pub stride: u32,
    /// Step rate (only 1 is measured for both per-vertex and per-instance).
    pub step_rate: u32,
    pub inst: bool,
}

/// One vertex/instance buffer bound for a draw (`addr` = buffer VA + bind offset, `size` = bytes from `addr` to end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundVertexBuffer {
    pub buffer_index: u32,
    pub addr: u64,
    pub size: u32,
}

/// Driver-allocated vertex mask buffer for location 30 ([`vertex_mask_words`]), stride 16, per-vertex rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskBuffer {
    pub addr: u64,
    pub size: u32,
}

/// Vertex index range of the draw, used to validate buffer bounds and negative effective indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexIndexRange {
    Direct { first_vertex: u32, vertex_count: u32 },
    Indexed { min_index: i64, max_index: i64 },
}

/// Draw vertex and instance range for binding validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexDrawRange {
    pub indices: VertexIndexRange,
    pub first_instance: u32,
    pub instance_count: u32,
}

/// Output of [`bind_vertex_attrs`]: PDS code, data, and VDM metadata for `DrawPds` / `DrawOpts::vs_data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VertexFetchOut {
    pub bindings: Vec<Binding>,
    pub attrs: Vec<Attr>,
    pub code_vs: Vec<u32>,
    pub data_vs: Vec<u32>,
    /// Total words of the vertex PDS block including the 4-word preload, padded to 4.
    pub vs_words: usize,
    /// `VDM word 23 bits 22+` = `ceil(max(ao + n) / 2)`.
    pub vdm_w23_inputs: u32,
}

/// Driver-supplied vertex mask words for `location = 30` (`lower::vertex_mask(i)`), `count` vertices from 0
/// (stride 16 bytes = 4 `f32` words per vertex: `x = !(i & 1)`, `y = !(i & 2)`, `z = 1 - x`, `w = 1 - y`).
pub fn vertex_mask_words(count: u32) -> Vec<u32> {
    let mut w = Vec::with_capacity(4 * count as usize);
    for i in 0..count {
        let x = if i & 1 == 0 { 1.0f32 } else { 0.0f32 };
        let y = if i & 2 == 0 { 1.0f32 } else { 0.0f32 };
        w.extend([x.to_bits(), y.to_bits(), (1.0f32 - x).to_bits(), (1.0f32 - y).to_bits()]);
    }
    w
}

/// Resolve compiled vertex attribute requirements ([`VertexAttrReq`]) against the pipeline descriptor, bound buffers,
/// optional `vertex_id` mask buffer, and draw range into PDS fetch code/data. Refuses unmeasured shapes by name.
pub fn bind_vertex_attrs(
    reqs: &[VertexAttrReq],
    attr_descs: &[VertexAttrDesc],
    layouts: &[VertexBufferLayout],
    bound: &[BoundVertexBuffer],
    mask_buf: Option<MaskBuffer>,
    range: VertexDrawRange,
    vs_usc: u64,
    vs_hi: u32,
) -> Result<VertexFetchOut, String> {
    if reqs.is_empty() {
        return Err("vertex fetch with 0 attributes: use DOUTW/DOUTU without fetch".into());
    }
    if range.instance_count == 0 {
        return Err("instanceCount == 0".into());
    }
    let max_vertex_index = match range.indices {
        VertexIndexRange::Direct { first_vertex, vertex_count } => {
            if vertex_count == 0 {
                return Err("vertexCount == 0".into());
            }
            (first_vertex as u64)
                .checked_add(vertex_count as u64 - 1)
                .ok_or_else(|| "vertex index range overflow".to_string())?
        }
        VertexIndexRange::Indexed { min_index, max_index } => {
            if min_index < 0 {
                return Err(format!("negative effective vertex index {min_index}"));
            }
            if min_index > max_index {
                return Err(format!("empty indexed vertex range {min_index}..={max_index}"));
            }
            max_index as u64
        }
    };
    for (i, d) in attr_descs.iter().enumerate() {
        if attr_descs[..i].iter().any(|x| x.location == d.location) {
            return Err(format!("duplicate vertex attribute descriptor for location {}", d.location));
        }
    }
    for (i, l) in layouts.iter().enumerate() {
        if layouts[..i].iter().any(|x| x.buffer_index == l.buffer_index) {
            return Err(format!("duplicate vertex buffer layout for binding {}", l.buffer_index));
        }
    }
    for (i, b) in bound.iter().enumerate() {
        if bound[..i].iter().any(|x| x.buffer_index == b.buffer_index) {
            return Err(format!("duplicate bound vertex buffer at index {}", b.buffer_index));
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum BindKey {
        User(u32),
        Mask,
        Instance(u32),
    }

    struct ResolvedAttr {
        key: BindKey,
        binding: Binding,
        off: u64,
        ao: u32,
        n: u32,
    }

    let mut resolved = Vec::with_capacity(reqs.len());
    for req in reqs {
        match *req {
            VertexAttrReq::Vertex { location, ao, words, half } => {
                let desc = attr_descs
                    .iter()
                    .find(|d| d.location == location)
                    .ok_or_else(|| format!("vertex attribute location {location} missing from vertex descriptor"))?;
                let layout = layouts
                    .iter()
                    .find(|l| l.buffer_index == desc.buffer_index)
                    .ok_or_else(|| format!("vertex buffer layout for binding {} is missing", desc.buffer_index))?;
                if layout.step_rate == 0 {
                    return Err(format!(
                        "vertex binding {} step rate 0 (constant) was never captured",
                        desc.buffer_index
                    ));
                }
                if layout.step_rate != 1 {
                    return Err(format!(
                        "vertex binding {} step rate {} != 1 was never captured",
                        desc.buffer_index, layout.step_rate
                    ));
                }
                let fmt_words = desc.format.words()?;
                if desc.format.is_half() != half {
                    return Err(format!(
                        "vertex attribute location {location} format half={} does not match shader half={half}",
                        desc.format.is_half()
                    ));
                }
                if words == 0 || words > fmt_words {
                    return Err(format!(
                        "vertex attribute location {location} wants {words} words, format provides {fmt_words}"
                    ));
                }
                let buf = bound
                    .iter()
                    .find(|b| b.buffer_index == desc.buffer_index)
                    .ok_or_else(|| format!("vertex buffer {} is not bound", desc.buffer_index))?;
                resolved.push(ResolvedAttr {
                    key: BindKey::User(desc.buffer_index),
                    binding: Binding { stride: layout.stride, addr: buf.addr, size: buf.size, inst: layout.inst },
                    off: desc.offset,
                    ao,
                    n: words,
                });
            }
            VertexAttrReq::VertexMask { ao, words } => {
                if words != 4 {
                    return Err(format!("vertex_id mask attribute wants {words} words, expected 4"));
                }
                let mb = mask_buf.ok_or_else(|| {
                    "vertex_id mask attribute (location 30) requires a mask buffer".to_string()
                })?;
                resolved.push(ResolvedAttr {
                    key: BindKey::Mask,
                    binding: Binding { stride: 16, addr: mb.addr, size: mb.size, inst: false },
                    off: 0,
                    ao,
                    n: 4,
                });
            }
            VertexAttrReq::Instance { buffer_binding, stride, offset, half, ao, words, bit16_id } => {
                let inst_end = (range.first_instance as u64) + (range.instance_count as u64);
                if bit16_id && inst_end > 65536 {
                    return Err(format!(
                        "16-bit instance_id with baseInstance ({}) + instanceCount ({}) = {inst_end} > 65536",
                        range.first_instance, range.instance_count
                    ));
                }
                let max_words = if half { 2 } else { 4 };
                if words == 0 || words > max_words {
                    return Err(format!(
                        "instance attribute (binding {buffer_binding} half={half}) wants {words} words, expected 1..={max_words}"
                    ));
                }
                if layouts.iter().any(|l| l.buffer_index == buffer_binding) {
                    return Err(format!(
                        "buffer binding {buffer_binding} used by both vertex descriptor layout and per-instance load"
                    ));
                }
                let buf = bound
                    .iter()
                    .find(|b| b.buffer_index == buffer_binding)
                    .ok_or_else(|| format!("instance buffer binding {buffer_binding} is not bound"))?;
                resolved.push(ResolvedAttr {
                    key: BindKey::Instance(buffer_binding),
                    binding: Binding { stride, addr: buf.addr, size: buf.size, inst: true },
                    off: offset as u64,
                    ao,
                    n: words,
                });
            }
        }
    }

    resolved.sort_by_key(|r| (r.key, r.ao));
    let mut keys: Vec<BindKey> = Vec::new();
    let mut bindings: Vec<Binding> = Vec::new();
    let mut attrs: Vec<Attr> = Vec::new();
    for r in resolved {
        let bi = match keys.iter().position(|&k| k == r.key) {
            Some(i) => i,
            None => {
                keys.push(r.key);
                bindings.push(r.binding);
                bindings.len() - 1
            }
        };
        attrs.push(Attr { binding: bi, off: r.off, ao: r.ao, n: r.n });
    }
    if bindings.len() > 2 {
        return Err(format!(
            "{} vertex bindings: only 1 or 2 bindings were captured (VERTEX-NOTES 10.3, 11.3)",
            bindings.len()
        ));
    }

    for (bi, b) in bindings.iter().enumerate() {
        if b.inst {
            if range.first_instance != 0 {
                return Err(format!(
                    "firstInstance {} != 0 with instanced vertex fetch was never captured (v13 used 0)",
                    range.first_instance
                ));
            }
            let needed = (range.first_instance as u64 + range.instance_count as u64)
                .checked_mul(b.stride as u64)
                .ok_or_else(|| format!("instance binding {bi} byte span overflow"))?;
            if (b.size as u64) < needed {
                return Err(format!(
                    "instance binding {bi} size {} smaller than {needed} needed for {} instances * stride {}",
                    b.size, range.instance_count, b.stride
                ));
            }
        } else {
            let needed = (max_vertex_index + 1)
                .checked_mul(b.stride as u64)
                .ok_or_else(|| format!("vertex binding {bi} byte span overflow"))?;
            if (b.size as u64) < needed {
                return Err(format!(
                    "vertex binding {bi} size {} smaller than {needed} needed for vertex index {max_vertex_index} * stride {}",
                    b.size, b.stride
                ));
            }
        }
    }

    validate_fetch(&bindings, &attrs)?;
    let (code_vs, data_vs) = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        fetch: Some((bindings.clone(), attrs.clone())),
        dmas: vec![],
        usc: Some((vs_usc, vs_hi)),
    }
    .try_assemble()?;
    if 4 * code_vs.len() as u32 > SH_CODE - VS_CODE {
        return Err(format!(
            "vertex PDS code {} words exceeds {:#x} bytes before SH_CODE",
            code_vs.len(),
            SH_CODE - VS_CODE
        ));
    }
    let vs_words = r4(data_vs.len() + VS_PRELOAD);
    let vdm_w23_inputs = attrs.iter().map(|a| a.ao + a.n).max().unwrap_or(0).div_ceil(2);
    Ok(VertexFetchOut { bindings, attrs, code_vs, data_vs, vs_words, vdm_w23_inputs })
}

fn r4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// The vertex PDS program sees 4 words before its data [inf, VERTEX-NOTES 4: offset 0 fails 0/16 held out].
pub const VS_PRELOAD: usize = 4;

/// The draw's PDS fields (vtx.py `build`): everything the code and data area depend on.
#[derive(Clone, Debug)]
pub struct DrawPds {
    /// Vertex program: USC start and high word; `vb` = vertex fetch instead of the index DOUTW.
    pub vs_usc: u64,
    pub vs_hi: u32,
    pub vb: Option<(Vec<Binding>, Vec<Attr>)>,
    /// Fragment (per-draw) program: DMAs, optional USC start.
    pub fs_dmas: Option<Vec<(u64, u32, u32)>>,
    pub fs_usc: Option<(u64, u32)>,
    /// Shared program: DMAs, optional USC start.
    pub sh_dmas: Vec<(u64, u32, u32)>,
    pub sh_usc: Option<u64>,
    /// Per-render (eor) program and the terminate block (bg data = term + 0x30, eot data = term + 0x40).
    pub render_usc: u64,
    pub term: u64,
}

/// Where the draw's PDS code and data area sit (heap offsets; all captures) [meas].
pub const VS_CODE: u32 = 0x1da80;
pub const SH_CODE: u32 = 0x1db00;
pub const FS_CODE: u32 = 0x1dc00;
pub const DRAW_DATA: u32 = 0x1f000;

/// The draw's PDS objects: code of the vertex/shared/fragment programs and the data area, with each block's
/// offset in the area ("vs", "fs", "sh", "render", "bg", "eot").
pub struct DrawOut {
    pub code_vs: Vec<u32>,
    pub code_sh: Vec<u32>,
    pub code_fs: Option<Vec<u32>>,
    pub area: Vec<u32>,
    pub offsets: Vec<(&'static str, u32)>,
    /// Data area word count of the vertex and shared blocks (VDM words 23 / 3 carry it >> 2).
    pub vs_words: usize,
    pub sh_words: usize,
}

pub fn try_draw(f: &DrawPds) -> Result<DrawOut, String> {
    let vs = DmaProgram {
        preload: VS_PRELOAD,
        write: if f.vb.is_some() { None } else { Some((0x60, 0x8000_0001)) },
        fetch: f.vb.clone(),
        dmas: vec![],
        usc: Some((f.vs_usc, f.vs_hi)),
    };
    let (code_vs, vs_data) = vs.try_assemble()?;
    let mut blocks: Vec<(&'static str, Vec<u32>, usize)> = vec![("vs", vs_data.clone(), r4(vs_data.len() + VS_PRELOAD))];
    let mut code_fs = None;
    if let Some(d) = &f.fs_dmas {
        let (c, data) = DmaProgram { dmas: d.clone(), usc: f.fs_usc, ..Default::default() }.try_assemble()?;
        let n = r4(data.len());
        blocks.push(("fs", data, n));
        code_fs = Some(c);
    }
    let (code_sh, sh_data) = DmaProgram { dmas: f.sh_dmas.clone(), usc: f.sh_usc.map(|u| (u, 0)), ..Default::default() }.try_assemble()?;
    let sh_words = r4(sh_data.len());
    blocks.push(("sh", sh_data, sh_words));
    blocks.push(("render", vec![usc_exe(f.render_usc), 0, 0], 4));
    for (name, at) in [("bg", f.term + 0x30), ("eot", f.term + 0x40)] {
        blocks.push((name, vec![at as u32, (at >> 32) as u32, dma_ctrl(0, 1, true)], 4));
    }
    let mut area = Vec::new();
    let mut offsets = Vec::new();
    for (name, ws, size) in blocks {
        offsets.push((name, DRAW_DATA + 4 * area.len() as u32));
        area.extend(&ws);
        area.resize(area.len() + size - ws.len(), 0);
    }
    Ok(DrawOut { code_vs, code_sh, code_fs, area, offsets, vs_words: r4(vs_data.len() + VS_PRELOAD), sh_words })
}

pub fn draw(f: &DrawPds) -> DrawOut {
    try_draw(f).expect("pds::draw")
}

// ---------------------------------------------------------------- fixed-shape programs

/// `dout.U data[0:1], data[2] end` (= f4001002): starts the USC program named by its own data segment.
pub fn usc_start_code() -> u32 {
    dout(Dst::U, 0, 2, true)
}
/// `dout.D data[0:1], data[2] end` (= f4001000): one DMA, operands in its data segment.
pub fn dma_code() -> u32 {
    dout(Dst::D, 0, 2, true)
}

/// A USC-start descriptor (data {exe, hi, 0}) at `va` with its code `usc_start_code` 0x20 above [meas w14/w16:
/// the code reads the descriptor 0x20 below it]. `hi`: temps / bit 16 [unknown meaning, constant per program].
pub fn usc_start(name: &'static str, va: u64, usc: u64, hi: u32) -> Placed {
    let mut b = Block::new(name, 0x24);
    b.set(0, usc_exe(usc), Measured, "USC-start descriptor: exe >> 2");
    b.set(4, hi, Unknown, "USC-start descriptor high word (temps / bit 16, constant)");
    b.set(0x20, usc_start_code(), Measured, "dout.U data[0:1], data[2] end");
    Placed { va, block: b }
}

/// One context store/resume PDS program (8 of them, 0x40 apart): data {buffer, 0x43, 0x8000040c, 0x4000, exe, 0},
/// code at +0x30 `dout.W q0 -> w2, dout.W q2 -> w3, dout.U q3, w8 end` [meas w3; the three middle words are
/// constants of unknown meaning, fixed::CTX_DATA].
pub fn ctx_program(va: u64, buf: u64, usc: u64) -> Placed {
    let mut b = Block::new("context PDS program", 0x3c);
    b.set64(0, buf, Measured, "context buffer address");
    for (i, v) in crate::fixed::CTX_DATA.iter().enumerate() {
        b.set(8 + 4 * i, *v, Unknown, "context PDS data constant (DOUTW values)");
    }
    b.set64(0x18, usc_exe(usc) as u64, Measured, "context USC exe >> 2");
    b.set(0x30, dout(Dst::W, 0, 2, false), Measured, "dout.W q0, w2");
    b.set(0x34, dout(Dst::W, 2, 3, false), Measured, "dout.W q2, w3");
    b.set(0x38, dout(Dst::U, 3, 8, true), Measured, "dout.U q3, w8 end");
    Placed { va, block: b }
}

/// Every PDS block of the triangle render at `l` (the PDS heap does not move with the target size; the data
/// operands that point into the constants do). See OWNBYTES-NOTES.md for the hook-up.
pub fn render_blocks(l: &Layout) -> Vec<Placed> {
    use crate::fixed::*;
    let mut v = Vec::new();
    let at = |off: u32| PDS_HEAP + off as u64;
    // PDS heap page 0: two USC-start stubs [meas s0_2080: +0x20 (TA side) and +0x80 (3D side) needed; the
    // guessed halt at +0x100 is not needed and not generated].
    let mut p0 = Block::new("PDS page 0 stubs", 0x84);
    p0.set(0x20, usc_start_code(), Measured, "PDS page 0 +0x20: dout.U data[0:1], data[2] end (TA side)");
    p0.set(0x80, usc_start_code(), Measured, "PDS page 0 +0x80: dout.U data[0:1], data[2] end (3D side)");
    v.push(Placed { va: PDS_HEAP, block: p0 });
    for i in 0..8 {
        v.push(ctx_program(CTX_PDS + 0x40 * i as u64, CTX_BUF[i / 2], CTX_USC[i]));
    }
    v.push(usc_start("bg USC start", at(P_BG_DESC), U_BG, 0x10002));
    v.push(usc_start("prbg USC start", at(P_EOT_DESC), U_PRBG, 0x10002));
    v.push(usc_start("per-pixel USC start", at(P_PIX_DESC), U_PIX, 2));
    let mut spm = Block::new("descriptor of USC 0xe000249400", 4);
    spm.set(0, usc_exe(U_SPM), Measured, "descriptor of USC 0xe000249400 (named by nothing we know)");
    v.push(Placed { va: at(P_SPM_DESC), block: spm });
    for (name, off) in [("bg DMA code", P_BG_CODE), ("prbg DMA code", P_EOT_CODE)] {
        let mut b = Block::new(name, 4);
        b.set(0, dma_code(), Measured, "dout.D data[0:1], data[2] end");
        v.push(Placed { va: at(off), block: b });
    }
    // The draw (vtx.py build for rawtri's index-only triangle).
    let k = l.consts;
    let st = k + 0x110;
    let f = DrawPds {
        vs_usc: U_VS,
        vs_hi: 2,
        vb: None,
        fs_dmas: Some(vec![(k + 0x20, 1, 4)]),
        fs_usc: Some((U_FRAG, 2)),
        sh_dmas: vec![(k, 1, 7), (k + 0x100, 0xa, 4)],
        sh_usc: Some(U_SH),
        render_usc: U_EOR,
        term: st + 0x80,
    };
    let o = draw(&f);
    let code = |name: &'static str, ws: &[u32]| {
        let mut b = Block::new(name, 4 * ws.len());
        for (i, w) in ws.iter().enumerate() {
            let n = match Op::decode(*w) {
                Some(Op::Dout { dst: Dst::D, .. }) => "dout.D (DMA)",
                Some(Op::Dout { dst: Dst::W, .. }) => "dout.W (index word)",
                Some(Op::Dout { dst: Dst::U, .. }) => "dout.U (USC start)",
                _ => "PDS word",
            };
            b.set(4 * i, *w, Measured, n);
        }
        b
    };
    v.push(Placed { va: at(VS_CODE), block: code("vertex PDS code", &o.code_vs) });
    v.push(Placed { va: at(SH_CODE), block: code("shared PDS code", &o.code_sh) });
    if let Some(c) = &o.code_fs {
        v.push(Placed { va: at(FS_CODE), block: code("fragment PDS code", c) });
    }
    let mut a = Block::new("draw PDS data area", 4 * o.area.len());
    for (i, w) in o.area.iter().enumerate() {
        let kind: Kind = if *w == 2 { Unknown } else { Measured };
        a.set(4 * i, *w, kind, if *w == 2 { "USC start high word (2: temps?)" } else { "PDS data operand" });
    }
    v.push(Placed { va: at(DRAW_DATA), block: a });
    // Copy (TDM) program: DMA of the TDM stream, and the start of the copy USC program (not in any buffer).
    let mut t = Block::new("copy PDS", 0x124);
    t.set(0, dma_code(), Measured, "copy DMA code");
    t.set64(0x80, l.tdm_stream, Measured, "copy DMA source: TDM stream");
    t.set(0x88, dma_ctrl(0, 1, true), Measured, "copy DMA control");
    t.set(0x100, usc_exe(U_TDM), Measured, "copy USC exe >> 2 (program in no mapped buffer)");
    t.set(0x104, 2, Unknown, "copy USC descriptor high word");
    t.set(0x120, usc_start_code(), Measured, "copy USC-start code");
    v.push(Placed { va: at(P_TDM_CODE), block: t });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_words() {
        assert_eq!(usc_start_code(), 0xf400_1002);
        assert_eq!(dma_code(), 0xf400_1000);
        assert_eq!(Op::Fetch { stride_word: 4, base: 3, ctrl: 5, inst: false }.encode(), 0x0040_0195);
        for w in [0xf400_1002, 0xf000_1b01, 0xf800_3012, 0xd280_0000, 0xdcb4_0002, 0x0040_0195] {
            assert_eq!(Op::decode(w).map(Op::encode), Some(w), "{w:08x}");
        }
    }

    #[test]
    fn slots_first_fit() {
        let mut s = Slots::new(0);
        assert_eq!(s.put(&[1]), 0);
        assert_eq!(s.put(&[2, 3]), 2);
        assert_eq!(s.put(&[4]), 1);
        assert_eq!(s.words(), vec![1, 4, 2, 3]);
    }
}

#[cfg(test)]
mod no_guess {
    #[test]
    fn nothing_submitted_holds_a_guessed_word() {
        for p in crate::fixed::all_blocks(&crate::desc::Layout::vendor(&crate::desc::Target::new(32, 32))) {
            for w in &p.block.words {
                assert!(!matches!(super::Op::decode(*w), Some(super::Op::Halt | super::Op::Jump(_))), "{}", p.block.name);
            }
        }
    }
}
