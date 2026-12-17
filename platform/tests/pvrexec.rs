//! `PvrExecutor` on the recording transport: a metaltri-like pass (32x32 linear BGRA8, clear, one centred
//! triangle, a uniform colour from a fragment buffer) committed through the platform API must send the packets of
//! smelt-cmd's proven `draw --linear --bgra8` (same command bytes for the contexts, TA and 3D), with only the
//! expected differences for the wrapped target; refusals send nothing; the clean-up order and the hang rules hold.
//!
//! The runs need tri.cmd and tri_va.bin in $SMELT_TRI_DATA (vendor data, never in the repository); they are
//! skipped without it. Refusals need no data.

#[allow(dead_code, unused_imports, clippy::all)]
mod draw {
    include!("../../smelt/smelt-cmd/examples/draw.rs");
}

use reims_vgpu_vulkan::core::platform::HostRange;
use reims_vgpu_vulkan::core::platform::{Platform, command::*, compute::*, descriptor::*, device::*, render::*, resource::*, types::*, values::*};
use reims_vgpu_vulkan::core::raise::OnFault;
use smelt_kmd::abi::{self, Call, DrmVersion, InRender, InRenderCtx};
use smelt_kmd::transport::Errno;
use smelt_kmd::{Packet, Recorder, Transport};
use smelt_platform::cmd::library_hash;
use smelt_platform::objects::FnRef;
use smelt_platform::{ExecError, HostRegion, KnownPair, KnownShaders, PvrExecutor, PvrPlatform};
use std::mem::offset_of;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const ON: OnFault = OnFault::Return;
const BGRA8: u64 = 80;
const RGBA8: u64 = 70;
const LIB: &[u8] = b"metaltri-like library (placeholder AIR)";
const COLOUR: [f32; 4] = [1.0, 0.5, 0.25, 1.0];
/// ABGR of COLOUR, unorm8.
const COLOUR_ABGR: u32 = 0xff40_80ff;
/// Desc::CLEAR_WORD 0xff400000 as a Metal clear colour.
const CLEAR: [f64; 4] = [0.0, 0.0, 64.0 / 255.0, 1.0];
/// The centred triangle (Draw::BASE_CORNERS) in Metal NDC (y up).
const TRI: [f32; 6] = [-0.5, -0.5, 0.5, -0.5, 0.0, 0.5];

#[derive(Default)]
struct Log {
    packets: Vec<Packet>,
    /// Command bytes behind 130.13 (ctxF, ctxG) and 130.10 (TA, 3D).
    cmds: Vec<(String, Vec<u8>)>,
}

/// A Recorder whose packets land in an `Arc<Mutex>` (the executor opens its transport itself).
struct Shared {
    inner: Recorder,
    log: Arc<Mutex<Log>>,
    poll_delay_ms: u64,
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
/// # Safety: `p` points at `n` readable bytes (the caller's command, alive during the bridge call).
unsafe fn copy(p: u64, n: u32) -> Vec<u8> {
    if p == 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(p as *const u8, n as usize).to_vec() }
}

