// phone_present: Smelt's own present pass (INTEGRATION-NOTES 3d, platform/src/pvrpresent.rs) through PvrExecutor:
// the vendor's k03L job replayed with the guest's picture as a wrapped texture, nearest, 1:1, into a linear RGBA8
// MAP_SHARED memfd target; then every pixel is compared with the picture (tol 0: 1:1 samples texel centres).
//
//   phone_present [--dry] --base DIR --size N | --width W --height H [--dump DIR] [--save FILE]
//   --base DIR  rawtex inputs of a capture of the same job at this size (pvr/tools/mkk03.py; k03L 32x32, p2 780x1740)
//   --dry       Mac or phone: everything through the recording transport, no device
//   --dump DIR  rawtri-form tri.cmd / tri_va.bin of what is submitted (pvr/tools/ptrcheck.py DIR)
//   --fill DIR  rawtri input (sz32) for the driver's own buffers the capture lacks (pvrpresent::DRIVER_BUFS)
//   --input DIR an input built by smelt-cmd assemble (present_job): its commands and buffers replace the replay's
//   --pattern 2 a second picture (new data: an old result cannot pass by accident)
//   --save FILE the target's bytes (present_ref.py check W H EXPECT FILE --tol 0)
// Gates: PvrExecutor's (ATTACH-NOTES 16 limit, 5 ms after the kick / 20 ms total, hang = everything kept, exit 4).
// The picture is smelt/tools/present_ref.py's (`picture W H`), built here the same way.
use smelt_kmd::Transport;
use smelt_platform::{HostRegion, KnownShaders, PvrExecutor};
use std::path::PathBuf;
use std::sync::Arc;

/// Sentinel bytes after the image (checked: nothing written there).
const TAIL: usize = 0x1_0000;
const SENTINEL: u32 = 0xdead_beef;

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
            let fd = memfd_create(c"phone_present".as_ptr(), 1 /* MFD_CLOEXEC */);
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

/// present_ref.py `picture`: R = x ramp, G = y ramp, B = checker (7 x 3), A = 0x80 on the top row and left column.
fn picture(w: u32, h: u32, pattern: u32) -> Vec<u8> {
    if pattern == 2 {
        // R = y ramp, G = x ramp inverted, B = checker (5 x 11), A = 0xc0 on the bottom row and right column.
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let r = (y * 255) / (h - 1).max(1);
                let g = 255 - (x * 255) / (w - 1).max(1);
                let b = if ((x / 5) + (y / 11)) & 1 == 1 { 0x30 } else { 0xd0 };
                let a = if y == h - 1 || x == w - 1 { 0xc0 } else { 0xff };
                let i = ((y * w + x) * 4) as usize;
                out[i..i + 4].copy_from_slice(&[r as u8, g as u8, b, a]);
            }
        }
        return out;
    }
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let r = (x * 255) / (w - 1).max(1);
            let g = (y * 255) / (h - 1).max(1);
            let b = if ((x / 7) + (y / 3)) & 1 == 1 { 0xe0 } else { 0x20 };
            let a = if y == 0 || x == 0 { 0x80 } else { 0xff };
            let i = ((y * w + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&[r as u8, g as u8, b, a]);
        }
    }
    out
}

