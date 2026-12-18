//! `TranslateExecutor`: turns a committed [`CommandList`] into a description in the terms of
//! smelt-cmd (render: target, clear, draws, programs) and smelt-compute (CDM dispatch), then
//! checks it against what those builders can do today. It answers with the precise list of
//! what is missing, never a success: nothing here touches a GPU.
//!
//! What "today's builders" can do is stated from their READMEs (smelt/README.md,
//! smelt/smelt-compute/README.md, compiler/README.md, 2026-12-17); this crate does not link them
//! (other owners, and smelt-cmd has no Metal-shaped input yet). Each check names its source.

use crate::cmd::{Cmd, CommandList, Executor};
use crate::objects::{Bytes, FnRef};
use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::ObjId;
use reims_vgpu_vulkan::core::platform::types::NsErrorText;

pub use crate::cmd::library_hash;

const BGRA8: u64 = 80;
const RGBA8: u64 = 70;
const LOAD_CLEAR: u64 = 2;
const TRIANGLE: u64 = 3;
/// `MTLPrimitiveTypeTriangleStrip`.
pub const STRIP: u64 = 4;

/// The vertices `start..start + count` of a triangle strip as the index list of its triangles, each
/// in the strip's winding (Metal's: triangle k of an odd k takes its first two vertices swapped);
/// `None` for fewer than 3 vertices or indices past u32. No index buffer holds them (buffer 0, u32).
pub fn strip_as_list(start: u64, count: u64) -> Option<IndexDesc> {
    if count < 3 || start.checked_add(count)? > u64::from(u32::MAX) {
        return None;
    }
    let s = start as u32;
    let values = (0..(count - 2) as u32)
        .flat_map(|k| if k % 2 == 0 { [s + k, s + k + 1, s + k + 2] } else { [s + k + 1, s + k, s + k + 2] })
        .collect();
    Some(IndexDesc { index_type: 1, buffer: ObjId(0), offset: 0, values })
}

/// The indices of an indexed triangle strip as the index list of its triangles (u32), each in the
/// strip's winding as [`strip_as_list`]. Metal's indexed strips always restart at the type's all-ones
/// index (`index_type` 0: 0xFFFF, 1: 0xFFFFFFFF): each run between restarts is a strip of its own,
/// its winding counted from its own first triangle, and a run of fewer than 3 indices draws nothing.
/// `None` where no triangle is left.
pub fn indexed_strip_as_list(values: &[u32], index_type: u64) -> Option<Vec<u32>> {
    let restart = if index_type == 0 { 0xFFFF } else { u32::MAX };
    let mut out = Vec::new();
    for run in values.split(|v| *v == restart) {
        for (k, w) in run.windows(3).enumerate() {
            out.extend_from_slice(&if k % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] });
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The colour target of a pass.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetDesc {
    pub texture: ObjId,
    pub width: u64,
    pub height: u64,
    pub pixel_format: u64,
    pub resource_options: Option<u64>,
    pub usage: u64,
}

/// One draw, with everything it reads resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawDesc {
    pub primitive: u64,
    pub start: u64,
    pub count: u64,
    pub vertex_fn: FnRef,
    pub fragment_fn: Option<FnRef>,
    /// (index, bytes from the bound offset to the buffer's end, buffer, lent from the guest?)
    pub vertex_buffers: Vec<(u64, Vec<u8>, ObjId, bool)>,
    pub fragment_buffers: Vec<(u64, Vec<u8>, ObjId, bool)>,
    /// The pipeline the draw used.
    pub pipeline: ObjId,
    /// An indexed draw's indices: `count` above is the index count, `start` 0.
    pub index: Option<IndexDesc>,
    /// (index, texture) and (index, (min, mag, mip) filters) bound for the fragment stage.
    pub fragment_textures: Vec<(u64, ObjId)>,
    pub fragment_samplers: Vec<(u64, [u64; 3])>,
    /// Viewport and scissor as set in the pass (None: never set).
    pub viewport: Option<[f64; 6]>,
    pub scissor: Option<[u64; 4]>,
}

/// The index buffer of an indexed draw.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexDesc {
    /// 0: u16, 1: u32 (`MTLIndexType`).
    pub index_type: u64,
    pub buffer: ObjId,
    pub offset: u64,
    /// The indices as read from the buffer.
    pub values: Vec<u32>,
}