impl Transport for Shared {
    fn drm_version(&self, v: &mut DrmVersion) -> Result<(), Errno> {
        self.inner.drm_version(v)
    }
    fn bridge(&self, call: &Call, input: &[u8], output: &mut [u8]) -> Result<(), Errno> {
        let mut l = self.log.lock().unwrap();
        // SAFETY: the pointers in these inputs point at the caller's command bytes, alive during the call.
        unsafe {
            match (call.group, call.func) {
                (130, 13) => {
                    l.cmds.push(("ctxF".into(), copy(u64_at(input, offset_of!(InRenderCtx, frag)), u32_at(input, offset_of!(InRenderCtx, frag_size)))));
                    l.cmds.push(("ctxG".into(), copy(u64_at(input, offset_of!(InRenderCtx, geom)), u32_at(input, offset_of!(InRenderCtx, geom_size)))));
                }
                (130, 10) => {
                    l.cmds.push(("TA".into(), copy(u64_at(input, offset_of!(InRender, cmd_ta)), u32_at(input, offset_of!(InRender, size_ta)))));
                    l.cmds.push(("3D".into(), copy(u64_at(input, offset_of!(InRender, cmd_3d)), u32_at(input, offset_of!(InRender, size_3d)))));
                }
                _ => {}
            }
        }
        let r = self.inner.bridge(call, input, output);
        l.packets.push(self.inner.packets.borrow().last().cloned().unwrap());
        r
    }
    fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, Errno> {
        self.inner.map(pmr, size)
    }
    unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
        unsafe { self.inner.unmap(ptr, size) }
    }
    fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, Errno> {
        self.inner.open_timeline(name)
    }
    fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, Errno> {
        std::thread::sleep(std::time::Duration::from_millis(self.poll_delay_ms));
        self.inner.poll(fd, timeout_ms)
    }
    fn close(&self, fd: i32) {
        self.inner.close(fd)
    }
}

fn data_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("SMELT_TRI_DATA")?);
    (d.join("tri.cmd").is_file() && d.join("tri_va.bin").is_file()).then_some(d)
}

/// A page-aligned block standing in for the memfd target (no GPU here: only the recorder sees its address).
fn region(len: usize, fill: u32) -> HostRegion {
    let l = std::alloc::Layout::from_size_align(len, 4096).unwrap();
    // SAFETY: nonzero size.
    let p = unsafe { std::alloc::alloc_zeroed(l) };
    assert!(!p.is_null());
    for i in 0..len / 4 {
        // SAFETY: inside the block.
        unsafe { (p as *mut u32).add(i).write(fill) };
    }
    let addr = p as usize;
    // SAFETY: our own block, freed only by the release closure.
    unsafe { HostRegion::new(p, len, Some(Box::new(move || std::alloc::dealloc(addr as *mut u8, l)))) }
}

struct Rig {
    exec: Arc<PvrExecutor>,
    log: Arc<Mutex<Log>>,
    connects: Arc<AtomicUsize>,
}

fn rig(dir: PathBuf, signal: bool, poll_delay_ms: u64, region_len: usize) -> Rig {
    let log = Arc::new(Mutex::new(Log::default()));
    let connects = Arc::new(AtomicUsize::new(0));
    let (l2, c2) = (log.clone(), connects.clone());
    let factory = Box::new(move || {
        c2.fetch_add(1, Ordering::SeqCst);
        let inner = if signal { Recorder::new(false) } else { Recorder::new(false).unsignalled() };
        Ok(Box::new(Shared { inner, log: l2.clone(), poll_delay_ms }) as Box<dyn Transport>)
    });
    let h = library_hash(LIB);
    let pair = KnownPair {
        vertex: FnRef { library_hash: h, function: "v0".into() },
        fragment: FnRef { library_hash: h, function: "f0".into() },
        positions_index: 0,
        positions_offset: 0,
        positions_stride: 8,
        colour_index: 0,
    };
    let exec = Arc::new(PvrExecutor::new(factory, dir, KnownShaders(vec![pair]), region(region_len, 0x1122_3344)));
    Rig { exec, log, connects }
}

/// What a pass looks like (defaults: the metaltri-like case).
#[derive(Clone)]
struct Pass {
    side: u64,
    format: u64,
    load: u64,
    positions: Vec<f32>,
    draws: Vec<(u64, u64, u64)>,
    vertex_fn: &'static str,
    viewport: Option<[f64; 6]>,
    compute_too: bool,
}

impl Default for Pass {
    fn default() -> Self {
        Pass { side: 32, format: BGRA8, load: 2, positions: TRI.to_vec(), draws: vec![(3, 0, 3)], vertex_fn: "v0", viewport: None, compute_too: false }
    }
}

type Dev = <PvrPlatform as Platform>::Device;