fn main() {
    let (mut dry, mut base, mut w, mut h, mut dump, mut save, mut fill) = (false, None, 0u32, 0u32, None, None, None::<PathBuf>);
    let (mut input, mut pattern) = (None::<PathBuf>, 1u32);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let v = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--dry" => { dry = true; i += 1; continue; }
            "--base" => base = Some(PathBuf::from(v)),
            "--size" => { w = v.parse().unwrap_or(0); h = w; }
            "--width" => w = v.parse().unwrap_or(0),
            "--height" => h = v.parse().unwrap_or(0),
            "--dump" => dump = Some(PathBuf::from(v)),
            "--save" => save = Some(PathBuf::from(v)),
            "--fill" => fill = Some(PathBuf::from(v)),
            "--input" => input = Some(PathBuf::from(v)),
            "--pattern" => pattern = v.parse().unwrap_or(0),
            _ => { eprintln!("usage: phone_present [--dry] --base DIR --size N | --width W --height H [--dump DIR] [--save FILE]"); std::process::exit(2); }
        }
        i += 2;
    }
    let base = base.unwrap_or_else(|| { eprintln!("--base DIR needed"); std::process::exit(2) });
    if pattern != 1 && pattern != 2 { eprintln!("--pattern 1 or 2"); std::process::exit(2); }
    let mut p = match smelt_platform::pvrpresent::prepare_with(&base, fill.as_deref(), w, h) {
        Ok(p) => p,
        Err(e) => { println!("REFUSED {e}"); std::process::exit(3) }
    };
    if let Some(d) = &input {
        match smelt_platform::pvrpresent::use_assembled(&mut p, d) {
            Ok(n) => for c in n { println!("CHANGE {c}"); },
            Err(e) => { println!("REFUSED {e}"); std::process::exit(3) }
        }
    }
    for c in &p.checks { println!("CHECK {c}"); }
    for c in &p.changes { println!("CHANGE {c}"); }
    let pic = picture(w, h, pattern);
    if let Some(dir) = &dump {
        smelt_platform::pvrpresent::dump(&p, &pic, dir).unwrap_or_else(|e| { eprintln!("dump: {e}"); std::process::exit(3) });
        println!("DUMP {}", dir.display());
    }
    // Target: the image and a sentinel tail; texture: our picture.
    let img = p.desc.layout.image_size as usize;
    let region_len = img + TAIL;
    let (tptr, trel) = host::memfd(region_len).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(3) });
    let (xptr, xrel) = host::memfd(p.tex_size as usize).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(3) });
    // SAFETY: our own fresh mappings of these lengths; nothing else touches them while the executor lives.
    unsafe {
        for k in 0..region_len / 4 { (tptr as *mut u32).add(k).write(SENTINEL); }
        std::ptr::copy_nonoverlapping(pic.as_ptr(), xptr, pic.len());
    }
    // SAFETY: as above; released by the drops only (never after a hang).
    let region = unsafe { HostRegion::new(tptr, region_len, Some(trel)) };
    let texture = Arc::new(unsafe { HostRegion::new(xptr, p.tex_size as usize, Some(xrel)) });
    let exec = PvrExecutor::new(Box::new(move || transport(dry)), base.clone(), KnownShaders(vec![]), region);
    let r = exec.run_replay(&p.desc, &p.snap, &p.replay, &[(p.tex_va, texture.clone())]);
    let hung = exec.hung();
    match &r {
        Ok(t) => println!("TIMING kick {} us, TA {} us, 3D {} us", t.kick_us, t.ta_us, t.d3_us),
        Err(e) => println!("ERROR {e:?}"),
    }
    // SAFETY: the target mapping is live (kept for good after a hang); read once after the run.
    let got = unsafe { std::slice::from_raw_parts(tptr as *const u8, region_len) }.to_vec();
    if let Some(f) = &save { let _ = std::fs::write(f, &got[..(w * h * 4) as usize]); }
    let (mut ok, mut bad) = (0usize, 0usize);
    for k in 0..(w * h) as usize {
        if got[4 * k..4 * k + 4] == pic[4 * k..4 * k + 4] { ok += 1 } else {
            if bad < 8 { println!("MISS ({}, {}) got {:02x?} want {:02x?}", k as u32 % w, k as u32 / w, &got[4 * k..4 * k + 4], &pic[4 * k..4 * k + 4]); }
            bad += 1;
        }
    }
    let tail_ok = got[img..].chunks(4).all(|c| u32::from_le_bytes(c.try_into().unwrap()) == SENTINEL);
    let pass = r.is_ok() && bad == 0 && tail_ok;
    println!("RESULT {} ok={ok} bad={bad} tail={} (tol 0{})", if dry { "DRY" } else if pass { "PASS" } else { "FAIL" }, if tail_ok { "ok" } else { "WRITTEN" },
        if dry { ", dry: no GPU, picture not drawn" } else { "" });
    if hung {
        std::mem::forget(exec);
        std::mem::forget(texture);
        std::process::exit(4);
    }
    drop(exec);
    std::process::exit(if pass || (dry && r.is_ok()) { 0 } else { 1 });
}
