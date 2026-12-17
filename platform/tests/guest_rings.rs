//! metaltri's first frame sent as wire messages through reims-vgpu core's real decoder
//! (`GraphicsDevice::with_platform`) on `PvrPlatform`, with a minimal stand-in for the guest's
//! rings. The messages are the ones the guest bundle sends for metaltri's first pass
//! (tests/guest/metaltri.m, the `tri_vertex_buffer` / `tri_fragment_buffer` kind): library,
//! render pipeline, Shared buffers over region blocks, a 64x64 BGRA8 target, then one command
//! buffer with the render pass (clear blue, draw 3) and the blit back.
//!
//! The ring helpers follow core's own test guest (reims-vgpu `graphics/tests.rs`: `Guest`,
//! `QueueRing`, `block_grant`, `texture_create`, ...). Those are `#[cfg(test)]` items inside the
//! private `graphics` module, written against `super::*`, so they cannot be used by path from
//! another crate; what is here is the smallest re-statement over the public wire structs.

use reims_vgpu::{GraphicsCallbacks, GraphicsConfig, GraphicsDevice, GuestArch};
use reims_vgpu_graphics::ops::blit::{RGFX_OP_BLIT_COPY_TEXTURE_TO_BUFFER, RgfxBlitOpCopyTextureToBuffer};
use reims_vgpu_graphics::ops::render::{
    RGFX_OP_RENDER_DRAW_PRIMITIVES, RGFX_OP_RENDER_SET_FRAGMENT_BUFFER, RGFX_OP_RENDER_SET_RENDER_PIPELINE_STATE,
    RGFX_OP_RENDER_SET_VERTEX_BUFFER, RgfxOpDrawPrimitives, RgfxOpSetFragmentBuffer, RgfxOpSetRenderPipelineState,
    RgfxOpSetVertexBuffer,
};
use reims_vgpu_graphics::ops::{
    RGFX_OP_ENCODER_BEGIN_BLIT, RGFX_OP_ENCODER_BEGIN_RENDER, RGFX_OP_ENCODER_END, RGFX_PASS_FLAG_DEFAULT_RASTER_SAMPLE_COUNT,
    RGFX_PASS_FLAG_RT_SIZE, RGFX_RENDER_PASS_COLOR_OFFSET, RgfxCommandBuffer, RgfxOpHeader, RgfxRenderPassColorAttachment,
    RgfxRenderPassDesc,
};
use reims_vgpu_graphics::wire::*;
use smelt_platform::translate::{Missing, TranslateExecutor};
use smelt_platform::{Cmd, PvrPlatform, RecordingExecutor};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Duration;
use zerocopy::{FromBytes, IntoBytes};

const RING_DATA: u64 = RGFX_CONTROL_RING_DATA_SIZE as u64;
const PATIENCE: u32 = 20_000; // polls, 1 ms apart
const CTX: u32 = 1;
const Q_DATA: u32 = 0x1_0000;
const SUBMIT_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET;
const COMPLETE_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET + 0x2_0000;
/// The guest's block of Shared buffers (the bundle's allocator hands buffers out of granted
/// region blocks): 64 KiB after the queue's rings.
const BLOCK_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET + 0x4_0000;
const BLOCK_LEN: u64 = 0x1_0000;

fn obj(n: u64) -> u64 {
    (u64::from(CTX) << RGFX_CONTEXT_OBJ_ID_SHIFT) | n
}

/// One ring pair in the region: submission at `submit`, completion at `complete`, `data` bytes each.
struct Ring {
    base: *mut u8,
    submit: u64,
    complete: u64,
    data: u64,
    doorbell: u32,
    produced: u64,
    consumed: u64,
    seqno: u64,
}

impl Ring {
    // SAFETY (all accesses): `base` is the live device's region; every offset lies in this
    // ring pair's fields, which only this stand-in guest writes on the guest's side.
    fn at(&self, off: u64) -> *mut u8 {
        unsafe { self.base.add(off as usize) }
    }
    fn u64_at(&self, off: u64) -> &AtomicU64 {
        unsafe { AtomicU64::from_ptr(self.at(off).cast()) }
    }

