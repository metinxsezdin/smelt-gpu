//! metaltri's host-side call sequence (iD tests/guest/metaltri.m, traced through reims-vgpu
//! graphics/decode: README "Trace"), driven through core's Platform trait API on PvrPlatform,
//! and the command list the recording executor got.

use reims_vgpu_vulkan::core::platform::{
    Handle, Platform, blit::*, command::*, compute::*, descriptor::*, device::*, render::*,
    resource::*, types::*, values::*,
};
use reims_vgpu_vulkan::core::raise::OnFault;
use reims_vgpu_vulkan::core::platform::HostRange;
use smelt_platform::{Cmd, PvrPlatform, RecordingExecutor};
use std::sync::{Arc, Mutex};

const ON: OnFault = OnFault::Return;
const BGRA8: u64 = 80;
const SHARED: u64 = 0; // MTLResourceStorageModeShared
const SIDE: u64 = 64;
const WORDS: u64 = 4096;

fn buffer(dev: &<PvrPlatform as Platform>::Device, len: u64, bytes: Option<&[u8]>) -> <PvrPlatform as Platform>::Buffer {
    dev.new_buffer(BufferDesc {
        length: len,
        options: vec![OptionSet::ResourceOptions(SHARED)],
        pinned_gpu_address: None,
        pin_block: None,
        contents: bytes.map(HostRange::of_slice),
        no_copy: false,
        deallocator: None,
        zero_from: None,
    })
    .unwrap()
    .unwrap()
}

#[test]
fn metaltri_sequence_records_the_right_list() {
    let exec = Arc::new(RecordingExecutor::default());
    let p = PvrPlatform::new(exec.clone());
    // Setup: open_device, caps.
    let dev = p.open_device(PvrPlatform::REGISTRY_ID).expect("device");
    let caps = dev.caps();
    assert!(caps.families.iter().all(|f| *f == Ok(false)), "no Apple family claimed");
    assert_eq!(dev.pixel_format_info(BGRA8).block_bytes, 4);
    // newLibraryWithData, newCommandQueue.
    let lib = dev.new_library(b"AIR placeholder").unwrap().unwrap().unwrap();
    let queue = dev.new_command_queue_with_max_command_buffer_count(64).unwrap();
    // 4 render pipelines (vs/fs by name, colour 0 BGRA8).
    let mut pipes = Vec::new();
    for (vs, fs) in [("v0", "f0"), ("v1", "f1"), ("v2", "f2"), ("v3", "f3")] {
        let v = lib.new_function_with_constants(ON, vs, &[]).unwrap().unwrap();
        let f = lib.new_function_with_constants(ON, fs, &[]).unwrap().unwrap();
        let desc = FullRenderPipelineDesc::<PvrPlatform> {
            colors: vec![(0, ColorAttachmentDesc { pixel_format: BGRA8, ..Default::default() })],
            ..FullRenderPipelineDesc::new(&v, Some(&f))
        };
        pipes.push(dev.new_render_pipeline_state_full(&desc).unwrap().unwrap());
    }
    let k = lib.new_function_with_constants(ON, "triple_plus_one", &[]).unwrap().unwrap();
    let compute = dev.new_compute_pipeline_state_full(&FullComputePipelineDesc::new(&k)).unwrap().unwrap();
    // Textures: texture2DDescriptor -> TextureDesc (RT|ShaderRead, Private) -> newTexture.
    let mut td = TextureDesc { usage: 5, resource_options: Some(0x20), ..tex2d() };
    td.pixel_format = BGRA8;
    let positions: [f32; 6] = [-1., -1., 1., -1., -1., 1.];
    let colour: [f32; 4] = [1.0, 0.5, 0.25, 1.0];
    let vb = buffer(&dev, 24, Some(bytes(&positions)));
    let ub = buffer(&dev, 16, Some(bytes(&colour)));
    assert_eq!(vb.length(), 24);
    let words_in = buffer(&dev, WORDS * 4, None);
    let words_out = buffer(&dev, WORDS * 4, None);
    let cb = queue.command_buffer(ON).unwrap().unwrap();
    let seen = Arc::new(Mutex::new(None));
    let s2 = seen.clone();
    cb.add_completion_seen_handler(ON, Box::new(move |i| *s2.lock().unwrap() = Some(i))).unwrap();
    let mut expect = Vec::new();
    let mut targets = Vec::new();
    for pipe in &pipes {
        let tex = dev.new_texture(ON, &p.texture_descriptor(&td)).unwrap().unwrap();
        let px = buffer(&dev, SIDE * SIDE * 4, None);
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
            RenderCmd::SetRenderPipelineState { pipeline_state: Some(pipe) },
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
            source_origin: MtlOrigin { x: 0, y: 0, z: 0 }, source_size: MtlSize { width: SIDE, height: SIDE, depth: 1 },
            destination_buffer: &px, destination_offset: 0,
            destination_bytes_per_row: SIDE * 4, destination_bytes_per_image: SIDE * SIDE * 4,
        }).unwrap().recorded());
        assert!(be.encode(ON, BlitCmd::EndEncoding).unwrap().recorded());
        expect.extend([
            Cmd::BeginRender { color0: Some(tex.id()), load: 2, store: 1, clear: [0., 0., 1., 1.] },
            Cmd::SetRenderPipeline(pipe.id()),
            Cmd::SetVertexBuffer { buffer: vb.id(), offset: 0, index: 0 },
            Cmd::SetFragmentBuffer { buffer: ub.id(), offset: 0, index: 0 },
            Cmd::Draw { primitive: 3, start: 0, count: 3 },
            Cmd::EndEncoding,
            Cmd::BeginBlit,
            Cmd::CopyTextureToBuffer {
                texture: tex.id(), slice: 0, level: 0, origin: [0; 3], size: [SIDE, SIDE, 1],
                buffer: px.id(), offset: 0, bytes_per_row: SIDE * 4, bytes_per_image: SIDE * SIDE * 4,
            },
            Cmd::EndEncoding,
        ]);
        targets.push((tex, px));
    }
    let ce = cb.compute_encoder_for_pass(&ComputePassDesc { dispatch_type: None }).unwrap().unwrap();
    let bufs = [Some(&words_in), Some(&words_out)];
    for c in [
        ComputeCmd::SetComputePipelineState { state: Some(&compute) },
        ComputeCmd::SetBuffers { buffers: &bufs, offsets: &[0, 0], range: NsRange { location: 0, length: 2 } },
        ComputeCmd::DispatchThreads {
            threads_per_grid: MtlSize { width: WORDS, height: 1, depth: 1 },
            threads_per_threadgroup: MtlSize { width: 64, height: 1, depth: 1 },
        },
        ComputeCmd::EndEncoding,
    ] {
        assert!(ce.encode(ON, c).unwrap().recorded());
    }
    expect.extend([
        Cmd::BeginCompute,
        Cmd::SetComputePipeline(compute.id()),
        Cmd::SetComputeBuffer { buffer: words_in.id(), offset: 0, index: 0 },
        Cmd::SetComputeBuffer { buffer: words_out.id(), offset: 0, index: 1 },
        Cmd::DispatchThreads { grid: [WORDS, 1, 1], group: [64, 1, 1] },
        Cmd::EndEncoding,
    ]);
    cb.commit(ON).unwrap();

    let lists = exec.lists.lock();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].command_buffer, cb.id());
    assert_eq!(lists[0].cmds, expect);
    // Honest completion: recorded, not run.
    assert_eq!(cb.status(), CommandBufferStatus::ERROR);
    let info = seen.lock().unwrap().clone().expect("completion handler ran");
    assert_eq!(info.status, CommandBufferStatus::ERROR);
    assert!(info.error.is_some());
}

