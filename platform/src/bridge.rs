//! Gap (a) of the hybrid hook: the pass reims-vgpu-vulkan's render encoder recorded for the offload
//! hook (`offload::PassRecord`, plain data) as the `CommandList` `pvrexec::plan_ios` takes, the same
//! list core's decoder builds on `PvrPlatform` for the same pass (tests/ios_rings.rs compares them).
//!
//! It accepts only what `m4.rs` records (and refuses what M4 refuses): any other command, a
//! pipeline state made before the hook was on, a function of a library whose bytes were not hashed,
//! an unreadable buffer, is a [`Refusal`] naming its class, never a default.

use std::sync::Arc;

use reims_vgpu_vulkan::core::platform::ObjId;
use reims_vgpu_vulkan::core::platform::values::TextureDesc;
use reims_vgpu_vulkan::offload::{PassRecord, RecCmd, RecFn, RecPipeline};

use crate::cmd::{Cmd, CommandList, Refs};
use crate::objects::{
    BufferData, Bytes, FnRef, PvrBuffer, PvrRenderPipeline, PvrTexture, RenderPipelineData, TextureData, VertexLayout,
};

/// Why a recorded pass has no command list: a stable class (the refusal counter's key) and a detail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub class: String,
    pub detail: String,
}

fn no(class: &str, detail: impl Into<String>) -> Refusal {
    Refusal { class: class.to_owned(), detail: detail.into() }
}

/// The queue's fence pair: ordering between this queue's passes, which the hook offers in commit
/// order (as the decoded fixture leaves them out, tests/ios_rings.rs); skipped, not refused.
pub(crate) const FENCES: [&str; 2] = ["updateFence:afterStages:", "waitForFence:beforeStages:"];

/// The draws a record holds (the counter's second count).
pub fn draws(rec: &PassRecord) -> u64 {
    rec.cmds
        .iter()
        .filter(|c| {
            matches!(c, RecCmd::Draw { .. } | RecCmd::DrawIndexed { .. } | RecCmd::DrawInstanced { .. } | RecCmd::DrawIndexedInstanced { .. })
        })
        .count() as u64
}

