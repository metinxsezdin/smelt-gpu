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

/// The screen's texture regions (host address, bytes, GPU address, region): made on demand, never unmapped.
#[cfg(any(target_os = "linux", target_os = "android"))]
static RING: std::sync::Mutex<Vec<(usize, usize, u64, Arc<HostRegion>)>> = std::sync::Mutex::new(Vec::new());
/// Frames that can wait for the reader at once.
#[cfg(any(target_os = "linux", target_os = "android"))]
const RING_LEN: usize = 4;
/// 8 MiB between them: a 780x1740 frame is 5.2 MiB.
#[cfg(any(target_os = "linux", target_os = "android"))]
const RING_STEP: u64 = 0x80_0000;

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
                crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: ts_va={ts_va:#x} not in snap");
                continue;
            };
            let len = bytes.len().next_multiple_of(4096);
            let map = || {
                // PROT_READ | PROT_WRITE = 1 | 2, MAP_SHARED | MAP_ANONYMOUS = 0x01 | 0x20
                let p = unsafe { mmap(std::ptr::null_mut(), len, 1 | 2, 0x01 | 0x20, -1, 0) };
                (p != !0usize as *mut std::ffi::c_void).then_some(p as *mut u8)
            };
            // The screen's session wraps a region once and keeps it: one of a few that are never unmapped, each at its own
            // address, free again when the job that had it is gone.
            let (ptr, va, region) = if crate::screen::wanted() {
                let Ok(mut ring) = RING.lock() else { continue };
                if ring.len() < RING_LEN {
                    let Some(p) = map() else { continue };
                    let va = GUEST_TEX_BASE_VA + ring.len() as u64 * RING_STEP;
                    // SAFETY: a live mapping that is never unmapped.
                    ring.push((p as usize, len, va, Arc::new(unsafe { HostRegion::new(p, len, None) })));
                }
                let Some(r) = ring.iter().rev().find(|r| r.1 == len && Arc::strong_count(&r.3) == 1) else {
                    crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: every region of the ring is in use");
                    continue;
                };
                (r.0 as *mut u8, r.2, r.3.clone())
            } else {
                let Some(p) = map() else {
                    crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: mmap({len}) failed");
                    continue;
                };
                let addr = p as usize;
                let region = Arc::new(unsafe {
                    HostRegion::new(
                        p,
                        len,
                        Some(Box::new(move || {
                            let _ = munmap(addr as *mut std::ffi::c_void, len);
                        })),
                    )
                });
                let va = next_va;
                next_va = next_va.wrapping_add((len as u64).next_multiple_of(GUEST_TEX_VA_ALIGN));
                (p, va, region)
            };
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
            if crate::screen::wanted() && std::env::var("SMELT_MARK").ok().as_deref() == Some("1") {
                // The green square (`iosgpu::mark`) in our copy of the frame: only a picture Smelt drew has it.
                let row = 4 * tw as usize;
                for (y, x) in (1440..1488usize).flat_map(|y| (10..58usize).map(move |x| (y, x))) {
                    let at = y * row + 4 * x;
                    if at + 4 <= bytes.len() {
                        // SAFETY: inside the `len`-byte mapping made above.
                        unsafe { std::ptr::copy_nonoverlapping([0u8, 255, 0, 255].as_ptr(), ptr.add(at), 4) };
                    }
                }
            }

            // The whole entry, built for guest memory (linear rows): the scratch texture's own may be tiled.
            use smelt_cmd::texstate::{guest_linear_image, Format};
            let f = match tf { 70 => Format::Rgba8, 80 => Format::Bgra8, _ => {
                crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: MTLPixelFormat {tf} has no linear entry here");
                continue;
            } };
            let e = match guest_linear_image(va, len as u64, 0, tw as u32, th as u32, f, "rgba", 4 * tw as u32, 1) {
                Ok(e) => e,
                Err(e) => { crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: {e}"); continue }
            };
            let old = std::mem::replace(snap.bufs[bi].words.as_chunks_mut::<8>().0.get_mut(at / 8).expect("8 words"), e);
            crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] entry {old:08x?} -> {e:08x?}");
            crate::iosgpu::klog!(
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

/// reims-vgpu's present shader (gpu/shaders.metal): `positions[vid]` (float4, buffer 0) and `tex_coords[vid]` (float2,
/// buffer 1).
pub const PRESENT_VERTEX: &str = "displayPresentVertex";
/// Where our copy of the present draw's vertices goes: above the guest textures, below nothing pm4 or the vendor maps.
const PRESENT_VERTICES_VA: u64 = 0x80_0f00_0000;
/// The buffer length the scratch draw binds at every index.
const SCRATCH_LEN: u32 = 0x10_0000;

/// Gives a placed displayPresent draw the guest's vertices. The pushed block (at the shared PDS program's first DMA source) is
/// {buffer 0 address, buffer 1 address} (each - 0x80000000), +0x1c buffer 0's length, +0x3c buffer 1's, as iOS's own present
/// pass has it beside the scratch draw's (shadow103: lengths 0x40 and 0x20 for its 4-vertex strip). The draw's indices are
/// written out as a plain list, so the {count, instances} record becomes {indices, 1}. Other draws are left alone.
pub fn bind_present_vertices(snap: &mut Snapshot, draws: &[IosDrawPlan]) -> Result<(), String> {
    let [d] = draws else { return Ok(()) };
    if d.vertex.function != PRESENT_VERTEX {
        return Ok(());
    }
    let data = |slot: u64| d.vertex_data.iter().find(|v| v.0 == slot).map(|v| &v.1[..])
        .ok_or_else(|| format!("present vertices: buffer {slot} not bound"));
    let (pos, tex) = (data(0)?, data(1)?);
    let gather = |b: &[u8], size: usize| -> Result<Vec<u32>, String> {
        let mut o = Vec::new();
        for &i in &d.index.values {
            let e = b.get(i as usize * size..(i as usize + 1) * size).ok_or_else(|| format!("present vertices: vertex {i} past the buffer ({} bytes)", b.len()))?;
            o.extend(e.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
        }
        Ok(o)
    };
    let (p, t) = (gather(pos, 16)?, gather(tex, 8)?);
    if p.len() > 0x200 {
        return Err(format!("present vertices: {} indices", d.index.values.len()));
    }
    let rd = |s: &Snapshot, a: u64| s.find(a, 1).map(|(i, at)| s.bufs[i].words[at]).ok_or_else(|| format!("present vertices: {a:#x} not in the job"));
    const STREAM: u64 = 0xeb_0000_2000;
    let shared = 0xda_0000_0000 + rd(snap, STREAM + 4 * 4)? as u64;
    let push = rd(snap, shared)? as u64 | ((rd(snap, shared + 4)? & 0xff) as u64) << 32;
    let count = 0x80_0000_0000 + ((rd(snap, STREAM + 4 * 30)? as u64) << 2);
    if [rd(snap, push + 0x1c)?, rd(snap, push + 0x3c)?] != [SCRATCH_LEN; 2] || rd(snap, count + 4)? != 1 {
        return Err("present vertices: the pushed block is not the scratch draw's".into());
    }
    if snap.bufs.iter().any(|b| b.va < PRESENT_VERTICES_VA + 0x1000 && PRESENT_VERTICES_VA < b.va + 4 * b.words.len() as u64) {
        return Err(format!("present vertices: {PRESENT_VERTICES_VA:#x} is taken"));
    }
    let mut words = vec![0u32; 0x400];
    words[..p.len()].copy_from_slice(&p);
    words[0x200..0x200 + t.len()].copy_from_slice(&t);
    snap.bufs.push(smelt_cmd::snap::Buf { va: PRESENT_VERTICES_VA, flags: 0x333, words });
    snap.bufs.sort_by_key(|b| b.va);
    let addr = |a: u64| { let x = a - 0x8000_0000; [x as u32, (x >> 32) as u32] };
    let (a0, a1) = (addr(PRESENT_VERTICES_VA), addr(PRESENT_VERTICES_VA + 0x800));
    for (at, x) in [(push, a0[0]), (push + 4, a0[1]), (push + 8, a1[0]), (push + 12, a1[1]), (push + 0x1c, 4 * p.len() as u32),
        (push + 0x3c, 4 * t.len() as u32), (count, d.index.values.len() as u32)] {
        let (i, k) = snap.find(at, 1).ok_or_else(|| format!("present vertices: {at:#x} not in the job"))?;
        snap.bufs[i].words[k] = x;
    }
    let f = |w: &[u32]| w.iter().map(|&x| f32::from_bits(x)).collect::<Vec<_>>();
    crate::iosgpu::klog!("smelt-hybrid: present vertices: indices {:?} positions {:?} tex {:?}", d.index.values, f(&p), f(&t));
    Ok(())
}

/// The share (per mille) of 4-byte pixels whose first and third channel differ by more than 16: 0 in a grey picture, which
/// cannot tell red from blue.
pub fn colour_per_mille(px: &[u8]) -> usize {
    let px = px.as_chunks::<4>().0;
    1000 * px.iter().filter(|p| p[0].abs_diff(p[2]) > 16).count() / px.len().max(1)
}
