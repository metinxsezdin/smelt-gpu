// phone_tri: the platform API (PvrPlatform, the Metal objects core drives) draws one triangle through PvrExecutor
// into a MAP_SHARED memfd that the executor wraps (22.0) as the colour target; then the CPU checks every pixel of
// the memfd directly and of the texture's CPU copy (read_pixels).
//
//   phone_tri [--dry] [--dir DIR] [--rgba8] [--frag FILE ENTRY] [--size N | --width W --height H]
//
// DIR (default .) holds rawtri's 32x32 tri.cmd and tri_va.bin (vendor data, never in the repository). The pass:
// NxN (default 32) linear BGRA8 (RGBA8 with --rgba8), clear (0, 0, 0.25, 1), the centred triangle in Metal NDC,
// uniform (1, 0.5, 0.25, 1) in fragment buffer 0. The library is FILE (default DIR/frag.bc, our own bitcode of
// compiler/tests/frag/cc1_move.ll, `clang -c -emit-llvm -x ir`): its fragment function ENTRY (default cc1_move) is
// compiled by the executor; the vertex function name "tri_vertex" is mapped to the vendor's tri.vert.
//
// Hang rule (PHONE-RUNS "Changed rules"): the last fence later than 5 ms after the kick call returned, later than
// 20 ms counting the kick call, or none within 1 s, is a hang: the executor frees nothing. If the fences did signal,
// the picture is still judged (printed, RESULT line); then this program exits 4 without unmapping the memfd or
// closing the device; the kernel cleans up at process exit, as after rawtri. Exit: 0 PASS, 1 FAIL (wrong picture), 2 usage, 3 refused or kernel error, 4 hang.
// Run on the phone only with iOS shut down. Kernel driver 26.1.6967606 only.

use reims_vgpu::ApiPlatform;
use reims_vgpu_vulkan::core::platform::HostRange;
use reims_vgpu_vulkan::core::platform::{Platform, command::*, descriptor::*, device::*, render::*, resource::*, types::*, values::*};
use reims_vgpu_vulkan::core::raise::OnFault;
use smelt_kmd::Transport;
use smelt_platform::cmd::library_hash;
use smelt_platform::objects::FnRef;
use smelt_platform::{HostRegion, KnownShaders, KnownVertex, PvrExecutor, PvrPlatform};
use std::path::PathBuf;
use std::sync::Arc;

const ON: OnFault = OnFault::Return;
/// Sentinel bytes after the image (checked: nothing written there).
const TAIL: usize = 0x1_0000;
const SENTINEL: u32 = 0xdead_beef;
const TRI: [f32; 6] = [-0.5, -0.5, 0.5, -0.5, 0.0, 0.5];
const COLOUR: [f32; 4] = [1.0, 0.5, 0.25, 1.0];

/// A host mapping and what unmaps it.
type Mapping = Result<(*mut u8, Box<dyn FnOnce() + Send + Sync>), String>;

