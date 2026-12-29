//! `PvrExecutor`: the first executor that runs a committed list on the GPU.
//!
//! It takes one simple render pass (clear, one draw of N non-indexed triangles, a uniform colour, a linear RGBA8 or
//! BGRA8 target), turns it into a smelt-cmd [`Desc`], and runs it through smelt-kmd as smelt-cmd's proven `draw`
//! does (examples/draw.rs, included below: same buffers, contexts, built commands, kick and clean-up order). Then it
//! waits on the fences and maps the outcome to the command buffer's status: `Ok` only when both fences signalled in
//! time. Everything else is refused with a named [`ExecError`] before any bridge call.
//!
//! What stands in for the missing pieces, honestly:
//! - Fragment shader: compiled from the guest's AIR by smelt-shaderc (compiler/): lowering, `isel::select_fragment`
//!   for rawtri's slot (colour vec4 of one fragment buffer DMA'd to sh1-4), `Pvr` encoding. The words replace the
//!   vendor's fragment program at [`FRAG_PROGRAM`]; the guest's exact 16 bytes of that buffer become the push
//!   constant the PDS DMA reads; the pixel the GPU should write is predicted by `isel::simulate` (both temporary
//!   models must agree). Anything the compiler refuses is refused here ([`ExecError::Shader`], with its message).
//! - Vertex shader: still not compiled. A pipeline runs only when its vertex function is in the run-time table of
//!   [`KnownShaders`]; the vendor's `tri.vert` from tri.cmd (position from index) then stands in for it, fed with the
//!   corners read from the guest's vertex buffer. Any other vertex function is refused ([`ExecError::Shader`]).
//! - Vendor bytes (tri.cmd, tri_va.bin: programs, context words, buffers) are read from `data_dir` at each submit,
//!   never stored in the repository.
//! - The target: the GPU renders into a host mapping the executor was given ([`HostRegion`], on the phone a
//!   `MAP_SHARED` memfd), wrapped with 22.0 at the vendor layout's image address. After the fence and the 13.1
//!   invalidate the pixels are copied into the texture's CPU copy (what `read_pixels` and later blits read).
//! - Hangs: a fence not signalled within `wait_ms` (default 1 s), or signalled later than `hang_us` (default 5 ms)
//!   after the kick call returned or later than `total_us` (default 20 ms) counting the kick call (PHONE-RUNS.md
//!   "Changed rules"). If the fences did signal, the picture is still invalidated and copied out first.
//!   A hang poisons the device: nothing is freed, the render node stays open and the target mapping is kept for good; the executor refuses every later submit ([`ExecError::Hung`]).

use crate::cmd::{CommandList, Executor};
use crate::objects::FnRef;
use crate::translate::{self, Missing, PassDesc};
use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::types::NsErrorText;
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Desc, Draw, Format, Layout, Target, Tiling};
use smelt_kmd::{Device, Transport};
use std::path::PathBuf;

#[allow(dead_code, unused_imports, clippy::all)]
pub(crate) mod draw {
    include!("../../smelt/smelt-cmd/examples/draw.rs");

    /// `render`'s spill buffer.
    pub(crate) const SPILL: (u64, u64) = (VA_SPILL, 0x24_0000);

    /// rawtri's GPU-only buffers for `d` (pvrpresent starts from these).
    pub(crate) fn hidden_of(d: &Desc) -> Vec<(u64, u64, u64, &'static str)> {
        hidden(d)
    }

    /// The render half of `draw`'s `job`, with the colour target wrapped from host memory instead of allocated.
    /// Same packets as `job` up to the kick except the image (22.0 + 6.16 in place of 6.8 + 6.16 + CPU map) and the
    /// 13.1 clean before the kick; then 13.1 invalidate after the fences, no 137.4 copy, and `job`'s clean-up order.
    pub(crate) mod job {
        use super::*;
        use smelt_kmd::import::{Imports, GUEST_WINDOW, WRAP_FLAGS};
        use std::time::Instant;

        /// Microseconds from just before the kick call: its return (`kick_us`, the submit ioctl), and each fence.
        /// The hang limit applies to `d3_us`, which includes the kick call.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        pub struct Timing {
            pub kick_us: u64,
            pub ta_us: u64,
            pub d3_us: u64,
            /// When this thread saw the 3D fence, where `ta_us` and `d3_us` are the kernel's times; 0 where they are this thread's.
            pub woke_us: u64,
        }

        pub enum JobError {
            Kmd(Error),
            /// Not sent ([`Extra::ask`]).
            Late(String),
            /// Not signalled in `wait_ms` (`timed_out`), or later than the hang limit. The device is poisoned.
            /// `timing`: what was measured (0 = not reached). `picture_read`: both fences signalled (too late), so the
            /// target was invalidated and handed to `read` before the device was poisoned.
            Hang { what: &'static str, after_us: u64, timed_out: bool, timing: Timing, picture_read: bool },
        }

        /// Says what a fence's error was: [`JobError::Hang`] and `ExecError::Hang` have no room for it.
        pub(crate) fn told(e: &Error) {
            eprintln!("smelt-hybrid: fence: {e}");
        }

        impl From<Error> for JobError {
            fn from(e: Error) -> Self {
                JobError::Kmd(e)
            }
        }