/// `rec` as one render pass's command list. Buffer bytes are read last, after everything else
/// was accepted (they are the costly part).
pub fn command_list(rec: &PassRecord) -> Result<CommandList, Refusal> {
    let mut colors = rec.colors.clone();
    colors.sort_by_key(|c| c.index);
    let c0 = colors.first().filter(|c| c.index == 0).ok_or_else(|| no("bridge-attachment", "no colour attachment 0"))?;
    let mut refs = Refs::default();
    let mut cmds = vec![Cmd::BeginRender {
        color0: Some(ObjId(c0.texture)),
        load: c0.load,
        store: c0.store,
        clear: c0.clear.map(f64::from_bits),
    }];
    for c in &colors[1..] {
        cmds.push(Cmd::ColorAttachment { index: c.index, texture: Some(ObjId(c.texture)), load: c.load, store: c.store });
    }
    let mut buffers = Vec::new();
    let mut buffer = |id: u64| {
        buffers.push(id);
        ObjId(id)
    };
    // The buffer bound at each (vertex, fragment) index in this pass: an offset-only command
    // rebinds it at the new offset (Metal's meaning), as the full setter the command list has.
    let (mut vb, mut fb) = (std::collections::HashMap::new(), std::collections::HashMap::new());
    // Track whether any draw in this pass executes with a non-default (active) depth/stencil state.
    let mut ds_enabled = false;
    let mut any_draw_with_ds = false;
    for c in &rec.cmds {
        if let RecCmd::Other(sel) = c
            && FENCES.contains(sel)
        {
            continue;
        }
        cmds.push(match c {
            RecCmd::Pipeline(Some(id)) => Cmd::SetRenderPipeline(ObjId(*id)),
            RecCmd::Pipeline(None) => return Err(no("bridge-pipeline", "nil, or no recorded descriptor (a display value pipeline, or made with the hook off)")),
            RecCmd::VertexBuffer { buffer: b, offset, index } => {
                vb.insert(*index, *b);
                Cmd::SetVertexBuffer { buffer: buffer(*b), offset: *offset, index: *index }
            }
            RecCmd::FragmentBuffer { buffer: b, offset, index } => {
                fb.insert(*index, *b);
                Cmd::SetFragmentBuffer { buffer: buffer(*b), offset: *offset, index: *index }
            }
            RecCmd::VertexBufferOffset { offset, index } => match vb.get(index) {
                Some(b) => Cmd::SetVertexBuffer { buffer: ObjId(*b), offset: *offset, index: *index },
                None => return Err(no("bridge-buffer-offset", format!("vertex index {index}: no buffer bound in this pass"))),
            },
            RecCmd::FragmentBufferOffset { offset, index } => match fb.get(index) {
                Some(b) => Cmd::SetFragmentBuffer { buffer: ObjId(*b), offset: *offset, index: *index },
                None => return Err(no("bridge-buffer-offset", format!("fragment index {index}: no buffer bound in this pass"))),
            },
            // Track depth/stencil state across the pass:
            // - If all pipelines have depth_pixel_format == 0 && stencil_pixel_format == 0,
            //   Metal has no depth/stencil attachment so setDepthStencilState: is a no-op.
            // - If a pipeline has depth_pixel_format != 0 || stencil_pixel_format != 0,
            //   pipeline() below accepts it ONLY when no draw executes with ds_enabled == true
            //   (i.e. depth/stencil test and write are disabled on every draw in the pass).
            RecCmd::DepthStencil { disabled } => {
                ds_enabled = !*disabled;
                continue;
            }
            RecCmd::DrawInstanced { instances, .. } | RecCmd::DrawIndexedInstanced { instances, .. } if *instances != 1 => {
                return Err(no("bridge-instances", format!("{instances} instances: the command list draws one (no instance count in Cmd::Draw/DrawIndexed)")));
            }
            RecCmd::DrawInstanced { primitive: p @ (3 | 4), start, count, .. } => {
                any_draw_with_ds |= ds_enabled;
                Cmd::Draw { primitive: *p, start: *start, count: *count }
            }
            RecCmd::DrawIndexedInstanced { primitive: p @ (3 | 4), count, index_type, buffer: b, offset, .. } if *index_type <= 1 => {
                any_draw_with_ds |= ds_enabled;
                Cmd::DrawIndexed { primitive: *p, count: *count, index_type: *index_type, buffer: buffer(*b), offset: *offset }
            }
            RecCmd::FragmentTexture { texture, index } => Cmd::SetFragmentTexture { texture: texture.map(ObjId), index: *index },
            RecCmd::FragmentSampler { filters, index, .. } => Cmd::SetFragmentSampler { filters: *filters, index: *index },
            RecCmd::Viewport(v) => Cmd::SetViewport(v.map(f64::from_bits)),
            RecCmd::Scissor(r) => Cmd::SetScissor(*r),
            RecCmd::CullMode(m) if *m <= 2 => Cmd::SetCullMode(*m),
            RecCmd::FrontFacing(w) if *w <= 1 => Cmd::SetFrontFacing(*w),
            // 4: triangle strip, which translate draws as an indexed triangle list (strip_as_list,
            // indexed_strip_as_list).
            RecCmd::Draw { primitive: p @ (3 | 4), start, count } => {
                any_draw_with_ds |= ds_enabled;
                Cmd::Draw { primitive: *p, start: *start, count: *count }
            }
            RecCmd::DrawIndexed { primitive: p @ (3 | 4), count, index_type, buffer: b, offset } if *index_type <= 1 => {
                any_draw_with_ds |= ds_enabled;
                Cmd::DrawIndexed { primitive: *p, count: *count, index_type: *index_type, buffer: buffer(*b), offset: *offset }
            }
            RecCmd::Other(sel) => return Err(no(&format!("bridge-command:{sel}"), *sel)),
            other => return Err(no("bridge-command:value", format!("{other:?}"))),
        });
    }
    cmds.push(Cmd::EndEncoding);
    for (id, p) in &rec.pipelines {
        refs.render_pipelines.insert(ObjId(*id), pipeline(p, any_draw_with_ds)?);
    }
    for c in &rec.cmds {
        if let RecCmd::Pipeline(Some(id)) = c
            && !rec.pipelines.contains_key(id)
        {
            return Err(no("bridge-pipeline", format!("{id:#x} not recorded")));
        }
    }
    let is_display_present = rec.pipelines.values().any(|p| {
        p.vertex.name == "displayPresentVertex"
            && p.fragment.as_ref().is_some_and(|f| f.name == "displayPresentFragment")
    });
    let present_tex_id = if is_display_present {
        rec.cmds.iter().find_map(|c| match c {
            RecCmd::FragmentTexture { index: 0, texture: Some(id) } => Some(*id),
            _ => None,
        })
    } else {
        None
    };
    for (id, t) in &rec.textures {
        let desc = TextureDesc {
            texture_type: t.texture_type,
            pixel_format: t.pixel_format,
            width: t.width,
            height: t.height,
            depth: t.depth,
            mipmap_level_count: t.mipmap_level_count,
            sample_count: t.sample_count,
            array_length: t.array_length,
            usage: t.usage,
            ..TextureDesc::default()
        };
        // Passes whose sampled texture is copied (5.4 MB each): enough to outlast the vendor grab of displayPresent, which
        // takes 8 or more passes (shadow104 ran out at 8 and never had a texture to bind).
        // Replace mode reads each frame's.
        let max_reads = if replacing() { usize::MAX } else { 64 };
        static READ_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        // Pixels that come with the pass's own command buffer are not read here: the job takes them after Vulkan's fence
        // (`guest_tex::fill_late`).
        let late = t.late.clone().filter(|_| present_tex_id == Some(*id) && texture_read_due());
        let bytes = if t.late.is_none()
            && present_tex_id == Some(*id)
            && t.width > 0
            && t.height > 0
            && texture_read_due()
            && READ_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < max_reads
        {
            let bpp = crate::caps::bpp(t.pixel_format).unwrap_or(4) as usize;
            let began = std::time::Instant::now();
            let b = t.bytes(t.width as usize * bpp);
            crate::iosgpu::klog!("smelt-hybrid: bridge: sampled texture read in {} us", began.elapsed().as_micros());
            if b.is_none() {
                eprintln!("smelt-hybrid: bridge present_tex id={id:#x} {}x{} fmt={} bytes() returned None", t.width, t.height, t.pixel_format);
            }
            b.map(Vec::into_boxed_slice).unwrap_or_default()
        } else {
            Box::default()
        };
        refs.textures.insert(ObjId(*id), PvrTexture::make_late(TextureData { desc, bytes }, late));
    }
    for id in buffers {
        if refs.buffers.contains_key(&ObjId(id)) {
            continue;
        }
        let b = rec.buffers.get(&id).ok_or_else(|| no("bridge-buffer", format!("{id:#x} not recorded")))?;
        let bytes = b.bytes().ok_or_else(|| no("bridge-buffer", format!("{id:#x}: not readable on the CPU")))?;
        refs.buffers.insert(ObjId(id), PvrBuffer::make(BufferData { bytes: Bytes::Own(bytes.into_boxed_slice()), options: 0 }));
    }
    Ok(CommandList { command_buffer: ObjId::default(), cmds, refs })
}

