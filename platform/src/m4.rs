//! The M4 methods' bodies: plain CPU objects, and recording into the command list.

use crate::cmd::{Cmd, CommandList};
use crate::prelude::*;

impl PvrDevice {
    pub fn dev(&self) -> Arc<DeviceState> {
        self.0.d.lock().clone()
    }
}

pub fn make_buffer(length: u64, options: u64, bytes: Option<&[u8]>) -> Option<PvrBuffer> {
    let len = usize::try_from(length).ok()?;
    let mut v = vec![0u8; len].into_boxed_slice();
    if let Some(b) = bytes {
        let n = b.len().min(len);
        v[..n].copy_from_slice(&b[..n]);
    }
    Some(PvrBuffer::make(BufferData { bytes: Bytes::Own(v), options }))
}

pub fn buffer_from_desc(mut desc: BufferDesc<'_>) -> RaiseResult<Option<PvrBuffer>> {
    // A pinned GPU address needs our own GPU VA allocator (smelt-kmd's heaps): not yet.
    if desc.pinned_gpu_address.is_some() || desc.pin_block.is_some() {
        return Err(unsupported("newBuffer (pinned GPU address)"));
    }
    let mut options = 0;
    for o in &desc.options {
        match o {
            OptionSet::ResourceOptions(v) => options = *v,
            OptionSet::ResourceOptionsOr(v) => options |= *v,
            _ => return Err(unsupported("newBuffer (descriptor option)")),
        }
    }
    let bytes = desc.contents.as_ref().map(|r| {
        // SAFETY: HostRange's constructor proves ptr..ptr+len readable for its lifetime.
        unsafe { std::slice::from_raw_parts(r.ptr().as_ptr::<u8>() as *const u8, r.len() as usize) }
    });
    if desc.no_copy {
        let Some(r) = desc.contents.as_ref() else { return Err(unsupported("newBuffer (no-copy without bytes)")) };
        if r.len() < desc.length {
            return Err(unsupported("newBuffer (no-copy span shorter than length)"));
        }
        // SAFETY: as above; the span is the caller's for the buffer's life.
        let r = unsafe { HostRange::new(r.ptr(), desc.length) };
        let (at, len) = (r.ptr().as_ptr::<u8>() as usize, desc.length);
        let dealloc: Option<NoCopyDeallocator> = desc.deallocator.take().map(|d| -> NoCopyDeallocator {
            Box::new(move || d(HostPtr::from_ptr(at as *mut u8), len))
        });
        return Ok(lent_buffer(r, options, dealloc));
    }
    Ok(make_buffer(desc.length, options, bytes))
}

/// A no-copy buffer over `bytes`, which stay the lender's: its deallocator runs at the drop.
pub fn lent_buffer(bytes: HostRange<'_>, options: u64, dealloc: Option<NoCopyDeallocator>) -> Option<PvrBuffer> {
    let len = usize::try_from(bytes.len()).ok()?;
    Some(PvrBuffer::make(BufferData { bytes: Bytes::Lent { ptr: bytes.ptr().as_ptr::<u8>(), len, dealloc }, options }))
}

/// 2D, one level, one slice, one sample, a format we know: else nil (Metal's answer for a
/// descriptor it refuses).
pub fn make_texture(d: &TextureDesc) -> Option<PvrTexture> {
    let bpp = crate::caps::kept_bpp(d.pixel_format)?;
    if d.texture_type != 2 || d.mipmap_level_count != 1 || d.array_length != 1 || d.sample_count != 1 || d.depth != 1 {
        return None;
    }
    if d.width == 0 || d.height == 0 || d.width > 4096 || d.height > 4096 {
        return None;
    }
    let len = usize::try_from(d.width * d.height * bpp).ok()?;
    Some(PvrTexture::make(TextureData { desc: *d, bytes: vec![0; len].into_boxed_slice() }))
}

pub fn replace_region(t: &PvrTexture, region: MtlRegion, level: u64, slice: u64, src: HostRange<'_>, bytes_per_row: u64) -> RaiseResult<()> {
    let sel = "replaceRegion:mipmapLevel:slice:withBytes:bytesPerRow:bytesPerImage:";
    let mut t = t.0.d.lock();
    let bpp = crate::caps::bpp(t.desc.pixel_format).unwrap_or(4);
    let (o, s) = (region.origin, region.size);
    if level != 0 || slice != 0 || o.z != 0 || s.depth > 1 || o.x + s.width > t.desc.width || o.y + s.height > t.desc.height || bytes_per_row < s.width * bpp {
        return Err(unsupported(sel));
    }
    if s.height == 0 || s.width == 0 {
        return Ok(());
    }
    let need = (s.height - 1) * bytes_per_row + s.width * bpp;
    if src.len() < need {
        return Err(unsupported(sel));
    }
    // SAFETY: as above.
    let src = unsafe { std::slice::from_raw_parts(src.ptr().as_ptr::<u8>() as *const u8, src.len() as usize) };
    let pitch = t.desc.width * bpp;
    for row in 0..s.height {
        let from = (row * bytes_per_row) as usize;
        let to = ((o.y + row) * pitch + o.x * bpp) as usize;
        let n = (s.width * bpp) as usize;
        t.bytes[to..to + n].copy_from_slice(&src[from..from + n]);
    }
    Ok(())
}