        /// What a replayed capture changes in `render` (pvrpresent); `Extra::default()` = rawtri's frame.
        #[derive(Default)]
        pub struct Extra<'a> {
            /// GPU-only buffers in place of `hidden(d)` (the colour target is still the one at `d.layout.image`).
            pub hidden: Option<&'a [(u64, u64, u64, &'static str)]>,
            /// TA command words in place of `build::ta(d)`; +0xa0 gets the sync prim's firmware address.
            pub ta: Option<&'a [u32]>,
            /// Where `SMELT_KICK=spill` puts the spill buffer of a job that names one itself.
            pub spill: Option<(u64, u64)>,
            /// Texture-state heap entries (va, words), written before the kick.
            pub tex_state: &'a [(u64, Vec<u32>)],
            /// More host mappings wrapped like the target (va, host address, bytes): the guest texture.
            pub imports: &'a [(u64, *mut u8, u64)],
            /// The colour target is this dma-buf (11.0) instead of the host mapping `target`, which is then not touched.
            pub target_dmabuf: Option<i32>,
            /// Pictures another driver made (11.0): va, descriptor, the whole memory's bytes.
            pub dmabufs: &'a [(u64, i32, u64)],
            /// Asked last of all, right before the kick: an error, and the job is not sent.
            pub ask: Option<&'a crate::uisession::Ask<'a>>,
        }

        /// GPU read and write, as the vendor maps its window images (6.16 flags 0x3, smelt-surface lines).
        const SCREEN_FLAGS: u64 = 0x3;

        /// How a picture that Vulkan also uses is mapped: GPU read and write, GPU cache mode 3 (bits 8-9), as the vendor's driver maps every
        /// AHardwareBuffer it imports (32 of 32 in capshare1 and capshare2) and every `VkDeviceMemory` it made (196 of 196). With 0x3, GPU
        /// uncached, Vulkan's frame was black on the phone (shadow127, shadow128). That this cures it is not shown yet (SHARED-TARGETS.md);
        /// `SMELT_PICTURE_FLAGS=3` gives the old mapping, to compare.
        pub(crate) fn picture_flags() -> u64 {
            static F: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            *F.get_or_init(|| if std::env::var("SMELT_PICTURE_FLAGS").is_ok_and(|v| v == "3") { 0x3 } else { 0x303 })
        }

        /// # Safety
        /// The target and every `extra.imports` range are live host mappings that stay mapped until this returns
        /// and, after a hang or a poisoned device, for good.
        /// `target..target + d.layout.image_size` is a live host mapping (not owned by a Rust object) that stays
        /// mapped until this returns and, if it returns [`JobError::Hang`] or the device is poisoned, for good.
        /// `read` gets the target after the fence and the invalidate, before the wrap goes away.
        pub unsafe fn render(dev: &Device, d: &Desc, snap: &Snapshot, target: *mut u8, wait_ms: i32, hang_us: u64,
            total_us: u64, extra: &Extra, read: &mut dyn FnMut(*const u8)) -> std::result::Result<Timing, JobError> {
            let mem = MemContext::new(dev)?;
            for i in 0..16u32 {
                let h = mem.open_heap(i)?;
                if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
                    return Err(Error::HeapLayout { index: i, base: h.base }.into());
                }
            }
            crate::uisession::lap("heaps");
            let mut imports = Imports::new(&mem, GUEST_WINDOW, WRAP_FLAGS);
            let bufs = BufferSet::new();
            let own_hidden = hidden(d);
            let hidden_list = extra.hidden.unwrap_or(&own_hidden);
            let use_tdm = std::env::var("SMELT_KICK_TDM").map(|v| v == "1").unwrap_or(false);
            let import_va = if use_tdm { d.layout.readback } else { d.layout.image };
            const TS_BASE: u64 = 0xf0_0001_0000;
            const TS_SIZE: u64 = 0x4000_0000;
            let has_ts_in_snap = snap.bufs.iter().any(|b| (b.flags >> 63) != 0 && b.va >= TS_BASE && b.va < TS_BASE + TS_SIZE);
            for &(va, size, flags, name) in hidden_list {
                if has_ts_in_snap && va >= TS_BASE && va < TS_BASE + TS_SIZE {
                    continue;
                }
                if let (true, Some(fd)) = (va == import_va, extra.target_dmabuf) {
                    bufs.add(mem.import_dmabuf(Place::At(va), fd, size, picture_flags(), "Picture")?);
                } else if va == import_va {
                    // SAFETY: the caller's contract for `target`.
                    unsafe { imports.import_at(va, target, size) }?;
                } else {
                    bufs.add(mem.alloc(Place::At(va), size, flags, name)?);
                }
            }
            for &(va, ptr, size) in extra.imports {
                // SAFETY: the caller's contract for `extra.imports`.
                unsafe { imports.import_at(va, ptr, size) }?;
            }
            for &(va, fd, size) in extra.dmabufs {
                bufs.add(mem.import_dmabuf(Place::At(va), fd, size, picture_flags(), "Picture")?);
            }
            let pages: Vec<u32> = (1..=0x17f).collect();
            bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
            crate::uisession::lap("gpu-only");
            let mut ts_bufs: Vec<(u64, &[u32])> = Vec::new();
            for (k, b) in snap.bufs.iter().enumerate() {
                let size = 4 * b.words.len() as u64;
                if (b.flags >> 63) != 0 && b.va >= TS_BASE && b.va < TS_BASE + TS_SIZE {
                    ts_bufs.push((b.va, &b.words));
                    continue;
                }
                let overlaps_hidden = hidden_list.iter().any(|&(va, sz, _, _)| b.va < va + sz && va < b.va + size);
                let overlaps_spill = b.va < VA_SPILL + 0x24_0000 && VA_SPILL < b.va + size;
                let overlaps_imports = extra.imports.iter().any(|&(va, _, sz)| b.va < va + sz && va < b.va + size);
                if overlaps_hidden || overlaps_spill || overlaps_imports {
                    crate::iosgpu::klog!("smelt-hybrid: skip snap.buf[{k}] va={:#x} size={:#x} (overlaps hidden/spill/imports)", b.va, size);
                    continue;
                }
                if size & 0xfff != 0 || size > 0x10_0000 || b.flags & 0x30 != 0x30 {
                    return Err(input(format!("tri_va.bin record {k}")).into());
                }
                let flags = if b.flags >> 32 != 0 { 0x333 } else { b.flags };
                let g = bufs.add(mem.alloc(Place::At(b.va), size, flags, SUB)?);
                if b.va >> 32 == 0xf0 {
                    crate::iosgpu::klog!("smelt-hybrid: snap.buf[{k}] f0-alloc va={:#x} size={:#x} flags={:#x}", b.va, size, b.flags);
                }
                let last = b.words[b.words.len() - 1];
                if !g.write_bytes(0, &bytes(&b.words)) || g.read(b.words.len() - 1) != Some(last) {
                    return Err(input(format!("readback of prepared buffer {k}")).into());
                }
            }
            crate::uisession::lap("buffers");
            if d.target.fbc() {
                mem.invalidate_fbsc_table(1)?;
            }
            let (frag, geom) = (bytes(&snap.parts["ctxF"]), bytes(&snap.parts["ctxG"]));
            let rctx = RenderContext::new(&mem, &RenderContextDesc { priority: 1, flags: 0, frag_state: &frag, geom_state: &geom,
                max_3d_deadline_ms: 0xffff_ffff, max_ta_deadline_ms: 0xffff_ffff, ccb_size: 0 })?;
            let pm = BufferSet::new();
            let pm_global = pm.add(mem.alloc(Place::At(0xfa_4000_0000), 0x41000, PM_FLAGS, PM)?);
            let change = crate::kickopts::get().map_err(|e| JobError::Kmd(input(e)))?;
            #[cfg(feature = "hybrid")]
            if let Some(why) = crate::kickopts::homeless(snap) { return Err(JobError::Kmd(input(why))) }
            let fl_global = FreeList::new(&mem, pm_global, None, 0x100, 0xd, change.global, 0x10000)?;
            let mut sync: Option<SyncBlock> = None;
            let mut sets: Vec<HwrtSet> = Vec::new();
            for i in 0..3 {
                let fl_buf = pm.add(mem.alloc(Place::At(PM_FL[i]), 0x1000, PM_FLAGS, PM)?);
                let fl_local = FreeList::new(&mem, fl_buf, Some(&fl_global), 0, 0, change.local.0, change.local.1)?;
                let ml = pm.add(mem.alloc(Place::At(PM_ML[i]), 0x2000, 0x400_0103, "MLIST")?);
                let st = pm.add(mem.alloc(Place::At(PM_ST[i]), 0x1000, 0x400_4103, "PMRenderStateBuffer")?);
                if sync.is_none() {
                    sync = Some(SyncBlock::new(dev)?);
                }
                let s = sync.as_ref().ok_or(Error::NoHandle("sync block"))?;
                for k in 0..2 {
                    s.set(i as u32 * 2 + k, 0)?;
                }
                let tails = if i == 2 && change.tails {
                    // 8 bytes a tile, as many as the TA's buffer in front of it is made for. Never an address nothing is mapped at.
                    let (at, n) = (d.layout.extra, d.layout.ta_buf_size.max(0x1000));
                    if d.layout.extra_size < n || !bufs.iter().any(|b| b.va() <= at && at + n <= b.va() + b.size()) {
                        return Err(input("SMELT_KICK: tails: the job has no buffer behind the TA's").into());
                    }
                    crate::iosgpu::klog!("smelt-hybrid: tail pointers at {at:#x}, {:#x} bytes mapped", d.layout.extra_size);
                    at
                } else { TAIL_PTR[i] };
                sets.push(HwrtSet::new(&mem, ml, st, &[tails], fl_local, &fl_global)?);
            }
            let sync = sync.ok_or(Error::NoHandle("sync block"))?;
            crate::uisession::lap("contexts");
            // Texture state (image and sampler entries, pvrtex::plan) in the heap; it cleans its own pages and lives
            // until this returns, after the fences.
            let tex_state = extra.tex_state;
            let heap = if tex_state.is_empty() && ts_bufs.is_empty() { None } else { Some(smelt_kmd::TextureStateHeap::new(&mem)?) };
            if let Some(h) = &heap {
                let ts_vas: Vec<u64> = ts_bufs.iter().map(|(va, _)| *va).collect();
                let extra_vas: Vec<u64> = tex_state.iter().map(|(va, _)| *va).collect();
                crate::iosgpu::klog!("smelt-hybrid: ts_bufs={} ({:?}) extra_tex_state={} ({:?})", ts_vas.len(), ts_vas.iter().map(|v| format!("{v:#x}")).collect::<Vec<_>>(), extra_vas.len(), extra_vas.iter().map(|v| format!("{v:#x}")).collect::<Vec<_>>());
                for (va, words) in ts_bufs {
                    h.write(va, words)?;
                }
                for (va, words) in tex_state {
                    h.write(*va, words)?;
                }
            }
            let mut d3_words = snap.parts["3D"].clone();
            let spill = if let (true, Some((va, size))) = (change.spill, extra.spill) {
                Some(smelt_kmd::SpillBuffer::new(&mem, va, size)?)
            } else if change.spill {
                let s = crate::kickopts::spill(d.target.width, d.target.height).map_err(|e| JobError::Kmd(input(e)))?;
                s.command(&mut d3_words);
                let state = bufs.iter().find(|b| b.va() <= s.state.0 && s.state.0 + 32 <= b.va() + b.size()).ok_or_else(|| input("no page for the spill buffer's image state"))?;
                if !state.write_words(((s.state.0 - state.va()) / 4) as usize, &s.state.1) {
                    return Err(input("the spill buffer's image state was not written").into());
                }
                let code = bufs.iter().find(|b| b.va() <= s.store.0 && s.store.0 + 16 <= b.va() + b.size()).ok_or_else(|| input("no store program in the job"))?;
                let at = ((s.store.0 - code.va()) / 4) as usize;
                if !(0..4).all(|i| code.read(at + i) == Some(s.store.1[i])) || !code.write_words(at, &s.store.2) {
                    return Err(input("the job's store program is not the one we know").into());
                }
                Some(smelt_kmd::SpillBuffer::new(&mem, s.va, s.size)?)
            } else { None };
            if !change.is_vendors() { crate::iosgpu::klog!("smelt-hybrid: kick changed: {change:x?}") }
            crate::uisession::lap("texstate");
            // The CPU wrote the target last (or never): write its lines back before the GPU uses the pages.
            imports.clean_all()?;
            crate::uisession::lap("clean");
            let timing = {
                let (tla, tl3) = (Timeline::new(dev, "rawtri-TA")?, Timeline::new(dev, "rawtri-3D")?);
                let mut ta_words = match extra.ta {
                    Some(w) => {
                        let mut w = w.to_vec();
                        *w.get_mut(0xa0 / 4).ok_or_else(|| input("TA command too short"))? = sync.fw_addr() + 0x10;
                        w
                    }
                    None => smelt_cmd::build::ta(d, sync.fw_addr() + 0x10).words,
                };
                if change.round8 {
                    crate::kickopts::round8(d.target.width, d.target.height, &mut ta_words, &mut d3_words).map_err(|e| JobError::Kmd(input(e)))?;
                }
                if change.scissors {
                    let (n, end) = crate::kickopts::scissors(snap, &mut ta_words, &mut d3_words).map_err(|e| JobError::Kmd(input(e)))?;
                    crate::iosgpu::klog!("smelt-hybrid: {n} changes of the scissor: their table ends at {end:#x}");
                }
                let ta = bytes(&ta_words);
                let d3 = bytes(&d3_words);
                if let Some(ask) = extra.ask {
                    ask().map_err(JobError::Late)?;
                }
                crate::uisession::lap("ask");
                let t0 = Instant::now();
                let t0_ns = smelt_kmd::transport::monotonic_ns();
                let (fta, f3d) = rctx.kick(&RenderKick { spill: spill.as_ref(),
                    hwrt: &sets[2], sync: &sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
                    update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: &tla, timeline_3d: &tl3, job_ref: 1,
                })?;
                let us = |t: Instant| t.duration_since(t0).as_micros() as u64;
                let kick_us = us(Instant::now());
                crate::uisession::lap("kick");
                let hang = |what, after_us, timed_out, timing, picture_read| JobError::Hang { what, after_us, timed_out, timing, picture_read };
                let t = Timing { kick_us, ..Timing::default() };
                fta.wait(wait_ms).map_err(|e| { told(&e); hang("TA", us(Instant::now()), true, t, false) })?;
                let ta_us = us(Instant::now());
                let t = Timing { ta_us, ..t };
                f3d.wait(wait_ms).map_err(|e| { told(&e); hang("3D", us(Instant::now()), true, t, false) })?;
                if let Some(s) = f3d.status() {
                    crate::uisession::say("fence", s as u64);
                }
                let d3_us = us(Instant::now());
                let mut t = Timing { d3_us, ..t };
                // As a session: the limits are the GPU's, by the kernel's own times of the fences where it gives them (shadow113 was
                // stopped by a busy CPU).
                if let (Some(a), Some(b)) = (fta.signalled_at(), f3d.signalled_at()) {
                    t = Timing { woke_us: d3_us, ta_us: a.saturating_sub(t0_ns) / 1000, d3_us: b.saturating_sub(t0_ns) / 1000, ..t };
                }
                let d3_us = t.d3_us;
                // PHONE-RUNS "Changed rules": a fence later than hang_us after the kick call returned, or later than
                // total_us counting the kick call, stops everything.
                if d3_us.saturating_sub(kick_us) > hang_us || d3_us > total_us {
                    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
                    let read_ok = imports.invalidate_all().is_ok();
                    if read_ok {
                        read(target);
                    }
                    dev.poison(Error::FenceTimeout("render signalled after the hang limit"));
                    return Err(hang("3D", d3_us, false, t, read_ok));
                }
                if use_tdm {
                    if let Some(tdm_words) = snap.parts.get("TDM") {
                        let tctx = smelt_kmd::TransferContext::new(&mem, 1, 4, 0xffff_ffff, 0x10)?;
                        let tlt = Timeline::new(dev, "rawtri-TDM")?;
                        let ftdm = tctx.submit(&bytes(tdm_words), &tlt, 1, 0, "TDM")?;
                        ftdm.wait(wait_ms).map_err(|_| hang("TDM", us(Instant::now()), true, t, false))?;
                    }
                }
                t
            };
            crate::uisession::lap("gpu");
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            imports.invalidate_all()?;
            read(target);
            crate::uisession::lap("invalidate");
            while let Some(s) = sets.pop() {
                drop(s);
            }
            drop(sets);
            drop(fl_global);
            drop(rctx);
            drop(sync);
            drop(pm);
            drop(imports);
            drop(bufs);
            drop(heap);
            drop(mem);
            crate::uisession::lap("free");
            Ok(timing)
        }

        /// `render`'s connection, address space and contexts by themselves, for a session of UI passes (`uisession`): made once, used by one job at a
        /// time, taken down in `render`'s order. What it lends is `'static` only on paper: nothing of it may outlive [`Ground::close`], and
        /// without that call it stays for good.
        pub(crate) struct Ground {
            pub mem: &'static MemContext<'static>,
            pub bufs: &'static BufferSet<'static>,
            pub imports: Imports<'static>,
            pub heap: Option<smelt_kmd::TextureStateHeap<'static>>,
            /// Kept for all kicks; None: each kick makes its own, as `render`.
            pub timelines: Option<(Timeline<'static>, Timeline<'static>)>,
            /// GPU-only buffers, the target and the spill buffer: where nothing of a job's may lie.
            pub hidden: Vec<(u64, u64)>,
            dev: &'static Device,
            pm: &'static BufferSet<'static>,
            lists: Option<(&'static FreeList<'static>, RenderContext<'static>, Vec<HwrtSet<'static>>, SyncBlock<'static>)>,
        }

        /// A kick of a [`Ground`] on its way: its fences, their timelines, and when it was given to the kernel.
        pub(crate) struct Flight {
            pub ta: smelt_kmd::Fence<'static>,
            pub d3: smelt_kmd::Fence<'static>,
            _timelines: Option<(Timeline<'static>, Timeline<'static>)>,
            pub began: Instant,
            pub began_ns: u64,
            pub kick_us: u64,
            /// How many fences the kernel was told to wait for: one that was done by then is not among them.
            pub waits: usize,
        }

        fn lend<T>(x: T) -> &'static T {
            Box::leak(Box::new(x))
        }

        impl Ground {
            /// The connection, the address space, the buffers only the GPU uses, and `target`, if there is one, at `d`'s image address.
            ///
            /// # Safety
            /// `target` is a live mapping of `d.layout.image_size` bytes that stays until [`Ground::close`] returned; for good without that call.
            pub(crate) unsafe fn open(t: Box<dyn Transport>, d: &Desc, snap: &Snapshot, target: Option<*mut u8>) -> Result<Ground> {
                let dev = lend(Device::connect(t)?);
                let mem = lend(MemContext::new(dev)?);
                for i in 0..16u32 {
                    let h = mem.open_heap(i)?;
                    if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
                        return Err(Error::HeapLayout { index: i, base: h.base });
                    }
                }
                let bufs = lend(BufferSet::new());
                let only = gpu_only(d, snap);
                for &(va, size, flags, name) in &only {
                    bufs.add(mem.alloc(Place::At(va), size, flags, name)?);
                }
                let mut imports = Imports::new(mem, GUEST_WINDOW, WRAP_FLAGS);
                if let Some(target) = target {
                    // SAFETY: the caller's contract.
                    unsafe { imports.import_at(d.layout.image, target, d.layout.image_size) }?;
                }
                let pages: Vec<u32> = (1..=0x17f).collect();
                bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
                Ok(Ground { mem, bufs, imports, heap: None, timelines: None, hidden: places(d, snap), dev, pm: lend(BufferSet::new()), lists: None })
            }

            /// The contexts, free lists and data sets, after the job's buffers as in `render`. `tails`: the tail pointer array of the data set
            /// that is used.
            pub(crate) fn contexts(&mut self, frag: &[u8], geom: &[u8], tails: u64) -> Result<()> {
                let (mem, pm) = (self.mem, self.pm);
                let rctx = RenderContext::new(mem, &RenderContextDesc { priority: 1, flags: 0, frag_state: frag, geom_state: geom,
                    max_3d_deadline_ms: 0xffff_ffff, max_ta_deadline_ms: 0xffff_ffff, ccb_size: 0 })?;
                let pm_global = pm.add(mem.alloc(Place::At(0xfa_4000_0000), 0x41000, PM_FLAGS, PM)?);
                let global = lend(FreeList::new(mem, pm_global, None, 0x100, 0xd, 0x200, 0x10000)?);
                let sync = SyncBlock::new(self.dev)?;
                let tails = [[TAIL_PTR[0]], [TAIL_PTR[1]], [tails]];
                let mut sets = Vec::new();
                for i in 0..3 {
                    let list = pm.add(mem.alloc(Place::At(PM_FL[i]), 0x1000, PM_FLAGS, PM)?);
                    let local = FreeList::new(mem, list, Some(global), 0, 0, 0x4a, 0x60)?;
                    let ml = pm.add(mem.alloc(Place::At(PM_ML[i]), 0x2000, 0x400_0103, "MLIST")?);
                    let st = pm.add(mem.alloc(Place::At(PM_ST[i]), 0x1000, 0x400_4103, "PMRenderStateBuffer")?);
                    sets.push(HwrtSet::new(mem, ml, st, &tails[i], local, global)?);
                }
                self.lists = Some((global, rctx, sets, sync));
                Ok(())
            }

            /// Where [`contexts`](Self::contexts) has the tail pointer array in every job that ran so far: over pm4's TA state record.
            pub(crate) const OLD_TAILS: u64 = TAIL_PTR[2];

            /// Another driver's memory of `len` bytes at `va`, whole; for the GPU alone.
            pub(crate) fn import(&self, va: u64, fd: i32, len: u64) -> Result<smelt_kmd::Buffer<'static>> {
                self.mem.import_dmabuf(Place::At(va), fd, len, picture_flags(), "Picture")
            }

            /// Gives the job in this memory to the kernel. Nothing of the job before it may still run. `ta`: its TA command, if not
            /// `build::ta(d)`. `after`: jobs of other connections of ours that must be done first; the GPU waits for them.
            /// `file`: another driver's sync file instead (`uisession::Session::kick_behind_another_driver`).
            pub(crate) fn kick(&self, d: &Desc, d3: &[u32], ta: &[u32], job: u32, after: &[&smelt_kmd::Fence], file: Option<std::os::fd::BorrowedFd>, spill: Option<&smelt_kmd::SpillBuffer>, pixels: bool) -> Result<Flight> {
                let (_, rctx, sets, sync) = self.lists.as_ref().ok_or(Error::NoHandle("contexts"))?;
                for k in 0..2 {
                    sync.set(4 + k, 0)?;
                }
                let own = if self.timelines.is_none() { Some(self.new_timelines()?) } else { None };
                let (tla, tl3) = self.timelines.as_ref().or(own.as_ref()).ok_or(Error::NoHandle("timelines"))?;
                let mut ta = if ta.is_empty() { smelt_cmd::build::ta(d, 0).words } else { ta.to_vec() };
                *ta.get_mut(0xa0 / 4).ok_or_else(|| input("TA command too short"))? = sync.fw_addr() + 0x10;
                let (ta, d3) = (bytes(&ta), bytes(d3));
                let after = match file {
                    None => smelt_kmd::Fence::after(after)?,
                    Some(f) if after.is_empty() => smelt_kmd::After::another_drivers_file(self.dev, f)?,
                    Some(_) => return Err(input("a kick behind jobs of ours and another driver's")),
                };
                crate::uisession::lap("before-kick");
                let (began, began_ns) = (Instant::now(), smelt_kmd::transport::monotonic_ns());
                let kick = RenderKick { spill,
                    hwrt: &sets[2], sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
                    update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: tla, timeline_3d: tl3, job_ref: job,
                };
                let (fta, f3d) = match &after {
                    Some(a) if pixels => rctx.kick_pixels_after(&kick, a)?,
                    a => rctx.kick_after(&kick, a.as_ref())?,
                };
                Ok(Flight { ta: fta, d3: f3d, _timelines: own, began, began_ns, kick_us: began.elapsed().as_micros() as u64, waits: after.map_or(0, |a| a.count) })
            }

            /// What the kernel says of a sync file, whosever it is, and when it was done.
            pub(crate) fn status(&self, file: std::os::fd::BorrowedFd) -> Option<i32> {
                self.dev.transport().status(std::os::fd::AsRawFd::as_raw_fd(&file))
            }
            pub(crate) fn signalled_at(&self, file: std::os::fd::BorrowedFd) -> Option<u64> {
                self.dev.transport().signalled_at(std::os::fd::AsRawFd::as_raw_fd(&file))
            }

            pub(crate) fn new_timelines(&self) -> Result<(Timeline<'static>, Timeline<'static>)> {
                Ok((Timeline::new(self.dev, "smelt-TA")?, Timeline::new(self.dev, "smelt-3D")?))
            }

            /// Memory of this process at `va`, for the GPU to read: another job's target.
            ///
            /// # Safety
            /// As [`Ground::open`]'s target, until the buffer is dropped; for good after a hang.
            pub(crate) unsafe fn wrap(&self, va: u64, ptr: *mut u8, len: u64) -> Result<Buffer<'static>> {
                // SAFETY: the caller's contract.
                unsafe { self.mem.wrap_host(Place::At(va), ptr, len, WRAP_FLAGS) }
            }

            /// [`Ground::wrap`] of memory that is iOS's: mapped so that the GPU cannot write there, whatever a job says.
            ///
            /// # Safety
            /// As [`Ground::wrap`].
            pub(crate) unsafe fn wrap_to_read(&self, va: u64, ptr: *mut u8, len: u64) -> Result<Buffer<'static>> {
                // SAFETY: the caller's contract.
                unsafe { self.mem.wrap_host_to_read(Place::At(va), ptr, len, WRAP_FLAGS) }
            }

            /// Nothing is freed any more: a fence came too late.
            pub(crate) fn poison(&self) {
                self.dev.poison(Error::FenceTimeout("render signalled after the hang limit"));
            }

            /// Takes everything down in `render`'s order and closes the connection.
            ///
            /// # Safety
            /// Nothing of it runs on the GPU, and the caller has let go of every buffer it borrowed.
            pub(crate) unsafe fn close(self) -> Result<()> {
                // SAFETY: made by `lend`, given back once; every borrower is dropped before what it borrows.
                unsafe fn back<T>(x: &'static T) {
                    drop(unsafe { Box::from_raw(x as *const T as *mut T) });
                }
                let Ground { mem, bufs, imports, heap, timelines, dev, pm, lists, .. } = self;
                drop(timelines);
                unsafe {
                    if let Some((global, rctx, mut sets, sync)) = lists {
                        while let Some(s) = sets.pop() {
                            drop(s);
                        }
                        back(global);
                        drop(rctx);
                        drop(sync);
                    }
                    back(pm);
                    drop(imports);
                    back(bufs);
                    drop(heap);
                    back(mem);
                    Box::from_raw(dev as *const Device as *mut Device).close()
                }
            }
        }

        /// Where a job for `d` may have nothing of its own: the GPU-only buffers, the target, the spill buffer.
        pub(crate) fn places(d: &Desc, snap: &Snapshot) -> Vec<(u64, u64)> {
            gpu_only(d, snap).iter().map(|h| (h.0, h.1)).chain([(d.layout.image, d.layout.image_size), (VA_SPILL, 0x24_0000)]).collect()
        }

        /// How many frames' buffers are read back to learn which ones the GPU writes.
        const LEARN: u32 = 3;

        /// One prepared buffer of a session: what it should hold before a kick.
        struct Kept {
            va: u64,
            words: Vec<u32>,
            /// None: a texture-state page (written through the heap).
            buf: Option<&'static smelt_kmd::Buffer<'static>>,
            /// The GPU writes it (seen in the first frames): written whole before each kick.
            gpu_writes: bool,
        }

        /// A guest texture of a session's frame.
        #[derive(Debug, Clone, Copy)]
        pub struct Tex {
            pub va: u64,
            /// Its host mapping; not used with `dmabuf`.
            pub ptr: *mut u8,
            pub len: u64,
            /// The memory it is in instead (11.0): its number, and an open descriptor.
            pub dmabuf: Option<(u64, i32)>,
        }

        /// `render`'s connection, contexts, free lists and buffers, made once and used for many frames of the same layout
        /// (the same buffers at the same addresses): each frame writes the words that changed. The frames are strictly one
        /// after the other (each waits its fences). Everything is made for the process's life (leaked): it ends with the
        /// process, as after a hang.
        pub struct Session {
            dev: &'static Device,
            mem: &'static MemContext<'static>,
            rctx: RenderContext<'static>,
            sets: Vec<HwrtSet<'static>>,
            sync: SyncBlock<'static>,
            heap: Option<smelt_kmd::TextureStateHeap<'static>>,
            kept: Vec<Kept>,
            imports: Imports<'static>,
            /// (GPU address, host address, bytes, index in `imports`).
            wraps: Vec<(u64, u64, u64, usize)>,
            /// The frames' dma-bufs, one a GPU address: (address, number, bytes, import). Kept between frames; one gives way when
            /// its address gets another's, all frames before that being done.
            frames_in: Vec<(u64, u64, u64, smelt_kmd::Buffer<'static>)>,
            contexts: (Vec<u8>, Vec<u8>),
            hidden: Vec<(u64, u64)>,
            frames: u32,
        }
        // SAFETY: the raw pointers inside (CPU mappings, host addresses) belong to the session alone, which is used under the
        // executor's lock by one thread at a time; the kernel calls take no thread's identity.
        unsafe impl Send for Session {}

        const TS: (u64, u64) = (0xf0_0001_0000, 0x4000_0000);
        pub(crate) fn is_ts(b: &smelt_cmd::snap::Buf) -> bool {
            b.flags >> 63 != 0 && b.va >= TS.0 && b.va < TS.0 + TS.1
        }
        /// `hidden(d)` without the target and, with texture-state pages in the snapshot, without that window (as `render`).
        fn gpu_only(d: &Desc, snap: &Snapshot) -> Vec<(u64, u64, u64, &'static str)> {
            let ts = snap.bufs.iter().any(is_ts);
            let depth = crate::pvrexec::depth_buffer().map(|(va, size)| (va, size, 0x3, "Depth"));
            hidden(d).into_iter().filter(|h| h.0 != d.layout.image && !(ts && h.0 >= TS.0 && h.0 < TS.0 + TS.1)).chain(depth).collect()
        }
        /// A buffer of the job's that a session would not hold, or a texture's address would hide, and what lies there: its GPU
        /// would read zeros or another's bytes at the address. shadow125 hung on one, the draw's state block. A page the draw no
        /// longer reads may lie under the target, which keeps the address mapped (1321 frames of shadow124 were so).
        pub fn lost(d: &Desc, snap: &Snapshot, textures: &[Tex]) -> Option<String> {
            let mut over: Vec<(u64, u64, &str)> = gpu_only(d, snap).iter().map(|h| (h.0, h.1, h.3)).collect();
            over.extend([(d.layout.image, d.layout.image_size, "the target"), (VA_SPILL, 0x24_0000, "the spill buffer")]);
            over.extend(textures.iter().map(|t| (t.va, t.len, "a texture")));
            snap.bufs.iter().filter(|b| !is_ts(b)).find_map(|b| {
                let r = (b.va, 4 * b.words.len() as u64);
                let o = over.iter().find(|o| overlap(r, (o.0, o.1)))?;
                if o.0 == d.layout.image && r.0 >= o.0 && r.0 + r.1 <= o.0 + o.1 && crate::guest_tex::unread(snap, b.va) {
                    return None;
                }
                Some(format!("the job's buffer {:#x} lies under {} ({:#x}+{:#x})", b.va, o.2, o.0, o.1))
            })
        }
        fn overlap(a: (u64, u64), b: (u64, u64)) -> bool {
            a.0 < b.0 + b.1 && b.0 < a.0 + a.1
        }
        /// The snapshot's buffers a session holds: those `render` allocates, in order.
        fn wanted<'s>(d: &Desc, snap: &'s Snapshot, hidden: &[(u64, u64, u64, &'static str)]) -> Vec<&'s smelt_cmd::snap::Buf> {
            let image = (d.layout.image, d.layout.image_size);
            snap.bufs.iter().filter(|b| {
                let r = (b.va, 4 * b.words.len() as u64);
                is_ts(b) || !(overlap(r, image) || overlap(r, (VA_SPILL, 0x24_0000)) || hidden.iter().any(|h| overlap(r, (h.0, h.1))))
            }).collect()
        }

        /// A buffer of the job's that a session cannot hold: no whole pages, over 1 MiB, or not for the CPU. To be asked before there is a connection, so that
        /// the job is refused and the executor goes on.
        pub fn unheld(d: &Desc, snap: &Snapshot) -> Option<String> {
            let hid = gpu_only(d, snap);
            wanted(d, snap, &hid).into_iter().filter(|b| !is_ts(b)).find_map(|b| {
                let size = 4 * b.words.len() as u64;
                (size & 0xfff != 0 || size > 0x10_0000 || b.flags & 0x30 != 0x30)
                    .then(|| format!("the job's buffer {:#x} ({size:#x} bytes, flags {:#x}) is none a session can hold", b.va, b.flags))
            })
        }

        impl Session {
            pub fn new(dev: Device, d: &Desc, snap: &Snapshot) -> std::result::Result<Session, JobError> {
                if let Some(why) = unheld(d, snap) {
                    return Err(input(why).into());
                }
                let dev: &'static Device = Box::leak(Box::new(dev));
                let mem: &'static MemContext<'static> = Box::leak(Box::new(MemContext::new(dev)?));
                for i in 0..16u32 {
                    let h = mem.open_heap(i)?;
                    if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
                        return Err(Error::HeapLayout { index: i, base: h.base }.into());
                    }
                }
                let bufs: &'static BufferSet<'static> = Box::leak(Box::new(BufferSet::new()));
                let hid = gpu_only(d, snap);
                for &(va, size, flags, name) in &hid {
                    bufs.add(mem.alloc(Place::At(va), size, flags, name)?);
                }
                let pages: Vec<u32> = (1..=0x17f).collect();
                bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
                let mut kept = Vec::new();
                for b in wanted(d, snap, &hid) {
                    let size = 4 * b.words.len() as u64;
                    let buf = if is_ts(b) {
                        None
                    } else {
                        let flags = if b.flags >> 32 != 0 { 0x333 } else { b.flags };
                        let g = bufs.add(mem.alloc(Place::At(b.va), size, flags, SUB)?);
                        if !g.write_bytes(0, &bytes(&b.words)) || g.read(b.words.len() - 1) != b.words.last().copied() {
                            return Err(input(format!("session: readback of buffer {:#x}", b.va)).into());
                        }
                        Some(g)
                    };
                    kept.push(Kept { va: b.va, words: b.words.clone(), buf, gpu_writes: false });
                }
                if d.target.fbc() {
                    mem.invalidate_fbsc_table(1)?;
                }
                let contexts = (bytes(&snap.parts["ctxF"]), bytes(&snap.parts["ctxG"]));
                let rctx = RenderContext::new(mem, &RenderContextDesc { priority: 1, flags: 0, frag_state: &contexts.0, geom_state: &contexts.1,
                    max_3d_deadline_ms: 0xffff_ffff, max_ta_deadline_ms: 0xffff_ffff, ccb_size: 0 })?;
                let pm: &'static BufferSet<'static> = Box::leak(Box::new(BufferSet::new()));
                let pm_global = pm.add(mem.alloc(Place::At(0xfa_4000_0000), 0x41000, PM_FLAGS, PM)?);
                let fl_global: &'static FreeList<'static> = Box::leak(Box::new(FreeList::new(mem, pm_global, None, 0x100, 0xd, 0x200, 0x10000)?));
                let sync = SyncBlock::new(dev)?;
                let mut sets = Vec::new();
                for i in 0..3 {
                    let fl_buf = pm.add(mem.alloc(Place::At(PM_FL[i]), 0x1000, PM_FLAGS, PM)?);
                    let fl_local = FreeList::new(mem, fl_buf, Some(fl_global), 0, 0, 0x4a, 0x60)?;
                    let ml = pm.add(mem.alloc(Place::At(PM_ML[i]), 0x2000, 0x400_0103, "MLIST")?);
                    let st = pm.add(mem.alloc(Place::At(PM_ST[i]), 0x1000, 0x400_4103, "PMRenderStateBuffer")?);
                    sets.push(HwrtSet::new(mem, ml, st, &TAIL_PTR[i..i + 1], fl_local, fl_global)?);
                }
                let heap = if kept.iter().any(|k| k.buf.is_none()) { Some(smelt_kmd::TextureStateHeap::new(mem)?) } else { None };
                if let Some(h) = &heap {
                    for k in kept.iter().filter(|k| k.buf.is_none()) {
                        h.write(k.va, &k.words)?;
                    }
                }
                Ok(Session { dev, mem, rctx, sets, sync, heap, kept, imports: Imports::new(mem, GUEST_WINDOW, WRAP_FLAGS), wraps: Vec::new(), frames_in: Vec::new(),
                    contexts, hidden: hid.iter().map(|h| (h.0, h.1)).collect(), frames: 0 })
            }

            /// Whether `snap` for `d` has this session's buffers and contexts, so only words differ.
            pub fn fits(&self, d: &Desc, snap: &Snapshot) -> bool {
                let hid = gpu_only(d, snap);
                let w = wanted(d, snap, &hid);
                self.hidden.iter().copied().eq(hid.iter().map(|h| (h.0, h.1)))
                    && w.len() == self.kept.len()
                    && w.iter().zip(&self.kept).all(|(b, k)| b.va == k.va && b.words.len() == k.words.len())
                    && self.contexts == (bytes(&snap.parts["ctxF"]), bytes(&snap.parts["ctxG"]))
            }

            /// Imports the dma-bufs of `textures` that the session does not hold at their addresses yet. To be called before
            /// `frame`, with nothing of the session's running (each frame waits its fences). An error: the kernel or the address
            /// table refused, and nothing was submitted. The CPU never writes this memory through a cache, so nothing is cleaned.
            pub fn bring(&mut self, textures: &[Tex]) -> std::result::Result<(), String> {
                for t in textures {
                    let Some((id, fd)) = t.dmabuf else { continue };
                    if let Some(i) = self.frames_in.iter().position(|f| f.0 == t.va) {
                        if (self.frames_in[i].1, self.frames_in[i].2) == (id, t.len) {
                            continue;
                        }
                        drop(self.frames_in.swap_remove(i));
                    }
                    let began = Instant::now();
                    let b = self.mem.import_dmabuf(Place::At(t.va), fd, t.len, picture_flags(), "Frame")
                        .map_err(|e| format!("import of frame buffer {id} at {:#x}: {e}", t.va))?;
                    self.frames_in.push((t.va, id, t.len, b));
                    crate::iosgpu::klog!("smelt-hybrid: session: frame buffer {id} imported at {:#x} with flags {:#x}, {} us, {} held", t.va, picture_flags(), began.elapsed().as_micros(),
                        self.frames_in.len());
                }
                Ok(())
            }

            /// Gives back the frames' dma-bufs: the session is not used again.
            pub fn let_go(&mut self) {
                self.frames_in.clear();
            }

            /// One frame into the dma-buf `screen`. A guest texture is wrapped the first time it is seen and cleaned each time.
            ///
            /// # Safety
            /// Each of `textures` is a live mapping that stays for the process's life, or was brought in ([`Session::bring`]).
            pub unsafe fn frame(&mut self, d: &Desc, snap: &Snapshot, textures: &[Tex], screen: i32, wait_ms: i32, hang_us: u64,
                total_us: u64) -> std::result::Result<Timing, JobError> {
                for (b, k) in wanted(d, snap, &gpu_only(d, snap)).into_iter().zip(&mut self.kept) {
                    let Some(g) = k.buf else {
                        if b.words != k.words {
                            self.heap.as_ref().ok_or_else(|| input("session: no texture-state heap"))?.write(k.va, &b.words)?;
                            k.words.clone_from(&b.words);
                        }
                        continue;
                    };
                    for (i, (&new, old)) in b.words.iter().zip(&mut k.words).enumerate() {
                        if new != *old || k.gpu_writes {
                            g.write(i, new);
                            *old = new;
                        }
                    }
                }
                for &Tex { va, ptr, len, .. } in textures.iter().filter(|t| t.dmabuf.is_none()) {
                    let i = match self.wraps.iter().find(|w| (w.0, w.1, w.2) == (va, ptr as u64, len)) {
                        Some(w) => w.3,
                        None => {
                            // SAFETY: the caller's contract.
                            let i = unsafe { self.imports.import_at(va, ptr, len) }?.region;
                            self.wraps.push((va, ptr as u64, len, i));
                            i
                        }
                    };
                    let b = self.imports.buffer(i).ok_or_else(|| input("session: wrap"))?;
                    b.cache_op(smelt_kmd::CacheOp::Clean, ptr, 0, len)?;
                }
                let target = self.mem.import_dmabuf(Place::At(d.layout.image), screen, d.layout.image_size, SCREEN_FLAGS, "Screen")?;
                for k in 0..2 {
                    self.sync.set(4 + k, 0)?;
                }
                let t = {
                    let (tla, tl3) = (Timeline::new(self.dev, "smelt-TA")?, Timeline::new(self.dev, "smelt-3D")?);
                    let ta = smelt_cmd::build::ta(d, self.sync.fw_addr() + 0x10).bytes();
                    let d3 = bytes(&snap.parts["3D"]);
                    let t0 = Instant::now();
                    let t0_ns = smelt_kmd::transport::monotonic_ns();
                    let us = |t: Instant| t.duration_since(t0).as_micros() as u64;
                    let (fta, f3d) = self.rctx.kick(&RenderKick { spill: None,
                        hwrt: &self.sets[2], sync: &self.sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
                        update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: &tla, timeline_3d: &tl3, job_ref: self.frames + 1,
                    })?;
                    let mut t = Timing { kick_us: us(Instant::now()), ..Timing::default() };
                    let late = |what, t: Timing| JobError::Hang { what, after_us: us(Instant::now()), timed_out: true, timing: t, picture_read: false };
                    if fta.wait(wait_ms).is_err() {
                        std::mem::forget(target);
                        return Err(late("TA", t));
                    }
                    t.ta_us = us(Instant::now());
                    if f3d.wait(wait_ms).is_err() {
                        std::mem::forget(target);
                        return Err(late("3D", t));
                    }
                    t.d3_us = us(Instant::now());
                    // The limits are the GPU's: the kernel's own times of the two fences, where it gives them, not when the
                    // scheduler let this thread run again.
                    if let (Some(a), Some(b)) = (fta.signalled_at(), f3d.signalled_at()) {
                        t.woke_us = t.d3_us;
                        t.ta_us = a.saturating_sub(t0_ns) / 1000;
                        t.d3_us = b.saturating_sub(t0_ns) / 1000;
                    }
                    t
                };
                if t.d3_us.saturating_sub(t.kick_us) > hang_us || t.d3_us > total_us {
                    // The same limits as `render`: the frame came, too late.
                    self.dev.poison(Error::FenceTimeout("render signalled after the hang limit"));
                    std::mem::forget(target);
                    return Err(JobError::Hang { what: "3D", after_us: t.d3_us, timed_out: false, timing: t, picture_read: false });
                }
                drop(target);
                self.frames += 1;
                if self.frames <= LEARN {
                    self.learn();
                }
                Ok(t)
            }

            /// Finds the buffers the GPU wrote in the frame just done.
            fn learn(&mut self) {
                for k in self.kept.iter_mut().filter(|k| !k.gpu_writes) {
                    let Some(g) = k.buf else { continue };
                    let n = (0..k.words.len()).filter(|&i| g.read(i) != Some(k.words[i])).count();
                    if n > 0 {
                        k.gpu_writes = true;
                        eprintln!("smelt-hybrid: session: the GPU wrote {n} words of buffer {:#x} ({:#x} bytes): written anew each frame", k.va, 4 * k.words.len());
                    }
                }
            }

            /// [`crate::kickopts::crowded`] for the memory as `changes` would leave it.
            pub fn crowded(&self, d: &Desc, parts: &Snapshot, changes: &[(u64, Vec<u32>)]) -> Option<String> {
                let rd = |a: u64, n: usize| {
                    let k = self.kept.iter().find(|k| a >= k.va && a + 4 * n as u64 <= k.va + 4 * k.words.len() as u64)?;
                    let at = ((a - k.va) / 4) as usize;
                    let mut w = k.words[at..at + n].to_vec();
                    for (va, new) in changes {
                        for (i, x) in new.iter().enumerate() {
                            let there = va + 4 * i as u64;
                            if there >= a && there < a + 4 * n as u64 { w[((there - a) / 4) as usize] = *x }
                        }
                    }
                    Some(w)
                };
                crate::kickopts::crowded(d, parts.parts.get("3D")?, &rd)
            }

            /// [`Session::frame`] for the very job of the frame before it but for `changes` (address, words): no compare of the
            /// buffers. `parts` is that job's snapshot without its buffers. None, with nothing done: a change lies in no buffer of
            /// the session.
            ///
            /// # Safety
            /// As [`Session::frame`].
            pub unsafe fn frame_with_changes(&mut self, d: &Desc, parts: &Snapshot, changes: &[(u64, Vec<u32>)], textures: &[Tex],
                screen: i32, wait_ms: i32, hang_us: u64, total_us: u64) -> std::result::Result<Option<Timing>, JobError> {
                let place = |kept: &[Kept], va: u64, n: usize| kept.iter()
                    .position(|k| va >= k.va && va % 4 == 0 && va + 4 * n as u64 <= k.va + 4 * k.words.len() as u64)
                    .map(|i| (i, ((va - kept[i].va) / 4) as usize));
                if !parts.bufs.is_empty() || changes.iter().any(|(va, w)| place(&self.kept, *va, w.len()).is_none()) {
                    return Ok(None);
                }
                for (va, words) in changes {
                    let Some((i, at)) = place(&self.kept, *va, words.len()) else { return Ok(None) };
                    let k = &mut self.kept[i];
                    if k.words[at..at + words.len()] == **words {
                        continue;
                    }
                    k.words[at..at + words.len()].copy_from_slice(words);
                    match k.buf {
                        Some(g) => words.iter().enumerate().for_each(|(j, &x)| { g.write(at + j, x); }),
                        None => self.heap.as_ref().ok_or_else(|| input("session: no texture-state heap"))?.write(k.va, &k.words)?,
                    }
                }
                // What the GPU writes is written whole, as `frame` does.
                for k in self.kept.iter().filter(|k| k.gpu_writes) {
                    if let Some(g) = k.buf {
                        k.words.iter().enumerate().for_each(|(i, &x)| { g.write(i, x); });
                    }
                }
                // With no buffers in `parts`, `frame` has none to compare: the rest of it is the same.
                // SAFETY: the caller's contract.
                unsafe { self.frame(d, parts, textures, screen, wait_ms, hang_us, total_us) }.map(Some)
            }
        }

        #[cfg(test)]
        mod session_tests {
            use super::*;
            use smelt_cmd::snap::Buf;

            /// The buffers a session keeps are `render`'s: none under the target, the spill buffer or a GPU-only buffer.
            #[test]
            fn a_session_keeps_the_buffers_render_allocates() {
                let d = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Rgba8 });
                let b = |va, flags| Buf { va, flags, words: vec![0; 0x400] };
                let hid = hidden(&d);
                let snap = Snapshot { parts: Default::default(), bufs: vec![b(0xda_0001_a000, 0x333), b(d.layout.image + 0x1000, 0x333), b(VA_SPILL, 0x333),
                    b(hid[0].0, 0x333), b(TS.0, 1 << 63 | 0x1833)] };
                let got: Vec<u64> = wanted(&d, &snap, &gpu_only(&d, &snap)).iter().map(|b| b.va).collect();
                assert_eq!(got, [0xda_0001_a000, TS.0]);
                // Each it would not keep is named; one more, and the frame is refused.
                let one = |b: &Buf| Snapshot { parts: Default::default(), bufs: vec![b.clone()] };
                let why = |i: usize| lost(&d, &one(&snap.bufs[i]), &[Tex { va: 0xda_0001_a800, ptr: std::ptr::null_mut(), len: 0x1000, dmabuf: None }]);
                assert!(why(0).unwrap().contains("a texture") && why(1).unwrap().contains("the target") && why(2).unwrap().contains("the spill"));
                assert!(why(3).is_some() && why(4).is_none());
                assert_eq!(lost(&d, &one(&snap.bufs[0]), &[]), None);
                // The scratch draw's vertices, once replaced, may lie under the target; nothing else, and nowhere else.
                let mut under = one(&b(d.layout.image + 0x7_3000, 0x333));
                assert!(lost(&d, &under, &[]).is_some());
                let pushed = |va: u64| vec![(va - 0x8000_0000) as u32, 0x7f];
                under.parts.insert(crate::guest_tex::UNREAD, pushed(d.layout.image + 0x7_0000));
                assert_eq!(lost(&d, &under, &[]), None);
                under.parts.insert(crate::guest_tex::UNREAD, pushed(d.layout.image + 0x6_3000));
                assert!(lost(&d, &under, &[]).is_some());
                under.bufs[0].va = VA_SPILL;
                under.parts.insert(crate::guest_tex::UNREAD, pushed(VA_SPILL));
                assert!(lost(&d, &under, &[]).unwrap().contains("the spill"));
            }

            /// The recorder, which notes the descriptors imported (each of 0x530000 bytes, the screen's of the target's) and the kicks,
            /// and refuses descriptor 9.
            struct Fds(smelt_kmd::transport::Recorder, std::sync::Arc<std::sync::Mutex<Vec<i32>>>, std::sync::Arc<std::sync::Mutex<Vec<()>>>);
            impl smelt_kmd::Transport for Fds {
                fn drm_version(&self, v: &mut smelt_kmd::abi::DrmVersion) -> std::result::Result<(), i32> {
                    self.0.drm_version(v)
                }
                fn bridge(&self, call: &smelt_kmd::abi::Call, input: &[u8], output: &mut [u8]) -> std::result::Result<(), i32> {
                    if (call.group, call.func) == (11, 0) {
                        let at = std::mem::offset_of!(smelt_kmd::abi::InImportDmaBuf, fd);
                        let fd = i32::from_le_bytes(input[at..at + 4].try_into().unwrap());
                        self.1.lock().unwrap().push(fd);
                        if fd == 9 {
                            return Err(22);
                        }
                    }
                    if (call.group, call.func) == (130, 10) {
                        self.2.lock().unwrap().push(());
                    }
                    self.0.bridge(call, input, output)?;
                    if (call.group, call.func) == (11, 0) {
                        let size = if self.1.lock().unwrap().last() == Some(&3) { 0x52_e000u64 } else { 0x53_0000 };
                        output[8..16].copy_from_slice(&size.to_le_bytes());
                    }
                    Ok(())
                }
                fn map(&self, pmr: u64, size: usize) -> std::result::Result<*mut u8, i32> {
                    self.0.map(pmr, size)
                }
                unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
                    // SAFETY: the caller's contract.
                    unsafe { self.0.unmap(ptr, size) }
                }
                fn open_timeline(&self, name: &[u8; 32]) -> std::result::Result<i32, i32> {
                    self.0.open_timeline(name)
                }
                fn poll(&self, fd: i32, timeout_ms: i32) -> std::result::Result<bool, i32> {
                    self.0.poll(fd, timeout_ms)
                }
                fn close(&self, fd: i32) {
                    self.0.close(fd)
                }
            }

            /// A frame's dma-buf is imported once and kept; another at its address takes its place; after a refused
            /// import nothing is submitted, no session made and no connection opened.
            #[test]
            fn a_frames_dma_buf_is_imported_once_and_nothing_follows_a_refusal() {
                use crate::pvrexec::{ExecError, HostRegion, KnownShaders, PvrExecutor};
                use reims_vgpu_vulkan::offload::LateDmaBuf;
                use std::sync::{Arc, Mutex};
                let d = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Rgba8 });
                let mut snap = Snapshot { parts: Default::default(), bufs: vec![Buf { va: 0xda_0001_a000, flags: 0x333, words: vec![0; 0x400] }] };
                for part in ["ctxF", "ctxG", "3D"] {
                    snap.parts.insert(part, vec![0; 0x200]);
                }
                let parts = Snapshot { parts: snap.parts.clone(), bufs: Vec::new() };
                let kicks = Arc::new(Mutex::new(Vec::new()));
                let executor = || {
                    let (fds, opened) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0)));
                    let (f, o, k) = (fds.clone(), opened.clone(), kicks.clone());
                    // SAFETY: never read, as the frames go into a dma-buf.
                    let region = unsafe { HostRegion::new(std::ptr::null_mut(), 0, None) };
                    let exec = PvrExecutor::new(Box::new(move || {
                        *o.lock().unwrap() += 1;
                        Ok(Box::new(Fds(smelt_kmd::transport::Recorder::new(false), f.clone(), k.clone())) as Box<dyn smelt_kmd::Transport>)
                    }), "".into(), KnownShaders::default(), region);
                    (exec, fds, opened)
                };
                let (exec, fds, opened) = executor();
                const SCREEN: i32 = 3;
                let kept = Arc::new(());
                let tex = |id: u64, fd: i32, va: u64| {
                    let r = HostRegion::of_dmabuf(LateDmaBuf { id, fd, offset: 0, size: 0x53_0000 }, 0x53_0000, kept.clone());
                    vec![(va, Arc::new(r))]
                };
                let (a, b) = (0x80_0600_0000u64, 0x80_0680_0000u64);
                let took = |fds: &Mutex<Vec<i32>>| std::mem::take(&mut *fds.lock().unwrap());
                exec.run_screen(&d, &snap, &tex(1, 5, a), SCREEN).unwrap();
                assert_eq!(took(&fds), [5, SCREEN]);
                // Again, by either way: only the screen's. The descriptor's number says nothing, the buffer's own does.
                exec.run_screen(&d, &snap, &tex(1, 6, a), SCREEN).unwrap();
                exec.run_screen_with_changes(&d, &parts, &[(0xda_0001_a000, vec![7])], &tex(1, 5, a), SCREEN).unwrap().unwrap();
                assert_eq!(took(&fds), [SCREEN, SCREEN]);
                exec.run_screen(&d, &snap, &tex(2, 5, b), SCREEN).unwrap();
                exec.run_screen(&d, &snap, &tex(3, 5, a), SCREEN).unwrap();
                exec.run_screen(&d, &snap, &tex(2, 5, b), SCREEN).unwrap();
                assert_eq!(took(&fds), [5, SCREEN, 5, SCREEN, SCREEN]);
                assert_eq!(*opened.lock().unwrap(), 1);
                // Over another buffer of the session: refused by our own table before any call, and the session goes on.
                let e = exec.run_screen(&d, &snap, &tex(4, 5, 0xda_0001_a000), SCREEN).unwrap_err();
                assert!(matches!(&e, ExecError::Overlap(why) if why.contains("0xda0001a000 lies under a texture")), "{e:?}");
                assert!(took(&fds).is_empty() && !exec.hung());
                // A size that is not the dma-buf's, and the kernel's own no: the end, by either way in, for every kind of frame.
                for refused in [LateDmaBuf { id: 5, fd: 5, offset: 0, size: 0x52_e000 }, LateDmaBuf { id: 5, fd: 9, offset: 0, size: 0x53_0000 }] {
                    let (exec, fds, opened) = executor();
                    let sent = kicks.lock().unwrap().len();
                    let bad = vec![(a, Arc::new(HostRegion::of_dmabuf(refused, refused.size as usize, ())))];
                    let e = exec.run_screen(&d, &snap, &bad, SCREEN).unwrap_err();
                    assert!(matches!(&e, ExecError::Import(why) if why.contains("frame buffer 5")), "{e:?}");
                    assert!(exec.hung());
                    for textures in [vec![], tex(1, 5, a)] {
                        assert_eq!(exec.run_screen(&d, &snap, &textures, SCREEN), Err(ExecError::Hung));
                        assert_eq!(exec.run_screen_with_changes(&d, &parts, &[], &textures, SCREEN), Err(ExecError::Hung));
                    }
                    assert_eq!((took(&fds), *opened.lock().unwrap(), kicks.lock().unwrap().len()), (vec![refused.fd], 1, sent));
                }
                // Nor is a second session made for another layout.
                snap.bufs[0].va += 0x1000;
                assert!(matches!(exec.run_screen(&d, &snap, &[], SCREEN), Err(ExecError::Region(_))));
                assert_eq!(*opened.lock().unwrap(), 1);
                // No region was kept for good.
                assert_eq!(Arc::strong_count(&kept), 1);
            }
        }
    }
}