fn buffer(dev: &Dev, bytes: &[u8]) -> <PvrPlatform as Platform>::Buffer {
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

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Records `pass` through the platform API, commits it, and returns the status, the error and the target's bytes.
fn commit(exec: Arc<PvrExecutor>, pass: &Pass) -> (CommandBufferStatus, Option<NsErrorText>, Vec<u8>) {
    let p = PvrPlatform::new(exec);
    let dev = p.open_device(PvrPlatform::REGISTRY_ID).unwrap();
    let lib = dev.new_library(LIB).unwrap().unwrap().unwrap();
    let v = lib.new_function_with_constants(ON, pass.vertex_fn, &[]).unwrap().unwrap();
    let f = lib.new_function_with_constants(ON, "f0", &[]).unwrap().unwrap();
    let desc = FullRenderPipelineDesc::<PvrPlatform> {
        colors: vec![(0, ColorAttachmentDesc { pixel_format: pass.format, ..Default::default() })],
        ..FullRenderPipelineDesc::new(&v, Some(&f))
    };
    let pipe = dev.new_render_pipeline_state_full(&desc).unwrap().unwrap();
    let td = TextureDesc { usage: 5, resource_options: Some(0x20), ..smelt_platform::caps::tex2d(pass.format, pass.side, pass.side) };
    let tex = dev.new_texture(ON, &p.texture_descriptor(&td)).unwrap().unwrap();
    let vb = buffer(&dev, &f32_bytes(&pass.positions));
    let ub = buffer(&dev, &f32_bytes(&COLOUR));
    let q = dev.new_command_queue().unwrap();
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let rp = p.new_render_pass_descriptor();
    rp.set_color_attachment(ON, 0, &ColorAttachmentSet {
        texture: Some(Some(&tex)),
        load_action: Some(pass.load),
        store_action: Some(1),
        clear_color: Some(ClearColor { red: CLEAR[0], green: CLEAR[1], blue: CLEAR[2], alpha: CLEAR[3] }),
        ..Default::default()
    }).unwrap();
    let re = cb.render_encoder(ON, &rp).unwrap().unwrap();
    let mut cmds = vec![
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(&pipe) },
        RenderCmd::SetVertexBuffer { buffer: Some(&vb), offset: 0, index: 0 },
        RenderCmd::SetFragmentBuffer { buffer: Some(&ub), offset: 0, index: 0 },
    ];
    if let Some(vp) = pass.viewport {
        cmds.push(RenderCmd::SetViewport { viewport: MtlViewport { origin_x: vp[0], origin_y: vp[1], width: vp[2], height: vp[3], znear: vp[4], zfar: vp[5] } });
    }
    for &(primitive_type, vertex_start, vertex_count) in &pass.draws {
        cmds.push(RenderCmd::DrawPrimitives { primitive_type, vertex_start, vertex_count });
    }
    cmds.push(RenderCmd::EndEncoding);
    for c in cmds {
        assert!(re.encode(ON, c).unwrap().recorded());
    }
    if pass.compute_too {
        let k = lib.new_function_with_constants(ON, "k", &[]).unwrap().unwrap();
        let cp = dev.new_compute_pipeline_state_full(&FullComputePipelineDesc::new(&k)).unwrap().unwrap();
        let ce = cb.compute_encoder_for_pass(&ComputePassDesc { dispatch_type: None }).unwrap().unwrap();
        for c in [
            ComputeCmd::SetComputePipelineState { state: Some(&cp) },
            ComputeCmd::DispatchThreads {
                threads_per_grid: MtlSize { width: 64, height: 1, depth: 1 },
                threads_per_threadgroup: MtlSize { width: 64, height: 1, depth: 1 },
            },
            ComputeCmd::EndEncoding,
        ] {
            assert!(ce.encode(ON, c).unwrap().recorded());
        }
    }
    cb.commit(ON).unwrap();
    cb.wait_until_completed(ON).unwrap();
    let n = (pass.side * pass.side * 4) as usize;
    let mut px = vec![0u8; n];
    use reims_vgpu::ApiPlatform;
    p.read_pixels(&tex, &mut px, (pass.side * 4) as usize);
    (cb.status(), cb.error(), px)
}