pub fn render_pipeline(desc: &FullRenderPipelineDesc<'_, P>) -> Result<Option<PvrRenderPipeline>, NsErrorText> {
    let sel = "newRenderPipelineStateWithDescriptor:error:";
    if desc.raster_sample_count > 1 || desc.depth_pixel_format != 0 || desc.stencil_pixel_format != 0 {
        return Err(ns_unsupported(sel));
    }
    // Vertex descriptor and blending are kept for the executor, which decides per pass (pvrexec plan_ios);
    // nothing is promised here beyond keeping them.
    let layout = desc.vertex_descriptor.as_ref().map(|v| crate::objects::VertexLayout {
        layouts: v.layouts.iter().map(|l| (l.buffer_index, l.stride)).collect(),
        attributes: v.attributes.iter().map(|a| (a.attribute_index, a.format, a.offset, a.buffer_index)).collect(),
    });
    let mut colors = Vec::new();
    let mut blends = Vec::new();
    for (i, c) in &desc.colors {
        if c.pixel_format == 0 {
            continue;
        }
        if crate::caps::kept_bpp(c.pixel_format).is_none() {
            return Err(ns_unsupported(sel));
        }
        if c.blending_enabled {
            blends.push((*i, [c.source_rgb_blend_factor, c.destination_rgb_blend_factor, c.rgb_blend_operation,
                c.source_alpha_blend_factor, c.destination_alpha_blend_factor, c.alpha_blend_operation, c.write_mask]));
        }
        colors.push((*i, c.pixel_format));
    }
    Ok(Some(PvrRenderPipeline::make(RenderPipelineData {
        vertex: fn_ref(desc.vertex),
        fragment: desc.fragment.map(fn_ref),
        fragment_air: desc.fragment.map(|f| f.0.d.lock().air.clone()),
        colors,
        blends,
        layout,
    })))
}

pub fn compute_pipeline(desc: &FullComputePipelineDesc<'_, P>) -> Result<Option<PvrComputePipeline>, NsErrorText> {
    if desc.stage_input.is_some() {
        return Err(ns_unsupported("newComputePipelineStateWithDescriptor:"));
    }
    Ok(Some(PvrComputePipeline::make(ComputePipelineData { function: fn_ref(desc.function) })))
}

fn fn_ref(f: &PvrFunction) -> FnRef {
    let d = f.0.d.lock();
    FnRef { library_hash: d.library_hash, function: d.name.clone(), constants: d.constants.clone() }
}

pub fn set_color(p: &PvrPassDesc, index: u64, set: &ColorAttachmentSet<'_, P>) -> RaiseResult<()> {
    if index > 7 {
        return Err(unsupported("colorAttachments[n>7]"));
    }
    if set.resolve_texture.is_some_and(|t| t.is_some()) {
        return Err(unsupported("resolveTexture"));
    }
    let mut d = p.0.d.lock();
    let d = &mut *d;
    let (c, tex) = if index == 0 {
        (&mut d.color0, &mut d.color0_texture)
    } else {
        let at = match d.more.iter().position(|m| m.0 == index) {
            Some(at) => at,
            None => {
                d.more.push((index, Default::default(), None));
                d.more.len() - 1
            }
        };
        let m = &mut d.more[at];
        (&mut m.1, &mut m.2)
    };
    if let Some(t) = set.texture {
        c.texture = t.map(|t| t.id());
        *tex = t.map(Handle::clone_ref);
    }
    if let Some(v) = set.load_action {
        c.load = v;
    }
    if let Some(v) = set.store_action {
        c.store = v;
    }
    if let Some(cc) = set.clear_color {
        c.clear = [cc.red, cc.green, cc.blue, cc.alpha];
    }
    Ok(())
}

pub fn color_state(p: &PvrPassDesc, index: u64) -> AttachmentState {
    let d = p.0.d.lock();
    if index == 0 {
        AttachmentState { load_action: d.color0.load, store_action: d.color0.store }
    } else if let Some(m) = d.more.iter().find(|m| m.0 == index) {
        AttachmentState { load_action: m.1.load, store_action: m.1.store }
    } else {
        AttachmentState::default()
    }
}

