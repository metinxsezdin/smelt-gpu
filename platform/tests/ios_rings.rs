//! Step (c) of the iOS integration plan, offline: one real render-server pass from the M0 recording
//! (~/idroid-m0/run1, queue 33, frame 1245) sent as wire messages through reims-vgpu core's real decoder on
//! `PvrPlatform`, then `pvrexec::plan_ios` on the committed list. Recording data never enters git: the pass is
//! read from a private fixture (`SMELT_IOS_FIXTURE`, default the scratchpad's `hybrid/`, made by a scratchpad
//! extractor from run1); without it the tests print why and pass. The planned job is compared with a prediction
//! frozen before the code (its SHA-256 is below).
//!
//! What the stand-in guest leaves out of the recorded pass: the queue's waitForFence/updateFence pair (ordering
//! between this queue's passes only), the pixels of the textures (the plan reads none), and c0 is a plain BGRA8
//! texture where the recording has a view of the render server's surface. Draws are filtered (see the fixture):
//! no queue-33 pass of run1 is made of the drawable variant alone.

use reims_vgpu::{GraphicsCallbacks, GraphicsConfig, GraphicsDevice, GuestArch};
use reims_vgpu_graphics::ops::render::*;
use reims_vgpu_graphics::ops::{
    RGFX_OP_ENCODER_BEGIN_RENDER, RGFX_OP_ENCODER_END, RGFX_PASS_FLAG_DEFAULT_RASTER_SAMPLE_COUNT, RGFX_PASS_FLAG_RT_SIZE,
    RGFX_RENDER_PASS_COLOR_OFFSET, RgfxCommandBuffer, RgfxOpHeader, RgfxRenderPassColorAttachment, RgfxRenderPassDesc,
};
use reims_vgpu_graphics::wire::*;
use smelt_platform::pvrexec::{IosPipeline, IosTable, plan_ios};
use smelt_platform::{PvrPlatform, RecordingExecutor};
use smelt_platform::objects::FnRef;
use reims_vgpu_vulkan::offload::{PassRecord, RecAttachment, RecBuffer, RecCmd, RecFn, RecPipeline, RecTexture};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use zerocopy::{FromBytes, IntoBytes};

/// SHA-256 of hybrid/ios-pass-prediction.txt, written before plan_ios (2026-12-18).
const PREDICTION_SHA256: &str = "6678c72a6866ff54e82a50cde06e80e7bb8102511075877e16cf229cbb0c0bf8";

/// A 2D texture of one level, layer and sample.
fn texture(pixel_format: u64, width: u64, height: u64, usage: u64) -> RecTexture {
    let mut t = RecTexture::default();
    (t.texture_type, t.pixel_format, t.width, t.height, t.usage) = (2, pixel_format, width, height, usage);
    (t.depth, t.mipmap_level_count, t.sample_count, t.array_length) = (1, 1, 1, 1);
    t
}

const RING_DATA: u64 = RGFX_CONTROL_RING_DATA_SIZE as u64;
const PATIENCE: u32 = 20_000; // polls, 1 ms apart
const CTX: u32 = 1;
const Q_DATA: u32 = 0x1_0000;
const SUBMIT_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET;
const COMPLETE_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET + 0x2_0000;
/// The guest's block of Shared buffers (the bundle's allocator hands buffers out of granted
/// region blocks): 64 KiB after the queue's rings.
const BLOCK_OFF: u64 = RGFX_CONTEXT_ALLOCATIONS_OFFSET + 0x4_0000;
const BLOCK_LEN: u64 = 0x4_0000;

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
        let c = RgfxComplete::read_from_bytes(&e).unwrap_or_else(|_| panic!("a COMPLETE record, got type {:#x} len {}", u32::from_le_bytes(e[0..4].try_into().unwrap()), e.len()));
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

