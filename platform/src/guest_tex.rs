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
            let (Some(ts_va), Some(bytes), Some(&(_, _, tw, th))) = (
                ts_va_opt,
                draw.fragment_tex0_bytes.as_deref(),
                draw.fragment_textures.iter().find(|t| t.0 == 0),
            ) else {
                continue;
            };
            if bytes.is_empty() || tw == 0 || th == 0 {
                continue;
            }
            let Some((bi, at)) = snap.find(ts_va, 4) else {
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

            let w = &mut snap.bufs[bi].words[at..at + 4];
            let wm1 = (tw - 1) as u32;
            let hm1 = (th - 1) as u32;
            w[0] = (w[0] & !(0x1f << 27)) | ((wm1 & 0x1f) << 27);
            w[1] = (w[1] & !0x00ff_ffff) | ((wm1 >> 5) & 0x3ff) | ((hm1 & 0x3fff) << 10);
            w[2] = va as u32;
            w[3] = (w[3] & !0xff) | (((va >> 32) & 0xff) as u32);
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