#[test]
fn replace_region_in_bounds_ok_and_level_1_refused() {
    let p = PvrPlatform::new(Arc::new(RecordingExecutor::default()));
    let dev = p.open_device(0).unwrap();
    let td = TextureDesc { pixel_format: BGRA8, width: 16, height: 16, ..tex2d() };
    let t = dev.new_texture(ON, &p.texture_descriptor(&td)).unwrap().unwrap();
    let px = [0x11u8; 16 * 16 * 4];
    let region = MtlRegion { origin: MtlOrigin { x: 0, y: 0, z: 0 }, size: MtlSize { width: 16, height: 16, depth: 1 } };
    t.replace_region(region, 0, 0, HostRange::of_slice(&px), 64, 0).unwrap();
    assert!(t.replace_region(region, 1, 0, HostRange::of_slice(&px), 64, 0).is_err(), "level 1: unsupported");
}

#[test]
fn unsupported_is_an_error_or_nil_never_a_success() {
    let p = PvrPlatform::new(Arc::new(RecordingExecutor::default()));
    let dev = p.open_device(0).unwrap();
    assert!(dev.new_fence().is_err());
    // Samplers are kept (filters, for plan_ios); RGBA16Float / R32Float / A8 textures are kept (caps::kept_bpp).
    assert!(dev.new_sampler_state(&Default::default()).unwrap().is_some());
    let td = TextureDesc { pixel_format: 10 /* R8Unorm */, ..tex2d() };
    assert!(dev.new_texture(ON, &p.texture_descriptor(&td)).unwrap().is_none());
    let q = dev.new_command_queue().unwrap();
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let re = cb.render_encoder(ON, &p.new_render_pass_descriptor()).unwrap().unwrap();
    assert!(!re.encode(ON, RenderCmd::DrawPrimitives { primitive_type: 0, vertex_start: 0, vertex_count: 1 }).unwrap().recorded());
}

fn tex2d() -> TextureDesc {
    smelt_platform::caps::tex2d(BGRA8, SIDE, SIDE)
}

fn bytes<T>(v: &[T]) -> &[u8] {
    // SAFETY: plain f32 data.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

/// Shared events live on the CPU (core makes two at device start): the value, waits, and a
/// listener's notification once the value is reached.
#[test]
fn shared_events_signal_wait_and_notify_on_the_cpu() {
    use reims_vgpu_vulkan::core::platform::event::SharedEvent;
    let p = PvrPlatform::new(Arc::new(RecordingExecutor::default()));
    let dev = p.open_device(0).unwrap();
    let e = dev.new_shared_event().expect("a shared event");
    assert_eq!(e.signaled_value(), 0);
    assert!(!e.wait_until_signaled_value(1, 2));
    let (tx, rx) = std::sync::mpsc::channel();
    e.notify_listener(&p.new_shared_event_listener(), 3, Box::new(move || tx.send(()).unwrap())).unwrap();
    e.set_signaled_value(2).unwrap();
    assert!(rx.recv_timeout(std::time::Duration::from_millis(50)).is_err(), "not yet at 3");
    e.set_signaled_value(3).unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(2)).expect("notified at 3");
    assert!(e.wait_until_signaled_value(3, 0));
}