/// A recorded pipeline's push block as [`crate::pushbind`] takes it.
#[cfg(feature = "ui")]
pub fn push(p: &reims_vgpu_vulkan::offload::PushFields) -> crate::pushbind::Push {
    use crate::pushbind::{Binding, Field, Kind, Push, Stage};
    use reims_vgpu_vulkan::offload::PushValue as V;
    let kind = |v| match v {
        V::Buffer { slot, mask } => Kind::Buffer { slot, mask },
        V::Bounds { slot } => Kind::Bounds { slot },
        V::Texture { slot } => Kind::Texture { slot },
        V::Sampler { slot } => Kind::Sampler { slot },
        V::ZeroAddress => Kind::ZeroAddress,
        V::ConstexprSampler => Kind::ConstexprSampler,
        V::FetchedColor { color } => Kind::FetchedColor { color },
        V::Other(name) => Kind::Other(name),
    };
    Push {
        len: p.len,
        ranges: p.ranges,
        // A field in a parameter block is left out: `blocks` refuses the pipeline.
        fields: p.fields.iter().filter(|f| !f.in_block)
            .map(|f| Field { stage: if f.stage == 0 { Stage::Vertex } else { Stage::Fragment }, offset: f.offset, kind: kind(f.value) }).collect(),
        blocks: p.blocks.map(|b| b.map(|(len, _)| len)),
        bindings: p.bindings.iter().map(|&(binding, slot, stride)| Binding { binding, slot, stride }).collect(),
    }
}