/// One render pass: colour attachment 0 and its draws.
#[derive(Debug, Clone, PartialEq)]
pub struct PassDesc {
    pub target: TargetDesc,
    pub load: u64,
    pub store: u64,
    /// The clear colour where the load action is Clear.
    pub clear: Option<[f64; 4]>,
    /// smelt-cmd's clear word (ABGR, unorm8, as `Desc::clear`), where there is a clear.
    pub clear_abgr: Option<u32>,
    pub draws: Vec<DrawDesc>,
    /// Colour attachments 1..: (index, texture, load, store).
    pub more: Vec<(u64, Option<ObjId>, u64, u64)>,
}

/// A texture-to-buffer copy (blit).
#[derive(Debug, Clone, PartialEq)]
pub struct ReadbackDesc {
    pub texture: ObjId,
    pub buffer: ObjId,
    pub buffer_lent: bool,
    pub origin: [u64; 3],
    pub size: [u64; 3],
    pub offset: u64,
    pub bytes_per_row: u64,
}

/// One compute dispatch.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputeDesc {
    pub function: FnRef,
    pub grid: [u64; 3],
    pub group: [u64; 3],
    pub buffers: Vec<(u64, ObjId, bool)>,
}

/// A committed command buffer, described for the builders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameDesc {
    pub passes: Vec<PassDesc>,
    pub readbacks: Vec<ReadbackDesc>,
    pub computes: Vec<ComputeDesc>,
}

/// What today's builders lack for a frame, one item per gap, in the order the frame meets them.
#[derive(Debug, Clone, PartialEq)]
pub enum Missing {
    /// The list names an object the commit did not keep, or a command outside an encoder.
    Malformed(String),
    /// Our own USC code for this function, from the AIR in its library. compiler/README
    /// (2026-12-17): smelt-shaderc does not emit USC for a whole vertex or fragment function yet
    /// (position/varying writes, vertex attribute and varying reads, float constants are unknown
    /// GPU operations), and smelt-cmd runs only the vendor's USC from tri.cmd.
    ShaderCompile { function: FnRef, stage: &'static str },
    /// Our own PDS programs for a render (vertex, shared, fragment, per-render, background).
    /// smelt-cmd takes them as `Programs` offsets into the vendor's tri.cmd; only smelt-compute
    /// builds its own PDS words, and only for CDM.
    RenderPdsPrograms,
    /// Vertex data read from a bound buffer. smelt/README: "vertex buffers are outside the
    /// model"; r09's 19 vertex-fetch words and 5 PDS address slots are not decoded.
    VertexBufferFetch { index: u64, buffer: ObjId },
    /// A fragment uniform read from a bound buffer. smelt-cmd's fragment program DMAs one ABGR
    /// word from its own constants block (`Draw::colour`); a DMA from a buffer the guest owns at
    /// the guest's address is not built.
    FragmentBufferRead { index: u64, buffer: ObjId },
    /// A target outside smelt-cmd's measured sizes (32x32, 64x64 without `force`).
    TargetSize { width: u64, height: u64 },
    /// A colour format smelt-cmd has no `Format` for (it has RGBA8 and BGRA8).
    TargetFormat { pixel_format: u64 },
    /// A load action other than Clear (smelt-cmd always clears; Load/DontCare are not modelled).
    LoadAction { load: u64 },
    /// A pass with no draw: smelt/README "clear-only ... outside the model" (r05).
    ClearOnlyPass,
    /// More than one draw in a pass (smelt-cmd: one draw).
    DrawCount { draws: usize },
    /// A primitive other than triangles, or a vertex count that is not a multiple of 3.
    Primitive { primitive: u64, count: u64 },
    /// Buffers whose bytes are the guest's own memory (region blocks lent to core). smelt-kmd
    /// allocates its own PMRs only: importing the guest's pages into the GPU's address space is
    /// not built.
    GuestMemoryImport { buffers: Vec<ObjId> },
    /// A copy of the target into a buffer the guest named. smelt-cmd's 137.4 copy writes its own
    /// linear buffer at the vendor layout's address for the size; a destination address, offset and
    /// pitch from the guest are not built.
    ReadbackDestination { buffer: ObjId },
    /// A compute dispatch's limits in smelt-compute (one buffer, 1..=64 constants, one page of
    /// code).
    ComputeLimit(String),
    /// Fixed-function render state other than its default (a viewport or scissor that is not the
    /// whole target, face culling). smelt-cmd's ISP/PPP words are copied from tri.cmd; which
    /// words carry viewport, scissor and cull is not decoded.
    RenderState(String),
    /// Running it at all: this crate does not link smelt-kmd yet; an executor that kicks TA/3D/
    /// TDM/CDM and turns the fence into the command buffer's status is the last step.
    KmdSubmission,
}

/// What one commit became.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub frame: FrameDesc,
    pub missing: Vec<Missing>,
}

