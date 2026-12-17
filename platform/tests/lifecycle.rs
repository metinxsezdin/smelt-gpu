//! Command buffer and encoder lifecycle, refusals that name what is missing, and metaltri's whole
//! call order replayed end to end against the recording backend (then the translating one).

use reims_vgpu_vulkan::core::platform::{
    Handle, HostRange, Platform, blit::*, command::*, compute::*, descriptor::*, device::*,
    render::*, resource::*, types::*, values::*,
};
use reims_vgpu_vulkan::core::raise::OnFault;
use smelt_platform::translate::Missing;
use smelt_platform::{Cmd, PvrPlatform, RecordingExecutor, TranslateExecutor};
use std::sync::{Arc, Mutex};

const ON: OnFault = OnFault::Return;
const BGRA8: u64 = 80;
type Dev = <PvrPlatform as Platform>::Device;
type Buf = <PvrPlatform as Platform>::Buffer;

fn setup() -> (Arc<RecordingExecutor>, PvrPlatform, Dev) {
    let exec = Arc::new(RecordingExecutor::default());
    let p = PvrPlatform::new(exec.clone());
    let dev = p.open_device(0).unwrap();
    (exec, p, dev)
}

fn buffer(dev: &Dev, bytes: &[u8]) -> Buf {
    dev.new_buffer(BufferDesc {
        length: bytes.len() as u64,
        options: vec![OptionSet::ResourceOptions(0)],
        pinned_gpu_address: None,
        pin_block: None,
        contents: Some(HostRange::of_slice(bytes)),
        no_copy: false,
        deallocator: None,
        zero_from: None,
    })
    .unwrap()
    .unwrap()
}

fn viewport(side: f64) -> MtlViewport {
    MtlViewport { origin_x: 0., origin_y: 0., width: side, height: side, znear: 0., zfar: 1. }
}