fn fn_ref(f: &Arc<RecFn>) -> Result<FnRef, Refusal> {
    let library_hash = f.library_hash.ok_or_else(|| no("bridge-library", format!("{}: library made before the hook was on", f.name)))?;
    Ok(FnRef { library_hash, function: f.name.clone(), constants: f.constants.clone() })
}

/// As `m4::render_pipeline` keeps a pipeline (and refuses what it refuses).
fn pipeline(p: &RecPipeline, any_draw_with_ds: bool) -> Result<PvrRenderPipeline, Refusal> {
    if p.raster_sample_count > 1 {
        return Err(no("bridge-pipeline:multisample", format!("raster_sample_count={}", p.raster_sample_count)));
    }
    if p.depth_pixel_format != 0 || p.stencil_pixel_format != 0 {
        if any_draw_with_ds {
            return Err(no(
                "bridge-pipeline:depth-stencil",
                format!("depth={} stencil={}", p.depth_pixel_format, p.stencil_pixel_format),
            ));
        }
        static LOGGED_DS_RELAX: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !LOGGED_DS_RELAX.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!(
                "smelt-hybrid: bridge accepting depth={} stencil={} pipeline (no draw has depth/stencil enabled)",
                p.depth_pixel_format, p.stencil_pixel_format
            );
        }
    }
    if let Some((_, f)) = p.colors.iter().find(|(_, f)| crate::caps::kept_bpp(*f).is_none()) {
        return Err(no("bridge-pipeline:format", format!("colour format {f}")));
    }
    Ok(PvrRenderPipeline::make(RenderPipelineData {
        vertex: fn_ref(&p.vertex)?,
        fragment: p.fragment.as_ref().map(fn_ref).transpose()?,
        // The AIR is not kept by the hook; plan_ios does not read it (only the M4 executor's own compile does).
        fragment_air: None,
        colors: p.colors.clone(),
        blends: p.blends.clone(),
        layout: p.vertex_layout.as_ref().map(|(l, a)| VertexLayout { layouts: l.clone(), attributes: a.clone() }),
    }))
}
fn replacing() -> bool {
    static R: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *R.get_or_init(|| std::env::var("SMELT_HYBRID").ok().as_deref().map(str::trim) == Some("replace"))
}

/// With `SMELT_KICK_AFTER_S=n` the sampled texture is copied only from n seconds after the first pass, and at most every 200 ms:
/// a kick that waits for the home screen must not spend the copies on the boot logo. Always due without it.
fn texture_read_due() -> bool {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static AFTER: OnceLock<Option<u64>> = OnceLock::new();
    static CLOCK: Mutex<Option<(Instant, Option<Instant>)>> = Mutex::new(None);
    let Some(after) = *AFTER.get_or_init(|| std::env::var("SMELT_KICK_AFTER_S").ok().and_then(|v| v.parse().ok())) else { return true };
    let Ok(mut c) = CLOCK.lock() else { return false };
    let now = Instant::now();
    let (first, last) = c.get_or_insert((now, None));
    if now - *first < Duration::from_secs(after) || (!replacing() && last.is_some_and(|l| now - l < Duration::from_millis(200))) {
        return false;
    }
    *last = Some(now);
    true
}


#[cfg(test)]
mod tests {
    use super::*;
    use reims_vgpu_vulkan::offload::{Late, RecAttachment, RecBuffer, RecTexture};

