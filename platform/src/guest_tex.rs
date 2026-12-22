//! Per-draw guest slot-0 texture binding for multi-draw iOS passes.
//!
//! Each draw that carries `fragment_tex0_bytes` and has a mapped `tex_state_vas[k]` entry in
//! `snap` gets its own `MAP_SHARED | MAP_ANONYMOUS` host mapping and a non-overlapping GPU VA
//! starting at [`GUEST_TEX_BASE_VA`], with the 4-word PowerVR texture-state descriptor patched
//! in-place for width, height, and base address.

use std::sync::Arc;

use smelt_cmd::snap::Snapshot;

use crate::pvrexec::{HostRegion, IosDrawPlan};
#[cfg(feature = "hybrid")]
use crate::pvrexec::LateFill;

/// Base GPU VA for guest slot-0 texture mappings (above pm4 and relocated target ranges).
pub const GUEST_TEX_BASE_VA: u64 = 0x80_0400_0000;

/// Alignment step between consecutive guest texture GPU VAs (64 KiB).
#[cfg(any(target_os = "linux", target_os = "android"))]
const GUEST_TEX_VA_ALIGN: u64 = 0x10000;

/// Frames that can wait for the reader at once.
const RING_LEN: usize = 4;
/// 8 MiB between them: a 780x1740 frame is 5.2 MiB.
const RING_STEP: u64 = 0x80_0000;

/// The screen's texture regions. The session wraps a region once and keeps it, so they are made on demand and never
/// unmapped, each at its own GPU address. A frame holds its place until its region is dropped (drawn, refused, or never
/// presented).
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
struct Ring(Vec<Place>);