fn dir() -> PathBuf {
    std::env::var_os("SMELT_IOS_FIXTURE").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/hybrid"))
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn n(s: &str) -> u64 {
    s.parse().unwrap_or_else(|_| panic!("number: {s}"))
}

/// "i:type:hex,..." or "-".
fn consts(s: &str) -> Vec<(u32, u32, Vec<u8>)> {
    if s == "-" {
        return Vec::new();
    }
    s.split(',').map(|c| {
        let v: Vec<&str> = c.split(':').collect();
        let bytes = (0..v[2].len() / 2).map(|k| u8::from_str_radix(&v[2][2 * k..2 * k + 2], 16).unwrap()).collect();
        (n(v[0]) as u32, n(v[1]) as u32, bytes)
    }).collect()
}

fn wire_consts(c: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut v = Vec::new();
    for (index, data_type, bytes) in c {
        let mut value = [0u8; RGFX_FUNCTION_CONSTANT_VALUE_BYTES];
        value[..bytes.len()].copy_from_slice(bytes);
        v.extend_from_slice(RgfxFunctionConstant { index: *index, data_type: *data_type, value }.as_bytes());
    }
    v
}

/// `pipeline id vname vconsts fname fconsts layouts;attributes colours`.
fn pipeline_create(id: u64, library: u64, f: &[&str]) -> Vec<u8> {
    let (vs, vc, fs, fc) = (f[0], wire_consts(&consts(f[1])), f[2], wire_consts(&consts(f[3])));
    let (lay, att) = f[4].split_once(';').unwrap();
    let mut lv = Vec::new();
    for l in lay.split(',') {
        let x: Vec<u64> = l.split(':').map(n).collect();
        lv.extend_from_slice(RgfxVertexBufferLayout { buffer_index: x[0] as u32, stride: x[1] as u32, step_function: 1, step_rate: 1 }.as_bytes());
    }
    let mut av = Vec::new();
    for a in att.split(',') {
        let x: Vec<u64> = a.split(':').map(n).collect();
        av.extend_from_slice(RgfxVertexAttribute { attribute_index: x[0] as u32, format: x[1] as u32, offset: x[2] as u32, buffer_index: x[3] as u32 }.as_bytes());
    }
    let mut colors = [RgfxColorAttachmentDesc::default(); 8];
    let mut count = 0;
    for c in f[5].split(',') {
        let x: Vec<u32> = c.split(':').map(|s| n(s) as u32).collect();
        colors[x[0] as usize] = RgfxColorAttachmentDesc {
            pixel_format: x[1], blending_enabled: x[2], source_rgb_blend_factor: x[3], destination_rgb_blend_factor: x[4],
            rgb_blend_operation: x[5], source_alpha_blend_factor: x[6], destination_alpha_blend_factor: x[7],
            alpha_blend_operation: x[8], write_mask: x[9], reserved_24: 0,
        };
        count = count.max(x[0] + 1);
    }
    let head = size_of::<RgfxRenderPipelineCreate>() as u32;
    let at = |k: u32| head + k;
    let (o_vs, o_fs) = (at(0), at(vs.len() as u32));
    let o_vc = (o_fs + fs.len() as u32).next_multiple_of(8);
    let o_fc = o_vc + vc.len() as u32;
    let o_l = o_fc + fc.len() as u32;
    let o_a = o_l + lv.len() as u32;
    let m = RgfxRenderPipelineCreate {
        header: hdr(RGFX_CMD_RENDER_PIPELINE_CREATE),
        obj_id: id,
        vertex_library_obj_id: library,
        fragment_library_obj_id: library,
        vertex_name_offset: o_vs,
        vertex_name_len: vs.len() as u32,
        fragment_name_offset: o_fs,
        fragment_name_len: fs.len() as u32,
        vertex_constants_offset: o_vc,
        vertex_constant_count: (vc.len() / size_of::<RgfxFunctionConstant>()) as u32,
        fragment_constants_offset: o_fc,
        fragment_constant_count: (fc.len() / size_of::<RgfxFunctionConstant>()) as u32,
        vertex_layouts_offset: o_l,
        vertex_layout_count: (lv.len() / size_of::<RgfxVertexBufferLayout>()) as u32,
        vertex_attributes_offset: o_a,
        vertex_attribute_count: (av.len() / size_of::<RgfxVertexAttribute>()) as u32,
        raster_sample_count: 1,
        color_attachment_count: count,
        flags: RGFX_RENDER_PIPELINE_RASTERIZATION_ENABLED,
        max_vertex_amplification_count: 1,
        colors,
        ..RgfxRenderPipelineCreate::default()
    };
    let mut v = m.as_bytes().to_vec();
    v.extend_from_slice(vs.as_bytes());
    v.extend_from_slice(fs.as_bytes());
    v.resize(o_vc as usize, 0);
    for p in [vc, fc, lv, av] {
        v.extend(p);
    }
    padded(v)
}

fn op<T: IntoBytes + zerocopy::Immutable>(tag: u16, m: T) -> (u16, Vec<u8>) {
    (tag, m.as_bytes().to_vec())
}

/// Plays `name` (hybrid/ios-*.ops) to the decoder; returns the committed lists' plan.
fn play(name: &str) -> Option<Result<Vec<String>, String>> {
    play_job(name).map(|planned| planned.map(|j| j.lines()).map_err(|e| match e {
        smelt_platform::pvrexec::ExecError::Shader { why, .. } => format!("refuse {why}"),
        e => format!("refuse {e:?}"),
    }))
}

fn play_job(name: &str) -> Option<Result<smelt_platform::pvrexec::IosJob, smelt_platform::pvrexec::ExecError>> {
    let (list, table) = decode(name)?;
    let planned = plan_ios(&list, &table);
    if let Ok(j) = &planned {
        // c0 load is measured (capst c_ld_*, capmix2 h_ld3_*): any refusal before building is another reason (A8).
        if let Err(e) = smelt_platform::pvrexec::ios_buildable(j) {
            assert!(!format!("{e:?}").contains("c0 load"), "{e:?}");
        }
    }
    Some(planned)
}

/// Plays `name` to core's decoder on `PvrPlatform`: the committed list and the fixture's iOS table.
fn decode(name: &str) -> Option<(smelt_platform::cmd::CommandList, IosTable)> {
    let path = dir().join(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        println!("SKIP: no private fixture {} (made from ~/idroid-m0/run1, never in git)", path.display());
        return None;
    };
    let table = std::fs::read_to_string(dir().join("ios-table.txt")).expect("ios-table.txt");
    Some(decode_text(&text, &table))
}

/// [`decode`] of a fixture text and an iOS table text.
fn decode_text(text: &str, table: &str) -> (smelt_platform::cmd::CommandList, IosTable) {
    let exec = Arc::new(RecordingExecutor::default());
    let config = GraphicsConfig { callbacks: GraphicsCallbacks::default(), window: None, memory_map: None, guest_arch: GuestArch::Arm64, doorbell_pages: false, ..GraphicsConfig::default() };
    let device = GraphicsDevice::with_platform(Arc::new(PvrPlatform::new(exec.clone())), config).expect("core's device on PvrPlatform");
    device.mmio_write(RGFX_REG_STATUS.into(), RGFX_STATUS_DRIVER_READY);
    let base = device.region_base();
    let mut control = Ring { base, submit: RGFX_CONTROL_SUBMIT_OFFSET, complete: RGFX_CONTROL_COMPLETE_OFFSET, data: RING_DATA,
        doorbell: RGFX_CONTROL_RING_ID, produced: 0, consumed: 0, seqno: 0 };
    let span = u64::from(RGFX_RING_HEADER_SIZE + Q_DATA);
    control.send(&device, block_grant(SUBMIT_OFF, span));
    control.send(&device, block_grant(COMPLETE_OFF, span));
    let q = RgfxQueueCreate { header: hdr(RGFX_CMD_QUEUE_CREATE), obj_id: obj(1), submit_offset: SUBMIT_OFF, complete_offset: COMPLETE_OFF,
        submit_data_size: Q_DATA, complete_data_size: Q_DATA, priority: 2, vector: 0 };
    assert_eq!(control.answered(&device, q.as_bytes().to_vec()), RGFX_STATUS_OK, "QUEUE_CREATE");
    control.send(&device, RgfxResourceIdChunk { header: hdr(RGFX_CMD_RESOURCE_ID_CHUNK), context: CTX, chunk: 7 }.as_bytes().to_vec());
    let mut rid = 1 + 7 * RGFX_RESOURCE_ID_CHUNK;
    control.send(&device, block_grant(BLOCK_OFF, BLOCK_LEN));
    let id = |k: u64| obj(0x1000 + k); // recorded object k -> our guest's id
    let mut ops: Vec<(u16, Vec<u8>)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f[0] {
            "library" => {
                // LIBRARY_FROM_REGION in chunks through a granted block (the library is larger than the control ring).
                let bytes = std::fs::read(f[1]).expect("the library blob (run1/blobs)");
                const LIB_OFF: u64 = BLOCK_OFF + BLOCK_LEN;
                const CHUNK: u64 = 0x4_0000;
                let ack = LIB_OFF + CHUNK;
                control.send(&device, block_grant(LIB_OFF, CHUNK + 0x1000));
                let mut status = None;
                for (k, c) in bytes.chunks(CHUNK as usize).enumerate() {
                    unsafe { std::ptr::copy_nonoverlapping(c.as_ptr(), base.add(LIB_OFF as usize), c.len()) };
                    let m = RgfxLibraryFromRegion { header: hdr(RGFX_CMD_LIBRARY_FROM_REGION), obj_id: obj(2), region_offset: LIB_OFF,
                        byte_length: c.len() as u64, total_length: bytes.len() as u64, chunk_offset: k as u64 * CHUNK, ack_offset: ack,
                        ack_value: k as u64 + 1, ..RgfxLibraryFromRegion::default() };
                    if (k as u64 + 1) * CHUNK >= bytes.len() as u64 {
                        status = Some(control.answered(&device, m.as_bytes().to_vec()));
                    } else {
                        control.send(&device, m.as_bytes().to_vec());
                    }
                    let slot = unsafe { AtomicU64::from_ptr(base.add(ack as usize).cast()) };
                    let mut waited = 0;
                    while slot.load(Ordering::SeqCst) != k as u64 + 1 {
                        std::thread::sleep(Duration::from_millis(1));
                        waited += 1;
                        assert!(waited < PATIENCE, "chunk {k} not taken");
                    }
                }
                assert_eq!(status, Some(RGFX_STATUS_OK), "LIBRARY_FROM_REGION");
            }
            "buffer" => {
                let bytes = std::fs::read(f[2]).expect("buffer bytes");
                assert!(bytes.len() as u64 <= BLOCK_LEN && n(f[3]) == bytes.len() as u64);
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(BLOCK_OFF as usize), bytes.len()) };
                control.send(&device, RgfxBufferOverHostMemory { header: hdr(RGFX_CMD_BUFFER_OVER_HOST_MEMORY), obj_id: id(n(f[1])),
                    gpu_address: 0, region_offset: BLOCK_OFF, length: bytes.len() as u64, options: 0, reserved_34: 0 }.as_bytes().to_vec());
            }
            "texture" => {
                let m = RgfxTextureCreate { header: hdr(RGFX_CMD_TEXTURE_CREATE), obj_id: id(n(f[1])), resource_id: rid,
                    desc: RgfxTextureDescriptor { pixel_format: n(f[2]) as u32, texture_type: 2, width: n(f[3]) as u32, height: n(f[4]) as u32,
                        depth: 1, mipmap_level_count: 1, array_length: 1, sample_count: 1, usage: n(f[5]) as u32, options: 0x20,
                        ..RgfxTextureDescriptor::default() },
                    ..RgfxTextureCreate::default() };
                rid += 1;
                control.send(&device, m.as_bytes().to_vec());
            }
            "sampler" => {
                let m = RgfxSamplerCreate { header: hdr(RGFX_CMD_SAMPLER_CREATE), obj_id: id(n(f[1])), min_filter: n(f[2]) as u32,
                    mag_filter: n(f[3]) as u32, mip_filter: n(f[4]) as u32, max_anisotropy: 1, lod_max_clamp_bits: f32::MAX.to_bits(),
                    flags: 1, ..RgfxSamplerCreate::default() };
                control.send(&device, m.as_bytes().to_vec());
                let e = control.event().expect("a SAMPLER_STATE answer");
                assert_eq!(u32::from_le_bytes(e[0..4].try_into().unwrap()), RGFX_EVT_SAMPLER_STATE, "SAMPLER_CREATE");
            }
            "pipeline" => {
                let seq = control.send(&device, pipeline_create(id(n(f[1])), obj(2), &f[2..]));
                let e = control.event().expect("a pipeline reflection");
                let r = RgfxPipelineReflection::read_from_prefix(&e).expect("reflection").0;
                assert_eq!((r.header.r#type, r.header.seqno, r.status), (RGFX_EVT_PIPELINE_REFLECTION, seq, RGFX_PIPELINE_OK), "pipeline {}", f[1]);
            }
            "pass" => {
                let at: Vec<Vec<u64>> = f[3..].iter().map(|a| a.split(':').map(n).collect()).collect();
                let mut pass = RgfxRenderPassDesc { color_count: at.len() as u32, flags: RGFX_PASS_FLAG_RT_SIZE | RGFX_PASS_FLAG_DEFAULT_RASTER_SAMPLE_COUNT,
                    render_target_width: n(f[1]) as u32, render_target_height: n(f[2]) as u32, default_raster_sample_count: 1,
                    ..RgfxRenderPassDesc::default() }.as_bytes().to_vec();
                pass.resize(RGFX_RENDER_PASS_COLOR_OFFSET as usize, 0);
                for a in &at {
                    pass.extend_from_slice(RgfxRenderPassColorAttachment { texture_obj_id: id(a[1]), load_action: a[2] as u32,
                        store_action: a[3] as u32, ..RgfxRenderPassColorAttachment::default() }.as_bytes());
                }
                ops.push((RGFX_OP_ENCODER_BEGIN_RENDER, pass));
            }
            "op" => ops.push(match f[1] {
                "pipeline" => op(RGFX_OP_RENDER_SET_RENDER_PIPELINE_STATE, RgfxOpSetRenderPipelineState { pipeline_obj_id: id(n(f[2])) }),
                "vb" => op(RGFX_OP_RENDER_SET_VERTEX_BUFFER, RgfxOpSetVertexBuffer { buffer_obj_id: id(n(f[2])), offset: n(f[3]), index: n(f[4]) }),
                "fb" => op(RGFX_OP_RENDER_SET_FRAGMENT_BUFFER, RgfxOpSetFragmentBuffer { buffer_obj_id: id(n(f[2])), offset: n(f[3]), index: n(f[4]) }),
                "tex" => op(RGFX_OP_RENDER_SET_FRAGMENT_TEXTURE, RgfxOpSetFragmentTexture { texture_obj_id: id(n(f[2])), index: n(f[3]) }),
                "smp" => {
                    let mut b = RgfxOpSetFragmentSamplerStates { range_location: n(f[3]), range_length: 1 }.as_bytes().to_vec();
                    b.extend_from_slice(RgfxSamplerBinding { sampler_obj_id: id(n(f[2])) }.as_bytes());
                    (RGFX_OP_RENDER_SET_FRAGMENT_SAMPLER_STATES, b)
                }
                "viewport" => {
                    let v: Vec<u64> = f[2..8].iter().map(|s| s.parse::<f64>().unwrap().to_bits()).collect();
                    op(RGFX_OP_RENDER_SET_VIEWPORT, RgfxOpSetViewport { origin_x_bits: v[0], origin_y_bits: v[1], width_bits: v[2], height_bits: v[3], znear_bits: v[4], zfar_bits: v[5] })
                }
                "scissor" => op(RGFX_OP_RENDER_SET_SCISSOR_RECT, RgfxOpSetScissorRect { x: n(f[2]), y: n(f[3]), width: n(f[4]), height: n(f[5]) }),
                "drawidx" => op(RGFX_OP_RENDER_DRAW_INDEXED_PRIMITIVES, RgfxOpDrawIndexedPrimitives { primitive_type: n(f[2]), index_count: n(f[3]),
                    index_type: n(f[4]), index_buffer_obj_id: id(n(f[5])), index_buffer_offset: n(f[6]) }),
                other => panic!("op {other}"),
            }),
            other => panic!("fixture line {other}"),
        }
    }
    ops.push((RGFX_OP_ENCODER_END, vec![]));
    let mut stream = Vec::new();
    for (tag, body) in &ops {
        stream.extend_from_slice(RgfxOpHeader { tag: *tag, flags: 0, len: (8 + body.len()) as u32 }.as_bytes());
        stream.extend_from_slice(body);
    }
    let mut cbm = RgfxCommandBuffer { header: hdr(RGFX_CMD_COMMAND_BUFFER), queue_obj_id: obj(1), cb_obj_id: 100, op_bytes: stream.len() as u64 }.as_bytes().to_vec();
    cbm.extend(stream);
    let mut queue = Ring { base, submit: SUBMIT_OFF, complete: COMPLETE_OFF, data: u64::from(Q_DATA), doorbell: SUBMIT_OFF as u32, produced: 0, consumed: 0, seqno: 0 };
    queue.send(&device, cbm);
    let done = queue.event().expect("a CB_COMPLETE");
    let done = RgfxCbComplete::read_from_bytes(&done).expect("CB_COMPLETE record");
    assert_eq!((done.header.r#type, done.cb_obj_id), (RGFX_EVT_CB_COMPLETE, 100));
    assert_ne!(done.status, RGFX_CB_OK, "the recording executor runs nothing: never a fake success");
    let t: Vec<&str> = table.split_whitespace().collect();
    let lib = smelt_platform::translate::library_hash(&std::fs::read(text.lines().next().unwrap().split_whitespace().nth(1).unwrap()).unwrap());
    let colors = t[4].split(',').map(|c| { let (a, b) = c.split_once(':').unwrap(); (n(a), n(b)) }).collect();
    let table = IosTable(vec![IosPipeline {
        vertex: FnRef { library_hash: lib, function: t[0].into(), constants: consts(t[1]) },
        fragment: FnRef { library_hash: lib, function: t[2].into(), constants: consts(t[3]) },
        colors,
    }], false);
    let lists = exec.lists.lock();
    assert_eq!(lists.len(), 1, "one committed command buffer");
    let list = lists[0].clone();
    drop(lists);
    drop(device);
    (list, table)
}

/// The home-screen shapes of the first refusal table (PHONE-RUNS count1: 1 colour attachment 1223 passes, c0 format
/// 70 = RGBA8Unorm 958 passes), made from the run1 fixture pass by editing its attachments: run1 itself records no
/// RGBA8 or c0-alone pipeline of the render server (census.txt), so these are derived, not recorded passes.
/// `alone`: c0 only (pass, pipeline colours, table); `rgba8`: c0 texture / pipeline / table format 80 -> 70.
fn variant(alone: bool, rgba8: bool, table_too: bool) -> Option<(String, String)> {
    let text = std::fs::read_to_string(dir().join("ios-accept.ops")).ok()?;
    let table = std::fs::read_to_string(dir().join("ios-table.txt")).ok()?;
    let c0 = text.lines().find(|l| l.starts_with("pass ")).and_then(|l| l.split_whitespace().nth(3))
        .and_then(|a| a.split(':').nth(1)).expect("c0 of the pass").to_string();
    let fmt = if rgba8 { "70" } else { "80" };
    let lines: Vec<String> = text.lines().map(|l| {
        let mut f: Vec<String> = l.split_whitespace().map(String::from).collect();
        match f[0].as_str() {
            "pass" if alone => f.truncate(4),
            "texture" if f[1] == c0 => f[2] = fmt.into(),
            "pipeline" => {
                let cs: Vec<&str> = f[7].split(',').filter(|c| !alone || c.starts_with("0:")).collect();
                f[7] = cs.join(",").replacen("0:80:", &format!("0:{fmt}:"), 1);
            }
            _ => {}
        }
        f.join(" ")
    }).collect();
    let mut t: Vec<String> = table.split_whitespace().map(String::from).collect();
    if table_too {
        let cs: Vec<&str> = t[4].split(',').filter(|c| !alone || c.starts_with("0:")).collect();
        t[4] = cs.join(",").replacen("0:80", &format!("0:{fmt}"), 1);
    }
    Some((lines.join("\n"), t.join(" ")))
}

#[test]
fn ios_home_shapes_c0_alone_and_rgba8_are_planned() {
    let base = match play_job("ios-accept.ops") { Some(Ok(j)) => j, _ => return println!("SKIP: no fixture") };
    for (alone, rgba8) in [(true, false), (false, true), (true, true)] {
        let (text, table) = variant(alone, rgba8, true).unwrap();
        let (list, table) = decode_text(&text, &table);
        let j = plan_ios(&list, &table).unwrap_or_else(|e| panic!("alone={alone} rgba8={rgba8}: {e:?}"));
        assert_eq!(j.target.format, if rgba8 { 70 } else { 80 });
        assert_eq!(j.more.len(), if alone { 0 } else { 2 });
        assert_eq!(j.draws.len(), base.draws.len());
        // The draws plan as in the recorded pass; only the attachments differ.
        let body = |j: &smelt_platform::pvrexec::IosJob| j.lines().into_iter().filter(|l| l.starts_with("draw ")).collect::<Vec<_>>();
        assert_eq!(body(&j), body(&base));
        // c0 load (the recorded pass loads) is measured now: not a reason to refuse before building.
        if let Err(e) = smelt_platform::pvrexec::ios_buildable(&j) {
            assert!(!format!("{e:?}").contains("c0 load"), "{e:?}");
        }
    }
}

/// capdc1 (2026-12-18): c0 DontCare alone (RGBA8 / BGRA8) and c0 clear + c1 RGBA16F not stored are planned and
/// buildable; c0 DontCare with c1, c0 load with c1 and a stored c1 are refused by name. Derived from the run1
/// fixture pass by editing its attachments (as `variant`).
#[test]
fn ios_capdc1_shapes() {
    let Some(_) = variant(true, false, true) else { return println!("SKIP: no fixture") };
    let c0 = |t: &str| t.lines().find(|l| l.starts_with("pass ")).unwrap().split_whitespace().nth(3).unwrap().to_string();
    let plan = |text: &str, table: &str| { let (l, t) = decode_text(text, table); plan_ios(&l, &t) };
    for rgba8 in [false, true] {
        let (text, table) = variant(true, rgba8, true).unwrap();
        let a = c0(&text);
        let mut f: Vec<&str> = a.split(':').collect();
        f[2] = "0";
        let j = plan(&text.replace(&a, &f.join(":")), &table).unwrap_or_else(|e| panic!("dc rgba8={rgba8}: {e:?}"));
        assert_eq!((j.target.load, j.more.len()), (0, 0));
        // the fixture's draws sample an A8 texture (refused on its own): only the attachments are judged here
        if let Err(e) = smelt_platform::pvrexec::ios_buildable(&j) {
            assert!(format!("{e:?}").contains("A8Unorm"), "dc rgba8={rgba8}: {e:?}");
        }
    }
    // two attachments: the fixture's c0 + c1 (584, RGBA16F 115, load 0 store 0)
    let (text, table) = variant(false, false, true).unwrap();
    let two = |text: &str, c0l: &str, c1: &str| {
        let t: String = text.lines().map(|l| if l.starts_with("pass ") {
            let f: Vec<&str> = l.split_whitespace().collect();
            let mut a: Vec<&str> = f[3].split(':').collect();
            a[2] = c0l;
            format!("{} {} {} {} {}", f[0], f[1], f[2], a.join(":"), c1)
        } else if l.starts_with("pipeline ") {
            let mut f: Vec<String> = l.split_whitespace().map(String::from).collect();
            f[7] = f[7].split(',').filter(|c| !c.starts_with("2:")).collect::<Vec<_>>().join(",");
            f.join(" ")
        } else { l.to_string() }).collect::<Vec<_>>().join("\n");
        let mut tb: Vec<String> = table.split_whitespace().map(String::from).collect();
        tb[4] = tb[4].split(',').filter(|c| !c.starts_with("2:")).collect::<Vec<_>>().join(",");
        plan(&t, &tb.join(" "))
    };
    let j = two(&text, "2", "1:584:0:0").unwrap_or_else(|e| panic!("2att: {e:?}"));
    assert_eq!(j.more.len(), 1);
    if let Err(e) = smelt_platform::pvrexec::ios_buildable(&j) {
        assert!(format!("{e:?}").contains("A8Unorm"), "2att: {e:?}");
    }
    // refused by name
    let e = format!("{:?}", two(&text, "0", "1:584:0:0").unwrap_err());
    assert!(e.contains("LoadAction(0)"), "{e}");
    for (c0l, c1) in [("1", "1:584:0:0"), ("2", "1:584:0:1")] {
        let j = two(&text, c0l, c1).unwrap();
        let e = format!("{:?}", smelt_platform::pvrexec::ios_buildable(&j).unwrap_err());
        assert!(e.contains("2 colour attachments"), "{c0l} {c1}: {e}");
    }
}

#[test]
fn ios_home_shapes_with_the_3_target_table_are_refused_with_reasons() {
    let Some((text, table)) = variant(true, true, false) else { return println!("SKIP: no fixture") };
    let (list, table) = decode_text(&text, &table);
    let e = format!("{:?}", plan_ios(&list, &table).unwrap_err());
    assert!(e.contains("is not in the iOS table"), "{e}");
    // c0 alone with another format: refused by format.
    let (text, table) = variant(true, false, true).unwrap();
    let (list, table) = decode_text(&text.replace(" 80 780 1740 5", " 115 780 1740 5"), &table);
    let e = format!("{:?}", plan_ios(&list, &table).unwrap_err());
    assert!(e.contains("TargetFormat(115)") || e.contains("not in the iOS table"), "{e}");
}

/// The prediction, checked against its frozen hash: (accept lines, refuse lines).
fn prediction() -> Option<(Vec<String>, Vec<String>)> {
    let text = std::fs::read_to_string(dir().join("ios-pass-prediction.txt")).ok()?;
    assert_eq!(sha256_hex(text.as_bytes()), PREDICTION_SHA256, "the prediction was changed after it was frozen");
    let keep = |s: &str| s.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(String::from).collect::<Vec<_>>();
    let (a, r) = text.split_once("---\n").unwrap();
    Some((keep(a), keep(r)))
}

#[test]
fn ios_render_server_draw_is_planned_as_predicted() {
    let Some((want, _)) = prediction() else { return println!("SKIP: no prediction file") };
    let Some(got) = play("ios-accept.ops") else { return };
    let got = got.unwrap_or_else(|e| panic!("refused: {e}"));
    assert_eq!(got, want);
}

#[test]
fn ios_render_server_pass_with_other_pipelines_is_refused() {
    let Some((_, want)) = prediction() else { return println!("SKIP: no prediction file") };
    let Some(got) = play("ios-refuse.ops") else { return };
    assert_eq!(got.err().map(|e| vec![e]), Some(want));
}

/// Gap (c): the run1 draw 13 job against the one iOS-layout base that ran (pm4, read at test time from
/// $PVRSP/ios3pm/pm4, never in git). The base itself: ios_pass with pm4's arguments changes 0 words of it.
/// Draw 13 (780x1740): `layout` refuses the size; its blocks built with the base's places/inputs/ISPA at
/// 780x1740 and fake programs are assembled and read back word for word, or refused at a block outside the base.
#[test]
fn ios_draw13_job_words_against_ios_pass_and_pm4() {
    use smelt_cmd::passes::{ios_pass, IosDraw};
    use smelt_platform::iosgpu::IosBase;
    let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
    let Ok(base) = IosBase::load_pm4(&PathBuf::from(sp).join("ios3pm/pm4")) else { return println!("SKIP: no pm4 input") };
    let (pl, inp, ispa) = (base.places, base.inputs().unwrap(), base.ispa().unwrap());
    let rd = |va, n| { let (i, at) = base.snap.find(va, n).unwrap(); base.snap.bufs[i].words[at..at + n].to_vec() };
    let fw = 0xe0_0024_9634;
    let d = IosDraw { ispa_va: ispa[0].0, ispa: ispa[0].1, blend: true, programs: vec![(fw, rd(fw, 1))] };
    let pm4 = ios_pass(32, 32, true, Some(0x80_003b_8000), 0xff40_0000, &[d], &pl, &inp).unwrap();
    let (_, n, changed) = base.assemble(&pm4).unwrap();
    assert_eq!(changed, 0, "ios_pass with pm4's arguments must reproduce the pm4 base");
    println!("pm4 base: {} blocks, {n} words, 0 changed", pm4.len());

    let Some(job) = play_job("ios-accept.ops") else { return };
    let job = job.unwrap_or_else(|e| panic!("refused: {e:?}"));
    let why = base.layout(&job).unwrap_err();
    assert!(why.contains("780x1740"), "{why}");
    assert!(base.data_refusal(&job).is_some());
    let fake = vec![0xdead_0000u32, 0xdead_0001];
    let d = IosDraw { ispa_va: ispa[0].0, ispa: ispa[0].1, blend: true, programs: vec![(fw, fake.clone())] };
    let (w, h) = (job.target.width as u32, job.target.height as u32);
    let blocks = ios_pass(w, h, true, None, 0, &[d], &pl, &inp).unwrap();
    match base.assemble(&blocks) {
        Ok((snap, n, changed)) => {
            for b in &blocks {
                let (i, at) = snap.find(b.va, b.words.len()).unwrap();
                assert_eq!(snap.bufs[i].words[at..at + b.words.len()], b.words[..], "{} at {:#x}", b.name, b.va);
            }
            println!("draw 13 at {w}x{h}: {} blocks, {n} words written, {changed} changed vs pm4", blocks.len());
        }
        Err(e) => println!("draw 13 at {w}x{h}: assembly refused: {e}"),
    }
}

/// The same fixture as the hook's encoder would record it (`offload::PassRecord`), built from the ops
/// directly: the stand-in for reims' render encoder, which does not run offline (no Metal toolchain here).
fn record(name: &str) -> Option<(PassRecord, [u8; 32])> {
    let text = std::fs::read_to_string(dir().join(name)).ok()?;
    let id = |k: &str| obj(0x1000 + n(k));
    let mut rec = PassRecord::default();
    let mut lib = None;
    let mut samplers = std::collections::HashMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f[0] {
            "library" => lib = Some(smelt_platform::translate::library_hash(&std::fs::read(f[1]).unwrap())),
            "buffer" => {
                let path = PathBuf::from(f[2]);
                rec.buffers.insert(id(f[1]), RecBuffer::new(n(f[3]), move || std::fs::read(&path).ok()));
            }
            "texture" => {
                rec.textures.insert(id(f[1]), texture(n(f[2]), n(f[3]), n(f[4]), n(f[5])));
            }
            "sampler" => {
                samplers.insert(f[1].to_owned(), [n(f[2]), n(f[3]), n(f[4])]);
            }
            "pipeline" => {
                let fnr = |name: &str, c: &str| Arc::new(RecFn { library_hash: lib, name: name.into(), constants: consts(c) });
                let (lay, att) = f[6].split_once(';').unwrap();
                let num = |s: &str| s.split(':').map(n).collect::<Vec<u64>>();
                let (mut colors, mut blends) = (Vec::new(), Vec::new());
                for c in f[7].split(',') {
                    let x = num(c);
                    if x[2] != 0 {
                        blends.push((x[0], [x[3], x[4], x[5], x[6], x[7], x[8], x[9]]));
                    }
                    colors.push((x[0], x[1]));
                }
                rec.pipelines.insert(id(f[1]), Arc::new(RecPipeline {
                    vertex: fnr(f[2], f[3]),
                    fragment: Some(fnr(f[4], f[5])),
                    colors,
                    blends,
                    vertex_layout: Some((lay.split(',').map(|l| { let x = num(l); (x[0], x[1]) }).collect(),
                        att.split(',').map(|a| { let x = num(a); (x[0], x[1], x[2], x[3]) }).collect())),
                    raster_sample_count: 1,
                    depth_pixel_format: 0,
                    stencil_pixel_format: 0,
                    #[cfg(feature = "ui")] write_masks: vec![], #[cfg(feature = "ui")] steps: vec![], #[cfg(feature = "ui")] push: None,
                }));
            }
            "pass" => {
                for a in &f[3..] {
                    let x: Vec<&str> = a.split(':').collect();
                    rec.colors.push(RecAttachment { index: n(x[0]), texture: id(x[1]), load: n(x[2]), store: n(x[3]), clear: [0f64; 4].map(f64::to_bits) });
                }
            }
            "op" => rec.cmds.push(match f[1] {
                "pipeline" => RecCmd::Pipeline(Some(id(f[2]))),
                "vb" => RecCmd::VertexBuffer { buffer: id(f[2]), offset: n(f[3]), index: n(f[4]) },
                "fb" => RecCmd::FragmentBuffer { buffer: id(f[2]), offset: n(f[3]), index: n(f[4]) },
                "tex" => RecCmd::FragmentTexture { texture: Some(id(f[2])), index: n(f[3]) },
                "smp" => RecCmd::FragmentSampler { filters: Some(samplers[f[2]]), index: n(f[3]), #[cfg(feature = "ui")] sampler: None },
                "viewport" => RecCmd::Viewport(std::array::from_fn(|k| f[2 + k].parse::<f64>().unwrap().to_bits())),
                "scissor" => RecCmd::Scissor([n(f[2]), n(f[3]), n(f[4]), n(f[5])]),
                "drawidx" => RecCmd::DrawIndexed { primitive: n(f[2]), count: n(f[3]), index_type: n(f[4]), buffer: id(f[5]), offset: n(f[6]) },
                "vbo" => RecCmd::VertexBufferOffset { offset: n(f[2]), index: n(f[3]) },
                "fbo" => RecCmd::FragmentBufferOffset { offset: n(f[2]), index: n(f[3]) },
                "draw" => RecCmd::Draw { primitive: n(f[2]), start: n(f[3]), count: n(f[4]) },
                "drawi" => RecCmd::DrawInstanced { primitive: n(f[2]), start: n(f[3]), count: n(f[4]), instances: n(f[5]) },
                "drawidxi" => RecCmd::DrawIndexedInstanced { primitive: n(f[2]), count: n(f[3]), index_type: n(f[4]), buffer: id(f[5]), offset: n(f[6]), instances: n(f[7]) },
                "ds" => RecCmd::DepthStencil { disabled: f[2] == "off" },
                other => panic!("op {other}"),
            }),
            other => panic!("fixture line {other}"),
        }
    }
    Some((rec, lib.expect("a library line")))
}

/// Gap (a): the hook's record, through the bridge, plans exactly as core's decoder's list does.
fn bridged_equals_decoded(name: &str) {
    let Some((list, table)) = decode(name) else { return };
    let (rec, lib) = record(name).unwrap();
    let _ = lib;
    let bridged = smelt_platform::bridge::command_list(&rec).unwrap_or_else(|r| panic!("bridge refused: {r:?}"));
    // Object ids are each platform's own (PvrPlatform's nodes, the encoder's core ids): equal up to renaming.
    assert_eq!(renamed(&format!("{:?}", bridged.cmds)), renamed(&format!("{:?}", list.cmds)), "the same commands");
    let (b, d) = (plan_ios(&bridged, &table), plan_ios(&list, &table));
    assert_eq!(b.is_ok(), d.is_ok());
    assert_eq!(renamed(&format!("{b:?}")), renamed(&format!("{d:?}")));
}

/// `text` with each `ObjId(n)` named by its order of first appearance.
fn renamed(text: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("ObjId(") {
        let (head, tail) = rest.split_at(i + 6);
        let end = tail.find(')').unwrap();
        let k = seen.iter().position(|s| s == &tail[..end]).unwrap_or_else(|| { seen.push(tail[..end].to_owned()); seen.len() - 1 });
        out.push_str(head);
        out.push_str(&format!("#{k}"));
        rest = &tail[end..];
    }
    out + rest
}

#[test]
fn the_bridged_record_plans_as_the_decoded_list() {
    bridged_equals_decoded("ios-accept.ops");
    bridged_equals_decoded("ios-refuse.ops");
}

/// count2's forms of the same pass: each rebind of the buffer already at an index as the
/// offset-only setter, each indexed draw as its instanceCount:1 form, and the disabled
/// depth-stencil state first. The bridge gives the very same list.
#[test]
fn count2_forms_bridge_as_the_run1_record() {
    for name in ["ios-accept.ops", "ios-refuse.ops"] {
        let Some((rec, _)) = record(name) else {
            println!("SKIP: no private fixture {name}");
            continue;
        };
        let mut alt = PassRecord { cmds: vec![RecCmd::DepthStencil { disabled: true }], ..rec.clone() };
        let (mut vb, mut fb) = (std::collections::HashMap::new(), std::collections::HashMap::new());
        let mut offsets = 0;
        for c in &rec.cmds {
            alt.cmds.push(match c.clone() {
                RecCmd::VertexBuffer { buffer, offset, index } if vb.insert(index, buffer) == Some(buffer) => {
                    offsets += 1;
                    RecCmd::VertexBufferOffset { offset, index }
                }
                RecCmd::FragmentBuffer { buffer, offset, index } if fb.insert(index, buffer) == Some(buffer) => {
                    offsets += 1;
                    RecCmd::FragmentBufferOffset { offset, index }
                }
                RecCmd::DrawIndexed { primitive, count, index_type, buffer, offset } => {
                    RecCmd::DrawIndexedInstanced { primitive, count, index_type, buffer, offset, instances: 1 }
                }
                other => other,
            });
        }
        println!("{name}: {offsets} offset-only setters");
        let a = smelt_platform::bridge::command_list(&rec).unwrap();
        let b = smelt_platform::bridge::command_list(&alt).unwrap();
        assert_eq!(format!("{:?}", a.cmds), format!("{:?}", b.cmds), "{name}");
        assert_eq!(smelt_platform::bridge::draws(&rec), smelt_platform::bridge::draws(&alt));
    }
}

/// The count2 commands on a record made here (no fixture): what each bridges to, and each refusal's class.
#[test]
fn bridge_count2_commands() {
    use smelt_platform::bridge::command_list;
    use smelt_platform::cmd::Cmd;
    use reims_vgpu_vulkan::core::platform::ObjId;
    let base = || {
        let mut rec = PassRecord::default();
        rec.colors.push(RecAttachment { index: 0, texture: 7, load: 2, store: 1, clear: [0f64; 4].map(f64::to_bits) });
        rec.textures.insert(7, texture(80, 4, 4, 4));
        rec.buffers.insert(9, RecBuffer::new(64, || Some(vec![0u8; 64])));
        rec.buffers.insert(10, RecBuffer::new(64, || Some(vec![0u8; 64])));
        rec
    };
    let with = |cmds: Vec<RecCmd>| PassRecord { cmds, ..base() };
    let body = |r: &PassRecord| {
        let l = command_list(r).unwrap();
        l.cmds[1..l.cmds.len() - 1].to_vec()
    };
    let class = |r: &PassRecord| command_list(r).unwrap_err().class;

    let r = with(vec![
        RecCmd::VertexBuffer { buffer: 9, offset: 0, index: 1 },
        RecCmd::FragmentBuffer { buffer: 10, offset: 4, index: 0 },
        RecCmd::VertexBufferOffset { offset: 32, index: 1 },
        RecCmd::FragmentBufferOffset { offset: 16, index: 0 },
        RecCmd::DepthStencil { disabled: true },
        RecCmd::DrawInstanced { primitive: 3, start: 0, count: 6, instances: 1 },
        RecCmd::DrawIndexedInstanced { primitive: 3, count: 3, index_type: 0, buffer: 9, offset: 0, instances: 1 },
    ]);
    assert_eq!(body(&r), vec![
        Cmd::SetVertexBuffer { buffer: ObjId(9), offset: 0, index: 1 },
        Cmd::SetFragmentBuffer { buffer: ObjId(10), offset: 4, index: 0 },
        Cmd::SetVertexBuffer { buffer: ObjId(9), offset: 32, index: 1 },
        Cmd::SetFragmentBuffer { buffer: ObjId(10), offset: 16, index: 0 },
        Cmd::Draw { primitive: 3, start: 0, count: 6 },
        Cmd::DrawIndexed { primitive: 3, count: 3, index_type: 0, buffer: ObjId(9), offset: 0 },
    ]);
    assert_eq!(smelt_platform::bridge::draws(&r), 2);
    // The same as the plain forms.
    let plain = with(vec![
        RecCmd::VertexBuffer { buffer: 9, offset: 0, index: 1 },
        RecCmd::FragmentBuffer { buffer: 10, offset: 4, index: 0 },
        RecCmd::VertexBuffer { buffer: 9, offset: 32, index: 1 },
        RecCmd::FragmentBuffer { buffer: 10, offset: 16, index: 0 },
        RecCmd::Draw { primitive: 3, start: 0, count: 6 },
        RecCmd::DrawIndexed { primitive: 3, count: 3, index_type: 0, buffer: 9, offset: 0 },
    ]);
    assert_eq!(body(&r), body(&plain));

    // An offset at an index with nothing bound (another stage's binding does not count).
    assert_eq!(class(&with(vec![RecCmd::VertexBufferOffset { offset: 0, index: 0 }])), "bridge-buffer-offset");
    assert_eq!(class(&with(vec![
        RecCmd::VertexBuffer { buffer: 9, offset: 0, index: 0 },
        RecCmd::FragmentBufferOffset { offset: 0, index: 0 },
    ])), "bridge-buffer-offset");
    // Without a depth or stencil attachment the state does nothing (70def6e).
    assert!(body(&with(vec![RecCmd::DepthStencil { disabled: false }])).is_empty());
    assert_eq!(class(&with(vec![RecCmd::DrawInstanced { primitive: 3, start: 0, count: 3, instances: 2 }])), "bridge-instances");
    assert_eq!(class(&with(vec![
        RecCmd::DrawIndexedInstanced { primitive: 3, count: 3, index_type: 0, buffer: 9, offset: 0, instances: 0 },
    ])), "bridge-instances");
    // A triangle strip passes (translate draws it as an indexed list); not triangles: refused by value.
    assert!(command_list(&with(vec![RecCmd::DrawInstanced { primitive: 4, start: 0, count: 3, instances: 1 }])).is_ok());
    assert_eq!(class(&with(vec![RecCmd::DrawInstanced { primitive: 1, start: 0, count: 3, instances: 1 }])), "bridge-command:value");
}

/// Target ownership (src/target_owner.rs) on the run1 record and its count2 forms: the accepted and the
/// refused pass into the same target make one chain, so a frame with both goes vendor as a whole.
#[test]
fn target_owner_on_run1_and_count2_passes() {
    use smelt_platform::target_owner::{FrameOwner, LearnedOwner, PassInfo, Route};
    let mut infos = Vec::new();
    for name in ["ios-accept.ops", "ios-refuse.ops"] {
        let (Some((rec, _)), Some((list, table))) = (record(name), decode(name)) else {
            println!("SKIP: no private fixture {name}");
            return;
        };
        let ok = plan_ios(&list, &table).is_ok();
        // count2's form of the same pass bridges to the same list, so it owns the same way.
        let b = smelt_platform::bridge::command_list(&rec).map(|l| plan_ios(&l, &table).is_ok()).unwrap_or(false);
        assert_eq!(ok, b, "{name}");
        infos.push(PassInfo::from_record(&rec, ok));
    }
    let (acc, refd) = (infos[0].clone(), infos[1].clone());
    assert!(acc.accepted && !refd.accepted);
    let mut f = FrameOwner::default();
    f.push(acc.clone());
    assert_eq!(f.present(), [Route::Smelt]);
    f.push(acc.clone());
    f.push(refd.clone());
    let shared = acc.targets.iter().any(|t| refd.targets.contains(t));
    assert_eq!(f.present(), if shared { vec![Route::Vendor; 2] } else { vec![Route::Smelt, Route::Vendor] });
    let mut o = LearnedOwner::new(2);
    for _ in 0..2 {
        assert_eq!(o.route(&acc), Route::Vendor);
        o.present();
    }
    assert_eq!(o.route(&acc), Route::Smelt);
    let r = o.route(&refd);
    assert_eq!(r, if shared { Route::VendorAfterFlush } else { Route::Vendor });
}

/// capfmt81 (2026-12-18): c0 BGRA8_sRGB (81) alone, clear, stored is buildable; with more attachments, load or
/// DontCare it is refused by name (MSAA + resolve: Precheck "samples").
#[test]
fn ios_capfmt81_c0_srgb_alone() {
    use smelt_platform::pvrexec::{ios_buildable, IosAttachment, IosJob, BGRA8_SRGB};
    let job = |load, more: Vec<IosAttachment>| IosJob {
        target: IosAttachment { index: 0, format: BGRA8_SRGB, width: 32, height: 32, load, store: 1 },
        more, draws: vec![], build: String::new(), clear_abgr: Some(0) };
    assert!(ios_buildable(&job(2, vec![])).is_ok());
    for (load, more) in [(1, vec![]), (0, vec![]), (2, vec![IosAttachment { index: 1, format: 115, width: 32, height: 32, load: 2, store: 0 }])] {
        let e = format!("{:?}", ios_buildable(&job(load, more)).unwrap_err());
        assert!(e.contains("format 81"), "{e}");
    }
}