fn name(e: &Option<NsErrorText>) -> String {
    e.as_ref().map(|e| e.description.split(':').next().unwrap_or("").to_string()).unwrap_or_default()
}

fn find(p: &[Packet], g: u32, f: u32) -> Vec<usize> {
    p.iter().enumerate().filter(|(_, k)| (k.group, k.func) == (g, f)).map(|(i, _)| i).collect()
}

fn cache_op(k: &Packet) -> u32 {
    u32_at(&k.input, 32)
}

#[test]
fn metaltri_pass_matches_the_draw_path() {
    let Some(dir) = data_dir() else {
        eprintln!("SKIP: set SMELT_TRI_DATA to the folder with tri.cmd and tri_va.bin (vendor data, not in the repo)");
        return;
    };
    let r = rig(dir.clone(), true, 0, 0x2000);
    let (status, err, px) = commit(r.exec.clone(), &Pass::default());
    assert_eq!(status, CommandBufferStatus::COMPLETED, "{err:?}");
    assert!(err.is_none());
    // No GPU behind the recorder: the target keeps the region's fill, and the texture got exactly those bytes.
    assert!(px.chunks(4).all(|c| u32::from_le_bytes(c.try_into().unwrap()) == 0x1122_3344));
    let runs = r.exec.runs();
    let d = runs[0].desc.clone().unwrap();
    assert_eq!(d.draws[0].colour, COLOUR_ABGR);
    assert_eq!(d.clear, 0xff40_0000);
    assert_eq!(d.draws[0].corners, smelt_cmd::Draw::BASE_CORNERS);

    // The proven path: draw --linear --bgra8 with the same colour, on the same kind of transport.
    let dlog = Arc::new(Mutex::new(Log::default()));
    let t = Box::new(Shared { inner: Recorder::new(false), log: dlog.clone(), poll_delay_ms: 0 });
    let o = draw::Opts { linear: true, bgra8: true, colour: COLOUR_ABGR, ..Default::default() };
    draw::run(t, &dir, &o).expect("draw");

    let (mine, theirs) = (r.log.lock().unwrap(), dlog.lock().unwrap());
    assert_eq!(mine.cmds, theirs.cmds, "ctxF, ctxG, TA and 3D command bytes");
    let image = d.layout.image;
    let maps_image = |k: &Packet| (k.group, k.func) == (6, 16) && u64_at(&k.input, 0) == image;
    let kick = |p: &[Packet]| find(p, 130, 10)[0];
    let (km, kt) = (kick(&mine.packets), kick(&theirs.packets));
    // Up to the kick: draw's 6.8 of the image becomes our 22.0; the image's 6.16 differs only in its flags; we add a
    // 13.1 clean. Everything else is equal (pointers and handles masked).
    let strip = |p: &[Packet], end: usize, ours: bool| -> Vec<(u32, u32, Vec<u8>)> {
        let mut v = Vec::new();
        for (i, k) in p[..=end].iter().enumerate() {
            let image_pmr = p.get(i + 1).is_some_and(maps_image) && (k.group, k.func) == if ours { (22, 0) } else { (6, 8) };
            if image_pmr || (ours && (k.group, k.func) == (13, 1)) {
                continue;
            }
            let mut b = abi::mask_packet(k.group, k.func, &k.input, true);
            if maps_image(k) {
                b[8..16].fill(0); // mapping flags: 0x1833 (wrap) vs 0x33 (draw's linear image)
            }
            v.push((k.group, k.func, b));
        }
        v
    };
    let (a, b) = (strip(&mine.packets, km, true), strip(&theirs.packets, kt, false));
    assert_eq!(a.len(), b.len(), "packets up to the kick");
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x, y, "packet #{i} differs");
    }
    assert_eq!(find(&mine.packets[..km], 22, 0).len(), 1, "one wrap");
    assert_eq!(find(&mine.packets[..km], 6, 8).len(), find(&theirs.packets[..kt], 6, 8).len() - 1, "no RAM PMR for the image");
    println!("equal up to the kick: {} packets; ours {} in all, draw {} (its 137.4 copy included)", a.len(), mine.packets.len(), theirs.packets.len());
}