pub use draw::classify;
pub use draw::job::Timing;
#[cfg(test)]
pub(crate) use draw::job::picture_flags;

/// `draw::job::lost` for a job with these pictures (address, bytes) beside it.
pub(crate) fn lost(d: &Desc, snap: &Snapshot, beside: &[(u64, u64)]) -> Option<String> {
    let tex: Vec<_> = beside.iter().map(|&(va, len)| draw::job::Tex { va, ptr: std::ptr::null_mut(), len, dmabuf: None }).collect();
    draw::job::lost(d, snap, &tex)
}

/// Metal's pixel formats the executor renders to.
const BGRA8: u64 = 80;
const RGBA8: u64 = 70;
/// BGRA8Unorm_sRGB: c0 alone, clear, stored, single sample [meas capfmt81 srgb_* 4/4, passes::AttFormat::Bgra8Srgb].
pub const BGRA8_SRGB: u64 = 81;
const LOAD_CLEAR: u64 = 2;
const TRIANGLE: u64 = 3;

/// A vertex function the executor runs with the vendor's `tri.vert`, and where the guest keeps its positions.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownVertex {
    pub vertex: FnRef,
    /// Vertex buffer index of the positions: float x, y at `offset + vertex * stride` (Metal NDC, y up).
    pub positions_index: u64,
    pub positions_offset: u64,
    pub positions_stride: u64,
}