/// Is `enc` the encoder open on `cb`? If not, the command is refused (and noted, so the commit
/// fails naming it): an encoder used after `endEncoding`, or after another one opened.
fn live(cb: &PvrCmdBuf, enc: ObjId, sel: &'static str) -> bool {
    let ok = cb.0.d.lock().open_encoder == Some(enc);
    if !ok {
        crate::seen(sel);
        cb.refuse(format!("{sel}: encoder already ended"));
    }
    ok
}

/// A command M4 does not record: refused, and noted by its selector.
fn refused(cb: &PvrCmdBuf, sel: &'static str) -> Encoded {
    crate::seen(sel);
    cb.refuse(format!("{sel}: {UNSUPPORTED}"));
    Encoded::REFUSED
}

/// `endEncoding`: records the end and closes the encoder.
fn end(cb: &PvrCmdBuf) -> Encoded {
    let mut d = cb.0.d.lock();
    d.cmds.push(Cmd::EndEncoding);
    d.open_encoder = None;
    Encoded::RECORDED
}

/// Opens an encoder on `cb`, first recording `begin`. Refused (an error naming why) while
/// another encoder is open or once the buffer is committed.
pub fn open_encoder(cb: &PvrCmdBuf, enc: ObjId, begin: Cmd, sel: &'static str) -> RaiseResult<()> {
    let mut d = cb.0.d.lock();
    if d.status != CommandBufferStatus::NOT_ENQUEUED {
        drop(d);
        cb.refuse(format!("{sel}: command buffer already committed"));
        return Err(unsupported(sel).with_detail("command buffer already committed"));
    }
    if d.open_encoder.is_some() {
        drop(d);
        cb.refuse(format!("{sel}: another encoder is still open"));
        return Err(unsupported(sel).with_detail("another encoder is still open (endEncoding first)"));
    }
    d.open_encoder = Some(enc);
    d.cmds.push(begin);
    Ok(())
}

/// The buffer this render pass last bound at vertex (`vertex`) or fragment `index`: what an
/// offset-only setter rebinds at its new offset. `None` where none was bound since `BeginRender`.
fn bound_in_pass(cb: &PvrCmdBuf, index: u64, vertex: bool) -> Option<ObjId> {
    let d = cb.0.d.lock();
    for c in d.cmds.iter().rev() {
        match *c {
            Cmd::BeginRender { .. } => return None,
            Cmd::SetVertexBuffer { buffer, index: i, .. } if vertex && i == index => return Some(buffer),
            Cmd::SetFragmentBuffer { buffer, index: i, .. } if !vertex && i == index => return Some(buffer),
            _ => {}
        }
    }
    None
}