    fn texture(format: u64) -> RecTexture {
        let mut t = RecTexture::default().with_reader(|_| panic!("read on the CPU"));
        (t.texture_type, t.pixel_format, t.width, t.height, t.depth) = (2, format, 780, 1740, 1);
        (t.mipmap_level_count, t.sample_count, t.array_length) = (1, 1, 1);
        t
    }

    /// The display's pass, its sampled texture's pixels to come: they are not read, and the plan carries the handle.
    #[test]
    fn a_picture_to_come_is_carried_to_the_plan_and_not_read() {
        let f = |name: &str| Arc::new(RecFn { library_hash: Some([1; 32]), name: name.into(), constants: Vec::new() });
        let mut rec = PassRecord::default();
        rec.colors.push(RecAttachment { index: 0, texture: 1, load: 2, store: 1, clear: [0; 4] });
        rec.textures.insert(1, texture(70));
        let late = Late::default();
        let mut sampled = texture(80);
        sampled.late = Some(late.clone());
        rec.textures.insert(5, sampled);
        rec.pipelines.insert(9, Arc::new(RecPipeline {
            vertex: f("displayPresentVertex"),
            fragment: Some(f("displayPresentFragment")),
            colors: vec![(0, 70)],
            blends: Vec::new(),
            vertex_layout: None,
            raster_sample_count: 1,
            depth_pixel_format: 0,
            stencil_pixel_format: 0,
            #[cfg(feature = "ui")] write_masks: vec![], #[cfg(feature = "ui")] steps: vec![], #[cfg(feature = "ui")] push: None,
        }));
        for (id, len) in [(20, 64), (21, 32)] {
            rec.buffers.insert(id, RecBuffer::new(len, move || Some(vec![0; len as usize])));
        }
        rec.cmds = vec![
            RecCmd::Pipeline(Some(9)),
            RecCmd::VertexBuffer { buffer: 20, offset: 0, index: 0 },
            RecCmd::VertexBuffer { buffer: 21, offset: 0, index: 1 },
            RecCmd::FragmentTexture { texture: Some(5), index: 0 },
            RecCmd::FragmentSampler { filters: Some([1, 1, 0]), index: 0, #[cfg(feature = "ui")] sampler: None },
            RecCmd::Draw { primitive: 4, start: 0, count: 4 },
        ];
        let list = command_list(&rec).unwrap();
        assert_eq!(list.refs.textures[&ObjId(5)].1, Some(late.clone()));
        assert_eq!(list.refs.textures[&ObjId(1)].1, None);
        let job = crate::pvrexec::plan_ios(&list, &crate::pvrexec::IosTable::open()).unwrap();
        let tex0 = job.draws[0].fragment_tex0_bytes.as_ref().unwrap();
        assert!(tex0.is_empty() && tex0.late == Some(late));
    }

    /// displayPresent's description, as rt gives it, becomes the binder's.
    #[cfg(feature = "ui")]
    #[test]
    fn a_recorded_push_block_is_the_binders() {
        use crate::pushbind::{Field, Kind, Refusal, Stage, write};
        use reims_vgpu_vulkan::offload::{PushFieldAt, PushFields, PushValue as V};
        let f = |stage, offset, value| PushFieldAt { stage, offset, in_block: false, value };
        let mut p = PushFields { len: 104, ranges: [Some((0, 64)), Some((64, 104))], blocks: [None; 2], bindings: vec![(0, 1, Some(48))],
            fields: vec![f(0, 0, V::Buffer { slot: 0, mask: 15 }), f(1, 64, V::Texture { slot: 0 }), f(1, 72, V::ConstexprSampler)] };
        let q = push(&p);
        assert_eq!(q.fields[1], Field { stage: Stage::Fragment, offset: 64, kind: Kind::Texture { slot: 0 } });
        assert_eq!((q.len, q.ranges, q.bindings[0].stride), (104, p.ranges, Some(48)));
        p.blocks[1] = Some((32, 64));
        p.fields.push(PushFieldAt { in_block: true, ..f(1, 0, V::Other("TextureLevels")) });
        assert_eq!(write(&push(&p), &Default::default(), &[0; 64]).unwrap_err(), Refusal::ParameterBlock(Stage::Fragment));
    }
}