/// The run-time vertex shader table. Empty by default: nothing runs until the caller says which vertex functions
/// `tri.vert` may stand in for. Fragment functions are compiled, never looked up here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnownShaders(pub Vec<KnownVertex>);

/// USC address of the per-draw fragment program in rawtri's input (pvr/CCRUN-NOTES.md, compiler/tools/ccown.py).
pub const FRAG_PROGRAM: u64 = 0xe0_0024_9680;
/// End of the prepared USC buffer that holds it: a compiled program may grow into the zero words before this.
pub const FRAG_BUFFER_END: u64 = 0xe0_0024_a000;
/// The vendor's program is 15 words; compiled programs of 15 to 25 words ran (CCRUN-NOTES runs 1-6).
pub const FRAG_MIN_WORDS: usize = 15;
pub const FRAG_MAX_WORDS: usize = 25;

/// A compiled fragment program and what it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment {
    /// USC words for [`FRAG_PROGRAM`].
    pub words: Vec<u32>,
    /// Fragment buffer index the program's uniforms come from, and its first 16 bytes (sh1-4).
    pub binding: u32,
    pub uniform: [u8; 16],
    /// Lowest encoder confidence of its groups (smelt-shaderc `Confidence`), as text.
    pub confidence: String,
    /// The pixel word predicted for it (ABGR as for RGBA8).
    pub pixel: u32,
}

/// Memory the GPU renders into: a host mapping of the caller's (on the phone a `MAP_SHARED` memfd).
pub struct HostRegion {
    ptr: *mut u8,
    len: usize,
    release: Option<Box<dyn FnOnce() + Send + Sync>>,
    /// The picture that goes into it before the kick (`guest_tex::fill_late`).
    late: Option<LateFill>,
    /// The memory is this one instead, not mapped here (`guest_tex::late_dmabufs`).
    dmabuf: Option<reims_vgpu_vulkan::offload::LateDmaBuf>,
    /// It is a block of memory that iOS's buffers lie in, by this number (`uirings`).
    block: Option<u64>,
}

/// A frame's pixels to come, `rows` rows of `row` bytes without gaps.
#[derive(Debug, Clone, PartialEq)]
pub struct LateFill {
    pub late: reims_vgpu_vulkan::offload::Late,
    pub row: usize,
    pub rows: usize,
    /// The address of its image entry in the job.
    pub entry: u64,
    pub format: smelt_cmd::texstate::Format,
}

// SAFETY: the region is only touched by the executor under its job mutex (see `HostRegion::new`).
unsafe impl Send for HostRegion {}
unsafe impl Sync for HostRegion {}