/// metaltri, in its order: device, library, queue, functions, pipelines, textures, buffers,
/// replaceRegion, then one command buffer (handlers, render pass, blit readback, compute),
/// commit, waitUntilCompleted, status/error. Returns the commands it expects recorded.
type Replay = (<PvrPlatform as Platform>::CommandBuffer, Vec<Cmd>, Arc<Mutex<Vec<&'static str>>>);

fn metaltri(p: &PvrPlatform, dev: &Dev) -> Replay {
    let lib = dev.new_library(b"metaltri AIR").unwrap().unwrap().unwrap();
    let queue = dev.new_command_queue_with_max_command_buffer_count(64).unwrap();
    let v = lib.new_function_with_constants(ON, "tri_vertex_buffer", &[]).unwrap().unwrap();
    let f = lib.new_function_with_constants(ON, "tri_fragment_buffer", &[]).unwrap().unwrap();
    let desc = FullRenderPipelineDesc::<PvrPlatform> {
        colors: vec![(0, ColorAttachmentDesc { pixel_format: BGRA8, ..Default::default() })],
        ..FullRenderPipelineDesc::new(&v, Some(&f))
    };
    let pipe = dev.new_render_pipeline_state_full(&desc).unwrap().unwrap();
    let k = lib.new_function_with_constants(ON, "triple_plus_one", &[]).unwrap().unwrap();
    let kp = dev.new_compute_pipeline_state_full(&FullComputePipelineDesc::new(&k)).unwrap().unwrap();
    let td = smelt_platform::caps::tex2d(BGRA8, 64, 64);
    let tex = dev.new_texture(ON, &p.texture_descriptor(&TextureDesc { usage: 5, ..td })).unwrap().unwrap();
    let small = dev.new_texture(ON, &p.texture_descriptor(&smelt_platform::caps::tex2d(BGRA8, 16, 16))).unwrap().unwrap();
    let px = [0x5au8; 16 * 16 * 4];
    let region = MtlRegion { origin: MtlOrigin { x: 0, y: 0, z: 0 }, size: MtlSize { width: 16, height: 16, depth: 1 } };
    small.replace_region(region, 0, 0, HostRange::of_slice(&px), 64, 0).unwrap();
    let vb = buffer(dev, &[0u8; 24]);
    let ub = buffer(dev, &[0u8; 16]);
    let out = buffer(dev, &[0u8; 64 * 64 * 4]);
    let words_in = buffer(dev, &[0u8; 4096 * 4]);
    let words_out = buffer(dev, &[0u8; 4096 * 4]);

    let cb = queue.command_buffer(ON).unwrap().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let (e1, e2) = (events.clone(), events.clone());
    cb.add_submission_handler(ON, Box::new(move || e1.lock().unwrap().push("submitted"))).unwrap();
    cb.add_completion_seen_handler(ON, Box::new(move |_| e2.lock().unwrap().push("completed"))).unwrap();

    let rp = p.new_render_pass_descriptor();
    rp.set_color_attachment(ON, 0, &ColorAttachmentSet {
        texture: Some(Some(&tex)),
        load_action: Some(2),
        store_action: Some(1),
        clear_color: Some(ClearColor { red: 0., green: 0., blue: 1., alpha: 1. }),
        ..Default::default()
    }).unwrap();
    let re = cb.render_encoder(ON, &rp).unwrap().unwrap();
    for c in [
        RenderCmd::SetViewport { viewport: viewport(64.) },
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(&pipe) },
        RenderCmd::SetVertexBuffer { buffer: Some(&vb), offset: 0, index: 0 },
        RenderCmd::SetFragmentBuffer { buffer: Some(&ub), offset: 0, index: 0 },
        RenderCmd::DrawPrimitives { primitive_type: 3, vertex_start: 0, vertex_count: 3 },
        RenderCmd::EndEncoding,
    ] {
        assert!(re.encode(ON, c).unwrap().recorded());
    }
    let be = cb.blit_encoder(ON).unwrap().unwrap();
    assert!(be.encode(ON, BlitCmd::CopyTextureToBuffer {
        source_texture: &tex, source_slice: 0, source_level: 0,
        source_origin: MtlOrigin { x: 0, y: 0, z: 0 }, source_size: MtlSize { width: 64, height: 64, depth: 1 },
        destination_buffer: &out, destination_offset: 0,
        destination_bytes_per_row: 256, destination_bytes_per_image: 256 * 64,
    }).unwrap().recorded());
    assert!(be.encode(ON, BlitCmd::EndEncoding).unwrap().recorded());
    let ce = cb.compute_encoder_for_pass(&ComputePassDesc { dispatch_type: None }).unwrap().unwrap();
    let bufs = [Some(&words_in), Some(&words_out)];
    for c in [
        ComputeCmd::SetComputePipelineState { state: Some(&kp) },
        ComputeCmd::SetBuffers { buffers: &bufs, offsets: &[0, 0], range: NsRange { location: 0, length: 2 } },
        ComputeCmd::DispatchThreads {
            threads_per_grid: MtlSize { width: 4096, height: 1, depth: 1 },
            threads_per_threadgroup: MtlSize { width: 64, height: 1, depth: 1 },
        },
        ComputeCmd::EndEncoding,
    ] {
        assert!(ce.encode(ON, c).unwrap().recorded());
    }
    let expect = vec![
        Cmd::BeginRender { color0: Some(tex.id()), load: 2, store: 1, clear: [0., 0., 1., 1.] },
        Cmd::SetViewport([0., 0., 64., 64., 0., 1.]),
        Cmd::SetRenderPipeline(pipe.id()),
        Cmd::SetVertexBuffer { buffer: vb.id(), offset: 0, index: 0 },
        Cmd::SetFragmentBuffer { buffer: ub.id(), offset: 0, index: 0 },
        Cmd::Draw { primitive: 3, start: 0, count: 3 },
        Cmd::EndEncoding,
        Cmd::BeginBlit,
        Cmd::CopyTextureToBuffer {
            texture: tex.id(), slice: 0, level: 0, origin: [0; 3], size: [64, 64, 1],
            buffer: out.id(), offset: 0, bytes_per_row: 256, bytes_per_image: 256 * 64,
        },
        Cmd::EndEncoding,
        Cmd::BeginCompute,
        Cmd::SetComputePipeline(kp.id()),
        Cmd::SetComputeBuffer { buffer: words_in.id(), offset: 0, index: 0 },
        Cmd::SetComputeBuffer { buffer: words_out.id(), offset: 0, index: 1 },
        Cmd::DispatchThreads { grid: [4096, 1, 1], group: [64, 1, 1] },
        Cmd::EndEncoding,
    ];
    assert!(cb.wait_until_completed(ON).is_err(), "waiting before commit would never end");
    cb.commit(ON).unwrap();
    cb.wait_until_completed(ON).unwrap();
    cb.wait_until_scheduled().unwrap();
    (cb, expect, events)
}

#[test]
fn metaltri_replayed_end_to_end_against_the_recording_backend() {
    let (exec, p, dev) = setup();
    let (cb, expect, events) = metaltri(&p, &dev);
    let lists = exec.lists.lock();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].cmds, expect);
    assert_eq!(lists[0].refs.buffers.len(), 5);
    assert_eq!(lists[0].refs.textures.len(), 1);
    assert_eq!(*events.lock().unwrap(), ["submitted", "completed"]);
    assert_eq!(cb.status(), CommandBufferStatus::ERROR, "recorded only: never a fake completion");
    assert!(cb.error().unwrap().description.contains("recorded only"), "the executor's own error");
    assert!(cb.commit(ON).is_err(), "a second commit is refused");
    assert!(cb.device().is_some());
}