/// Describes each committed list and records the report. Every submit fails (no GPU), with the
/// missing list as the NSError's description.
#[derive(Default)]
pub struct TranslateExecutor {
    pub reports: Mutex<Vec<Report>>,
}

impl Executor for TranslateExecutor {
    fn submit(&self, list: CommandList) -> Result<(), NsErrorText> {
        let report = translate(&list);
        let description = format!("smelt cannot run this command buffer yet; missing: {:?}", report.missing);
        self.reports.lock().push(report);
        Err(NsErrorText { domain: "SmeltPvrPlatform".into(), code: 3, description })
    }
}

fn bound(list: &CommandList, buffer: ObjId, offset: u64) -> Option<(Vec<u8>, bool)> {
    let b = list.refs.buffers.get(&buffer)?;
    let d = b.0.d.lock();
    let all = d.bytes.snapshot();
    let from = usize::try_from(offset).ok()?.min(all.len());
    Some((all[from..].to_vec(), matches!(d.bytes, Bytes::Lent { .. })))
}

/// The description, and the check against today's builders.
pub fn translate(list: &CommandList) -> Report {
    let mut frame = FrameDesc::default();
    let mut bad = Vec::new();
    #[derive(PartialEq)]
    enum Enc {
        None,
        Render,
        Blit,
        Compute,
    }
    let mut enc = Enc::None;
    let mut pipeline: Option<(FnRef, Option<FnRef>)> = None;
    let mut vbs: Vec<(u64, Vec<u8>, ObjId, bool)> = Vec::new();
    let mut fbs: Vec<(u64, Vec<u8>, ObjId, bool)> = Vec::new();
    let mut kernel: Option<FnRef> = None;
    let mut cbufs: Vec<(u64, ObjId, bool)> = Vec::new();
    // Render state set in this pass, as recorded: viewport, scissor, cull mode.
    let mut viewport: Option<[f64; 6]> = None;
    let mut scissor: Option<[u64; 4]> = None;
    let mut cull = 0u64;
    let mut tex: Vec<(u64, ObjId)> = Vec::new();
    let mut smp: Vec<(u64, [u64; 3])> = Vec::new();
    let mut pipe: Option<ObjId> = None;
    fn set(v: &mut Vec<(u64, Vec<u8>, ObjId, bool)>, e: (u64, Vec<u8>, ObjId, bool)) {
        v.retain(|x| x.0 != e.0);
        v.push(e);
    }
    for c in &list.cmds {
        match c {
            Cmd::BeginRender { color0, load, store, clear } => {
                enc = Enc::Render;
                pipeline = None;
                vbs.clear();
                fbs.clear();
                (viewport, scissor, cull) = (None, None, 0);
                let Some(t) = color0.and_then(|id| list.refs.textures.get(&id)) else {
                    bad.push(Missing::Malformed("render pass without a kept colour attachment 0".into()));
                    continue;
                };
                let d = t.0.d.lock().desc;
                let is_clear = *load == LOAD_CLEAR;
                frame.passes.push(PassDesc {
                    target: TargetDesc {
                        texture: color0.unwrap(),
                        width: d.width,
                        height: d.height,
                        pixel_format: d.pixel_format,
                        resource_options: d.resource_options,
                        usage: d.usage,
                    },
                    load: *load,
                    store: *store,
                    clear: is_clear.then_some(*clear),
                    clear_abgr: is_clear.then(|| abgr(*clear)),
                    draws: Vec::new(),
                    more: Vec::new(),
                });
                (tex, smp) = (Vec::new(), Vec::new());
                pipe = None;
            }
            Cmd::SetRenderPipeline(id) => match list.refs.render_pipelines.get(id) {
                Some(p) => {
                    let d = p.0.d.lock();
                    pipeline = Some((d.vertex.clone(), d.fragment.clone()));
                    pipe = Some(*id);
                }
                None => bad.push(Missing::Malformed(format!("render pipeline {id:?} not kept"))),
            },
            Cmd::SetVertexBuffer { buffer, offset, index } => match bound(list, *buffer, *offset) {
                Some((bytes, lent)) => set(&mut vbs, (*index, bytes, *buffer, lent)),
                None => bad.push(Missing::Malformed(format!("vertex buffer {buffer:?} not kept"))),
            },
            Cmd::SetFragmentBuffer { buffer, offset, index } => match bound(list, *buffer, *offset) {
                Some((bytes, lent)) => set(&mut fbs, (*index, bytes, *buffer, lent)),
                None => bad.push(Missing::Malformed(format!("fragment buffer {buffer:?} not kept"))),
            },
            Cmd::SetViewport(v) => viewport = Some(*v),
            Cmd::SetScissor(r) => scissor = Some(*r),
            Cmd::SetCullMode(m) => cull = *m,
            Cmd::SetFrontFacing(_) => {} // matters only with culling, which is reported itself
            Cmd::ColorAttachment { index, texture, load, store } => match frame.passes.last_mut().filter(|_| enc == Enc::Render) {
                Some(p) => p.more.push((*index, *texture, *load, *store)),
                None => bad.push(Missing::Malformed("colour attachment outside a render pass".into())),
            },
            Cmd::SetFragmentTexture { texture, index } => {
                tex.retain(|x| x.0 != *index);
                if let Some(t) = texture {
                    tex.push((*index, *t));
                }
            }
            Cmd::SetFragmentSampler { filters, index } => {
                smp.retain(|x| x.0 != *index);
                if let Some(f) = filters {
                    smp.push((*index, *f));
                }
            }
            Cmd::Draw { .. } | Cmd::DrawIndexed { .. } => {
                let (mut primitive, mut start, mut count) = match c {
                    Cmd::Draw { primitive, start, count } => (*primitive, *start, *count),
                    Cmd::DrawIndexed { primitive, count, .. } => (*primitive, 0, *count),
                    _ => unreachable!(),
                };
                let mut index = None;
                // A triangle strip (no captured draw path takes one, pvr/DRAWS-NOTES.md) is drawn as the
                // indexed triangle list of the same triangles: pure index math, no encoding of its own.
                if let Cmd::Draw { primitive: STRIP, .. } = c {
                    index = strip_as_list(start, count);
                    if index.is_none() {
                        bad.push(Missing::Malformed(format!("triangle strip of {count} vertices")));
                        continue;
                    }
                    (primitive, start, count) = (TRIANGLE, 0, index.as_ref().map_or(0, |i| i.values.len() as u64));
                }
                if let Cmd::DrawIndexed { count: n, index_type, buffer, offset, .. } = c {
                    let w = if *index_type == 0 { 2 } else { 4 };
                    let values = bound(list, *buffer, *offset).and_then(|(b, _)| {
                        let b = b.get(..usize::try_from(*n).ok()?.checked_mul(w)?)?.to_vec();
                        Some(b.chunks(w).map(|c| if w == 2 { u32::from(u16::from_le_bytes([c[0], c[1]])) } else { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) }).collect::<Vec<u32>>())
                    });
                    // An indexed triangle strip: the same triangles as an index list, as a plain strip (restarts split it).
                    let values = match values {
                        Some(v) if primitive == STRIP => match indexed_strip_as_list(&v, *index_type) {
                            Some(list) => {
                                (primitive, count) = (TRIANGLE, list.len() as u64);
                                index = Some(IndexDesc { index_type: 1, buffer: ObjId(0), offset: 0, values: list });
                                None
                            }
                            None => {
                                bad.push(Missing::Malformed(format!("indexed triangle strip of {} indices: no triangle", v.len())));
                                continue;
                            }
                        },
                        v => v,
                    };
                    match values {
                        _ if index.is_some() => {}
                        Some(values) => index = Some(IndexDesc { index_type: *index_type, buffer: *buffer, offset: *offset, values }),
                        None => {
                            bad.push(Missing::Malformed(format!("index buffer {buffer:?}: {n} indices not kept")));
                            continue;
                        }
                    }
                }
                let (Some(pass), Some((v, f)), Some(pid)) = (frame.passes.last_mut().filter(|_| enc == Enc::Render), pipeline.clone(), pipe) else {
                    bad.push(Missing::Malformed("draw outside a render pass or without a pipeline".into()));
                    continue;
                };
                let (w, h) = (pass.target.width, pass.target.height);
                if let Some(vp) = viewport.filter(|vp| *vp != [0.0, 0.0, w as f64, h as f64, 0.0, 1.0]) {
                    bad.push(Missing::RenderState(format!("viewport {vp:?} (not the whole {w}x{h} target)")));
                }
                if let Some(r) = scissor.filter(|r| *r != [0, 0, w, h]) {
                    bad.push(Missing::RenderState(format!("scissor {r:?} (not the whole {w}x{h} target)")));
                }
                if cull != 0 {
                    bad.push(Missing::RenderState(format!("cull mode {cull}")));
                }
                pass.draws.push(DrawDesc {
                    primitive,
                    start,
                    count,
                    vertex_fn: v,
                    fragment_fn: f,
                    vertex_buffers: vbs.clone(),
                    fragment_buffers: fbs.clone(),
                    pipeline: pid,
                    index: index.take(),
                    fragment_textures: tex.clone(),
                    fragment_samplers: smp.clone(),
                    viewport,
                    scissor,
                });
            }
            Cmd::BeginBlit => enc = Enc::Blit,
            Cmd::CopyTextureToBuffer { texture, origin, size, buffer, offset, bytes_per_row, .. } => {
                let lent = list.refs.buffers.get(buffer).map(|b| matches!(b.0.d.lock().bytes, Bytes::Lent { .. }));
                if enc != Enc::Blit || lent.is_none() || !list.refs.textures.contains_key(texture) {
                    bad.push(Missing::Malformed("copy outside a blit encoder or of objects not kept".into()));
                    continue;
                }
                frame.readbacks.push(ReadbackDesc {
                    texture: *texture,
                    buffer: *buffer,
                    buffer_lent: lent.unwrap_or(false),
                    origin: *origin,
                    size: *size,
                    offset: *offset,
                    bytes_per_row: *bytes_per_row,
                });
            }
            Cmd::BeginCompute => {
                enc = Enc::Compute;
                kernel = None;
                cbufs.clear();
            }
            Cmd::SetComputePipeline(id) => match list.refs.compute_pipelines.get(id) {
                Some(p) => kernel = Some(p.0.d.lock().function.clone()),
                None => bad.push(Missing::Malformed(format!("compute pipeline {id:?} not kept"))),
            },
            Cmd::SetComputeBuffer { buffer, index, .. } => {
                let lent = list.refs.buffers.get(buffer).is_some_and(|b| matches!(b.0.d.lock().bytes, Bytes::Lent { .. }));
                cbufs.retain(|x| x.0 != *index);
                cbufs.push((*index, *buffer, lent));
            }
            Cmd::DispatchThreads { grid, group } => match (&kernel, enc == Enc::Compute) {
                (Some(k), true) => frame.computes.push(ComputeDesc { function: k.clone(), grid: *grid, group: *group, buffers: cbufs.clone() }),
                _ => bad.push(Missing::Malformed("dispatch outside a compute encoder or without a pipeline".into())),
            },
            Cmd::EndEncoding => enc = Enc::None,
        }
    }
    let mut missing = bad;
    missing.extend(check(&frame));
    Report { frame, missing }
}