impl HostRegion {
    /// # Safety
    /// `ptr..ptr + len` is a page-aligned mapping of this process that no Rust object owns, stays mapped until
    /// `release` runs (at the drop; never after a hang), and is not read or written by anyone else while the
    /// executor that holds it lives.
    pub unsafe fn new(ptr: *mut u8, len: usize, release: Option<Box<dyn FnOnce() + Send + Sync>>) -> HostRegion {
        HostRegion { ptr, len, release, late: None, dmabuf: None, block: None }
    }
    /// `len` bytes of `dmabuf`, kept as long as `keep`: for a session's textures alone.
    pub fn of_dmabuf(dmabuf: reims_vgpu_vulkan::offload::LateDmaBuf, len: usize, keep: impl Send + Sync + 'static) -> HostRegion {
        HostRegion { ptr: std::ptr::null_mut(), len, release: Some(Box::new(move || drop(keep))), late: None, dmabuf: Some(dmabuf), block: None }
    }
    /// Memory that iOS's buffers lie in, of this number and no other's as long as `keep` lives: the GPU reads it, iOS writes it (`uirings`).
    ///
    /// # Safety
    /// `ptr..ptr + len` is a page-aligned mapping of this process that stays as long as `keep`.
    pub unsafe fn of_block(ptr: *mut u8, len: usize, number: u64, keep: impl Send + Sync + 'static) -> HostRegion {
        HostRegion { ptr, len, release: Some(Box::new(move || drop(keep))), late: None, dmabuf: None, block: Some(number) }
    }
    pub fn block(&self) -> Option<u64> {
        self.block
    }
    fn tex(&self, va: u64) -> draw::job::Tex {
        draw::job::Tex { va, ptr: self.ptr, len: self.len as u64, dmabuf: self.dmabuf.map(|d| (d.id, d.fd)) }
    }
    pub fn dmabuf(&self) -> Option<reims_vgpu_vulkan::offload::LateDmaBuf> {
        self.dmabuf
    }
    /// The region with `late` to be written into it.
    pub fn with_late(mut self, late: Option<LateFill>) -> HostRegion {
        self.late = late;
        self
    }
    pub fn late(&self) -> Option<&LateFill> {
        self.late.as_ref()
    }
    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for HostRegion {
    fn drop(&mut self) {
        if let Some(r) = self.release.take() {
            r();
        }
    }
}

/// Where a UI pass's depth and stencil buffer lies, and its size: of both targets the same (capui2 `d_780x1740`, `d_832x1792`). The GPU keeps depth in its
/// tiles and writes here only in a partial render, which no pass of ours has; it is mapped whole all the same.
pub(crate) const DEPTH_AT: (u64, u64) = (0x80_0e00_0000, 0x100_0000);

static DEPTH_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on a session maps [`DEPTH_AT`].
#[cfg(feature = "ui")]
pub(crate) fn map_depth() {
    DEPTH_ON.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The buffer a session maps for depth, where one is wanted.
pub(crate) fn depth_buffer() -> Option<(u64, u64)> {
    DEPTH_ON.load(std::sync::atomic::Ordering::Relaxed).then_some(DEPTH_AT)
}

/// Why a list was not run, or how its run ended. Every refusal is decided before the first bridge call.
/// The addresses `render` keeps for itself: the GPU-only buffers and the spill buffer, without the colour target and the window of the
/// texture-state heap (its pages come from the job).
pub(crate) fn reserved(d: &Desc) -> Vec<(u64, u64)> {
    let ts = (0xf0_0001_0000, 0xf0_4001_0000);
    let own = draw::hidden_of(d).into_iter().map(|h| (h.0, h.1)).filter(|h| h.0 != d.layout.image && !(ts.0..ts.1).contains(&h.0));
    own.chain([(draw::SPILL.0, draw::SPILL.1)]).chain(depth_buffer()).collect()
}
pub(crate) fn tri_hidden(d: &Desc) -> Vec<(u64, u64, u64, &'static str)> {
    draw::hidden_of(d)
}

/// A replayed capture's own parts (pvrpresent::prepare): GPU-only buffers, TA words, texture-state entries.
#[derive(Clone, Debug, Default)]
pub struct Replay {
    pub hidden: Vec<(u64, u64, u64, &'static str)>,
    pub ta: Vec<u32>,
    pub tex_state: Vec<(u64, Vec<u32>)>,
    /// A capture's own spill buffer, for `SMELT_KICK=spill`: address and bytes. Its commands and programs name it already.
    pub spill: Option<(u64, u64)>,
}

/// Own-run limits until the partial-render store program is built and checked (ATTACH-NOTES 16).
pub const MAX_DRAWS_PER_PASS: usize = 64;
pub const MAX_TRIANGLES_PER_PASS: u64 = 1000;
pub const MAX_TARGET: (u64, u64) = (1080, 2410);
/// The iOS path's draw limit: `passes::ios_pass` writes the partial-render store program (ATTACH-NOTES 17), so the
/// 64 judgment above (no such program) does not apply; 300 = the largest measured vendor pass without a partial
/// render (cap17, 300 small draws). The triangle limit stays.
pub const MAX_IOS_DRAWS_PER_PASS: usize = 300;

/// The ATTACH-NOTES 16 limit. `fullscreen` = draws in the pass that cover the whole target.
pub fn pass_limit(draws: usize, triangles: u64, width: u64, height: u64, fullscreen: usize) -> Result<(), ExecError> {
    pass_limit_n(MAX_DRAWS_PER_PASS, draws, triangles, width, height, fullscreen)
}

/// [`pass_limit`] with `max_draws` draws allowed.
pub fn pass_limit_n(max_draws: usize, draws: usize, triangles: u64, width: u64, height: u64, fullscreen: usize) -> Result<(), ExecError> {
    let why = if draws > max_draws {
        format!("{draws} draws in one pass (at most {max_draws})")
    } else if triangles > MAX_TRIANGLES_PER_PASS {
        format!("{triangles} triangles in one pass (at most {MAX_TRIANGLES_PER_PASS})")
    } else if fullscreen > 1 {
        format!("{fullscreen} full-screen draws in one pass (or of unknown extent; repeated full-screen draws refused)")
    } else if width > MAX_TARGET.0 || height > MAX_TARGET.1 {
        format!("target {width}x{height} (at most {}x{})", MAX_TARGET.0, MAX_TARGET.1)
    } else {
        return Ok(());
    };
    Err(ExecError::PassLimit(why))
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExecError {
    /// The list has no render pass, more than one, or something besides it (blit, compute).
    NotOneRenderPass { passes: usize, blits: usize, computes: usize },
    /// A gap the translator names (malformed list, render state other than the default).
    Translate(Missing),
    /// A load action other than Clear.
    LoadAction(u64),
    /// Over the own-run limit until the partial-render store program is built and checked (ATTACH-NOTES 16):
    /// at most 64 draws and 1,000 triangles per pass, no repeated full-screen draws, targets up to 1080x2410.
    PassLimit(String),
    /// No draw, or more than one draw call in the pass.
    DrawCount(usize),
    /// Not a triangle list, or a vertex count that is not 3N (N >= 1).
    Primitive { primitive: u64, count: u64 },
    /// A colour format other than RGBA8 / BGRA8.
    TargetFormat(u64),
    /// A target smelt-cmd refuses (`Desc::check`: unmeasured linear sizes, more than one draw, ...).
    Target(String),
    /// A vertex function the run-time table does not hold, or a fragment function the compiler refuses (`why`).
    Shader { vertex: Box<FnRef>, fragment: Option<Box<FnRef>>, why: String },
    /// A buffer the shader pair reads is not bound, or too short.
    MissingData(String),
    /// The triangles are not what `tri.vert` draws (N triangles in N horizontal bands of one shape).
    Geometry(String),
    /// The target region is too small or not page aligned.
    Region(String),
    /// Vendor input files (tri.cmd, tri_va.bin) missing or not rawtri's 32x32 input.
    VendorData(String),
    /// smelt-kmd failed (bridge call, kernel).
    Kmd(String),
    /// The kernel or the address table refused a frame's dma-buf: nothing was submitted, and nothing will be.
    Import(String),
    /// A buffer of the job's has no place in the session (`draw::job::lost`): no call was made.
    Overlap(String),
    /// Right before the kick the caller said no (`uisession::Ask`): the job was not sent, and the next one may be.
    Late(String),
    /// A fence did not signal in time, or signalled after a limit. Nothing was freed. `timing` holds what was
    /// measured; `picture_read`: the fences did signal and the texture's CPU copy holds the picture.
    Hang { what: &'static str, after_us: u64, timed_out: bool, timing: Timing, picture_read: bool },
    /// An earlier submit hung: the executor runs nothing more.
    Hung,
}

impl ExecError {
    /// Whether nothing was sent to the kernel, or nothing but memory that is gone again: the executor goes on, and the pictures are free.
    pub fn unsent(&self) -> bool {
        !matches!(self, ExecError::Kmd(_) | ExecError::Import(_) | ExecError::Hang { .. } | ExecError::Hung)
    }
}

impl ExecError {
    pub fn name(&self) -> &'static str {
        match self {
            ExecError::NotOneRenderPass { .. } => "NotOneRenderPass",
            ExecError::Translate(_) => "Translate",
            ExecError::LoadAction(_) => "LoadAction",
            ExecError::DrawCount(_) => "DrawCount",
            ExecError::Primitive { .. } => "Primitive",
            ExecError::TargetFormat(_) => "TargetFormat",
            ExecError::Target(_) => "Target",
            ExecError::Shader { .. } => "Shader",
            ExecError::MissingData(_) => "MissingData",
            ExecError::Geometry(_) => "Geometry",
            ExecError::Region(_) => "Region",
            ExecError::VendorData(_) => "VendorData",
            ExecError::Kmd(_) => "Kmd",
            ExecError::Import(_) => "Import",
            ExecError::Overlap(_) => "Overlap",
            ExecError::Late(_) => "Late",
            ExecError::Hang { .. } => "Hang",
            ExecError::Hung => "Hung",
            ExecError::PassLimit(_) => "PassLimit",
        }
    }
    /// The NSError the command buffer ends with: domain SmeltPvrExecutor, code 10 + variant, description
    /// "<name>: <details>".
    pub fn ns_error(&self) -> NsErrorText {
        let code = 10 + match self {
            ExecError::NotOneRenderPass { .. } => 0,
            ExecError::Translate(_) => 1,
            ExecError::LoadAction(_) => 2,
            ExecError::DrawCount(_) => 3,
            ExecError::Primitive { .. } => 4,
            ExecError::TargetFormat(_) => 5,
            ExecError::Target(_) => 6,
            ExecError::Shader { .. } => 7,
            ExecError::MissingData(_) => 8,
            ExecError::Geometry(_) => 9,
            ExecError::Region(_) => 10,
            ExecError::VendorData(_) => 11,
            ExecError::Kmd(_) => 12,
            ExecError::Hang { .. } => 13,
            ExecError::Hung => 14,
            ExecError::PassLimit(_) => 15,
            ExecError::Import(_) => 16,
            ExecError::Overlap(_) => 17,
            ExecError::Late(_) => 18,
        };
        NsErrorText { domain: "SmeltPvrExecutor".into(), code, description: format!("{}: {self:?}", self.name()) }
    }
}

/// What one submit did.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub result: Result<Timing, ExecError>,
    /// The Desc it ran (None when refused before).
    pub desc: Option<Desc>,
    /// The compiled fragment program it ran (None when refused before).
    pub fragment: Option<Fragment>,
}

type TransportFactory = Box<dyn Fn() -> Result<Box<dyn Transport>, String> + Send + Sync>;

pub(crate) struct State {
    hung: bool,
    runs: Vec<Run>,
    /// After a hang: kept for good (never unmapped).
    kept: Vec<std::sync::Arc<HostRegion>>,
    /// The screen's session ([`PvrExecutor::run_screen`]) and how many were made.
    session: Option<draw::job::Session>,
    sessions: u32,
    /// The UI passes' session ([`PvrExecutor::run_ui`]) and the job whose picture `target_bytes` gives.
    ui: Option<crate::uisession::Session>,
    shown: Option<u64>,
    /// The job that ended the executor was only late: its fences came, and the target was read back.
    late: bool,
}

/// Runs one simple render pass per command buffer on the GPU (module doc).
pub struct PvrExecutor {
    transport: TransportFactory,
    data_dir: PathBuf,
    shaders: KnownShaders,
    region: std::sync::Arc<HostRegion>,
    /// Longest fence wait (ms); default 1000.
    pub wait_ms: i32,
    /// Hang limit, from the return of the kick call to the last fence (µs); default 5000.
    pub hang_us: u64,
    /// Hang limit from just before the kick call (µs); default 20000.
    pub total_us: u64,
    /// The most screen sessions; default 1. Each holds its GPU memory until the process ends, and a second in one process has never
    /// drawn a frame on the phone (shadow125's hung).
    pub max_sessions: u32,
    state: Mutex<State>,
}

impl PvrExecutor {
    /// `transport` opens a connection per submit (the render node on the phone, a recorder in tests). `data_dir`
    /// holds tri.cmd and tri_va.bin. `region` is the render target memory.
    pub fn new(transport: TransportFactory, data_dir: PathBuf, shaders: KnownShaders, region: HostRegion) -> PvrExecutor {
        // The user's limits stand once, in `sync`; every session of this executor takes them from here.
        let limits = crate::sync::Limits::default();
        PvrExecutor {
            transport,
            data_dir,
            shaders,
            region: std::sync::Arc::new(region),
            wait_ms: 1000,
            hang_us: limits.after_kick.as_micros() as u64,
            total_us: limits.total.as_micros() as u64,
            max_sessions: 1,
            state: Mutex::new(State { hung: false, runs: Vec::new(), kept: Vec::new(), session: None, sessions: 0, ui: None, shown: None, late: false }),
        }
    }
    /// True after a hang: nothing runs any more.
    pub fn hung(&self) -> bool {
        self.state.lock().hung
    }
    /// The hang cleanup for jobs run outside `submit` (hybrid's `sync::Sync` on_hang): the executor is poisoned,
    /// nothing is freed and the target stays mapped for good. Idempotent.
    pub fn poison_keep(&self) {
        let mut st = self.state.lock();
        if !st.hung {
            st.hung = true;
            st.kept.push(self.region.clone());
        }
    }
    /// The first `n` bytes of the target region (after a finished `run_replay`), or why not: hung or too short.
    /// Fills the whole target with `byte` from the CPU, before a submit (which cleans it to memory).
    pub fn fill_target(&self, byte: u8) -> Result<(), ExecError> {
        let st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        // SAFETY: the region holds `len` bytes (HostRegion::new contract); no job runs while the state is locked.
        unsafe { std::ptr::write_bytes(self.region.ptr, byte, self.region.len) };
        Ok(())
    }
    /// Writes `rows` (`row` bytes each) into the target's first rows, which are `stride` bytes apart, before a submit.
    pub fn write_target(&self, rows: &[u8], row: usize, stride: usize) -> Result<(), ExecError> {
        let st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        if row == 0 || row > stride || rows.len() % row != 0 || rows.len() / row * stride > self.region.len {
            return Err(ExecError::Region(format!("{} bytes in rows of {row} (apart: {stride})", rows.len())));
        }
        for (y, r) in rows.chunks_exact(row).enumerate() {
            // SAFETY: the region holds `len` bytes (HostRegion::new contract), checked above; no job runs while the state is locked.
            unsafe { std::ptr::copy_nonoverlapping(r.as_ptr(), self.region.ptr.add(y * stride), row) };
        }
        Ok(())
    }
    /// The first `n` bytes of the target after a job of [`run_replay`](Self::run_replay) that was over the limits, but whose fences came by themselves
    /// within 20 ms. The executor stays ended; this is for `ui_replay`, which wants to see what such a job drew.
    pub fn late_picture(&self, n: usize) -> Option<Vec<u8>> {
        let st = self.state.lock();
        if !st.late || n > self.region.len { return None }
        let mut v = vec![0u8; n];
        // SAFETY: the region holds `len >= n` bytes and is kept for good; the job that wrote it ended, and no other is sent.
        unsafe { std::ptr::copy_nonoverlapping(self.region.ptr, v.as_mut_ptr(), n) };
        Some(v)
    }
    pub fn target_bytes(&self, n: usize) -> Result<Vec<u8>, ExecError> {
        let st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        if let (Some(ui), Some(t)) = (&st.ui, st.shown) {
            return ui.picture(t, n);
        }
        if n > self.region.len {
            return Err(ExecError::Region(format!("{n:#x} bytes asked, region holds {:#x}", self.region.len)));
        }
        let mut v = vec![0u8; n];
        // SAFETY: the region holds `len >= n` bytes (HostRegion::new contract); no job runs while the state is locked.
        unsafe { std::ptr::copy_nonoverlapping(self.region.ptr, v.as_mut_ptr(), n) };
        Ok(v)
    }
    /// The target's first `len` bytes for a job of another executor to sample, after this one's fence. They stay as they are only until this executor
    /// draws again: the caller sends one job at a time.
    pub fn target_view(&self, len: u64) -> Result<std::sync::Arc<HostRegion>, ExecError> {
        if self.hung() {
            return Err(ExecError::Hung);
        }
        if len > self.region.len as u64 {
            return Err(ExecError::Region(format!("{len:#x} bytes asked, region holds {:#x}", self.region.len)));
        }
        let keep = self.region.clone();
        // SAFETY: the same mapping, which `keep` holds as long as this lives (`HostRegion::new`'s contract, but for the other user: see above).
        Ok(std::sync::Arc::new(unsafe { HostRegion::new(self.region.ptr, len as usize, Some(Box::new(move || drop(keep)))) }))
    }
    /// Every submit so far.
    pub fn runs(&self) -> Vec<Run> {
        self.state.lock().runs.clone()
    }

    /// The Desc a list becomes, or why it is refused. Touches no file and no device.
    /// Whether a draw may cover the whole target: its clip-space x/y span [-1, 1] on both axes, or its positions
    /// cannot be read (unknown vertex function or short buffer), which counts as full-screen to stay safe.
    fn covers_target(&self, dr: &crate::translate::DrawDesc) -> bool {
        let Some(pair) = self.shaders.0.iter().find(|k| k.vertex == dr.vertex_fn) else { return true };
        let Some(vb) = dr.vertex_buffers.iter().find(|b| b.0 == pair.positions_index) else { return true };
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for v in dr.start..dr.start + dr.count {
            let at = (pair.positions_offset + v * pair.positions_stride) as usize;
            let Some(b) = vb.1.get(at..at + 8) else { return true };
            for k in 0..2 {
                let x = f32::from_le_bytes(b[4 * k..4 * k + 4].try_into().unwrap());
                if !x.is_finite() { return true; }
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
        (0..2).all(|k| lo[k] <= -1.0 && hi[k] >= 1.0)
    }

    pub fn plan(&self, list: &CommandList) -> Result<(Desc, crate::objects::PvrTexture, Fragment), ExecError> {
        let report = translate::translate(list);
        let f = &report.frame;
        if f.passes.len() != 1 || !f.readbacks.is_empty() || !f.computes.is_empty() {
            return Err(ExecError::NotOneRenderPass { passes: f.passes.len(), blits: f.readbacks.len(), computes: f.computes.len() });
        }
        if let Some(m) = report.missing.iter().find(|m| matches!(m, Missing::Malformed(_) | Missing::RenderState(_))) {
            return Err(ExecError::Translate(m.clone()));
        }
        let p: &PassDesc = &f.passes[0];
        if p.load != LOAD_CLEAR {
            return Err(ExecError::LoadAction(p.load));
        }
        let tris: u64 = p.draws.iter().map(|d| d.count / 3).sum();
        let full = p.draws.iter().filter(|d| self.covers_target(d)).count();
        pass_limit(p.draws.len(), tris, p.target.width, p.target.height, full)?;
        if p.draws.len() != 1 {
            return Err(ExecError::DrawCount(p.draws.len()));
        }
        let dr = &p.draws[0];
        if dr.primitive != TRIANGLE || dr.count == 0 || dr.count % 3 != 0 || dr.index.is_some() {
            return Err(ExecError::Primitive { primitive: dr.primitive, count: dr.count });
        }
        let format = match p.target.pixel_format {
            RGBA8 => Format::Rgba8,
            BGRA8 => Format::Bgra8,
            other => return Err(ExecError::TargetFormat(other)),
        };
        let refuse = |why: String| ExecError::Shader { vertex: Box::new(dr.vertex_fn.clone()), fragment: dr.fragment_fn.clone().map(Box::new), why };
        let pair = self.shaders.0.iter().find(|k| k.vertex == dr.vertex_fn)
            .ok_or_else(|| refuse("vertex function not in the run-time table".into()))?;
        let ffn = dr.fragment_fn.as_ref().ok_or_else(|| refuse("no fragment function".into()))?;
        let air = list.refs.render_pipelines.values().find_map(|p| {
            let d = p.0.d.lock();
            (d.fragment.as_ref() == Some(ffn)).then(|| d.fragment_air.clone()).flatten()
        }).ok_or_else(|| refuse("the fragment function's library bytes are not kept".into()))?;
        let (words, binding, confidence, ops) = compile_fragment(&air, &ffn.function).map_err(refuse)?;
        let vb = dr.vertex_buffers.iter().find(|b| b.0 == pair.positions_index)
            .ok_or_else(|| ExecError::MissingData(format!("vertex buffer {} (positions) not bound", pair.positions_index)))?;
        let fb = dr.fragment_buffers.iter().find(|b| b.0 == binding as u64)
            .ok_or_else(|| ExecError::MissingData(format!("fragment buffer {binding} (the shader's uniforms) not bound")))?;
        let f32_at = |b: &[u8], at: u64| -> Option<f32> {
            let at = usize::try_from(at).ok()?;
            Some(f32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
        };
        let mut pos = Vec::new();
        for v in dr.start..dr.start + dr.count {
            let at = pair.positions_offset + v * pair.positions_stride;
            match (f32_at(&vb.1, at), f32_at(&vb.1, at + 4)) {
                (Some(x), Some(y)) if x.is_finite() && y.is_finite() => pos.push([x, -y]), // Metal y up -> Vulkan y down
                _ => return Err(ExecError::MissingData(format!("vertex {v}: positions buffer holds {} bytes", vb.1.len()))),
            }
        }
        let uniform: [u8; 16] = fb.1.get(..16).and_then(|b| b.try_into().ok())
            .ok_or_else(|| ExecError::MissingData(format!("fragment buffer {binding} holds {} bytes, 16 needed", fb.1.len())))?;
        let mut sh = [0f32; 8];
        for k in 0..4 {
            sh[1 + k] = f32::from_le_bytes(uniform[4 * k..4 * k + 4].try_into().unwrap_or_default());
        }
        use smelt_shaderc::isel::{simulate, TempModel};
        let colour = match (simulate(&ops, &sh, TempModel::F32), simulate(&ops, &sh, TempModel::PerOpF16)) {
            (Some(a), Some(b)) if a == b => a,
            (a, b) => return Err(refuse(format!("no single predicted pixel for these uniforms ({a:x?} / {b:x?})"))),
        };
        let corners = band_corners(&pos)?;
        let n = dr.count as u32 / 3;
        let target = Target { width: p.target.width as u32, height: p.target.height as u32, tiling: Tiling::Linear, format };
        if p.target.width > 4096 || p.target.height > 4096 {
            return Err(ExecError::Target(format!("{}x{}", p.target.width, p.target.height)));
        }
        let mut d = Desc::new(target);
        d.clear = p.clear_abgr.unwrap_or(Desc::CLEAR_WORD);
        d.draws = vec![Draw::triangles(n, corners, colour)];
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        if (self.region.ptr as u64) % 0x1000 != 0 || (self.region.len as u64) < d.layout.image_size {
            return Err(ExecError::Region(format!("target region {:p}+{:#x}: page aligned and {:#x} bytes needed",
                self.region.ptr, self.region.len, d.layout.image_size)));
        }
        let tex = list.refs.textures.get(&p.target.texture).map(reims_vgpu_vulkan::core::platform::Handle::clone_ref)
            .ok_or_else(|| ExecError::Translate(Missing::Malformed("target texture not kept".into())))?;
        let fragment = Fragment { words, binding, uniform, confidence, pixel: colour };
        Ok((d, tex, fragment))
    }

    fn run(&self, list: &CommandList, state: &mut State) -> Run {
        let (d, tex, frag) = match self.plan(list) {
            Ok(x) => x,
            Err(e) => return Run { result: Err(e), desc: None, fragment: None },
        };
        let r = self.run_desc(&d, &tex, &frag, state);
        Run { result: r, desc: Some(d), fragment: Some(frag) }
    }

    fn run_desc(&self, d: &Desc, tex: &crate::objects::PvrTexture, frag: &Fragment, state: &mut State) -> Result<Timing, ExecError> {
        let tris: u64 = d.draws.iter().map(|x| x.vertices as u64 / 3).sum();
        pass_limit(d.draws.len(), tris, d.width() as u64, d.height() as u64, 0)?;
        let mut snap = Snapshot::load_tri(&self.data_dir).map_err(ExecError::VendorData)?;
        let base = Layout::vendor(&Target::new(32, 32));
        if !snap.is_baseline32() || !snap.bufs.iter().any(|b| b.va == base.consts) || snap.bufs.len() != 31 {
            return Err(ExecError::VendorData(format!("{} is not rawtri's 32x32 input (pvr/tools/mktri.py)", self.data_dir.display())));
        }
        snap.relocate(&base, &d.layout);
        if !d.target.fbc() {
            snap.remove(d.layout.fbc_table);
        }
        let sync_placeholder = snap.parts.get("TA").and_then(|w| w.get(0xa0 / 4)).copied().unwrap_or(0);
        // build.rs + pds.rs/fixed.rs (OWNBYTES-NOTES 4); SMELT_NEEDED_ONLY=1 clears all but the program ranges.
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        smelt_cmd::fixed::prepare(&mut snap, d, sync_placeholder, smelt_cmd::fixed::needed_only_from_env())
            .map_err(ExecError::VendorData)?;
        put_fragment(&mut snap, &d.layout, frag).map_err(ExecError::VendorData)?;
        self.run_prepared_in(d, &snap, tex, &[], state)
    }

    /// Submit a prepared snapshot for `d` and copy the linear picture into `tex` (phone_present / phone_tex hook).
    /// Same gates as `run_desc`: the ATTACH-NOTES 16 limit, `Desc::check`, the hang gate (5 ms after the kick,
    /// 20 ms in total), and on a hang the target region is kept for good. The caller has put every page it writes
    /// (texture state, vertex data) into `snap`; render() cleans them all before the kick.
    #[allow(dead_code)] // phone_present / phone_tex hook
    /// `tex_state`: texture-state heap entries (va, words) from pvrtex::plan, written before the kick; empty for none.
    /// Does not call plan() and does not check for rawtri's 32x32 baseline; the caller relocates and prepares `snap`.
    pub(crate) fn run_prepared(&self, d: &Desc, snap: &Snapshot, tex: &crate::objects::PvrTexture, tex_state: &[(u64, Vec<u32>)]) -> Result<Timing, ExecError> {
        let mut st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        self.run_prepared_in(d, snap, tex, tex_state, &mut st)
    }

    /// Replay of a prepared capture (pvrpresent): `snap`'s 3D, contexts and buffers, `r.ta` as the TA command,
    /// `r.hidden` as the GPU-only buffers, `r.tex_state` into the texture-state heap, and each `textures` region
    /// wrapped at its GPU address like the target. The picture stays in the executor's region (the caller's memfd).
    /// Gates as `run_prepared`; after a hang or a poisoned device the target and every texture region are kept.
    pub fn run_replay(&self, d: &Desc, snap: &Snapshot, r: &Replay, textures: &[(u64, std::sync::Arc<HostRegion>)]) -> Result<Timing, ExecError> {
        self.run_replay_to(d, snap, r, textures, None, None)
    }

    /// As `run_replay`, into the dma-buf `screen` where there is one (the executor's region is then not used). Textures may be dma-bufs.
    /// With any dma-buf in the job, a buffer of it without a place is a refusal before the first call ([`ExecError::Overlap`]), and any
    /// error of the driver, a refused import first of all, ends the executor as a hang does (shadow125). `ask` is asked right before the kick:
    /// after its error nothing is sent, and the executor goes on ([`ExecError::Late`]).
    pub fn run_replay_to(&self, d: &Desc, snap: &Snapshot, r: &Replay, textures: &[(u64, std::sync::Arc<HostRegion>)], screen: Option<i32>, ask: Option<&crate::uisession::Ask>) -> Result<Timing, ExecError> {
        let mut st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        // The picture is the executor's own region again.
        if let State { ui: Some(ui), shown, .. } = &mut *st
            && let Some(t) = shown.take()
        {
            ui.release(t);
        }
        let tris: u64 = d.draws.iter().map(|x| x.vertices as u64 / 3).sum();
        pass_limit(d.draws.len(), tris, d.width() as u64, d.height() as u64, 0)?;
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        if !d.target.linear() {
            return Err(ExecError::Target("run_replay reads a linear picture only".into()));
        }
        if screen.is_none() && (self.region.len as u64) < d.layout.image_size {
            return Err(ExecError::Region(format!("{:#x} bytes needed", d.layout.image_size)));
        }
        let (outside, own): (Vec<_>, Vec<_>) = textures.iter().partition(|t| t.1.dmabuf.is_some());
        let imports: Vec<(u64, *mut u8, u64)> = own.iter().map(|(va, h)| (*va, h.ptr, h.len as u64)).collect();
        let dmabufs: Vec<(u64, i32, u64)> = outside.iter().filter_map(|(va, h)| Some((*va, h.dmabuf?.fd, h.len as u64))).collect();
        let shared = screen.is_some() || !dmabufs.is_empty();
        if shared {
            let tex: Vec<_> = textures.iter().map(|(va, h)| h.tex(*va)).collect();
            if let Some(why) = draw::job::lost(d, snap, &tex) {
                return Err(ExecError::Overlap(why));
            }
        }
        let t = (self.transport)().map_err(ExecError::Kmd)?;
        let dev = Device::connect(t).map_err(|e| ExecError::Kmd(e.to_string()))?;
        crate::uisession::lap("connect");
        let extra = draw::job::Extra {
            hidden: (!r.hidden.is_empty()).then_some(r.hidden.as_slice()),
            ta: (!r.ta.is_empty()).then_some(r.ta.as_slice()),
            spill: r.spill,
            tex_state: &r.tex_state,
            imports: &imports,
            target_dmabuf: screen,
            dmabufs: &dmabufs,
            ask,
        };
        // SAFETY: the regions' contract (HostRegion::new); on a hang or poison they are kept for good below.
        let res = unsafe { draw::job::render(&dev, d, snap, self.region.ptr, self.wait_ms, self.hang_us, self.total_us, &extra, &mut |_| {}) };
        let keep = |st: &mut State| {
            st.kept.push(self.region.clone());
            st.kept.extend(textures.iter().map(|t| t.1.clone()));
        };
        match res {
            Ok(t) => dev.close().map(|()| t).map_err(|e| ExecError::Kmd(e.to_string())),
            Err(draw::job::JobError::Hang { what, after_us, timed_out, timing, picture_read }) => {
                std::mem::forget(dev);
                keep(&mut st);
                st.hung = true;
                st.late = !timed_out && picture_read && after_us <= 20_000;
                Err(ExecError::Hang { what, after_us, timed_out, timing, picture_read })
            }
            Err(draw::job::JobError::Late(why)) => dev.close().map_err(|e| ExecError::Kmd(e.to_string())).and(Err(ExecError::Late(why))),
            Err(draw::job::JobError::Kmd(e)) => {
                if dev.is_poisoned() {
                    keep(&mut st);
                }
                st.hung |= shared;
                let _ = dev.close();
                Err(ExecError::Kmd(e.to_string()))
            }
        }
    }

    /// [`run_replay`](Self::run_replay) for a finished UI job in the session kept between jobs (`uisession`), and its target prepared there:
    /// `fill` in every byte, then `before` ([`write_target`](Self::write_target)'s rows, their bytes and distance). Its limits are those of `run_replay`.
    pub fn run_ui(&self, d: &Desc, snap: &Snapshot, fill: u8, before: Option<(&[u8], usize, usize)>) -> Result<Timing, ExecError> {
        self.run_ui_beside(d, snap, Some(fill), before, crate::uisession::Beside::default())
    }

    /// [`run_ui`](Self::run_ui) with other drivers' pictures: `beside`. Into one of them nothing is filled, and no picture is ours to read. Any
    /// error with [`ExecError::unsent`] leaves the executor as it was; any other ends it, and the caller keeps the pictures for good then. With an
    /// [`Ask`](crate::uisession::Ask), somebody waits for the job's end: [`ui_look_due`](Self::ui_look_due) is the caller's to call then.
    pub fn run_ui_beside(&self, d: &Desc, snap: &Snapshot, fill: Option<u8>, before: Option<(&[u8], usize, usize)>, beside: crate::uisession::Beside) -> Result<Timing, ExecError> {
        let into = beside.into.is_some();
        let t = self.ui_give(d, snap, fill, before, &[], false, beside)?;
        let r = self.ui_wait(t)?;
        if into {
            self.ui_release(t);
            return Ok(r);
        }
        self.state.lock().shown = Some(t);
        Ok(r)
    }

    /// Gives a finished job to the kernel in the UI passes' session, behind the jobs already there; `after`: those whose pictures it reads or
    /// that read its target. Its number, for [`ui_wait`](Self::ui_wait). Refused before the first call: [`ExecError::Overlap`] and
    /// [`ExecError::Region`]; any other error ends the executor.
    pub fn ui_submit(&self, d: &Desc, snap: &Snapshot, fill: Option<u8>, before: Option<(&[u8], usize, usize)>, after: &[u64], anew: bool) -> Result<u64, ExecError> {
        self.ui_send(&crate::uisession::Job { desc: d, snap, fill, before, after, anew, changes: crate::uipool::changes(snap), source: None, onto: None, unordered: false, beside: crate::uisession::Beside::default() })
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_give(&self, d: &Desc, snap: &Snapshot, fill: Option<u8>, before: Option<(&[u8], usize, usize)>, after: &[u64], anew: bool, beside: crate::uisession::Beside) -> Result<u64, ExecError> {
        self.ui_send(&crate::uisession::Job { desc: d, snap, fill, before, after, anew, changes: crate::uipool::changes(snap), source: None, onto: None, unordered: false, beside })
    }

    /// [`ui_submit`](Self::ui_submit) of a job that may also read another's target ([`Job::source`](crate::uisession::Job::source)).
    pub fn ui_send(&self, j: &crate::uisession::Job) -> Result<u64, ExecError> {
        let t = self.ui_lay(j)?;
        self.ui_kick(t, j.beside.ask)?;
        Ok(t)
    }

    /// See [`Session::numbers`](crate::uisession::Session::numbers).
    pub fn ui_numbers(&self, n: usize) -> Result<u64, ExecError> {
        let limits = crate::uisession::Limits { wait_ms: self.wait_ms, hang_us: self.hang_us, total_us: self.total_us };
        let mut st = self.state.lock();
        if st.hung { return Err(ExecError::Hung) }
        Ok(st.ui.get_or_insert_with(|| crate::uisession::Session::new(limits)).numbers(n))
    }

    /// See [`Session::rewrite`](crate::uisession::Session::rewrite).
    pub fn ui_rewrite(&self, t: u64, va: u64, bytes: &[u8]) -> Result<(), ExecError> {
        let mut st = self.state.lock();
        let r = st.ui.as_mut().ok_or(ExecError::Hung)?.rewrite(t, va, bytes);
        Self::ui_ended(&mut st);
        r
    }

    /// See [`Session::clear`](crate::uisession::Session::clear).
    pub fn ui_clear(&self, first: u64, n: usize) -> usize { self.state.lock().ui.as_mut().map_or(0, |u| u.clear(first, n)) }

    /// Gives the oldest job that is laid out to the kernel, if `ask` lets it go ([`Session::kick`](crate::uisession::Session::kick)).
    pub fn ui_kick(&self, t: u64, ask: Option<&crate::uisession::Ask>) -> Result<(), ExecError> {
        let mut st = self.state.lock();
        let Some(ui) = st.ui.as_mut() else { return Err(ExecError::Hung) };
        let r = ui.kick(t, ask);
        Self::ui_ended(&mut st);
        r
    }

    #[cfg(test)]
    pub(crate) fn ui_trusted(&self) -> (bool, u32) {
        self.state.lock().ui.as_ref().map_or((true, 0), |ui| ui.trusted())
    }

    /// For a tool, before its first job ([`Session::let_kicks_wait_for_others`](crate::uisession::Session::let_kicks_wait_for_others)); after [`ui_with`](Self::ui_with).
    pub fn ui_let_kicks_wait_for_others(&self) -> Result<(), ExecError> {
        self.state.lock().ui.as_mut().ok_or(ExecError::Hung)?.let_kicks_wait_for_others()
    }

    /// See [`Session::kick_behind_another_driver`](crate::uisession::Session::kick_behind_another_driver).
    pub fn ui_kick_behind_another_driver(&self, t: u64, file: std::os::fd::OwnedFd) -> Result<(), ExecError> {
        let mut st = self.state.lock();
        let Some(ui) = st.ui.as_mut() else { return Err(ExecError::Hung) };
        let r = ui.kick_behind_another_driver(t, file);
        Self::ui_ended(&mut st);
        r
    }

    /// The first half of [`ui_send`](Self::ui_send): everything but the kick.
    pub fn ui_lay(&self, j: &crate::uisession::Job) -> Result<u64, ExecError> {
        let d = j.desc;
        let mut st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        let tris: u64 = d.draws.iter().map(|x| x.vertices as u64 / 3).sum();
        pass_limit(d.draws.len(), tris, d.width() as u64, d.height() as u64, 0)?;
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        if !d.target.linear() {
            return Err(ExecError::Target("the UI session reads a linear picture only".into()));
        }
        let limits = crate::uisession::Limits { wait_ms: self.wait_ms, hang_us: self.hang_us, total_us: self.total_us };
        let st = &mut *st;
        let ui = st.ui.get_or_insert_with(|| crate::uisession::Session::new(limits));
        if let Some(t) = st.shown.take() {
            ui.release(t);
        }
        let r = ui.lay(&self.transport, j);
        Self::ui_ended(st);
        r
    }

    /// [`crate::uisession::Session::idle`].
    pub fn ui_idle(&self) {
        if let Some(ui) = &mut self.state.lock().ui { ui.idle() }
    }

    /// Looks for what the GPU wrote into the memory of the UI jobs that somebody waited for (`uisession::Beside::ask`): the slot's next job waits for
    /// it otherwise.
    pub fn ui_look_due(&self) {
        if let Some(ui) = self.state.lock().ui.as_mut() {
            ui.look_due();
        }
    }

    /// The base's buffers that finished UI jobs come without from now on (`uisession::Maker`).
    pub fn ui_rest(&self, rest: std::sync::Arc<Vec<smelt_cmd::snap::Buf>>) {
        let limits = crate::uisession::Limits { wait_ms: self.wait_ms, hang_us: self.hang_us, total_us: self.total_us };
        self.state.lock().ui.get_or_insert_with(|| crate::uisession::Session::new(limits)).rest = rest;
    }

    /// A session with these settings and not the environment's, before the first job: for a tool that says itself what it runs.
    pub fn ui_with(&self, settings: crate::uisession::Settings) {
        let limits = crate::uisession::Limits { wait_ms: self.wait_ms, hang_us: self.hang_us, total_us: self.total_us };
        self.state.lock().ui.get_or_insert_with(|| crate::uisession::Session::with(limits, settings));
    }

    /// See [`Session::let_one_be_dropped`](crate::uisession::Session::let_one_be_dropped).
    pub fn ui_let_one_be_dropped(&self, end: u64) -> Result<(), ExecError> {
        self.state.lock().ui.as_mut().ok_or(ExecError::Hung)?.let_one_be_dropped(end)
    }

    /// See [`Session::let_pixels_wait`](crate::uisession::Session::let_pixels_wait).
    pub fn ui_let_pixels_wait(&self) -> Result<(), ExecError> {
        self.state.lock().ui.as_mut().ok_or(ExecError::Hung)?.let_pixels_wait()
    }

    /// See [`Session::fence`](crate::uisession::Session::fence).
    pub fn ui_fence(&self, t: u64) -> Result<i32, ExecError> {
        self.state.lock().ui.as_ref().ok_or(ExecError::Hung)?.fence(t)
    }

    /// From the next job on the GPU waits for what a job must come after, or the CPU does; it was the CPU before if the answer is false ([`Settings::fences`](crate::uisession::Settings::fences)).
    pub fn ui_fences(&self, on: bool) -> bool {
        self.state.lock().ui.as_mut().is_some_and(|ui| std::mem::replace(&mut ui.settings.fences, on))
    }

    /// When a finished job was sent and ended. None: it is not here, or the kernel did not say.
    pub fn ui_ends(&self, t: u64) -> Option<crate::uisession::Ends> {
        self.state.lock().ui.as_ref()?.ends(t)
    }

    /// How many jobs the UI passes' session takes at once.
    pub fn ui_slots(&self) -> usize {
        self.state.lock().ui.as_ref().map_or(1, |u| u.settings.slots)
    }

    /// How many jobs that bring their target (another driver's image, or a landing) go at once.
    pub fn ui_others_at_once(&self) -> usize { self.state.lock().ui.as_ref().map_or(1, |u| u.others_at_once()) }

    /// See [`Session::room_for`](crate::uisession::Session::room_for).
    pub fn ui_room_for(&self, n: usize) {
        if let Some(ui) = self.state.lock().ui.as_mut() { ui.room_for(n) }
    }

    /// See [`Session::make_room`](crate::uisession::Session::make_room). The lock is held for this one slot.
    pub fn ui_make_room(&self, job: (&Desc, &Snapshot), t: &mut crate::uisession::Trial) -> Result<(), ExecError> {
        let mut st = self.state.lock();
        if st.hung { return Err(ExecError::Hung) }
        let st = &mut *st;
        let Some(ui) = st.ui.as_mut() else { return Err(ExecError::Region("no session yet".into())) };
        let r = ui.make_room(&self.transport, job, t);
        Self::ui_ended(st);
        r
    }

    /// See [`Session::make_none`](crate::uisession::Session::make_none).
    pub fn ui_make_none(&self, on: bool) -> bool { self.state.lock().ui.as_mut().is_some_and(|u| u.make_none(on)) }

    /// See [`Session::room_changed`](crate::uisession::Session::room_changed).
    pub fn ui_room_changed(&self) -> u32 { self.state.lock().ui.as_ref().map_or(0, |u| u.room_changed()) }

    /// See [`Session::give_back_room`](crate::uisession::Session::give_back_room).
    pub fn ui_give_back_room(&self) -> Result<usize, ExecError> {
        let mut st = self.state.lock();
        let Some(ui) = st.ui.as_mut() else { return Ok(0) };
        let r = ui.give_back_room();
        Self::ui_ended(&mut st);
        r
    }

    /// From now on the session makes up to `n` slots, whatever `SMELT_UI_SLOTS` says: for `uilive::picture`, once all its jobs are known.
    #[cfg(feature = "timing")]
    pub fn ui_room(&self, n: usize) {
        if let Some(ui) = self.state.lock().ui.as_mut() { ui.settings.slots = ui.settings.slots.max(n) }
    }

    /// Waits for a job of [`ui_submit`](Self::ui_submit) and those before it. Its picture stays until [`ui_release`](Self::ui_release).
    pub fn ui_wait(&self, t: u64) -> Result<Timing, ExecError> {
        let mut st = self.state.lock();
        let Some(ui) = st.ui.as_mut() else { return Err(ExecError::Hung) };
        let r = ui.wait(t);
        Self::ui_ended(&mut st);
        r
    }

    /// See [`Session::kicks`](crate::uisession::Session::kicks).
    pub fn ui_kicks(&self) -> Vec<(u64, u64)> {
        self.state.lock().ui.as_mut().map(|u| u.kicks()).unwrap_or_default()
    }

    /// Reads back all memory of the UI passes' free slots, for pages the GPU wrote: after jobs that were timed ([`uisession::Job::fill`] None), which do without.
    pub fn ui_look(&self) {
        if let Some(ui) = self.state.lock().ui.as_mut() {
            ui.look();
        }
    }

    /// The first `n` bytes of a finished job's target.
    pub fn ui_picture(&self, t: u64, n: usize) -> Result<Vec<u8>, ExecError> {
        self.state.lock().ui.as_ref().ok_or(ExecError::Hung)?.picture(t, n)
    }

    /// The memory of a finished job may be used again.
    pub fn ui_release(&self, t: u64) {
        if let Some(ui) = self.state.lock().ui.as_mut() {
            ui.release(t);
        }
    }

    /// A session that ended takes the executor with it, and stays as it is for good: the GPU may still use any of it.
    fn ui_ended(st: &mut State) {
        if st.ui.as_ref().is_some_and(|u| u.ended()) {
            st.hung = true;
            st.shown = None;
            std::mem::forget(st.ui.take());
        }
    }

    /// The screen's hang limit, from the kick's return to the 3D fence. The 5 ms rule of the experiments does not hold there (the
    /// user, 2026-12-22): Vulkan shares the GPU and a frame may wait behind its work. Real hangs, which the firmware ends
    /// with a reset, took 55 to 70 ms (PHONE-RUNS "Changed rules").
    const SCREEN_HANG_US: u64 = 50_000;
    /// No fence at all after this long: hung.
    const SCREEN_WAIT_MS: i32 = 300;
    /// Slower frames are counted in the log.
    const SCREEN_LATE_US: u64 = 5_000;

    /// The screen's limits for the shadow runs too (the user, 2026-12-23): own2 was stopped by a job that ended 5.1 ms after the kick, while
    /// Vulkan had the GPU as well. What is sent with iOS shut down (`ui_replay`, `phone_tri`) keeps 5 ms and 20 ms.
    pub fn beside_vulkan(&mut self) {
        (self.wait_ms, self.hang_us, self.total_us) = (Self::SCREEN_WAIT_MS, Self::SCREEN_HANG_US, u64::MAX);
    }

    /// Counts a screen frame slower than [`Self::SCREEN_LATE_US`].
    pub(crate) fn note_late(t: &Timing) {
        static LATE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if t.d3_us.saturating_sub(t.kick_us) > Self::SCREEN_LATE_US {
            let n = LATE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n <= 10 || n % 50 == 0 {
                eprintln!("smelt-hybrid: session: late frame {n}: kick_us={} ta_us={} d3_us={} woke_us={}", t.kick_us, t.ta_us, t.d3_us, t.woke_us);
            }
        }
    }

    /// The session's end of a frame's dma-bufs, before anything of the frame. A refusal ends the executor as a hang does, whether
    /// or not the connection lives: nothing is submitted after it, by this session or another.
    fn bring(st: &mut State, tex: &[draw::job::Tex]) -> Result<(), ExecError> {
        let Some(s) = st.session.as_mut() else { return Ok(()) };
        let r = s.bring(tex);
        st.hung |= r.is_err();
        r.map_err(ExecError::Import)
    }

    /// As `run_replay_to` into the dma-buf `screen`, in a session kept between frames (`draw::job::Session`): the contexts and
    /// buffers are made once. `textures` must be regions kept for good (`guest_tex`'s ring) or dma-bufs.
    pub fn run_screen(&self, d: &Desc, snap: &Snapshot, textures: &[(u64, std::sync::Arc<HostRegion>)], screen: i32) -> Result<Timing, ExecError> {
        let mut st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        let kmd = |e: draw::job::JobError| match e {
            draw::job::JobError::Kmd(e) => ExecError::Kmd(e.to_string()),
            draw::job::JobError::Late(why) => ExecError::Late(why),
            draw::job::JobError::Hang { what, after_us, timed_out, timing, picture_read } => ExecError::Hang { what, after_us, timed_out, timing, picture_read },
        };
        let tex: Vec<_> = textures.iter().map(|(va, h)| h.tex(*va)).collect();
        if let Some(why) = draw::job::lost(d, snap, &tex) {
            return Err(ExecError::Overlap(why));
        }
        if let Some(why) = snap.parts.get("3D").and_then(|w| crate::kickopts::crowded(d, w, &|a, n| snap.find(a, n).map(|(i, k)| snap.bufs[i].words[k..k + n].to_vec()))) {
            return Err(ExecError::Overlap(why));
        }
        #[cfg(feature = "hybrid")]
        if let Some(why) = crate::kickopts::homeless(snap) {
            return Err(ExecError::Overlap(why));
        }
        if !st.session.as_ref().is_some_and(|s| s.fits(d, snap)) {
            if st.sessions >= self.max_sessions {
                return Err(ExecError::Region(format!("{} sessions made: the layout keeps changing", st.sessions)));
            }
            if let Some(why) = draw::job::unheld(d, snap) {
                return Err(ExecError::Overlap(why));
            }
            let t = (self.transport)().map_err(ExecError::Kmd)?;
            let dev = Device::connect(t).map_err(|e| ExecError::Kmd(e.to_string()))?;
            st.sessions += 1;
            if let Some(mut old) = st.session.take() {
                old.let_go();
                std::mem::forget(old);
            }
            let new = match draw::job::Session::new(dev, d, snap) {
                Ok(new) => new,
                Err(e) => {
                    // Its connection is dead, and no other follows a dead one.
                    st.hung = true;
                    return Err(kmd(e));
                }
            };
            eprintln!("smelt-hybrid: session {} made", st.sessions);
            st.session = Some(new);
        }
        Self::bring(&mut st, &tex)?;
        let Some(s) = st.session.as_mut() else { return Err(ExecError::Hung) };
        // SAFETY: the regions are the ring's, which are never unmapped (this function's contract).
        let r = unsafe { s.frame(d, snap, &tex, screen, Self::SCREEN_WAIT_MS, Self::SCREEN_HANG_US, u64::MAX) };
        if let Ok(t) = &r {
            Self::note_late(t);
        }
        if r.is_err() {
            st.hung = true;
            // The GPU may still read them: their places in the ring are not given out again.
            st.kept.extend(textures.iter().map(|t| t.1.clone()));
        }
        r.map_err(kmd)
    }

    fn run_prepared_in(&self, d: &Desc, snap: &Snapshot, tex: &crate::objects::PvrTexture, tex_state: &[(u64, Vec<u32>)], state: &mut State) -> Result<Timing, ExecError> {
        let tris: u64 = d.draws.iter().map(|x| x.vertices as u64 / 3).sum();
        pass_limit(d.draws.len(), tris, d.width() as u64, d.height() as u64, 0)?;
        d.check().map_err(|e| ExecError::Target(e.to_string()))?;
        if !d.target.linear() {
            return Err(ExecError::Target("run_prepared copies a linear picture only".into()));
        }
        if (self.region.len as u64) < d.layout.image_size {
            return Err(ExecError::Region(format!("{:#x} bytes needed", d.layout.image_size)));
        }
        let t = (self.transport)().map_err(ExecError::Kmd)?;
        let dev = Device::connect(t).map_err(|e| ExecError::Kmd(e.to_string()))?;
        // The texture stays locked from the clean to the copy: nothing reads its bytes while the GPU runs.
        let r = {
            let mut td = tex.0.d.lock();
            let row = d.target.row_pitch() as usize;
            let n = (row * d.height() as usize).min(td.bytes.len());
            let mut copy = |p: *const u8| {
                // SAFETY: after the fence and the invalidate; `p` holds image_size >= n bytes (checked in `plan`),
                // read once by raw pointer into our own buffer.
                unsafe { std::ptr::copy_nonoverlapping(p, td.bytes.as_mut_ptr(), n) };
            };
            // SAFETY: the region's contract (HostRegion::new); on a hang it is kept for good below.
            unsafe { draw::job::render(&dev, d, snap, self.region.ptr, self.wait_ms, self.hang_us, self.total_us,
                &draw::job::Extra { tex_state, ..Default::default() }, &mut copy) }
        };
        match r {
            Ok(t) => match dev.close() {
                Ok(()) => Ok(t),
                Err(e) => Err(ExecError::Kmd(e.to_string())),
            },
            Err(draw::job::JobError::Hang { what, after_us, timed_out, timing, picture_read }) => {
                // Free nothing: keep the render node open and the target mapped for good.
                std::mem::forget(dev);
                state.kept.push(self.region.clone());
                state.hung = true;
                Err(ExecError::Hang { what, after_us, timed_out, timing, picture_read })
            }
            Err(draw::job::JobError::Late(why)) => {
                let _ = dev.close();
                Err(ExecError::Late(why))
            }
            Err(draw::job::JobError::Kmd(e)) => {
                if dev.is_poisoned() {
                    // A failed call after the wraps: the kernel may still hold them; keep the target.
                    state.kept.push(self.region.clone());
                }
                let _ = dev.close();
                Err(ExecError::Kmd(e.to_string()))
            }
        }
    }

    /// [`PvrExecutor::run_screen`] for the very job of the call before it, which must have been `Ok`, but for `changes` (address,
    /// words; `draw::job::Session::frame_with_changes`). `parts`: that job's snapshot without its buffers. None, with nothing done:
    /// the session cannot take it, `run_screen` can.
    pub fn run_screen_with_changes(&self, d: &Desc, parts: &Snapshot, changes: &[(u64, Vec<u32>)], textures: &[(u64, std::sync::Arc<HostRegion>)],
        screen: i32) -> Result<Option<Timing>, ExecError> {
        let mut st = self.state.lock();
        if st.hung {
            return Err(ExecError::Hung);
        }
        if let Some(why) = st.session.as_ref().and_then(|s| s.crowded(d, parts, changes)) {
            return Err(ExecError::Overlap(why));
        }
        let tex: Vec<_> = textures.iter().map(|(va, h)| h.tex(*va)).collect();
        Self::bring(&mut st, &tex)?;
        let Some(s) = st.session.as_mut() else { return Ok(None) };
        // SAFETY: as in `run_screen`.
        let r = unsafe { s.frame_with_changes(d, parts, changes, &tex, screen, Self::SCREEN_WAIT_MS, Self::SCREEN_HANG_US, u64::MAX) };
        if let Ok(Some(t)) = &r {
            Self::note_late(t);
        }
        if r.is_err() {
            st.hung = true;
            // As in `run_screen`.
            st.kept.extend(textures.iter().map(|t| t.1.clone()));
        }
        r.map_err(|e| match e {
            draw::job::JobError::Kmd(e) => ExecError::Kmd(e.to_string()),
            draw::job::JobError::Late(why) => ExecError::Late(why),
            draw::job::JobError::Hang { what, after_us, timed_out, timing, picture_read } => ExecError::Hang { what, after_us, timed_out, timing, picture_read },
        })
    }
}

impl Executor for PvrExecutor {
    fn submit(&self, list: CommandList) -> Result<(), NsErrorText> {
        let mut st = self.state.lock();
        let run = if st.hung { Run { result: Err(ExecError::Hung), desc: None, fragment: None } } else { self.run(&list, &mut st) };
        let out = run.result.clone().map(|_| ()).map_err(|e| e.ns_error());
        st.runs.push(run);
        out
    }
}

impl Drop for PvrExecutor {
    fn drop(&mut self) {
        // Regions kept after a hang are never released.
        for r in self.state.get_mut().kept.drain(..) {
            std::mem::forget(r);
        }
    }
}

type Compiled = (Vec<u32>, u32, String, Vec<smelt_shaderc::backend::MachineOp>);

/// The guest's fragment function `entry` in library `air` -> (USC words, uniform buffer index, lowest confidence,
/// machine operations). Every refusal of the compiler is passed on as text; so is a program that reads no uniform
/// buffer or more than one, or whose length never ran in rawtri's slot.
pub fn compile_fragment(air: &[u8], entry: &str) -> Result<Compiled, String> {
    use smelt_shaderc::backend::{Confidence, Pvr};
    use smelt_shaderc::ir::Op;
    use smelt_shaderc::isel::{select_fragment, FragTarget};
    let f = smelt_shaderc::compile(air, entry).map_err(|e| format!("compiler: {e}"))?;
    let ops = select_fragment(&f, FragTarget { ao: 1, max_words: FRAG_MAX_WORDS }).map_err(|e| format!("compiler: {e}"))?;
    let mut bindings: Vec<u32> = f.insts.iter().filter_map(|i| match i.op { Op::LoadBuf { binding, .. } => Some(binding), _ => None }).collect();
    bindings.dedup();
    let [binding] = bindings[..] else {
        return Err(format!("the program reads uniform buffers {bindings:?}: exactly one is DMA'd to sh1-4"));
    };
    let (mut bytes, mut conf) = (Vec::new(), Confidence::ProvenOnGpu);
    for m in &ops {
        let (b, c, _) = Pvr.encode_tagged(m).map_err(|e| format!("encoder: {e}"))?;
        bytes.extend(b);
        conf = conf.max(c);
    }
    if bytes.len() % 4 != 0 {
        return Err(format!("program of {} bytes is not whole words", bytes.len()));
    }
    let words: Vec<u32> = bytes.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if !(FRAG_MIN_WORDS..=FRAG_MAX_WORDS).contains(&words.len()) {
        return Err(format!("program of {} words: only {FRAG_MIN_WORDS}-{FRAG_MAX_WORDS} ran in this slot", words.len()));
    }
    Ok((words, binding, format!("{conf:?}"), ops))
}

/// Puts a compiled program and its uniforms into the prepared input: the words at [`FRAG_PROGRAM`] (the words after
/// the vendor's 15 must be zero up to [`FRAG_BUFFER_END`], as `ccown.py` checks), the uniforms at the push constant
/// the fragment PDS DMA reads (constants + 0x20, smelt-cmd build.rs), in place of the colour's byte/255 floats.
pub fn put_fragment(snap: &mut Snapshot, l: &Layout, f: &Fragment) -> Result<(), String> {
    let tail = ((FRAG_BUFFER_END - FRAG_PROGRAM) / 4) as usize - FRAG_MIN_WORDS;
    let (b, w) = snap.find(FRAG_PROGRAM, FRAG_MIN_WORDS + tail).ok_or("the fragment program's USC buffer is not in tri_va.bin")?;
    let words = &mut snap.bufs[b].words;
    if words[w + FRAG_MIN_WORDS..w + FRAG_MIN_WORDS + tail].iter().any(|&x| x != 0) {
        return Err("USC words after the vendor's fragment program are not zero".into());
    }
    words[w..w + f.words.len()].copy_from_slice(&f.words);
    let (b, w) = snap.find(l.consts + 0x20, 4).ok_or("the push constants are not in tri_va.bin")?;
    for k in 0..4 {
        snap.bufs[b].words[w + k] = u32::from_le_bytes(f.uniform[4 * k..4 * k + 4].try_into().unwrap_or_default());
    }
    Ok(())
}

/// The corners `Draw::triangles(N, corners, _)` needs to draw exactly these N triangles (Vulkan NDC), each in the
/// winding of `Draw::BASE_CORNERS` (the proven one; ISP cull words are copied, not decoded). Refused unless
/// triangle t is triangle 0's shape in band t of N.
pub fn band_corners(pos: &[[f32; 2]]) -> Result<[[f32; 2]; 3], ExecError> {
    let n = pos.len() / 3;
    if n == 0 || pos.len() % 3 != 0 {
        return Err(ExecError::Geometry(format!("{} vertices", pos.len())));
    }
    let area = |v: &[[f32; 2]]| (v[1][0] - v[0][0]) * (v[2][1] - v[0][1]) - (v[1][1] - v[0][1]) * (v[2][0] - v[0][0]);
    let base_sign = area(&Draw::BASE_CORNERS).signum();
    let wind = |v: &[[f32; 2]]| -> [[f32; 2]; 3] {
        if area(v).signum() == base_sign { [v[0], v[1], v[2]] } else { [v[0], v[2], v[1]] }
    };
    let t0 = wind(&pos[0..3]);
    if area(&t0) == 0.0 {
        return Err(ExecError::Geometry("triangle 0 has no area".into()));
    }
    // Undo band 0's squeeze: y' = ((y + 1) / 2) / N * 2 - 1.
    let corners = t0.map(|[x, y]| [x, ((y + 1.0) * 0.5 * n as f32) * 2.0 - 1.0]);
    for t in 0..n {
        let want = corners.map(|[x, y]| [x, ((y + 1.0) * 0.5 + t as f32) / n as f32 * 2.0 - 1.0]);
        let got = wind(&pos[3 * t..3 * t + 3]);
        let close = |a: &[f32; 2], b: &[f32; 2]| (a[0] - b[0]).abs() <= 1e-4 && (a[1] - b[1]).abs() <= 1e-4;
        if !want.iter().all(|w| got.iter().any(|g| close(g, w))) {
            return Err(ExecError::Geometry(format!("triangle {t} is not triangle 0's shape in band {t} of {n}: {got:?}, expected {want:?}")));
        }
    }
    Ok(corners)
}

#[cfg(test)]
mod time_limit_tests {
    use super::*;

    fn new() -> PvrExecutor {
        let make = || Ok(Box::new(smelt_kmd::Recorder::new(false)) as Box<dyn Transport>);
        // SAFETY: nothing of the region is ever touched: no job is made.
        PvrExecutor::new(Box::new(make), PathBuf::new(), Default::default(), unsafe { HostRegion::new(std::ptr::null_mut(), 0, None) })
    }

    /// The user's safety limits, in what really runs our jobs: 5 ms from the kick's return and 20 ms with the kick, in a new executor and in a session of the UI's made from it.
    #[test]
    fn a_new_executor_has_the_agreed_limits() {
        let exec = new();
        assert_eq!((exec.hang_us, exec.total_us), (5_000, 20_000));
        #[cfg(feature = "hybrid")]
        {
            exec.ui_with(crate::uisession::Settings { slots: 1, tails: true, look: false, append: false, timelines: false, fences: false });
            assert_eq!(exec.state.lock().ui.as_ref().unwrap().limits(), (5_000, 20_000));
        }
    }

    /// The limits beside Vulkan (50 ms, or no fence for 300; over 5 only said in the log) are an executor's that was told so, and of its sessions; a new one has the others. And only the shadow mode tells
    /// one: no tool for iOS off does, nor anything else of the library.
    #[test]
    #[cfg(feature = "hybrid")]
    fn the_limits_beside_vulkan_are_the_shadow_modes_alone() {
        let mut exec = new();
        exec.beside_vulkan();
        assert_eq!((exec.wait_ms, exec.hang_us, exec.total_us), (300, 50_000, u64::MAX));
        assert_eq!(PvrExecutor::SCREEN_LATE_US, 5_000);
        exec.ui_with(crate::uisession::Settings { slots: 1, tails: true, look: false, append: false, timelines: false, fences: false });
        assert_eq!(exec.state.lock().ui.as_ref().unwrap().limits(), (50_000, u64::MAX));
        let other = new();
        assert_eq!((other.hang_us, other.total_us), (5_000, 20_000));
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let call = concat!(".beside_", "vulkan()");
        let who = |dir: &str| -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(here.join(dir)).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "rs"))
                .filter(|p| std::fs::read_to_string(p).unwrap().contains(call)).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert!(who("examples").is_empty(), "a tool for iOS off has the limits beside Vulkan: {:?}", who("examples"));
        // This file: the test above.
        assert_eq!(who("src"), ["pvrexec.rs", "uilive.rs"]);
    }
}

#[cfg(test)]
mod pass_limit_tests {
    use super::*;

    #[test]
    fn attach_notes_16_limit_refuses_by_name() {
        assert!(pass_limit(1, 1, 1080, 2410, 1).is_ok());
        assert!(pass_limit(64, 1000, 780, 1740, 1).is_ok());
        assert!(pass_limit_n(MAX_IOS_DRAWS_PER_PASS, 300, 1000, 780, 1740, 0).is_ok());
        assert!(pass_limit_n(MAX_IOS_DRAWS_PER_PASS, 301, 1, 780, 1740, 0).is_err());
        for (d, t, w, h, f) in [(65, 1, 32, 32, 0), (1, 1001, 32, 32, 0), (2, 2, 32, 32, 2), (1, 1, 1081, 32, 0), (1, 1, 32, 2411, 0)] {
            assert!(matches!(pass_limit(d, t, w, h, f), Err(ExecError::PassLimit(_))), "{d} {t} {w}x{h} {f}");
        }
    }
}

// ---------------------------------------------------------------- the iOS render-server pass (step c, offline)

/// A pipeline the iOS path draws: both functions with their constants, and the colour formats (index, format).
/// The table is the caller's input (from the census of a recording, never in git).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IosPipeline {
    pub vertex: FnRef,
    pub fragment: FnRef,
    pub colors: Vec<(u64, u64)>,
}

/// The pipelines plan_ios takes; `open`: any pipeline with a fragment function (the vendor compiler decides).
#[derive(Debug, Clone, Default)]
pub struct IosTable(pub Vec<IosPipeline>, pub bool);

impl IosTable {
    /// Admits every pipeline with a fragment function: shaders go through the vendor compiler (HANDOVER 1a).
    pub fn open() -> IosTable {
        IosTable(Vec::new(), true)
    }
}

/// Premultiplied over on c0: (one, oneMinusSourceAlpha, add) for RGB and alpha, all channels (census.py PREMUL).
pub(crate) const PREMUL_OVER: crate::objects::Blend = [1, 5, 0, 1, 5, 0, 15];
/// The iOS 3-target layout around c0 (IOS-SHADER-NEEDS 2026-12-18; smelt-cmd `passes::ios_attachments`):
/// c1 RGBA16Float, c2 R32Float, neither loaded nor stored.
const IOS_MORE: [(u64, u64); 2] = [(1, 115), (2, 55)];

#[derive(Debug, Clone, PartialEq)]
pub struct IosAttachment {
    pub index: u64,
    pub format: u64,
    pub width: u64,
    pub height: u64,
    pub load: u64,
    pub store: u64,
}

/// Fragment texture 0's pixels: here, or (`bytes` empty) to come with Vulkan's command buffer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tex0 {
    pub bytes: Vec<u8>,
    pub late: Option<reims_vgpu_vulkan::offload::Late>,
}

impl std::ops::Deref for Tex0 {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

/// One planned draw: everything the job reads, as offsets into the buffers the draw bound.
#[derive(Debug, Clone, PartialEq)]
pub struct IosDrawPlan {
    pub vertex: FnRef,
    pub fragment: FnRef,
    /// c0 premultiplied over (true) or blending off (false): the two c0 blends `plan_ios` takes.
    pub blend: bool,
    /// The blending of every colour attachment that blends, write mask included: part of the vendor compile's key.
    pub blends: Vec<(u64, crate::objects::Blend)>,
    pub primitive: u64,
    pub index: translate::IndexDesc,
    /// Lowest and highest vertex the indices name.
    pub vertices: (u32, u32),
    pub layout: crate::objects::VertexLayout,
    /// (index, offset in the buffer, bytes the layout needs (0 for buffers the layout does not read)).
    pub vertex_buffers: Vec<(u64, u64, u64)>,
    pub fragment_buffers: Vec<(u64, u64)>,
    /// (index, format, width, height).
    pub fragment_textures: Vec<(u64, u64, u64, u64)>,
    /// Optional CPU bytes for slot-0 fragment texture (populated only when requested, e.g. displayPresent).
    pub fragment_tex0_bytes: Option<Tex0>,
    /// The bound vertex buffers' bytes (slot, from the bound offset on), for displayPresent only (`guest_tex`).
    pub vertex_data: Vec<(u64, Vec<u8>)>,
    pub fragment_samplers: Vec<(u64, [u64; 3])>,
    pub viewport: [f64; 6],
    pub scissor: [u64; 4],
    /// The programs: TODO hooks until step (a) lands (our vertex program, the specialised fragment compile).
    pub vertex_program: String,
    pub fragment_program: String,
}

/// The planned job for one iOS pass. `build` is the pass builder's hook (smelt-cmd `passes::ios_pass`, step b).
#[derive(Debug, Clone, PartialEq)]
pub struct IosJob {
    pub target: IosAttachment,
    pub more: Vec<IosAttachment>,
    pub draws: Vec<IosDrawPlan>,
    pub build: String,
    /// smelt-cmd's clear word of c0 (`PassDesc::clear_abgr`), where c0 is cleared. Not in `lines`.
    pub clear_abgr: Option<u32>,
}

impl IosJob {
    /// The job as text lines: the format of the frozen prediction (hybrid/ios-pass-prediction.txt).
    pub fn lines(&self) -> Vec<String> {
        let t = &self.target;
        let mut v = vec!["accept".to_string(), format!("target c0 fmt={} {}x{} load={} store={}", t.format, t.width, t.height, t.load, t.store)];
        for a in &self.more {
            v.push(format!("attachment c{} fmt={} load={} store={}", a.index, a.format, a.load, a.store));
        }
        let list = |x: &[u32]| x.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        for (i, d) in self.draws.iter().enumerate() {
            v.push(format!("draw {i} vertex={} constants={} fragment={} constants={} blend=premul-over primitive={}",
                d.vertex.function, d.vertex.constants.len(), d.fragment.function, d.fragment.constants.len(), d.primitive));
            let w = if d.index.index_type == 0 { 2 } else { 4 };
            v.push(format!("draw {i} index type={} count={} offset={} bytes={} values={} vertices={}..={}", d.index.index_type,
                d.index.values.len(), d.index.offset, w * d.index.values.len(), list(&d.index.values), d.vertices.0, d.vertices.1));
            let attrs: Vec<String> = d.layout.attributes.iter().map(|a| format!("{}:{}@{}", a.0, a.1, a.2)).collect();
            let (lb, stride) = d.layout.layouts[0];
            v.push(format!("draw {i} layout buffer={lb} stride={stride} attributes={}", attrs.join(",")));
            for (k, off, need) in &d.vertex_buffers {
                v.push(if *need > 0 { format!("draw {i} vertex-buffer {k} offset={off} needed={need}") } else { format!("draw {i} vertex-buffer {k} offset={off}") });
            }
            for (k, off) in &d.fragment_buffers {
                v.push(format!("draw {i} fragment-buffer {k} offset={off}"));
            }
            for (k, f, w, h) in &d.fragment_textures {
                v.push(format!("draw {i} fragment-texture {k} fmt={f} {w}x{h}"));
            }
            for (k, f) in &d.fragment_samplers {
                v.push(format!("draw {i} fragment-sampler {k} min={} mag={} mip={}", f[0], f[1], f[2]));
            }
            let vp = d.viewport;
            let s = d.scissor;
            v.push(format!("draw {i} viewport={},{},{},{} scissor={},{},{},{}", vp[0], vp[1], vp[2], vp[3], s[0], s[1], s[2], s[3]));
            v.push(format!("draw {i} program vertex={}", d.vertex_program));
            v.push(format!("draw {i} program fragment={}", d.fragment_program));
        }
        v.push(format!("build {}", self.build));
        v
    }
}

/// The iOS render-server pass shape (step c of the integration plan): one render pass with c0 BGRA8 or RGBA8 (load
/// or clear, stored), alone or with the c1 RGBA16Float / c2 R32Float companions, indexed triangle draws whose pipelines are all
/// in `table` with premultiplied-over blending on c0, a vertex descriptor, fragment buffers / textures / samplers.
/// Anything else is refused with the reason (the pass then stays on Vulkan). Plans only: nothing is built or run;
/// the programs and the pass blocks are TODO hooks for steps (a) and (b).
pub fn plan_ios(list: &CommandList, table: &IosTable) -> Result<IosJob, ExecError> {
    let report = translate::translate(list);
    let f = &report.frame;
    if f.passes.len() != 1 || !f.readbacks.is_empty() || !f.computes.is_empty() {
        return Err(ExecError::NotOneRenderPass { passes: f.passes.len(), blits: f.readbacks.len(), computes: f.computes.len() });
    }
    // Viewport and scissor are checked here per draw; any other gap the translator names refuses the pass.
    let state_ok = |m: &Missing| matches!(m, Missing::RenderState(s) if s.starts_with("viewport") || s.starts_with("scissor"));
    if let Some(m) = report.missing.iter().find(|m| matches!(m, Missing::Malformed(_) | Missing::RenderState(_)) && !state_ok(m)) {
        return Err(ExecError::Translate(m.clone()));
    }
    let p: &PassDesc = &f.passes[0];
    let (w, h) = (p.target.width, p.target.height);
    // c0 BGRA8 or RGBA8 (MTLPixelFormat 80 / 70): the same pass words (smelt-cmd passes::ios_pass_atts).
    // c0 BGRA8_sRGB (81): alone, clear, stored (capfmt81); more attachments, load, DontCare refused (ios_buildable names it).
    if !matches!(p.target.pixel_format, BGRA8 | RGBA8 | BGRA8_SRGB) {
        return Err(ExecError::TargetFormat(p.target.pixel_format));
    }
    if p.target.pixel_format == BGRA8_SRGB && (!p.more.is_empty() || p.load != LOAD_CLEAR || p.store != 1) {
        return Err(ExecError::Target(format!("c0 format 81 (BGRA8_sRGB) with {} more attachments, load {} store {} (measured: alone, clear, stored; capfmt81)",
            p.more.len(), p.load, p.store)));
    }
    // c0 Load (capst c_ld_* 32x32/64x48/780x1740 alone, capmix2 h_ld3_* 32x32/64x48/128x96 in the 3-target layout)
    // or Clear, stored. DontCare (0): c0 alone only (capdc1 d_dc_{rgba8,bgra8}_* 32x32/64x48/780x1740); with more
    // attachments it has no capture: refused.
    if !(matches!(p.load, 1 | 2) || (p.load == 0 && p.more.is_empty())) || p.store != 1 {
        return Err(ExecError::LoadAction(p.load));
    }
    let tex_desc = |id: &reims_vgpu_vulkan::core::platform::ObjId| list.refs.textures.get(id).map(|t| t.0.d.lock().desc);
    // c0 alone, c0 + one more (cap10 n01/n02/n03/n09: c1 RGBA16F / R32F / RGBA8 / BGRA8 at c0's size), or the iOS
    // 3-target layout.
    let mut more = Vec::new();
    if p.more.len() == 1 {
        let m = &p.more[0];
        let d = m.1.as_ref().and_then(tex_desc).ok_or_else(|| ExecError::Target("c1 texture not kept".into()))?;
        if m.0 != 1 || !matches!(d.pixel_format, 115 | 55 | RGBA8 | BGRA8) || (d.width, d.height) != (w, h) {
            return Err(ExecError::Target(format!("2 colour attachments: c{} format {} {}x{} (captured: c1 115/55/70/80 at {w}x{h}, cap10)",
                m.0, d.pixel_format, d.width, d.height)));
        }
        more.push(IosAttachment { index: 1, format: d.pixel_format, width: w, height: h, load: m.2, store: m.3 });
    }
    for (k, &(index, format)) in IOS_MORE.iter().enumerate().take(if p.more.len() < 2 { 0 } else { IOS_MORE.len() }) {
        let m = p.more.get(k).filter(|m| m.0 == index)
            .ok_or_else(|| ExecError::Target(format!("colour attachment {index} missing (the iOS 3-target layout)")))?;
        let d = m.1.as_ref().and_then(tex_desc).ok_or_else(|| ExecError::Target(format!("c{index} texture not kept")))?;
        if d.pixel_format != format || (d.width, d.height) != (w, h) || m.3 != 0 {
            return Err(ExecError::Target(format!("c{index}: format {} {}x{} store {} (the iOS layout: {format} {w}x{h}, not stored)",
                d.pixel_format, d.width, d.height, m.3)));
        }
        more.push(IosAttachment { index, format, width: w, height: h, load: m.2, store: m.3 });
    }
    if p.more.len() > 1 && p.more.len() != IOS_MORE.len() {
        return Err(ExecError::Target(format!("{} colour attachments (captured: 1, 2, or the iOS 3-target layout)", p.more.len() + 1)));
    }
    if p.draws.is_empty() {
        return Err(ExecError::DrawCount(0));
    }
    let tris: u64 = p.draws.iter().map(|d| d.count / 3).sum();
    pass_limit_n(MAX_IOS_DRAWS_PER_PASS, p.draws.len(), tris, w, h, 0)?;
    let buf_len = |id| list.refs.buffers.get(id).map(|b| b.0.d.lock().bytes.len() as u64).unwrap_or(0);
    let mut draws = Vec::new();
    for (i, d) in p.draws.iter().enumerate() {
        let pl = list.refs.render_pipelines.get(&d.pipeline).ok_or_else(|| ExecError::Translate(Missing::Malformed("pipeline not kept".into())))?;
        let pd = pl.0.d.lock();
        let frag = d.fragment_fn.clone();
        let blend = pd.blends.iter().find(|b| b.0 == 0).map(|b| b.1);
        let names = format!("{} + {}", d.vertex_fn.function, frag.as_ref().map_or("(none)", |f| f.function.as_str()));
        let refuse = |why: String| ExecError::Shader { vertex: Box::new(d.vertex_fn.clone()), fragment: frag.clone().map(Box::new), why: format!("draw {i}: {why}") };
        let known = frag.as_ref().is_some_and(|f| table.1 || table.0.iter().any(|k| k.vertex == d.vertex_fn && &k.fragment == f && k.colors == pd.colors));
        if !known {
            return Err(refuse(format!("pipeline {names} (c0 blend {}) is not in the iOS table", if blend.is_some() { "on" } else { "off" })));
        }
        // Off (None; capst c_clr_* RGBA8 alone, capmix2 l_fmt_bgra8, a_c1_pm* BGRA8 3-target) or premultiplied over.
        if blend.is_some() && blend != Some(PREMUL_OVER) {
            return Err(refuse(format!("pipeline {names}: c0 blend {blend:?} is neither off nor premultiplied over")));
        }
        if d.primitive != TRIANGLE || d.count == 0 || d.count % 3 != 0 {
            return Err(ExecError::Primitive { primitive: d.primitive, count: d.count });
        }
        // A plain (non-indexed) triangle list is its sequential index list: pure index math, no buffer.
        let index = match d.index.clone() {
            Some(i) => i,
            None => translate::IndexDesc { index_type: 1, buffer: reims_vgpu_vulkan::core::platform::ObjId(0), offset: 0,
                values: (d.start..d.start + d.count).map(|v| u32::try_from(v).map_err(|_| ExecError::Primitive { primitive: d.primitive, count: d.count })).collect::<Result<_, _>>()? },
        };
        // Attribute-less vertex pulling (primitive_image: no MTLVertexDescriptor, vcown::find accepts its dumps,
        // capimg1 2026-12-18): no layout, nothing fetched; bound buffers are recorded with 0 bytes needed.
        let layout = match pd.layout.clone() {
            None => crate::objects::VertexLayout { layouts: vec![], attributes: vec![] },
            Some(l) => l,
        };
        let attrless = layout.layouts.is_empty() && layout.attributes.is_empty();
        if !attrless && !(layout.layouts.len() == 1 && layout.layouts[0].1 > 0) {
            return Err(refuse("not one vertex buffer layout (nor attribute-less)".into()));
        }
        let (lb, stride) = layout.layouts.first().copied().unwrap_or((u64::MAX, 0));
        let lo = *index.values.iter().min().unwrap_or(&0);
        let hi = *index.values.iter().max().unwrap_or(&0);
        let need = (u64::from(hi) + 1) * stride;
        let mut vbs: Vec<(u64, u64, u64)> = Vec::new();
        for (k, bytes, id, _) in &d.vertex_buffers {
            let n = if *k == lb { need } else { 0 };
            if n > bytes.len() as u64 {
                return Err(ExecError::MissingData(format!("draw {i}: vertex buffer {k} holds {} bytes, {n} needed", bytes.len())));
            }
            vbs.push((*k, buf_len(id) - bytes.len() as u64, n));
        }
        if !attrless && !vbs.iter().any(|b| b.0 == lb) {
            return Err(ExecError::MissingData(format!("draw {i}: vertex buffer {lb} (the layout's) not bound")));
        }
        vbs.sort();
        let mut fbs: Vec<(u64, u64)> = d.fragment_buffers.iter().map(|(k, b, id, _)| (*k, buf_len(id) - b.len() as u64)).collect();
        fbs.sort();
        let mut texs = Vec::new();
        let mut tex0_bytes = None;
        for (k, t) in &d.fragment_textures {
            let td = tex_desc(t).ok_or_else(|| ExecError::Translate(Missing::Malformed(format!("fragment texture {k} not kept"))))?;
            texs.push((*k, td.pixel_format, td.width, td.height));
            if *k == 0 {
                if let Some(tex_obj) = list.refs.textures.get(t) {
                    let b = &tex_obj.0.d.lock().bytes;
                    if !b.is_empty() || tex_obj.1.is_some() {
                        tex0_bytes = Some(Tex0 { bytes: b.to_vec(), late: tex_obj.1.clone() });
                    }
                }
            }
        }
        texs.sort();
        let mut smps = d.fragment_samplers.clone();
        smps.sort();
        let full = [0.0, 0.0, w as f64, h as f64, 0.0, 1.0];
        let viewport = d.viewport.unwrap_or(full);
        if viewport != full {
            return Err(refuse(format!("viewport {viewport:?} (not the whole {w}x{h} target)")));
        }
        let scissor = d.scissor.unwrap_or([0, 0, w, h]);
        if scissor[2] == 0 || scissor[3] == 0 || scissor[0] + scissor[2] > w || scissor[1] + scissor[3] > h {
            return Err(refuse(format!("scissor {scissor:?} outside the {w}x{h} target")));
        }
        draws.push(IosDrawPlan {
            vertex_program: format!("TODO(a) {}: our vertex program", d.vertex_fn.function),
            fragment_program: format!("TODO(a) {}: compile the specialised function", frag.as_ref().map_or("", |f| f.function.as_str())),
            vertex: d.vertex_fn.clone(),
            fragment: frag.unwrap_or_else(|| d.vertex_fn.clone()),
            blend: blend.is_some(),
            blends: pd.blends.clone(),
            primitive: d.primitive,
            vertices: (lo, hi),
            index,
            layout,
            vertex_buffers: vbs,
            fragment_buffers: fbs,
            fragment_textures: texs,
            fragment_tex0_bytes: tex0_bytes,
            vertex_data: if d.vertex_fn.function == crate::guest_tex::PRESENT_VERTEX {
                d.vertex_buffers.iter().map(|(k, b, _, _)| (*k, b.clone())).collect()
            } else {
                Vec::new()
            },
            fragment_samplers: smps,
            viewport,
            scissor,
        });
    }
    // Step (b): smelt-cmd passes::ios_pass builds the pass blocks, today for 32x32 with c0 Clear only (pm2/pm4).
    let build = if (w, h) == (32, 32) && p.load == 2 {
        "TODO(b) passes::ios_pass: inputs (IosPlaces, IosInputs) not wired".to_string()
    } else {
        format!("TODO(b) passes::ios_pass: 32x32 clear only; this pass is {w}x{h}, c0 {}", if p.load == 2 { "clear" } else { "load" })
    };
    let target = IosAttachment { index: 0, format: p.target.pixel_format, width: w, height: h, load: p.load, store: p.store };
    Ok(IosJob { target, more, draws, build, clear_abgr: p.clear_abgr })
}

/// What the iOS pass builder (smelt-cmd `passes::ios_pass`) cannot take yet, as a refusal with the reason: the
/// pass stays on Vulkan. c0 load and A8 textures are being measured separately (2026-12-18); until then refused.
pub fn ios_buildable(job: &IosJob) -> Result<(), ExecError> {
    // 2 attachments: c0 BGRA8/RGBA8 CLEAR stored + c1 RGBA16F not stored (built memoryless CLEAR; a DontCare c1 load is
    // served by the clear) [meas capdc1 t_2att_* 32x32/64x48/780x1740, passes::ios_two_attachments]. Others refused.
    if let [c1] = job.more.as_slice() {
        if c1.format != 115 || c1.store != 0 || !matches!(c1.load, 0 | 2) || job.target.load != 2 {
            return Err(ExecError::Target(format!("2 colour attachments: c0 load {} + c1 format {} load {} store {} (measured: c0 clear + c1 115 not stored, capdc1)",
                job.target.load, c1.format, c1.load, c1.store)));
        }
    }
    // c0 BGRA8_sRGB: alone, clear, stored [meas capfmt81]; passes::ios_pass_atts with AttFormat::Bgra8Srgb.
    if job.target.format == BGRA8_SRGB {
        if !job.more.is_empty() || job.target.load != LOAD_CLEAR || job.target.store != 1 {
            return Err(ExecError::Target(format!("c0 format 81 (BGRA8_sRGB) with {} more attachments, load {} store {} (measured: alone, clear, stored; capfmt81)",
                job.more.len(), job.target.load, job.target.store)));
        }
    } else if !matches!(job.target.format, BGRA8 | RGBA8) || !(job.more.len() <= 1 || job.more.len() == IOS_MORE.len()) {
        return Err(ExecError::Target(format!("c0 format {} with {} more attachments (passes::ios_pass_atts: c0 RGBA8/BGRA8, alone, 2 or 3)",
            job.target.format, job.more.len())));
    }
    // c0 Load: passes::ios_pass_load (3-target, capmix2 h_ld3_*) / build_load (alone, capst c_ld_*, bit 6 capmix2 l_ld_*).
    // c0 DontCare: alone only (passes::ios_pass_atts, capdc1 d_dc_*).
    if !(matches!(job.target.load, 1 | 2) || (job.target.load == 0 && job.more.is_empty() && job.target.store == 1)) {
        return Err(ExecError::Target(format!("c0 load action {} with {} more attachments (measured: clear, load; DontCare alone stored)",
            job.target.load, job.more.len())));
    }
    Ok(())
}