#[test]
fn metaltri_into_the_translator_reports_no_render_state_gap() {
    let exec = Arc::new(TranslateExecutor::default());
    let p = PvrPlatform::new(exec.clone());
    let dev = p.open_device(0).unwrap();
    let (cb, _, _) = metaltri(&p, &dev);
    let reports = exec.reports.lock();
    let r = &reports[0];
    assert_eq!(r.frame.passes.len(), 1);
    assert!(!r.missing.iter().any(|m| matches!(m, Missing::RenderState(_))), "a whole-target viewport is the default: {:?}", r.missing);
    assert!(r.missing.contains(&Missing::KmdSubmission));
    assert!(cb.error().unwrap().description.contains("missing"));
}

#[test]
fn render_state_other_than_default_is_reported_missing() {
    let exec = Arc::new(TranslateExecutor::default());
    let p = PvrPlatform::new(exec.clone());
    let dev = p.open_device(0).unwrap();
    let lib = dev.new_library(b"x").unwrap().unwrap().unwrap();
    let v = lib.new_function(ON, "v").unwrap().unwrap();
    let pipe = dev.new_render_pipeline_state_full(&FullRenderPipelineDesc::new(&v, None)).unwrap().unwrap();
    let tex = dev.new_texture(ON, &p.texture_descriptor(&smelt_platform::caps::tex2d(BGRA8, 64, 64))).unwrap().unwrap();
    let rp = p.new_render_pass_descriptor();
    rp.set_color_attachment(ON, 0, &ColorAttachmentSet { texture: Some(Some(&tex)), load_action: Some(2), ..Default::default() }).unwrap();
    let cb = dev.new_command_queue().unwrap().command_buffer(ON).unwrap().unwrap();
    let re = cb.render_encoder(ON, &rp).unwrap().unwrap();
    for c in [
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(&pipe) },
        RenderCmd::SetViewport { viewport: viewport(32.) },
        RenderCmd::SetScissorRect { rect: MtlScissorRect { x: 0, y: 0, width: 8, height: 8 } },
        RenderCmd::SetCullMode { cull_mode: 2 },
        RenderCmd::DrawPrimitives { primitive_type: 3, vertex_start: 0, vertex_count: 3 },
        RenderCmd::EndEncoding,
    ] {
        assert!(re.encode(ON, c).unwrap().recorded());
    }
    cb.commit(ON).unwrap();
    let n = exec.reports.lock()[0].missing.iter().filter(|m| matches!(m, Missing::RenderState(_))).count();
    assert_eq!(n, 3, "viewport, scissor, cull");
}

#[test]
fn encoder_lifecycle_and_refusals_name_what_is_missing() {
    let (exec, p, dev) = setup();
    let q = dev.new_command_queue().unwrap();

    // Two encoders at once: the second is an error.
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let be = cb.blit_encoder(ON).unwrap().unwrap();
    assert!(cb.compute_encoder(ON).is_err());
    assert!(be.encode(ON, BlitCmd::EndEncoding).unwrap().recorded());
    // Used after endEncoding: refused.
    assert!(!be.encode(ON, BlitCmd::EndEncoding).unwrap().recorded());
    cb.commit(ON).unwrap();
    assert_eq!(cb.status(), CommandBufferStatus::ERROR);
    let e = cb.error().unwrap().description;
    assert!(e.contains("another encoder is still open") && e.contains("encoder already ended"), "{e}");

    // Commit with an encoder open: not submitted, error names endEncoding.
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let _re = cb.render_encoder(ON, &p.new_render_pass_descriptor()).unwrap().unwrap();
    cb.commit(ON).unwrap();
    assert!(cb.error().unwrap().description.contains("endEncoding"));

    // An unsupported command: refused, and the commit names its selector.
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let re = cb.render_encoder(ON, &p.new_render_pass_descriptor()).unwrap().unwrap();
    assert!(!re.encode(ON, RenderCmd::SetLineWidth { line_width: 2.0 }).unwrap().recorded());
    assert!(re.encode(ON, RenderCmd::EndEncoding).unwrap().recorded());
    cb.commit(ON).unwrap();
    assert!(cb.error().unwrap().description.contains("setLineWidth:"));
    // Encoders after commit: an error.
    assert!(cb.blit_encoder(ON).is_err());
    // Concurrent compute: an explicit error, not nil.
    let cb2 = q.command_buffer(ON).unwrap().unwrap();
    assert!(cb2.compute_encoder_for_pass(&ComputePassDesc { dispatch_type: Some(1) }).is_err());

    // None of the refused buffers reached the executor.
    assert!(exec.lists.lock().is_empty());
}

#[test]
fn buffers_and_textures_as_cpu_memory() {
    let (_e, p, dev) = setup();
    let b = buffer(&dev, &[1, 2, 3, 4]);
    b.did_modify_range(ON, NsRange { location: 0, length: 4 }).unwrap();
    assert!(b.did_modify_range(ON, NsRange { location: 2, length: 4 }).is_err());
    let t = dev.new_texture(ON, &p.texture_descriptor(&smelt_platform::caps::tex2d(BGRA8, 16, 8))).unwrap().unwrap();
    let l = t.0.d.lock().layout();
    assert_eq!((l.bytes_per_pixel, l.row_pitch, l.len), (4, 64, 512));
}