#[test]
fn cleanup_order_and_cache_ops() {
    let Some(dir) = data_dir() else {
        eprintln!("SKIP: no SMELT_TRI_DATA");
        return;
    };
    let r = rig(dir, true, 0, 0x1000);
    let (status, err, _) = commit(r.exec.clone(), &Pass::default());
    assert_eq!(status, CommandBufferStatus::COMPLETED, "{err:?}");
    let l = r.log.lock().unwrap();
    let p = &l.packets;
    let kick = find(p, 130, 10);
    let ops: Vec<(usize, u32)> = find(p, 13, 1).into_iter().map(|i| (i, cache_op(&p[i]))).collect();
    assert_eq!(kick.len(), 1);
    assert_eq!(ops.len(), 2, "one clean, one invalidate");
    assert!(ops[0].0 < kick[0] && ops[0].1 == 1, "13.1 op 1 before the kick");
    let first_free = p.iter().position(|k| (k.group, k.func) == (6, 17)).unwrap();
    assert!(ops[1].0 > kick[0] && ops[1].1 == 2 && ops[1].0 < first_free, "13.1 op 2 after the fences, before any unreserve");
    // The wrap is unreserved and unreferenced; the context goes after every buffer; DISCONNECT is last.
    assert_eq!(find(p, 6, 17).len(), find(p, 6, 16).len(), "every map unreserved");
    let ctx_destroy = find(p, 6, 10)[0];
    assert!(find(p, 6, 17).iter().all(|&i| i < ctx_destroy));
    assert_eq!((p.last().unwrap().group, p.last().unwrap().func), (1, 1), "DISCONNECT last");
    assert!(find(p, 137, 4).is_empty(), "no TDM copy");
}

#[test]
fn unsignalled_fence_is_a_hang_and_frees_nothing() {
    let Some(dir) = data_dir() else {
        eprintln!("SKIP: no SMELT_TRI_DATA");
        return;
    };
    let r = rig(dir, false, 0, 0x1000);
    let (status, err, _) = commit(r.exec.clone(), &Pass::default());
    assert_eq!(status, CommandBufferStatus::ERROR);
    assert_eq!(name(&err), "Hang");
    assert!(err.unwrap().description.contains("timed_out: true"));
    let after_kick = {
        let l = r.log.lock().unwrap();
        let k = find(&l.packets, 130, 10)[0];
        l.packets[k + 1..].iter().map(|p| (p.group, p.func)).collect::<Vec<_>>()
    };
    assert!(after_kick.is_empty(), "nothing after the kick (no invalidate, no destroy, no DISCONNECT): {after_kick:?}");
    assert!(r.exec.hung());
    // Every later submit is refused without a connection.
    let n = r.connects.load(Ordering::SeqCst);
    let (status, err, _) = commit(r.exec.clone(), &Pass::default());
    assert_eq!((status, name(&err).as_str()), (CommandBufferStatus::ERROR, "Hung"));
    assert_eq!(r.connects.load(Ordering::SeqCst), n);
}