/// unorm8 of each channel, packed ABGR (smelt-cmd's clear word).
fn abgr(c: [f64; 4]) -> u32 {
    let u = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    u(c[3]) << 24 | u(c[2]) << 16 | u(c[1]) << 8 | u(c[0])
}

/// What today's builders lack for `frame`, in the order the frame meets it: shaders first
/// (nothing runs without them), then the render programs, the data the draws read, the target,
/// the guest's memory, the readback, compute, and the submission.
pub fn check(frame: &FrameDesc) -> Vec<Missing> {
    let mut m = Vec::new();
    let shader = |m: &mut Vec<Missing>, f: &FnRef, stage| {
        if !m.iter().any(|x| matches!(x, Missing::ShaderCompile { function, .. } if function == f)) {
            m.push(Missing::ShaderCompile { function: f.clone(), stage });
        }
    };
    for p in &frame.passes {
        for d in &p.draws {
            shader(&mut m, &d.vertex_fn, "vertex");
            if let Some(f) = &d.fragment_fn {
                shader(&mut m, f, "fragment");
            }
        }
    }
    for c in &frame.computes {
        shader(&mut m, &c.function, "kernel");
    }
    if frame.passes.iter().any(|p| !p.draws.is_empty()) {
        m.push(Missing::RenderPdsPrograms);
    }
    let mut lent: Vec<ObjId> = Vec::new();
    let mut note = |id: ObjId, is_lent: bool| {
        if is_lent && !lent.contains(&id) {
            lent.push(id);
        }
    };
    for p in &frame.passes {
        for d in &p.draws {
            for (index, _, b, l) in &d.vertex_buffers {
                m.push(Missing::VertexBufferFetch { index: *index, buffer: *b });
                note(*b, *l);
            }
            for (index, _, b, l) in &d.fragment_buffers {
                m.push(Missing::FragmentBufferRead { index: *index, buffer: *b });
                note(*b, *l);
            }
            if d.primitive != TRIANGLE || d.count % 3 != 0 {
                m.push(Missing::Primitive { primitive: d.primitive, count: d.count });
            }
        }
        let t = &p.target;
        if !matches!((t.width, t.height), (32, 32) | (64, 64)) {
            m.push(Missing::TargetSize { width: t.width, height: t.height });
        }
        if t.pixel_format != BGRA8 && t.pixel_format != RGBA8 {
            m.push(Missing::TargetFormat { pixel_format: t.pixel_format });
        }
        if p.load != LOAD_CLEAR {
            m.push(Missing::LoadAction { load: p.load });
        }
        match p.draws.len() {
            0 => m.push(Missing::ClearOnlyPass),
            1 => {}
            n => m.push(Missing::DrawCount { draws: n }),
        }
    }
    for r in &frame.readbacks {
        note(r.buffer, r.buffer_lent);
    }
    for c in &frame.computes {
        for (_, b, l) in &c.buffers {
            note(*b, *l);
        }
    }
    if !lent.is_empty() {
        m.push(Missing::GuestMemoryImport { buffers: lent });
    }
    for r in &frame.readbacks {
        m.push(Missing::ReadbackDestination { buffer: r.buffer });
    }
    for c in &frame.computes {
        if c.buffers.len() > 1 {
            m.push(Missing::ComputeLimit(format!("{} buffers bound; smelt-compute measures one", c.buffers.len())));
        }
    }
    if !(frame.passes.is_empty() && frame.readbacks.is_empty() && frame.computes.is_empty()) {
        m.push(Missing::KmdSubmission);
    }
    m
}

#[cfg(test)]
mod strip_tests {
    use super::strip_as_list;

    #[test]
    fn strip_becomes_a_list_in_its_winding() {
        assert_eq!(strip_as_list(0, 4).unwrap().values, vec![0, 1, 2, 2, 1, 3]);
        assert_eq!(strip_as_list(2, 5).unwrap().values, vec![2, 3, 4, 4, 3, 5, 4, 5, 6]);
        assert!(strip_as_list(0, 2).is_none());
    }

    #[test]
    fn indexed_strips_are_lists_split_at_restarts() {
        use super::indexed_strip_as_list as l;
        assert_eq!(l(&[5, 6, 7, 8], 1).unwrap(), vec![5, 6, 7, 7, 6, 8]);
        assert_eq!(l(&[0, 1, 2, 0xFFFF, 3, 4, 5, 6], 0).unwrap(), vec![0, 1, 2, 3, 4, 5, 5, 4, 6]);
        assert_eq!(l(&[0, 1, 2, 0xFFFF], 0).unwrap(), vec![0, 1, 2]);
        assert!(l(&[0, 1, u32::MAX, 2], 1).is_none());
    }
}