pub fn render(cb: &PvrCmdBuf, enc: ObjId, cmd: RenderCmd<'_, P>) -> Encoded {
    let sel = cmd.selector();
    if !live(cb, enc, sel) {
        return Encoded::REFUSED;
    }
    let c = match cmd {
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(p) } => {
            cb.refs(|r| r.render_pipeline(p));
            Cmd::SetRenderPipeline(p.id())
        }
        RenderCmd::SetVertexBuffer { buffer, offset, index } => match buffer.inspect(|b| cb.refs(|r| r.buffer(b))).map(Handle::id) {
            Some(buffer) => Cmd::SetVertexBuffer { buffer, offset, index },
            None => return refused(cb, sel),
        },
        RenderCmd::SetFragmentBuffer { buffer, offset, index } => match buffer.inspect(|b| cb.refs(|r| r.buffer(b))).map(Handle::id) {
            Some(buffer) => Cmd::SetFragmentBuffer { buffer, offset, index },
            None => return refused(cb, sel),
        },
        RenderCmd::SetViewport { viewport: v } => Cmd::SetViewport([v.origin_x, v.origin_y, v.width, v.height, v.znear, v.zfar]),
        RenderCmd::SetScissorRect { rect: r } => Cmd::SetScissor([r.x, r.y, r.width, r.height]),
        RenderCmd::SetCullMode { cull_mode } if cull_mode <= 2 => Cmd::SetCullMode(cull_mode),
        RenderCmd::SetFrontFacingWinding { front_facing_winding } if front_facing_winding <= 1 => Cmd::SetFrontFacing(front_facing_winding),
        RenderCmd::DrawPrimitives { primitive_type, vertex_start, vertex_count } if primitive_type == 3 => {
            Cmd::Draw { primitive: primitive_type, start: vertex_start, count: vertex_count }
        }
        RenderCmd::SetFragmentTexture { texture, index } => {
            if let Some(t) = texture {
                cb.refs(|r| r.texture(t));
            }
            Cmd::SetFragmentTexture { texture: texture.map(Handle::id), index }
        }
        RenderCmd::SetFragmentSamplerStates { samplers, range } if samplers.len() as u64 == range.length => {
            for (k, s) in samplers.iter().enumerate() {
                cb.push(Cmd::SetFragmentSampler { filters: s.map(|s| s.0.d.lock().filters), index: range.location + k as u64 });
            }
            return Encoded::RECORDED;
        }
        RenderCmd::DrawIndexedPrimitives { primitive_type, index_count, index_type, index_buffer, index_buffer_offset }
            if primitive_type == 3 && index_type <= 1 =>
        {
            cb.refs(|r| r.buffer(index_buffer));
            Cmd::DrawIndexed { primitive: primitive_type, count: index_count, index_type, buffer: index_buffer.id(), offset: index_buffer_offset }
        }
        RenderCmd::DrawPrimitivesInstances { primitive_type, vertex_start, vertex_count, instance_count: 1 } if primitive_type == 3 => {
            Cmd::Draw { primitive: primitive_type, start: vertex_start, count: vertex_count }
        }
        RenderCmd::DrawIndexedPrimitivesInstances { primitive_type, index_count, index_type, index_buffer, index_buffer_offset, instance_count: 1 }
            if primitive_type == 3 && index_type <= 1 =>
        {
            cb.refs(|r| r.buffer(index_buffer));
            Cmd::DrawIndexed { primitive: primitive_type, count: index_count, index_type, buffer: index_buffer.id(), offset: index_buffer_offset }
        }
        // This platform makes no depth-stencil state (new_depth_stencil_state refuses): only nil, which tests nothing.
        RenderCmd::SetDepthStencilState { depth_stencil_state: None } => return Encoded::RECORDED,
        RenderCmd::SetVertexBufferOffset { offset, index } => match bound_in_pass(cb, index, true) {
            Some(buffer) => Cmd::SetVertexBuffer { buffer, offset, index },
            None => return refused(cb, sel),
        },
        RenderCmd::SetFragmentBufferOffset { offset, index } => match bound_in_pass(cb, index, false) {
            Some(buffer) => Cmd::SetFragmentBuffer { buffer, offset, index },
            None => return refused(cb, sel),
        },
        RenderCmd::EndEncoding => return end(cb),
        _ => return refused(cb, sel), // not in M4: recorded nothing
    };
    cb.push(c);
    Encoded::RECORDED
}

pub fn blit(cb: &PvrCmdBuf, enc: ObjId, cmd: BlitCmd<'_, P>) -> Encoded {
    let sel = cmd.selector();
    if !live(cb, enc, sel) {
        return Encoded::REFUSED;
    }
    let c = match cmd {
        BlitCmd::CopyTextureToBuffer {
            source_texture, source_slice, source_level, source_origin: o, source_size: s,
            destination_buffer, destination_offset, destination_bytes_per_row, destination_bytes_per_image,
        } => {
            cb.refs(|r| {
                r.texture(source_texture);
                r.buffer(destination_buffer);
            });
            Cmd::CopyTextureToBuffer {
            texture: source_texture.id(),
            slice: source_slice,
            level: source_level,
            origin: [o.x, o.y, o.z],
            size: [s.width, s.height, s.depth],
            buffer: destination_buffer.id(),
            offset: destination_offset,
            bytes_per_row: destination_bytes_per_row,
            bytes_per_image: destination_bytes_per_image,
            }
        }
        BlitCmd::EndEncoding => return end(cb),
        _ => return refused(cb, sel),
    };
    cb.push(c);
    Encoded::RECORDED
}

pub fn compute(cb: &PvrCmdBuf, enc: ObjId, cmd: ComputeCmd<'_, P>) -> Encoded {
    let sel = cmd.selector();
    if !live(cb, enc, sel) {
        return Encoded::REFUSED;
    }
    match cmd {
        ComputeCmd::SetComputePipelineState { state: Some(p) } => {
            cb.refs(|r| r.compute_pipeline(p));
            cb.push(Cmd::SetComputePipeline(p.id()))
        }
        ComputeCmd::SetBuffers { buffers, offsets, range } => {
            for (i, (b, off)) in buffers.iter().zip(offsets).enumerate() {
                let Some(b) = b else { return refused(cb, sel) };
                cb.refs(|r| r.buffer(b));
                cb.push(Cmd::SetComputeBuffer { buffer: b.id(), offset: *off, index: range.location + i as u64 });
            }
        }
        ComputeCmd::DispatchThreads { threads_per_grid: g, threads_per_threadgroup: t } => {
            cb.push(Cmd::DispatchThreads { grid: [g.width, g.height, g.depth], group: [t.width, t.height, t.depth] })
        }
        ComputeCmd::EndEncoding => return end(cb),
        _ => return refused(cb, sel),
    }
    Encoded::RECORDED
}