    fn send<P: reims_vgpu::ApiPlatform>(&mut self, device: &GraphicsDevice<P>, mut m: Vec<u8>) -> u64 {
        self.seqno += 1;
        let len = m.len() as u32;
        m[4..8].copy_from_slice(&len.to_le_bytes());
        m[8..16].copy_from_slice(&self.seqno.to_le_bytes());
        let left = self.data - self.produced % self.data;
        unsafe {
            if left < m.len() as u64 {
                let mut pad = [0u8; 8];
                pad[4..8].copy_from_slice(&(left as u32).to_le_bytes());
                std::ptr::copy_nonoverlapping(pad.as_ptr(), self.at(self.submit + 256 + self.produced % self.data), 8);
                self.produced += left;
            }
            std::ptr::copy_nonoverlapping(m.as_ptr(), self.at(self.submit + 256 + self.produced % self.data), m.len());
        }
        self.produced += m.len() as u64;
        self.u64_at(self.submit).store(self.produced, Ordering::SeqCst);
        device.mmio_write(RGFX_REG_DOORBELL.into(), self.doorbell);
        self.seqno
    }

    /// The next completion event that is not a pad or a `CB_SCHEDULED`.
    fn event(&mut self) -> Option<Vec<u8>> {
        for _ in 0..PATIENCE {
            while self.u64_at(self.complete).load(Ordering::SeqCst) != self.consumed {
                let at = self.complete + 256 + self.consumed % self.data;
                let mut head = [0u8; 8];
                unsafe { std::ptr::copy_nonoverlapping(self.at(at), head.as_mut_ptr(), 8) };
                let ty = u32::from_le_bytes(head[0..4].try_into().unwrap());
                let size = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
                let mut v = vec![0u8; size];
                unsafe { std::ptr::copy_nonoverlapping(self.at(at), v.as_mut_ptr(), size) };
                self.consumed += size as u64;
                self.u64_at(self.complete + 0x40).store(self.consumed, Ordering::SeqCst);
                if ty != RGFX_MSG_PAD && ty != RGFX_EVT_CB_SCHEDULED {
                    return Some(v);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// Sends `m` and waits for its `COMPLETE`: its status.
    fn answered<P: reims_vgpu::ApiPlatform>(&mut self, device: &GraphicsDevice<P>, m: Vec<u8>) -> u32 {
        let seq = self.send(device, m);
        let e = self.event().expect("a COMPLETE");
        let c = RgfxComplete::read_from_bytes(&e).expect("a COMPLETE record");
        assert_eq!((c.header.r#type, c.header.seqno), (RGFX_EVT_COMPLETE, seq));
        c.status
    }
}

fn hdr(ty: u32) -> RgfxMsgHeader {
    RgfxMsgHeader { r#type: ty, size: 0, seqno: 0 }
}

fn block_grant(offset: u64, size: u64) -> Vec<u8> {
    RgfxBlockRelease { header: hdr(RGFX_CMD_BLOCK_GRANT), context: CTX, flags: 0, offset, size }.as_bytes().to_vec()
}

fn padded(mut v: Vec<u8>) -> Vec<u8> {
    v.resize(v.len().next_multiple_of(8), 0);
    v
}

fn library_create(id: u64, bytes: &[u8]) -> Vec<u8> {
    let mut m = RgfxLibraryCreate {
        header: hdr(RGFX_CMD_LIBRARY_CREATE),
        obj_id: id,
        byte_length: bytes.len() as u64,
        flags: 0,
        reserved_24: 0,
        key: [0; 32],
    }
    .as_bytes()
    .to_vec();
    m.extend_from_slice(bytes);
    padded(m)
}

fn render_pipeline_create(id: u64, library: u64, vs: &str, fs: &str) -> Vec<u8> {
    let head = size_of::<RgfxRenderPipelineCreate>() as u32;
    let mut colors = [RgfxColorAttachmentDesc::default(); 8];
    colors[0].pixel_format = 80;
    colors[0].write_mask = 0xf;
    let m = RgfxRenderPipelineCreate {
        header: hdr(RGFX_CMD_RENDER_PIPELINE_CREATE),
        obj_id: id,
        vertex_library_obj_id: library,
        fragment_library_obj_id: library,
        vertex_name_offset: head,
        vertex_name_len: vs.len() as u32,
        fragment_name_offset: head + vs.len() as u32,
        fragment_name_len: fs.len() as u32,
        raster_sample_count: 1,
        color_attachment_count: 1,
        colors,
        ..RgfxRenderPipelineCreate::default()
    };
    let mut v = m.as_bytes().to_vec();
    v.extend_from_slice(vs.as_bytes());
    v.extend_from_slice(fs.as_bytes());
    padded(v)
}

fn buffer_over_host_memory(id: u64, region_offset: u64, length: u64) -> Vec<u8> {
    RgfxBufferOverHostMemory {
        header: hdr(RGFX_CMD_BUFFER_OVER_HOST_MEMORY),
        obj_id: id,
        gpu_address: 0,
        region_offset,
        length,
        options: 0, // MTLResourceStorageModeShared
        reserved_34: 0,
    }
    .as_bytes()
    .to_vec()
}

fn texture_create(id: u64, resource_id: u64, side: u32) -> Vec<u8> {
    RgfxTextureCreate {
        header: hdr(RGFX_CMD_TEXTURE_CREATE),
        obj_id: id,
        resource_id,
        desc: RgfxTextureDescriptor {
            pixel_format: 80,
            texture_type: 2,
            width: side,
            height: side,
            depth: 1,
            mipmap_level_count: 1,
            array_length: 1,
            sample_count: 1,
            usage: 5,              // RenderTarget | ShaderRead
            options: 0x20,         // MTLResourceStorageModePrivate
            ..RgfxTextureDescriptor::default()
        },
        ..RgfxTextureCreate::default()
    }
    .as_bytes()
    .to_vec()
}

fn command_buffer(queue: u64, cb: u64, ops: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut stream = Vec::new();
    for (tag, body) in ops {
        stream.extend_from_slice(RgfxOpHeader { tag: *tag, flags: 0, len: (8 + body.len()) as u32 }.as_bytes());
        stream.extend_from_slice(body);
    }
    let mut v = RgfxCommandBuffer { header: hdr(RGFX_CMD_COMMAND_BUFFER), queue_obj_id: queue, cb_obj_id: cb, op_bytes: stream.len() as u64 }
        .as_bytes()
        .to_vec();
    v.extend(stream);
    v
}

/// What the test's frame names.
struct Frame {
    library: Vec<u8>,
    pipeline: u64,
    vb: u64,
    ub: u64,
    pixels: u64,
    target: u64,
}

const SIDE: u64 = 64;
const POSITIONS: [f32; 6] = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0];
const COLOUR: [f32; 4] = [1.0, 0.5, 0.25, 1.0];

/// Runs metaltri's first pass through core on a `PvrPlatform` over `exec`; returns the
/// `CB_COMPLETE` status and what the frame names.
fn run_frame(exec: Arc<dyn smelt_platform::Executor>) -> (u32, Frame) {
    let raised = Arc::new(AtomicU32::new(0));
    let r = raised.clone();
    let config = GraphicsConfig {
        callbacks: GraphicsCallbacks {
            raise_interrupt: Some(Arc::new(move |_| {
                r.fetch_add(1, Ordering::SeqCst);
            })),
            ..GraphicsCallbacks::default()
        },
        window: None,
        memory_map: None,
        guest_arch: GuestArch::Arm64,
        doorbell_pages: false,
        ..GraphicsConfig::default()
    };
    let platform = Arc::new(PvrPlatform::new(exec));
    let device = GraphicsDevice::with_platform(platform, config).expect("core's device on PvrPlatform");
    device.mmio_write(RGFX_REG_STATUS.into(), RGFX_STATUS_DRIVER_READY);
    let base = device.region_base();
    let mut control = Ring {
        base,
        submit: RGFX_CONTROL_SUBMIT_OFFSET,
        complete: RGFX_CONTROL_COMPLETE_OFFSET,
        data: RING_DATA,
        doorbell: RGFX_CONTROL_RING_ID,
        produced: 0,
        consumed: 0,
        seqno: 0,
    };
    // newCommandQueue: the kext grants the ring blocks, then QUEUE_CREATE.
    let span = u64::from(RGFX_RING_HEADER_SIZE + Q_DATA);
    control.send(&device, block_grant(SUBMIT_OFF, span));
    control.send(&device, block_grant(COMPLETE_OFF, span));
    let q = RgfxQueueCreate {
        header: hdr(RGFX_CMD_QUEUE_CREATE),
        obj_id: obj(1),
        submit_offset: SUBMIT_OFF,
        complete_offset: COMPLETE_OFF,
        submit_data_size: Q_DATA,
        complete_data_size: Q_DATA,
        priority: 2,
        vector: 0,
    };
    assert_eq!(control.answered(&device, q.as_bytes().to_vec()), RGFX_STATUS_OK, "QUEUE_CREATE");
    // newLibraryWithData: core keeps the bytes by content key; ours are a stand-in.
    let library = b"metaltri.metallib stand-in: AIR bitcode goes here".to_vec();
    assert_eq!(control.answered(&device, library_create(obj(2), &library)), RGFX_STATUS_OK, "LIBRARY_CREATE");
    // newRenderPipelineStateWithDescriptor: answered by a reflection.
    let pipeline = obj(3);
    let seq = control.send(&device, render_pipeline_create(pipeline, obj(2), "tri_vertex_buffer", "tri_fragment_buffer"));
    let e = control.event().expect("a pipeline reflection");
    let refl = RgfxPipelineReflection::read_from_prefix(&e).expect("reflection").0;
    assert_eq!((refl.header.r#type, refl.header.seqno, refl.obj_id), (RGFX_EVT_PIPELINE_REFLECTION, seq, pipeline));
    assert_eq!(refl.status, RGFX_PIPELINE_OK, "render pipeline made on PvrPlatform");
    // newBufferWithBytes / newBufferWithLength (Shared): buffers over a granted region block,
    // whose bytes the guest writes in place.
    control.send(&device, block_grant(BLOCK_OFF, BLOCK_LEN));
    let (vb_off, ub_off, px_off) = (BLOCK_OFF, BLOCK_OFF + 0x100, BLOCK_OFF + 0x1000);
    unsafe {
        std::ptr::copy_nonoverlapping(POSITIONS.as_bytes().as_ptr(), base.add(vb_off as usize), 24);
        std::ptr::copy_nonoverlapping(COLOUR.as_bytes().as_ptr(), base.add(ub_off as usize), 16);
    }
    let (vb, ub, pixels) = (obj(4), obj(5), obj(6));
    control.send(&device, buffer_over_host_memory(vb, vb_off, 24));
    control.send(&device, buffer_over_host_memory(ub, ub_off, 16));
    control.send(&device, buffer_over_host_memory(pixels, px_off, SIDE * SIDE * 4));
    // newTextureWithDescriptor: the kext's chunk of resource ids first.
    let rid = 1 + 7 * RGFX_RESOURCE_ID_CHUNK;
    control.send(&device, RgfxResourceIdChunk { header: hdr(RGFX_CMD_RESOURCE_ID_CHUNK), context: CTX, chunk: 7 }.as_bytes().to_vec());
    let target = obj(7);
    control.send(&device, texture_create(target, rid, SIDE as u32));
    // The frame: render pass (clear (0,0,1,1), draw 3), blit back into `pixels`.
    let mut pass = RgfxRenderPassDesc {
        color_count: 1,
        flags: RGFX_PASS_FLAG_RT_SIZE | RGFX_PASS_FLAG_DEFAULT_RASTER_SAMPLE_COUNT,
        render_target_array_length: 0,
        render_target_width: SIDE as u32,
        render_target_height: SIDE as u32,
        default_raster_sample_count: 1,
        ..RgfxRenderPassDesc::default()
    }
    .as_bytes()
    .to_vec();
    pass.resize(RGFX_RENDER_PASS_COLOR_OFFSET as usize, 0);
    pass.extend_from_slice(
        RgfxRenderPassColorAttachment {
            texture_obj_id: target,
            clear_color_bits: [0f64.to_bits(), 0f64.to_bits(), 1f64.to_bits(), 1f64.to_bits()],
            load_action: 2,
            store_action: 1,
            ..RgfxRenderPassColorAttachment::default()
        }
        .as_bytes(),
    );
    let ops = vec![
        (RGFX_OP_ENCODER_BEGIN_RENDER, pass),
        (RGFX_OP_RENDER_SET_RENDER_PIPELINE_STATE, RgfxOpSetRenderPipelineState { pipeline_obj_id: pipeline }.as_bytes().to_vec()),
        (RGFX_OP_RENDER_SET_VERTEX_BUFFER, RgfxOpSetVertexBuffer { buffer_obj_id: vb, offset: 0, index: 0 }.as_bytes().to_vec()),
        (RGFX_OP_RENDER_SET_FRAGMENT_BUFFER, RgfxOpSetFragmentBuffer { buffer_obj_id: ub, offset: 0, index: 0 }.as_bytes().to_vec()),
        (RGFX_OP_RENDER_DRAW_PRIMITIVES, RgfxOpDrawPrimitives { primitive_type: 3, vertex_start: 0, vertex_count: 3 }.as_bytes().to_vec()),
        (RGFX_OP_ENCODER_END, vec![]),
        (RGFX_OP_ENCODER_BEGIN_BLIT, vec![]),
        (
            RGFX_OP_BLIT_COPY_TEXTURE_TO_BUFFER,
            RgfxBlitOpCopyTextureToBuffer {
                source_texture_obj_id: target,
                destination_buffer_obj_id: pixels,
                source_size_width: SIDE,
                source_size_height: SIDE,
                source_size_depth: 1,
                destination_bytes_per_row: SIDE * 4,
                destination_bytes_per_image: SIDE * SIDE * 4,
                ..RgfxBlitOpCopyTextureToBuffer::default()
            }
            .as_bytes()
            .to_vec(),
        ),
        (RGFX_OP_ENCODER_END, vec![]),
    ];
    let mut queue = Ring {
        base,
        submit: SUBMIT_OFF,
        complete: COMPLETE_OFF,
        data: u64::from(Q_DATA),
        doorbell: SUBMIT_OFF as u32,
        produced: 0,
        consumed: 0,
        seqno: 0,
    };
    queue.send(&device, command_buffer(obj(1), 100, &ops));
    let done = queue.event().expect("a CB_COMPLETE");
    let done = RgfxCbComplete::read_from_bytes(&done).expect("CB_COMPLETE record");
    assert_eq!((done.header.r#type, done.cb_obj_id), (RGFX_EVT_CB_COMPLETE, 100));
    let status = done.status;
    drop(device);
    (status, Frame { library, pipeline, vb, ub, pixels, target })
}

/// Core's real decoder on PvrPlatform: the device opens, every create of metaltri's first pass is
/// made, and the command buffer reaches `commit` with exactly the pass and the blit. The
/// recording executor answers an honest error, which core turns into a failed `CB_COMPLETE`.
#[test]
fn core_decodes_metaltri_s_pass_onto_pvr_platform() {
    let exec = Arc::new(RecordingExecutor::default());
    let (status, _) = run_frame(exec.clone());
    assert_ne!(status, RGFX_CB_OK, "no GPU ran it: never a fake success");
    let lists = exec.lists.lock();
    assert_eq!(lists.len(), 1, "one committed command buffer");
    let cmds = &lists[0].cmds;
    let kinds: Vec<&'static str> = cmds
        .iter()
        .map(|c| match c {
            Cmd::BeginRender { .. } => "render",
            Cmd::SetRenderPipeline(_) => "pipeline",
            Cmd::SetVertexBuffer { .. } => "vb",
            Cmd::SetFragmentBuffer { .. } => "fb",
            Cmd::Draw { .. } => "draw",
            Cmd::BeginBlit => "blit",
            Cmd::CopyTextureToBuffer { .. } => "copy",
            Cmd::EndEncoding => "end",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["render", "pipeline", "vb", "fb", "draw", "end", "blit", "copy", "end"], "{cmds:#?}");
    match &cmds[0] {
        Cmd::BeginRender { color0, load, store, clear } => {
            assert!(color0.is_some());
            assert_eq!((*load, *store, *clear), (2, 1, [0.0, 0.0, 1.0, 1.0]));
        }
        _ => unreachable!(),
    }
    assert!(matches!(cmds[4], Cmd::Draw { primitive: 3, start: 0, count: 3 }));
    // What core called that answered a default or "unsupported" (README "What core calls").
    println!("SEEN {:?}", smelt_platform::seen_calls());
}

/// The translate executor on the same frame: a precise description, and the precise list of
/// what today's smelt-cmd builders lack for it. No fake success: the buffer still fails.
#[test]
fn translate_executor_describes_metaltri_s_frame_and_what_is_missing() {
    let exec = Arc::new(TranslateExecutor::default());
    let (status, frame) = run_frame(exec.clone());
    assert_ne!(status, RGFX_CB_OK);
    let reports = exec.reports.lock();
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    let d = &r.frame;
    assert_eq!(d.passes.len(), 1);
    let p = &d.passes[0];
    assert_eq!((p.target.width, p.target.height, p.target.pixel_format), (SIDE, SIDE, 80));
    assert_eq!(p.clear, Some([0.0, 0.0, 1.0, 1.0]));
    assert_eq!(p.draws.len(), 1);
    let draw = &p.draws[0];
    assert_eq!((draw.primitive, draw.start, draw.count), (3, 0, 3));
    assert_eq!(draw.vertex_fn.function, "tri_vertex_buffer");
    assert_eq!(draw.fragment_fn.as_ref().unwrap().function, "tri_fragment_buffer");
    assert_eq!(draw.vertex_fn.library_hash, smelt_platform::translate::library_hash(&frame.library));
    assert_eq!(draw.vertex_buffers[0].1, POSITIONS.as_bytes(), "vertex data read through the lent region block");
    assert_eq!(draw.fragment_buffers[0].1, COLOUR.as_bytes());
    assert_eq!(d.readbacks.len(), 1);
    let _ = (frame.pipeline, frame.vb, frame.ub, frame.pixels, frame.target);
    // The missing list, in the order metaltri's frame needs it.
    let missing: Vec<&Missing> = r.missing.iter().collect();
    assert!(!missing.is_empty(), "today's builders cannot run this frame: the list says why");
    assert!(matches!(missing[0], Missing::ShaderCompile { .. }), "{missing:#?}");
    for m in &missing {
        println!("MISSING {m:?}");
    }
}