#[test]
fn slow_fence_over_the_limit_is_a_hang() {
    let Some(dir) = data_dir() else {
        eprintln!("SKIP: no SMELT_TRI_DATA");
        return;
    };
    let r = rig(dir, true, 4, 0x1000); // two fences, 4 ms each: over 5 ms
    let (status, err, _) = commit(r.exec.clone(), &Pass::default());
    assert_eq!((status, name(&err).as_str()), (CommandBufferStatus::ERROR, "Hang"));
    assert!(err.unwrap().description.contains("timed_out: false"));
    let l = r.log.lock().unwrap();
    let k = find(&l.packets, 130, 10)[0];
    assert_eq!(l.packets.len(), k + 1, "nothing freed after the kick");
}

#[test]
fn refusals_are_named_and_send_nothing() {
    let dir = data_dir().unwrap_or_else(|| PathBuf::from("/nonexistent"));
    let two_bands: Vec<f32> = {
        // Two triangles in bands of the centred shape (what tri.vert draws for N = 2): accepted.
        let c = smelt_cmd::Draw::BASE_CORNERS;
        (0..2).flat_map(|t| c.iter().flat_map(move |[x, y]| [*x, -(((y + 1.0) * 0.5 + t as f32) / 2.0 * 2.0 - 1.0)])).collect()
    };
    let mut skewed = two_bands.clone();
    skewed[6] += 0.25; // triangle 1 moved right: not band 1 of triangle 0
    let cases: Vec<(&str, Pass)> = vec![
        ("NotOneRenderPass", Pass { compute_too: true, ..Default::default() }),
        ("LoadAction", Pass { load: 1, ..Default::default() }),
        ("DrawCount", Pass { draws: vec![(3, 0, 3), (3, 0, 3)], ..Default::default() }),
        ("Primitive", Pass { draws: vec![(3, 0, 4)], ..Default::default() }),
        ("Shader", Pass { vertex_fn: "v_unknown", ..Default::default() }),
        ("MissingData", Pass { positions: TRI[..4].to_vec(), ..Default::default() }),
        ("Geometry", Pass { positions: skewed, draws: vec![(3, 0, 6)], ..Default::default() }),
        ("Target", Pass { side: 64, ..Default::default() }), // linear 64x64 is not measured
        ("Translate", Pass { viewport: Some([0.0, 0.0, 16.0, 16.0, 0.0, 1.0]), ..Default::default() }),
        ("Region", Pass { side: 32, format: RGBA8, ..Default::default() }), // region below is too small
    ];
    for (want, pass) in cases {
        let small = want == "Region";
        let r = rig(dir.clone(), true, 0, if small { 0x800 } else { 0x1000 });
        let (status, err, _) = commit(r.exec.clone(), &pass);
        assert_eq!(status, CommandBufferStatus::ERROR, "{want}");
        assert_eq!(name(&err), want, "{err:?}");
        assert_eq!(r.connects.load(Ordering::SeqCst), 0, "{want}: no connection");
        assert!(r.log.lock().unwrap().packets.is_empty(), "{want}: no packet");
    }
    // Two banded triangles pass the plan (and run when the vendor data is there).
    let r = rig(dir.clone(), true, 0, 0x1000);
    let (status, err, _) = commit(r.exec.clone(), &Pass { positions: two_bands, draws: vec![(3, 0, 6)], ..Default::default() });
    if data_dir().is_some() {
        assert_eq!(status, CommandBufferStatus::COMPLETED, "{err:?}");
        assert_eq!(r.exec.runs()[0].desc.as_ref().unwrap().draws[0].vertices, 6);
    } else {
        assert_eq!(name(&err), "VendorData");
    }
}

#[test]
fn band_corners_rewinds_and_unsqueezes() {
    use smelt_platform::pvrexec::band_corners;
    let c = smelt_cmd::Draw::BASE_CORNERS;
    let flipped = [c[0], c[2], c[1]];
    assert_eq!(band_corners(&flipped).unwrap(), [c[0], c[1], c[2]]);
    assert!(matches!(band_corners(&[c[0], c[0], c[1]]), Err(ExecError::Geometry(_))));
    assert!(matches!(band_corners(&c[..2]), Err(ExecError::Geometry(_))));
}