/// Commit: hand the list to the executor; the status says what it answered, never more.
///
/// Refused (an error, nothing changes) when the buffer was already committed. Ends in
/// `Error` without reaching the executor when an encoder is still open or any command was
/// refused: the error names each one. The executor runs synchronously, so once `commit`
/// returns the status is final (`Completed` or `Error`).
pub fn commit(cb: &PvrCmdBuf) -> RaiseResult<()> {
    let sel = "commit";
    let (exec, list, submitted, refused) = {
        let mut d = cb.0.d.lock();
        if d.status != CommandBufferStatus::NOT_ENQUEUED {
            return Err(unsupported(sel).with_detail("command buffer already committed"));
        }
        d.status = CommandBufferStatus::COMMITTED;
        let mut refused = std::mem::take(&mut d.refused);
        if d.open_encoder.take().is_some() {
            refused.push("commit: an encoder is still open (missing endEncoding)".into());
        }
        let list = CommandList { command_buffer: cb.id(), cmds: std::mem::take(&mut d.cmds), refs: std::mem::take(&mut d.refs) };
        (d.dev.executor.clone(), list, std::mem::take(&mut d.submitted), refused)
    };
    for h in submitted {
        h();
    }
    let result = if refused.is_empty() {
        exec.submit(list)
    } else {
        Err(NsErrorText { domain: "SmeltPvrPlatform".into(), code: 4, description: format!("not submitted; refused: {}", refused.join("; ")) })
    };
    let (status, error) = match result {
        Ok(()) => (CommandBufferStatus::COMPLETED, None),
        Err(e) => (CommandBufferStatus::ERROR, Some(e)),
    };
    let completed = {
        let mut d = cb.0.d.lock();
        d.status = status;
        d.error = error.clone();
        std::mem::take(&mut d.completed)
    };
    for h in completed {
        h(CompletedInfo { status, error: error.clone(), gpu_times_ns: None });
    }
    Ok(())
}

/// `waitUntilCompleted` / `waitUntilScheduled`: the executor is synchronous, so a committed
/// buffer is already finished. Before the commit there is nothing to wait for: an error (Metal
/// would block forever).
pub fn wait(cb: &PvrCmdBuf, sel: &'static str) -> RaiseResult<()> {
    let s = cb.0.d.lock().status;
    if s == CommandBufferStatus::COMPLETED || s == CommandBufferStatus::ERROR {
        Ok(())
    } else {
        Err(unsupported(sel).with_detail("command buffer not committed: waiting would never end"))
    }
}

/// `didModifyRange:` on our CPU copy: the bytes are already where the executor reads them, so
/// an in-range call has nothing to do; out of range is an error.
pub fn did_modify_range(b: &PvrBuffer, range: NsRange) -> RaiseResult<()> {
    let len = b.0.d.lock().bytes.len() as u64;
    match range.location.checked_add(range.length) {
        Some(end) if end <= len => Ok(()),
        _ => Err(unsupported("didModifyRange:").with_detail("range past the buffer's end")),
    }
}

/// A shared event's new value (CPU side: `setSignaledValue:`). Notifications whose value is
/// reached run on a thread of their own, as Metal runs them on the listener's queue, never on
/// the caller's.
pub fn signal(e: &PvrSharedEvent, value: u64) {
    let due: Vec<_> = {
        let mut d = e.0.d.lock();
        d.value = value;
        let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut d.pending).into_iter().partition(|(v, _)| *v <= value);
        d.pending = keep;
        due
    };
    if !due.is_empty() {
        std::thread::spawn(move || due.into_iter().for_each(|(_, n)| n()));
    }
}

/// `notifyListener:atValue:block:`: at once (on its own thread) where the value is reached.
pub fn notify(e: &PvrSharedEvent, value: u64, block: Notification) {
    let mut d = e.0.d.lock();
    if d.value >= value {
        drop(d);
        std::thread::spawn(block);
    } else {
        d.pending.push((value, block));
    }
}

/// `waitUntilSignaledValue:timeoutMS:`, polled each millisecond.
pub fn wait_value(e: &PvrSharedEvent, value: u64, ms: u64) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        if e.0.d.lock().value >= value {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
