//! Per-draw guest slot-0 texture binding for multi-draw iOS passes.
//!
//! Each draw that carries `fragment_tex0_bytes` and has a mapped `tex_state_vas[k]` entry in
//! `snap` gets its own `MAP_SHARED | MAP_ANONYMOUS` host mapping and a non-overlapping GPU VA
//! starting at [`GUEST_TEX_BASE_VA`], with the 4-word PowerVR texture-state descriptor patched
//! in-place for width, height, and base address.

use std::sync::Arc;

use smelt_cmd::snap::Snapshot;

use crate::pvrexec::{HostRegion, IosDrawPlan};

/// Base GPU VA for guest slot-0 texture mappings (above pm4 and relocated target ranges).
pub const GUEST_TEX_BASE_VA: u64 = 0x80_0400_0000;

/// Alignment step between consecutive guest texture GPU VAs (64 KiB).
#[cfg(any(target_os = "linux", target_os = "android"))]
const GUEST_TEX_VA_ALIGN: u64 = 0x10000;

/// Bind per-draw guest slot-0 textures into `snap`, returning `(gpu_va, host_region)` pairs
/// to be wrapped as extra GPU imports at kick time.
///
/// On non-Linux/Android platforms, returns an empty `Vec` without modifying `snap`.
pub fn bind_draw_textures(
    snap: &mut Snapshot,
    draws: &[IosDrawPlan],
    tex_state_vas: &[Option<u64>],
) -> Vec<(u64, Arc<HostRegion>)> {
    let mut textures: Vec<(u64, Arc<HostRegion>)> = Vec::new();
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unsafe extern "C" {
            fn mmap(
                addr: *mut std::ffi::c_void,
                len: usize,
                prot: i32,
                flags: i32,
                fd: i32,
                off: i64,
            ) -> *mut std::ffi::c_void;
            fn munmap(addr: *mut std::ffi::c_void, len: usize) -> i32;
        }

        let mut next_va = GUEST_TEX_BASE_VA;
        for (k, (draw, &ts_va_opt)) in draws.iter().zip(tex_state_vas.iter()).enumerate() {
            let (Some(ts_va), Some(bytes), Some(&(_, tf, tw, th))) = (
                ts_va_opt,
                draw.fragment_tex0_bytes.as_deref(),
                draw.fragment_textures.iter().find(|t| t.0 == 0),
            ) else {
                continue;
            };
            if bytes.is_empty() || tw == 0 || th == 0 {
                continue;
            }
            let Some((bi, at)) = snap.find(ts_va, 8).filter(|&(_, at)| at % 8 == 0) else {
                eprintln!("smelt-hybrid: guest-tex0[{k}] skip: ts_va={ts_va:#x} not in snap");
                continue;
            };
            let len = bytes.len().next_multiple_of(4096);
            // PROT_READ | PROT_WRITE = 1 | 2, MAP_SHARED | MAP_ANONYMOUS = 0x01 | 0x20
            let ptr = unsafe { mmap(std::ptr::null_mut(), len, 1 | 2, 0x01 | 0x20, -1, 0) };
            if ptr == !0usize as *mut std::ffi::c_void {
                eprintln!("smelt-hybrid: guest-tex0[{k}] skip: mmap({len}) failed");
                continue;
            }
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len()) };
            let addr = ptr as usize;
            let region = Arc::new(unsafe {
                HostRegion::new(
                    ptr as *mut u8,
                    len,
                    Some(Box::new(move || {
                        let _ = munmap(addr as *mut std::ffi::c_void, len);
                    })),
                )
            });

            let va = next_va;
            next_va = next_va.wrapping_add((len as u64).next_multiple_of(GUEST_TEX_VA_ALIGN));

            // The whole entry, built for guest memory (linear rows): the scratch texture's own may be tiled.
            use smelt_cmd::texstate::{guest_linear_image, Format};
            let f = match tf { 70 => Format::Rgba8, 80 => Format::Bgra8, _ => {
                eprintln!("smelt-hybrid: guest-tex0[{k}] skip: MTLPixelFormat {tf} has no linear entry here");
                continue;
            } };
            let e = match guest_linear_image(va, len as u64, 0, tw as u32, th as u32, f, "rgba", 4 * tw as u32, 1) {
                Ok(e) => e,
                Err(e) => { eprintln!("smelt-hybrid: guest-tex0[{k}] skip: {e}"); continue }
            };
            let old = std::mem::replace(snap.bufs[bi].words.as_chunks_mut::<8>().0.get_mut(at / 8).expect("8 words"), e);
            eprintln!("smelt-hybrid: guest-tex0[{k}] entry {old:08x?} -> {e:08x?}");
            eprintln!(
                "smelt-hybrid: guest-tex0[{k}] bound va={va:#x} {tw}x{th} ({} bytes, {} not zero) ts_va={ts_va:#x}",
                bytes.len(),
                bytes.iter().filter(|&&b| b != 0).count()
            );
            textures.push((va, region));
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = (snap, draws, tex_state_vas);
    }
    textures
}
