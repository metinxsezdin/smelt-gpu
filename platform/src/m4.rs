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
    Some(PvrBuffer::make(BufferData { bytes: Bytes::Lent { ptr: bytes.ptr().as_ptr::<u8>() as *mut u8, len, dealloc }, options }))
}

/// 2D, one level, one slice, one sample, a format we know: else nil (Metal's answer for a
/// descriptor it refuses).
pub fn make_texture(d: &TextureDesc) -> Option<PvrTexture> {
    let bpp = crate::caps::bpp(d.pixel_format)?;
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
    if desc.vertex_descriptor.is_some() || desc.raster_sample_count > 1 || desc.depth_pixel_format != 0 || desc.stencil_pixel_format != 0 {
        return Err(ns_unsupported(sel));
    }
    let mut colors = Vec::new();
    for (i, c) in &desc.colors {
        if c.pixel_format == 0 {
            continue;
        }
        if crate::caps::bpp(c.pixel_format).is_none() || c.blending_enabled {
            return Err(ns_unsupported(sel));
        }
        colors.push((*i, c.pixel_format));
    }
    Ok(Some(PvrRenderPipeline::make(RenderPipelineData {
        vertex: fn_ref(desc.vertex),
        fragment: desc.fragment.map(fn_ref),
        colors,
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
    FnRef { library_hash: d.library_hash, function: d.name.clone() }
}

pub fn set_color(p: &PvrPassDesc, index: u64, set: &ColorAttachmentSet<'_, P>) -> RaiseResult<()> {
    if index != 0 {
        return Err(unsupported("colorAttachments[n>0]"));
    }
    if set.resolve_texture.is_some_and(|t| t.is_some()) {
        return Err(unsupported("resolveTexture"));
    }
    let mut d = p.0.d.lock();
    let c = &mut d.color0;
    if let Some(t) = set.texture {
        c.texture = t.map(|t| t.id());
        d.color0_texture = t.map(Handle::clone_ref);
    }
    let c = &mut d.color0;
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
        AttachmentState { load_action: d.color0.load, store_action: d.color0.store, ..Default::default() }
    } else {
        AttachmentState::default()
    }
}

pub fn render(cb: &PvrCmdBuf, cmd: RenderCmd<'_, P>) -> Encoded {
    let c = match cmd {
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(p) } => {
            cb.refs(|r| r.render_pipeline(p));
            Cmd::SetRenderPipeline(p.id())
        }
        RenderCmd::SetVertexBuffer { buffer, offset, index } => match buffer.inspect(|b| cb.refs(|r| r.buffer(b))).map(Handle::id) {
            Some(buffer) => Cmd::SetVertexBuffer { buffer, offset, index },
            None => return Encoded::REFUSED,
        },
        RenderCmd::SetFragmentBuffer { buffer, offset, index } => match buffer.inspect(|b| cb.refs(|r| r.buffer(b))).map(Handle::id) {
            Some(buffer) => Cmd::SetFragmentBuffer { buffer, offset, index },
            None => return Encoded::REFUSED,
        },
        RenderCmd::DrawPrimitives { primitive_type, vertex_start, vertex_count } if primitive_type == 3 => {
            Cmd::Draw { primitive: primitive_type, start: vertex_start, count: vertex_count }
        }
        RenderCmd::EndEncoding => Cmd::EndEncoding,
        _ => return Encoded::REFUSED, // not in M4: recorded nothing
    };
    cb.push(c);
    Encoded::RECORDED
}

pub fn blit(cb: &PvrCmdBuf, cmd: BlitCmd<'_, P>) -> Encoded {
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
        BlitCmd::EndEncoding => Cmd::EndEncoding,
        _ => return Encoded::REFUSED,
    };
    cb.push(c);
    Encoded::RECORDED
}

pub fn compute(cb: &PvrCmdBuf, cmd: ComputeCmd<'_, P>) -> Encoded {
    match cmd {
        ComputeCmd::SetComputePipelineState { state: Some(p) } => {
            cb.refs(|r| r.compute_pipeline(p));
            cb.push(Cmd::SetComputePipeline(p.id()))
        }
        ComputeCmd::SetBuffers { buffers, offsets, range } => {
            for (i, (b, off)) in buffers.iter().zip(offsets).enumerate() {
                let Some(b) = b else { return Encoded::REFUSED };
                cb.refs(|r| r.buffer(b));
                cb.push(Cmd::SetComputeBuffer { buffer: b.id(), offset: *off, index: range.location + i as u64 });
            }
        }
        ComputeCmd::DispatchThreads { threads_per_grid: g, threads_per_threadgroup: t } => {
            cb.push(Cmd::DispatchThreads { grid: [g.width, g.height, g.depth], group: [t.width, t.height, t.depth] })
        }
        ComputeCmd::EndEncoding => cb.push(Cmd::EndEncoding),
        _ => return Encoded::REFUSED,
    }
    Encoded::RECORDED
}

/// Commit: hand the list to the executor; the status says what it answered, never more.
pub fn commit(cb: &PvrCmdBuf) {
    let (exec, list, submitted) = {
        let mut d = cb.0.d.lock();
        d.status = CommandBufferStatus::COMMITTED;
        let list = CommandList { command_buffer: cb.id(), cmds: std::mem::take(&mut d.cmds), refs: std::mem::take(&mut d.refs) };
        (d.dev.executor.clone(), list, std::mem::take(&mut d.submitted))
    };
    for h in submitted {
        h();
    }
    let result = exec.submit(list);
    let (status, error) = match result {
        Ok(()) => (CommandBufferStatus::COMPLETED, None),
        Err(e) => (CommandBufferStatus::ERROR, Some(e)),
    };
    let completed = {
        let mut d = cb.0.d.lock();
        d.status = status;
        std::mem::take(&mut d.completed)
    };
    for h in completed {
        h(CompletedInfo { status, error: error.clone(), gpu_times_ns: None });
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