struct Place {
    ptr: usize,
    len: usize,
    va: u64,
    /// Held by the frame that has the place.
    lease: Arc<()>,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
static RING: std::sync::Mutex<Ring> = std::sync::Mutex::new(Ring(Vec::new()));

#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
impl Ring {
    /// A place of `len` bytes that no frame holds: its GPU address and its region.
    ///
    /// # Safety
    /// `map` gives a mapping of `len` bytes that is never unmapped.
    unsafe fn take(&mut self, len: usize, map: impl FnOnce() -> Option<*mut u8>) -> Result<(u64, HostRegion), String> {
        if len as u64 > RING_STEP {
            return Err(format!("the frame's {len} bytes are more than a place of the ring holds"));
        }
        let free = self.0.iter_mut().rposition(|p| p.len == len && Arc::get_mut(&mut p.lease).is_some());
        let i = match free {
            Some(i) => i,
            None if self.0.len() < RING_LEN => {
                let ptr = map().ok_or_else(|| format!("mmap({len}) failed"))? as usize;
                let va = GUEST_TEX_BASE_VA + self.0.len() as u64 * RING_STEP;
                self.0.push(Place { ptr, len, va, lease: Arc::new(()) });
                self.0.len() - 1
            }
            None => {
                let held = self.0.iter().filter(|p| Arc::strong_count(&p.lease) > 1).count();
                return Err(format!("no free place in the ring for {len} bytes ({held} of {RING_LEN} hold a frame)"));
            }
        };
        let (p, lease) = (&self.0[i], self.0[i].lease.clone());
        // SAFETY: a live mapping that is never unmapped, and nobody else's until the lease is dropped.
        Ok((p.va, unsafe { HostRegion::new(p.ptr as *mut u8, p.len, Some(Box::new(move || drop(lease)))) }))
    }
}

/// The longest [`fill_late`] waits for a picture after Vulkan's fence: the runtime's completion thread runs then.
#[cfg(feature = "hybrid")]
const LATE_WAIT: std::time::Duration = std::time::Duration::from_millis(10);

/// Copies the pictures that came with Vulkan's command buffer into the regions of `textures` that wait for one. Call it after
/// Vulkan's fence and before the kick. An error is a frame that cannot be drawn (no fault).
#[cfg(feature = "hybrid")]
pub fn fill_late(textures: &[(u64, Arc<HostRegion>)]) -> Result<(), String> {
    for (_, region) in textures {
        let Some(LateFill { late, row, rows, .. }) = region.late() else { continue };
        let from = late.wait(LATE_WAIT)?;
        let need = rows.checked_sub(1).and_then(|r| r.checked_mul(from.bytes_per_row)?.checked_add(*row));
        if from.bytes_per_row < *row || need.is_none_or(|n| n > from.len) || row * rows > region.len() {
            return Err(format!("the frame's copy ({} bytes, rows of {}) is not {rows} rows of {row}", from.len, from.bytes_per_row));
        }
        let (src, dst) = (from.address as *const u8, region.ptr());
        // SAFETY: `from` keeps its `len` bytes mapped and unwritten; the region's frame alone has its place in the ring and is
        // not kicked yet; both ranges were checked above, and they are different mappings.
        unsafe {
            if from.bytes_per_row == *row {
                std::ptr::copy_nonoverlapping(src, dst, row * rows);
            } else {
                for y in 0..*rows {
                    std::ptr::copy_nonoverlapping(src.add(y * from.bytes_per_row), dst.add(y * row), *row);
                }
            }
            mark(dst, row * rows, *row);
        }
    }
    Ok(())
}

/// Waits for the pictures `textures` are to get, as [`fill_late`] and [`late_dmabufs`] then find them.
#[cfg(feature = "hybrid")]
pub fn wait_late(textures: &[(u64, Arc<HostRegion>)]) -> Result<(), String> {
    textures.iter().filter_map(|t| t.1.late()).try_for_each(|l| l.late.wait(LATE_WAIT).map(drop))
}

/// Where the frames' own dma-bufs go: past the ring's places, [`RING_STEP`] apart, below [`PRESENT_VERTICES_VA`].
#[cfg(feature = "hybrid")]
const FRAMES_VA: u64 = GUEST_TEX_BASE_VA + RING_LEN as u64 * RING_STEP;
/// The most of them at once: iDroid's pool holds 6 (`offload::LatePool`), and a new size comes beside the old one.
#[cfg(feature = "hybrid")]
const FRAMES_MOST: usize = 8;

/// All the GPU addresses the frames' textures may take, the ring's and the dma-bufs'.
#[cfg(feature = "hybrid")]
pub const PLACES: std::ops::Range<u64> = GUEST_TEX_BASE_VA..FRAMES_VA + FRAMES_MOST as u64 * RING_STEP;

/// The dma-bufs' GPU addresses by number (`offload::LateDmaBuf::id`), the least recently used first.
#[cfg(feature = "hybrid")]
struct Frames(Vec<(u64, u64)>);
#[cfg(feature = "hybrid")]
static FRAMES: std::sync::Mutex<Frames> = std::sync::Mutex::new(Frames(Vec::new()));

#[cfg(feature = "hybrid")]
impl Frames {
    /// The address of `id`: its own, a free one, or that of the one not used for longest.
    fn place(&mut self, id: u64) -> u64 {
        let va = match self.0.iter().position(|f| f.0 == id) {
            Some(i) => self.0.remove(i).1,
            None if self.0.len() < FRAMES_MOST => FRAMES_VA + self.0.len() as u64 * RING_STEP,
            None => self.0.remove(0).1,
        };
        self.0.push((id, va));
        va
    }
}

/// A job's textures and changes, as [`late_dmabufs`] gives them.
#[cfg(feature = "hybrid")]
type FrameJob = (Vec<(u64, Arc<HostRegion>)>, Vec<(u64, Vec<u32>)>);

/// The job's `textures` and `changes` for sampling the pictures where Vulkan copied them, with no copy of ours: each is its dma-buf
/// (which its region keeps from being used again until it is dropped), and its image entry names that address. None: there is no
/// dma-buf to take, or one that is refused by name (they are then off); [`fill_late`] does it. Call it after Vulkan's fence, and
/// after [`wait_late`]. By then the submission that copied has also released the memory to the external queue family, which makes
/// its writes available outside Vulkan; the CPU wrote nothing there that a cache of its own could hold.
#[cfg(feature = "hybrid")]
pub fn late_dmabufs(textures: &[(u64, Arc<HostRegion>)], changes: &[(u64, Vec<u32>)]) -> Result<Option<FrameJob>, String> {
    use reims_vgpu_vulkan::offload;
    if !offload::late_dmabufs() || !textures.iter().any(|t| t.1.late().is_some()) {
        return Ok(None);
    }
    in_dmabufs(textures, changes)
}

/// [`late_dmabufs`] without its switch.
#[cfg(feature = "hybrid")]
pub(crate) fn in_dmabufs(textures: &[(u64, Arc<HostRegion>)], changes: &[(u64, Vec<u32>)]) -> Result<Option<FrameJob>, String> {
    use reims_vgpu_vulkan::offload;
    let (mut to, mut changes) = (Vec::with_capacity(textures.len()), changes.to_vec());
    for (va, region) in textures {
        let Some(fill) = region.late() else {
            to.push((*va, region.clone()));
            continue;
        };
        let from = fill.late.wait(LATE_WAIT)?;
        let Some(d) = from.dmabuf else { return Ok(None) };
        // The whole dma-buf: the kernel maps no part of one (`MemContext::import_dmabuf`).
        let len = d.size as usize;
        let entry = frame_fits(fill, &from, &d).and_then(|()| {
            let va = FRAMES.lock().unwrap_or_else(|p| p.into_inner()).place(d.id);
            let e = smelt_cmd::texstate::guest_linear_image(va, len as u64, 0, (fill.row / 4) as u32, fill.rows as u32, fill.format, "rgba", fill.row as u32, 1)?;
            Ok((va, e))
        });
        let (va, entry) = match entry {
            Ok(e) => e,
            Err(why) => {
                offload::late_dmabufs_off(&why);
                return Ok(None);
            }
        };
        match changes.iter_mut().find(|c| c.0 == fill.entry) {
            Some(c) => c.1 = entry.to_vec(),
            None => changes.push((fill.entry, entry.to_vec())),
        }
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 10 {
            // Before the mark: whether Vulkan's copy is in this memory at all, as the CPU sees it (shadow128 was black; SHARED-TARGETS.md).
            // SAFETY: as below.
            let (seen, of) = unsafe { sample(from.address as *const u8, fill.row * fill.rows) };
            eprintln!("smelt-hybrid: late dma-buf: buffer {} at {va:#x}: the CPU sees {seen} of {of} sampled pixels not black", d.id);
        }
        // SAFETY: this frame's own `len` bytes, mapped while `from` lives, and neither GPU works on them now.
        unsafe { mark(from.address as *mut u8, fill.row * fill.rows, fill.row) };
        to.push((va, Arc::new(HostRegion::of_dmabuf(d, len, from))));
    }
    Ok(Some((to, changes)))
}

/// Of one 4-byte pixel in each 4 KiB of the `len` bytes at `ptr`, how many have a colour (alpha aside), and how many were looked at.
///
/// # Safety
/// `len` readable bytes at `ptr`, 4-byte aligned.
#[cfg(feature = "hybrid")]
unsafe fn sample(ptr: *const u8, len: usize) -> (usize, usize) {
    // Not all in one column of the picture.
    let at = (0..len / 4096).map(|k| 4096 * k + 4 * (k * 37 % 1024));
    // SAFETY: inside the `len` bytes.
    let seen = at.clone().filter(|&o| unsafe { (ptr.add(o) as *const u32).read_volatile() } & 0xff_ffff != 0).count();
    (seen, at.count())
}

/// Whether Smelt has the words to sample `from`'s picture in `d`, mapped whole.
#[cfg(feature = "hybrid")]
fn frame_fits(fill: &LateFill, from: &reims_vgpu_vulkan::offload::LateBytes, d: &reims_vgpu_vulkan::offload::LateDmaBuf) -> Result<(), String> {
    if from.bytes_per_row != fill.row {
        return Err(format!("a source with rows of {} bytes for {} of picture was never captured", from.bytes_per_row, fill.row));
    }
    if d.offset != 0 {
        return Err(format!("a picture {:#x} bytes into its memory", d.offset));
    }
    if d.size > RING_STEP || d.size % 4096 != 0 {
        return Err(format!("memory of {:#x} bytes: whole pages, at most {RING_STEP:#x}", d.size));
    }
    if fill.row * fill.rows > from.len || from.len as u64 > d.size {
        return Err(format!("{} rows of {} do not lie in {} bytes of {:#x}", fill.rows, fill.row, from.len, d.size));
    }
    Ok(())
}

/// `SMELT_MARK=1` on the screen: the green square (`iosgpu::mark`) in our copy of the frame, so only a picture Smelt drew has it.
///
/// # Safety
/// `len` bytes at `ptr` are the caller's to write.
#[cfg(feature = "hybrid")]
unsafe fn mark(ptr: *mut u8, len: usize, row: usize) {
    if !crate::screen::wanted() || std::env::var("SMELT_MARK").ok().as_deref() != Some("1") {
        return;
    }
    for (y, x) in (1440..1488usize).flat_map(|y| (10..58usize).map(move |x| (y, x))) {
        let at = y * row + 4 * x;
        if at + 4 <= len {
            // SAFETY: inside the `len` bytes.
            unsafe { std::ptr::copy_nonoverlapping([0u8, 255, 0, 255].as_ptr(), ptr.add(at), 4) };
        }
    }
}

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
            let (Some(ts_va), Some(tex0), Some(&(_, tf, tw, th))) = (
                ts_va_opt,
                draw.fragment_tex0_bytes.as_ref(),
                draw.fragment_textures.iter().find(|t| t.0 == 0),
            ) else {
                continue;
            };
            let bytes = &tex0.bytes[..];
            if (bytes.is_empty() && tex0.late.is_none()) || tw == 0 || th == 0 {
                continue;
            }
            let Some((bi, at)) = snap.find(ts_va, 8).filter(|&(_, at)| at % 8 == 0) else {
                crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: ts_va={ts_va:#x} not in snap");
                continue;
            };
            use smelt_cmd::texstate::{guest_linear_image, Format};
            let f = match tf { 70 => Format::Rgba8, 80 => Format::Bgra8, _ => {
                crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: MTLPixelFormat {tf} has no linear entry here");
                continue;
            } };
            // A picture to come has rows of `tw` 4-byte pixels too (the formats taken above).
            let size = if tex0.late.is_some() { (4 * tw * th) as usize } else { bytes.len() };
            let len = size.next_multiple_of(4096);
            let map = || {
                // PROT_READ | PROT_WRITE = 1 | 2, MAP_SHARED | MAP_ANONYMOUS = 0x01 | 0x20
                let p = unsafe { mmap(std::ptr::null_mut(), len, 1 | 2, 0x01 | 0x20, -1, 0) };
                (p != !0usize as *mut std::ffi::c_void).then_some(p as *mut u8)
            };
            let (ptr, va, region) = if crate::screen::wanted() {
                let Ok(mut ring) = RING.lock() else { continue };
                // SAFETY: `map`'s mapping is never unmapped.
                match unsafe { ring.take(len, map) } {
                    Ok((va, region)) => {
                        let late = tex0.late.clone().map(|late| LateFill { late, row: 4 * tw as usize, rows: th as usize, entry: ts_va, format: f });
                        (region.ptr(), va, Arc::new(region.with_late(late)))
                    }
                    Err(why) => {
                        static MISSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                        let n = MISSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        if n <= 5 || n % 100 == 0 {
                            eprintln!("smelt-hybrid: guest-tex0[{k}] skip {n}: {why}");
                        }
                        continue;
                    }
                }
            } else if tex0.late.is_some() {
                crate::iosgpu::klog!("smelt-hybrid: guest-tex0[{k}] skip: a picture to come, without the screen mode");
                continue;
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
            if tex0.late.is_none() {
                // SAFETY: the `len >= bytes.len()` bytes made or taken above.
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
                    mark(ptr, bytes.len(), 4 * tw as usize);
                }
            }

            // The whole entry, built for guest memory (linear rows): the scratch texture's own may be tiled.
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

/// The part of a job's snapshot that holds the pushed addresses (each - 0x80000000) of buffers its draw no longer reads.
pub const UNREAD: &str = "unread";

/// Whether the page `va` is of such a buffer.
pub fn unread(snap: &Snapshot, va: u64) -> bool {
    snap.parts.get(UNREAD).is_some_and(|w| w.as_chunks::<2>().0.iter().any(|a| {
        let at = (a[0] as u64 | (a[1] as u64) << 32) + 0x8000_0000;
        (at & !0xfff..at + crate::vcown::PUSHED_BYTES).contains(&va)
    }))
}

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
    // The scratch draw's own vertices, which nothing names any more: they may lie under the target (`draw::job::lost`), as the
    // first's did in shadow120, 122 and 124.
    let mut unread = Vec::new();
    for at in [push, push + 8] {
        unread.extend([rd(snap, at)?, rd(snap, at + 4)?]);
    }
    snap.parts.insert(UNREAD, unread);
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

#[cfg(all(test, feature = "hybrid"))]
mod tests {
    use super::*;
    use reims_vgpu_vulkan::offload::{Late, LateBytes};

    /// `len` bytes for good.
    fn map(len: usize) -> Option<*mut u8> {
        Some(Box::leak(vec![0xeeu8; len].into_boxed_slice()).as_mut_ptr())
    }

    #[test]
    fn a_place_in_the_ring_is_given_out_again_only_once_its_frame_is_gone() {
        let mut ring = Ring(Vec::new());
        let mut take = |len: usize| unsafe { ring.take(len, || map(len)) };
        let mut frames: Vec<_> = (0..RING_LEN).map(|_| take(0x1000).unwrap()).collect();
        let vas: Vec<u64> = frames.iter().map(|f| f.0).collect();
        assert_eq!(vas, [0x80_0400_0000, 0x80_0480_0000, 0x80_0500_0000, 0x80_0580_0000]);
        let why = take(0x1000).err().unwrap();
        assert!(why.contains("4 of 4 hold a frame"), "{why}");
        // The job's clone keeps the place after the ring's caller let go of it.
        let (va, gone) = frames.remove(1);
        let gone = Arc::new(gone);
        let job = Arc::clone(&gone);
        let ptr = gone.ptr();
        drop(gone);
        assert!(take(0x1000).is_err());
        drop(job);
        let again = take(0x1000).unwrap();
        assert_eq!((again.0, again.1.ptr()), (va, ptr));
        // One of another size does not get a place made for this size, nor one larger than the step.
        drop(again);
        assert!(take(0x2000).is_err() && take(RING_STEP as usize + 1).err().unwrap().contains("more than"));
    }

    const ENTRY: u64 = 0xf0_4001_0020;

    fn region(len: usize, late: &Late, row: usize, rows: usize) -> Arc<HostRegion> {
        let r = unsafe { HostRegion::new(map(len).unwrap(), len, None) };
        Arc::new(r.with_late(Some(LateFill { late: late.clone(), row, rows, entry: ENTRY, format: smelt_cmd::texstate::Format::Bgra8 })))
    }
    fn picture(late: &Late, bytes: &Arc<Vec<u8>>, bytes_per_row: usize) {
        late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), bytes_per_row, Arc::clone(bytes) as _));
        late.ready();
    }
    fn read(r: &HostRegion, n: usize) -> Vec<u8> {
        unsafe { std::slice::from_raw_parts(r.ptr(), n) }.to_vec()
    }

    #[test]
    fn a_late_picture_is_copied_row_by_row_or_whole() {
        let (row, rows) = (8, 3);
        for pitch in [8usize, 12] {
            let late = Late::default();
            let bytes = Arc::new((0..(pitch * rows) as u8).collect::<Vec<u8>>());
            picture(&late, &bytes, pitch);
            let r = region(32, &late, row, rows);
            // A region with nothing to come is left alone.
            let plain = Arc::new(unsafe { HostRegion::new(map(32).unwrap(), 32, None) });
            fill_late(&[(1, r.clone()), (2, plain.clone())]).unwrap();
            let want: Vec<u8> = (0..rows).flat_map(|y| bytes[y * pitch..][..row].to_vec()).collect();
            assert_eq!(read(&r, 24), want);
            assert_eq!(read(&r, 32)[24..], [0xee; 8]);
            assert_eq!(read(&plain, 32), [0xee; 32]);
        }
    }

    #[test]
    fn a_picture_that_did_not_come_or_does_not_fit_is_refused_by_name() {
        let late = Late::default();
        let r = region(32, &late, 8, 3);
        assert!(fill_late(&[(1, r.clone())]).unwrap_err().contains("not recorded"));
        // Rows too short, then a buffer too short, then a region too small.
        for (n, pitch, len) in [(24, 4, 32), (23, 8, 32), (24, 8, 16)] {
            let late = Late::default();
            picture(&late, &Arc::new(vec![1; n]), pitch);
            let r = region(len, &late, 8, 3);
            assert!(fill_late(&[(1, r.clone())]).unwrap_err().contains("is not 3 rows of 8"));
            assert_eq!(read(&r, len), vec![0xee; len]);
        }
        late.fail("the texture's format");
        assert_eq!(fill_late(&[(1, r.clone())]), Err("the texture's format".into()));
        assert_eq!(read(&r, 32), [0xee; 32]);
    }

    #[test]
    fn a_black_picture_is_told_from_one_with_colours() {
        let mut p = vec![0xff00_0000u32; 3 * 1024 + 5];
        let look = |p: &[u32]| unsafe { sample(p.as_ptr() as *const u8, 4 * p.len()) };
        assert_eq!(look(&p), (0, 3), "black with alpha");
        p[1024 + 37] = 0xff00_0001;
        assert_eq!(look(&p), (1, 3));
        assert_eq!((look(&vec![0xffff_ffff; 1024 * 8]), look(&[1; 8])), ((8, 8), (0, 0)));
    }

    #[test]
    fn a_dma_buf_keeps_its_address_and_the_longest_unused_gives_way() {
        let mut f = Frames(Vec::new());
        let vas: Vec<u64> = (1..=FRAMES_MOST as u64).map(|id| f.place(id)).collect();
        assert_eq!((vas[0], vas[1], vas[FRAMES_MOST - 1]), (0x80_0600_0000, 0x80_0680_0000, 0x80_0980_0000));
        assert!(vas[FRAMES_MOST - 1] + RING_STEP <= PRESENT_VERTICES_VA);
        assert_eq!(f.place(1), vas[0]);
        // 2 is now the one not used for longest, then 3.
        assert_eq!((f.place(50), f.place(51), f.place(1), f.place(50)), (vas[1], vas[2], vas[0], vas[1]));
        assert_eq!(f.0.len(), FRAMES_MOST);
    }

    /// Every way through `late_dmabufs` in one test: what turns it off does so for the whole process.
    #[test]
    fn a_picture_in_a_dma_buf_is_sampled_where_it_is_until_one_is_refused() {
        use reims_vgpu_vulkan::offload::{late_dmabufs as on, LateDmaBuf};
        let (row, rows) = (4 * 780usize, 1740usize);
        let bytes = Arc::new(vec![7u8; row * rows]);
        let of = |pitch: usize, d: Option<LateDmaBuf>| {
            let late = Late::default();
            late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), pitch, Arc::clone(&bytes) as _).with_dmabuf(d));
            late.ready();
            late
        };
        let d = LateDmaBuf { id: 1 << 40, fd: 5, offset: 0, size: 0x53_0000 };
        let ring = |late: &Late| vec![(1u64, region(0x52_e000, late, row, rows)), (2, Arc::new(unsafe { HostRegion::new(map(32).unwrap(), 32, None) }))];
        if !on() {
            return println!("SKIP: SMELT_LATE_DMABUF=0");
        }
        // Not come yet: a frame's refusal, not the dma-bufs' end. None given: the copy.
        assert!(late_dmabufs(&ring(&Late::default()), &[]).err().unwrap().contains("not recorded"));
        assert!(late_dmabufs(&ring(&of(row, None)), &[]).unwrap().is_none() && on());

        let late = of(row, Some(d));
        let textures = ring(&late);
        for changes in [vec![(9, vec![1]), (ENTRY, vec![0; 8])], vec![(9, vec![1])]] {
            let (to, changed) = late_dmabufs(&textures, &changes).unwrap().unwrap();
            let (va, r) = &to[0];
            assert!(*va >= FRAMES_VA && (va - FRAMES_VA) % RING_STEP == 0);
            assert_eq!((r.dmabuf(), r.len(), r.late()), (Some(d), 0x53_0000, None));
            assert_eq!((to[1].0, to[1].1.ptr()), (2, textures[1].1.ptr()));
            let e = smelt_cmd::texstate::guest_linear_image(*va, 0x53_0000, 0, 780, 1740, smelt_cmd::texstate::Format::Bgra8, "rgba", 3120, 1).unwrap();
            assert_eq!(changed, [(9, vec![1]), (ENTRY, e.to_vec())]);
            // The ring's place is not touched.
            assert_eq!(read(&textures[0].1, 4), [0xee; 4]);
        }
        // The region alone keeps the picture's memory, whoever lets go of the rest (a hang keeps the regions for good).
        let held = late_dmabufs(&textures, &[]).unwrap().unwrap().0;
        drop((textures, late));
        assert_eq!(Arc::strong_count(&bytes), 2);
        drop(held);
        assert_eq!(Arc::strong_count(&bytes), 1);

        // Named refusals of what was never captured.
        let from = |pitch| LateBytes::new(bytes.as_ptr() as usize, bytes.len(), pitch, Arc::clone(&bytes) as _);
        let fill = LateFill { late: Late::default(), row, rows, entry: ENTRY, format: smelt_cmd::texstate::Format::Bgra8 };
        let why = |pitch, d: LateDmaBuf| frame_fits(&fill, &from(pitch), &d);
        assert_eq!(why(row, d), Ok(()));
        assert!(why(3200, d).unwrap_err().contains("rows of 3200 bytes for 3120 of picture was never captured"));
        assert!(why(row, LateDmaBuf { offset: 64, ..d }).unwrap_err().contains("0x40 bytes into"));
        assert!(why(row, LateDmaBuf { size: 0x52_d000, ..d }).unwrap_err().contains("do not lie in"));
        assert!(why(row, LateDmaBuf { size: 0x52_e800, ..d }).unwrap_err().contains("whole pages"));
        assert!(why(row, LateDmaBuf { size: RING_STEP + 0x1000, ..d }).unwrap_err().contains("at most"));
        // One of them ends it, and the copy takes that frame.
        let textures = ring(&of(row, Some(LateDmaBuf { offset: 64, ..d })));
        assert!(late_dmabufs(&textures, &[]).unwrap().is_none() && !on());
        assert!(late_dmabufs(&ring(&of(row, Some(d))), &[]).unwrap().is_none());
        fill_late(&textures).unwrap();
        assert_eq!(read(&textures[0].1, row * rows)[row * rows - 1], 7);
    }
}