#[cfg(any(target_os = "linux", target_os = "android"))]
mod host {
    use std::ffi::{c_char, c_int, c_long, c_uint, c_void};
    unsafe extern "C" {
        fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
        fn ftruncate(fd: c_int, len: c_long) -> c_int;
        fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: c_long) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
        fn close(fd: c_int) -> c_int;
    }
    /// A MAP_SHARED view of a fresh memfd: (address, release).
    pub fn memfd(len: usize) -> super::Mapping {
        // SAFETY: plain system calls on our own fd and mapping.
        unsafe {
            let fd = memfd_create(c"phone_tri".as_ptr(), 1 /* MFD_CLOEXEC */);
            if fd < 0 || ftruncate(fd, len as c_long) != 0 {
                return Err("memfd_create/ftruncate failed".into());
            }
            let p = mmap(std::ptr::null_mut(), len, 3 /* RW */, 1 /* MAP_SHARED */, fd, 0);
            if p as isize == -1 {
                close(fd);
                return Err("mmap memfd failed".into());
            }
            let a = p as usize;
            Ok((p as *mut u8, Box::new(move || {
                munmap(a as *mut c_void, len);
                close(fd);
            })))
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod host {
    /// No memfd here (--dry on the Mac): an aligned heap block.
    pub fn memfd(len: usize) -> super::Mapping {
        let l = std::alloc::Layout::from_size_align(len, 4096).map_err(|e| e.to_string())?;
        // SAFETY: nonzero size.
        let p = unsafe { std::alloc::alloc_zeroed(l) };
        let a = p as usize;
        // SAFETY: freed once, with its layout.
        Ok((p, Box::new(move || unsafe { std::alloc::dealloc(a as *mut u8, l) })))
    }
}

fn transport(dry: bool) -> Result<Box<dyn Transport>, String> {
    if dry {
        return Ok(Box::new(smelt_kmd::Recorder::new(false)));
    }
    #[cfg(unix)]
    {
        smelt_kmd::transport::Ioctl::open().map(|t| Box::new(t) as Box<dyn Transport>).map_err(|e| format!("open renderD128 errno {e}"))
    }
    #[cfg(not(unix))]
    Err("only --dry works here".into())
}

fn buffer(dev: &<PvrPlatform as Platform>::Device, bytes: &[u8]) -> <PvrPlatform as Platform>::Buffer {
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
    .expect("buffer")
    .expect("buffer")
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut dry, mut dir, mut format) = (false, PathBuf::from("."), 80u64);
    let (mut frag, mut entry, mut wid, mut hei) = (None, "cc1_move".to_string(), 32u64, 32u64);
    let dim = |n: &String| n.parse::<u64>().ok().filter(|n| (1..=4096).contains(n));
    let mut save: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match (args[i].as_str(), args.get(i + 1)) {
            ("--dry", _) => dry = true,
            ("--save", Some(f)) => {
                // The texture's CPU copy as raw RGBA/BGRA rows (W*4 bytes each), for a picture on the Mac.
                save = Some(PathBuf::from(f));
                i += 1;
            }
            ("--rgba8", _) => format = 70,
            ("--dir", Some(d)) => {
                dir = PathBuf::from(d);
                i += 1;
            }
            ("--frag", Some(f)) if i + 2 < args.len() => {
                frag = Some(PathBuf::from(f));
                entry = args[i + 2].clone();
                i += 2;
            }
            ("--size", Some(n)) if dim(n).is_some() => {
                (wid, hei) = (dim(n).unwrap_or(32), dim(n).unwrap_or(32));
                i += 1;
            }
            ("--width", Some(n)) if dim(n).is_some() => {
                wid = dim(n).unwrap_or(32);
                i += 1;
            }
            ("--height", Some(n)) if dim(n).is_some() => {
                hei = dim(n).unwrap_or(32);
                i += 1;
            }
            _ => {
                eprintln!("usage: phone_tri [--dry] [--dir DIR] [--rgba8] [--frag FILE ENTRY] [--size N | --width W --height H] (1..4096)");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let image = ((wid * hei * 4) as usize + 0xfff) & !0xfff;
    let region_len = image + TAIL;
    let (ptr, release) = host::memfd(region_len).unwrap_or_else(|e| {
        eprintln!("STOP: {e}");
        std::process::exit(3);
    });
    for k in 0..region_len / 4 {
        // SAFETY: inside our mapping; nothing else uses it yet.
        unsafe { (ptr as *mut u32).add(k).write_volatile(SENTINEL) };
    }
    let lib_path = frag.unwrap_or_else(|| dir.join("frag.bc"));
    let lib_bytes = std::fs::read(&lib_path).unwrap_or_else(|e| {
        eprintln!("STOP: {}: {e}", lib_path.display());
        std::process::exit(3);
    });
    let pair = KnownVertex {
        vertex: FnRef { library_hash: library_hash(&lib_bytes), function: "tri_vertex".into(), constants: Vec::new() },
        positions_index: 0,
        positions_offset: 0,
        positions_stride: 8,
    };
    // SAFETY: our own memfd mapping, page aligned, released only by the executor's drop (never after a hang).
    let region = unsafe { HostRegion::new(ptr, region_len, Some(release)) };
    let exec = Arc::new(PvrExecutor::new(Box::new(move || transport(dry)), dir, KnownShaders(vec![pair]), region));
    println!("LIMITS fence wait {} ms, hang after {} us", exec.wait_ms, exec.hang_us);

    let p = PvrPlatform::new(exec.clone());
    let dev = p.open_device(PvrPlatform::REGISTRY_ID).expect("device");
    let lib = dev.new_library(&lib_bytes).expect("library").expect("library").expect("library");
    let v = lib.new_function_with_constants(ON, "tri_vertex", &[]).unwrap().unwrap();
    let f = lib.new_function_with_constants(ON, &entry, &[]).unwrap().unwrap();
    let desc = FullRenderPipelineDesc::<PvrPlatform> {
        colors: vec![(0, ColorAttachmentDesc { pixel_format: format, ..Default::default() })],
        ..FullRenderPipelineDesc::new(&v, Some(&f))
    };
    let pipe = dev.new_render_pipeline_state_full(&desc).unwrap().unwrap();
    let td = TextureDesc { usage: 5, resource_options: Some(0x20), ..smelt_platform::caps::tex2d(format, wid, hei) };
    let tex = dev.new_texture(ON, &p.texture_descriptor(&td)).unwrap().unwrap();
    let vb = buffer(&dev, &f32_bytes(&TRI));
    let ub = buffer(&dev, &f32_bytes(&COLOUR));
    let q = dev.new_command_queue().unwrap();
    let cb = q.command_buffer(ON).unwrap().unwrap();
    let rp = p.new_render_pass_descriptor();
    rp.set_color_attachment(ON, 0, &ColorAttachmentSet {
        texture: Some(Some(&tex)),
        load_action: Some(2),
        store_action: Some(1),
        clear_color: Some(ClearColor { red: 0.0, green: 0.0, blue: 64.0 / 255.0, alpha: 1.0 }),
        ..Default::default()
    })
    .unwrap();
    let re = cb.render_encoder(ON, &rp).unwrap().unwrap();
    for c in [
        RenderCmd::SetRenderPipelineState { pipeline_state: Some(&pipe) },
        RenderCmd::SetVertexBuffer { buffer: Some(&vb), offset: 0, index: 0 },
        RenderCmd::SetFragmentBuffer { buffer: Some(&ub), offset: 0, index: 0 },
        RenderCmd::DrawPrimitives { primitive_type: 3, vertex_start: 0, vertex_count: 3 },
        RenderCmd::EndEncoding,
    ] {
        assert!(re.encode(ON, c).unwrap().recorded());
    }
    cb.commit(ON).unwrap();
    cb.wait_until_completed(ON).unwrap();
    let status = cb.status();
    let runs = exec.runs();
    println!("STATUS {status:?} {:?}", cb.error().map(|e| e.description));
    println!("RUN {:?}", runs.last().map(|r| &r.result));
    if let Some(f) = runs.last().and_then(|r| r.fragment.as_ref()) {
        println!("FRAG {entry}: {} words ({}), buffer {}, predicted pixel {:08x}", f.words.len(), f.confidence, f.binding, f.pixel);
    }
    let hang = runs.last().and_then(|r| match &r.result {
        Err(smelt_platform::ExecError::Hang { timing, picture_read, .. }) => Some((*timing, *picture_read)),
        _ => None,
    });
    if let Some((t, _)) = hang {
        println!("TIMES kick {} us, TA {} us after the kick, 3D {} us after the kick, total {} us",
            t.kick_us, t.ta_us.saturating_sub(t.kick_us), t.d3_us.saturating_sub(t.kick_us), t.d3_us);
    } else if let Some(Ok(t)) = runs.last().map(|r| &r.result) {
        println!("TIMES kick {} us, TA {} us after the kick, 3D {} us after the kick, total {} us",
            t.kick_us, t.ta_us - t.kick_us, t.d3_us - t.kick_us, t.d3_us);
    }
    let stop = |why: &str| -> ! {
        println!("HANG: stopping ({why}); nothing freed, memfd stays mapped, device stays open");
        std::process::exit(4); // no destructors: the executor and its region are never dropped
    };
    if exec.hung() && !matches!(hang, Some((_, true))) {
        stop("no picture: a fence did not signal");
    }
    if status != CommandBufferStatus::COMPLETED && hang.is_none() {
        println!("FAILED");
        std::process::exit(3);
    }
    let d = runs.last().and_then(|r| r.desc.clone()).expect("desc");
    let (colour, clear) = (d.target.pixel(d.draws[0].colour), d.target.pixel(d.clear));
    let mut texel = vec![0u8; (wid * hei * 4) as usize];
    p.read_pixels(&tex, &mut texel, (wid * 4) as usize);
    if let Some(f) = &save {
        if let Err(e) = std::fs::write(f, &texel) {
            eprintln!("--save {}: {e}", f.display());
        }
    }
    let (mut ok, mut bad, mut edge, mut copy_bad) = (0, 0, 0, 0);
    // Rows are printed up to 128 wide; wider pictures print every row's run lengths ('.'/'#' counts).
    for y in 0..hei as usize {
        let mut row = String::new();
        for x in 0..wid as usize {
            let k = y * wid as usize + x;
            // SAFETY: after the fence and the executor's invalidate; inside our mapping; raw volatile read.
            let w = unsafe { (ptr as *const u32).add(k).read_volatile() };
            if u32::from_le_bytes(texel[4 * k..4 * k + 4].try_into().unwrap()) != w {
                copy_bad += 1;
            }
            row.push(if w == colour { '#' } else if w == clear { '.' } else if w == SENTINEL { '-' } else { '?' });
            match smelt_platform::pvrexec::classify(&d, x as f32 + 0.5, y as f32 + 0.5) {
                None => edge += 1,
                Some(inside) if w == if inside { colour } else { clear } => ok += 1,
                Some(_) => bad += 1,
            }
        }
        if wid <= 128 {
            println!("MEMFD {y:3} {row}");
        } else if y % (hei as usize / 32).max(1) == 0 || row.contains(['-', '?']) {
            let hashes = row.matches('#').count();
            let first = row.find('#').map_or(-1, |i| i as i64);
            println!("MEMFD {y:4} '#' {hashes} from x={first}, '-' {}, '?' {}", row.matches('-').count(), row.matches('?').count());
        }
    }
    // SAFETY: as above, past the image (the region is 64 KiB, the image 4 KiB).
    let outside = (wid * hei) as usize..region_len / 4;
    let written_outside = outside.filter(|&k| unsafe { (ptr as *const u32).add(k).read_volatile() } != SENTINEL).count();
    let pass = bad == 0 && copy_bad == 0 && written_outside == 0;
    println!("RESULT {} ok={ok} bad={bad} edge={edge} texture_copy_mismatch={copy_bad} written_outside={written_outside}",
        if pass { "PASS" } else { "FAIL" });
    if hang.is_some() {
        stop("fence over the limit; the picture above was judged");
    }
    if dry {
        println!("DONE (dry: packets only, picture not checked)");
        return;
    }
    if !pass {
        std::process::exit(1);
    }
    println!("DONE");
}
