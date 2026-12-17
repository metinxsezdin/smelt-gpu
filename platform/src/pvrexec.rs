//! `PvrExecutor`: the first executor that runs a committed list on the GPU.
//!
//! It takes one simple render pass (clear, one draw of N non-indexed triangles, a uniform colour, a linear RGBA8 or
//! BGRA8 target), turns it into a smelt-cmd [`Desc`], and runs it through smelt-kmd as smelt-cmd's proven `draw`
//! does (examples/draw.rs, included below: same buffers, contexts, built commands, kick and clean-up order). Then it
//! waits on the fences and maps the outcome to the command buffer's status: `Ok` only when both fences signalled in
//! time. Everything else is refused with a named [`ExecError`] before any bridge call.
//!
//! What stands in for the missing pieces, honestly:
//! - Shaders: no USC is compiled from the guest's AIR. A pipeline runs only when its (vertex, fragment) pair is in
//!   the run-time table of [`KnownShaders`]: the pair is then executed by the vendor's `tri.vert`/`tri.frag` programs
//!   from tri.cmd (position from index, colour from a constant), fed with the corners read from the guest's vertex
//!   buffer and the colour read from its fragment buffer. Any other function is refused ([`ExecError::Shader`]).
//! - Vendor bytes (tri.cmd, tri_va.bin: programs, context words, buffers) are read from `data_dir` at each submit,
//!   never stored in the repository.
//! - The target: the GPU renders into a host mapping the executor was given ([`HostRegion`], on the phone a
//!   `MAP_SHARED` memfd), wrapped with 22.0 at the vendor layout's image address. After the fence and the 13.1
//!   invalidate the pixels are copied into the texture's CPU copy (what `read_pixels` and later blits read).
//! - Hangs: a fence not signalled within `wait_ms` (default 1 s) or signalled later than `hang_us` after the kick
//!   (default 5 ms) is a hang: the device is poisoned, nothing is freed, the render node stays open and the target
//!   mapping is kept for good; the executor refuses every later submit ([`ExecError::Hung`]).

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
mod draw {
    include!("../../smelt/smelt-cmd/examples/draw.rs");

    /// The render half of `draw`'s `job`, with the colour target wrapped from host memory instead of allocated.
    /// Same packets as `job` up to the kick except the image (22.0 + 6.16 in place of 6.8 + 6.16 + CPU map) and the
    /// 13.1 clean before the kick; then 13.1 invalidate after the fences, no 137.4 copy, and `job`'s clean-up order.
    pub(crate) mod job {
        use super::*;
        use smelt_kmd::import::{Imports, GUEST_WINDOW, WRAP_FLAGS};
        use std::time::Instant;

        /// How long each fence took after the kick, in microseconds.
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        pub struct Timing {
            pub ta_us: u64,
            pub d3_us: u64,
        }

        pub enum JobError {
            Kmd(Error),
            /// Not signalled in `wait_ms` (`timed_out`), or later than the hang limit. The device is poisoned.
            Hang { what: &'static str, after_us: u64, timed_out: bool },
        }

        impl From<Error> for JobError {
            fn from(e: Error) -> Self {
                JobError::Kmd(e)
            }
        }

        /// # Safety
        /// `target..target + d.layout.image_size` is a live host mapping (not owned by a Rust object) that stays
        /// mapped until this returns and, if it returns [`JobError::Hang`] or the device is poisoned, for good.
        /// `read` gets the target after the fence and the invalidate, before the wrap goes away.
        pub unsafe fn render(dev: &Device, d: &Desc, snap: &Snapshot, target: *mut u8, wait_ms: i32, hang_us: u64,
            read: &mut dyn FnMut(*const u8)) -> std::result::Result<Timing, JobError> {
            let mem = MemContext::new(dev)?;
            for i in 0..16u32 {
                let h = mem.open_heap(i)?;
                if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] {
                    return Err(Error::HeapLayout { index: i, base: h.base }.into());
                }
            }
            let mut imports = Imports::new(&mem, GUEST_WINDOW, WRAP_FLAGS);
            let bufs = BufferSet::new();
            for &(va, size, flags, name) in &hidden(d) {
                if va == d.layout.image {
                    // SAFETY: the caller's contract for `target`.
                    unsafe { imports.import_at(va, target, size) }?;
                } else {
                    bufs.add(mem.alloc(Place::At(va), size, flags, name)?);
                }
            }
            let pages: Vec<u32> = (1..=0x17f).collect();
            bufs.add(mem.alloc_sparse(Place::At(VA_SPILL), 0x24_0000, 0x40303, "Spill buffer", 0x240, &pages)?);
            for (k, b) in snap.bufs.iter().enumerate() {
                let size = 4 * b.words.len() as u64;
                if size & 0xfff != 0 || size > 0x10_0000 || b.flags & 0x30 != 0x30 {
                    return Err(input(format!("tri_va.bin record {k}")).into());
                }
                let g = bufs.add(mem.alloc(Place::At(b.va), size, b.flags, SUB)?);
                let last = b.words[b.words.len() - 1];
                if !g.write_bytes(0, &bytes(&b.words)) || g.read(b.words.len() - 1) != Some(last) {
                    return Err(input(format!("readback of prepared buffer {k}")).into());
                }
            }
            if d.target.fbc() {
                mem.invalidate_fbsc_table(1)?;
            }
            let (frag, geom) = (bytes(&snap.parts["ctxF"]), bytes(&snap.parts["ctxG"]));
            let rctx = RenderContext::new(&mem, &RenderContextDesc { priority: 1, flags: 0, frag_state: &frag, geom_state: &geom,
                max_3d_deadline_ms: 0xffff_ffff, max_ta_deadline_ms: 0xffff_ffff, ccb_size: 0 })?;
            let pm = BufferSet::new();
            let pm_global = pm.add(mem.alloc(Place::At(0xfa_4000_0000), 0x41000, PM_FLAGS, PM)?);
            let fl_global = FreeList::new(&mem, pm_global, None, 0x100, 0xd, 0x200, 0x10000)?;
            let mut sync: Option<SyncBlock> = None;
            let mut sets: Vec<HwrtSet> = Vec::new();
            for i in 0..3 {
                let fl_buf = pm.add(mem.alloc(Place::At(PM_FL[i]), 0x1000, PM_FLAGS, PM)?);
                let fl_local = FreeList::new(&mem, fl_buf, Some(&fl_global), 0, 0, 0x4a, 0x60)?;
                let ml = pm.add(mem.alloc(Place::At(PM_ML[i]), 0x2000, 0x400_0103, "MLIST")?);
                let st = pm.add(mem.alloc(Place::At(PM_ST[i]), 0x1000, 0x400_4103, "PMRenderStateBuffer")?);
                if sync.is_none() {
                    sync = Some(SyncBlock::new(dev)?);
                }
                let s = sync.as_ref().ok_or(Error::NoHandle("sync block"))?;
                for k in 0..2 {
                    s.set(i as u32 * 2 + k, 0)?;
                }
                sets.push(HwrtSet::new(&mem, ml, st, &TAIL_PTR[i..i + 1], fl_local, &fl_global)?);
            }
            let sync = sync.ok_or(Error::NoHandle("sync block"))?;
            // The CPU wrote the target last (or never): write its lines back before the GPU uses the pages.
            imports.clean_all()?;
            let timing = {
                let (tla, tl3) = (Timeline::new(dev, "rawtri-TA")?, Timeline::new(dev, "rawtri-3D")?);
                let ta = smelt_cmd::build::ta(d, sync.fw_addr() + 0x10);
                let (ta, d3) = (ta.bytes(), bytes(&snap.parts["3D"]));
                let t0 = Instant::now();
                let (fta, f3d) = rctx.kick(&RenderKick {
                    hwrt: &sets[2], sync: &sync, update_ta: Update { offset: 0x10, value: 1 }, update_3d: Update { offset: 0x10, value: 2 },
                    update_pr: Update { offset: 0x10, value: 1 }, cmd_ta: &ta, cmd_3d: &d3, ta_timeline: &tla, timeline_3d: &tl3, job_ref: 1,
                })?;
                let us = |t: Instant| t.duration_since(t0).as_micros() as u64;
                let hang = |what, after_us, timed_out| JobError::Hang { what, after_us, timed_out };
                fta.wait(wait_ms).map_err(|_| hang("TA", us(Instant::now()), true))?;
                let ta_us = us(Instant::now());
                f3d.wait(wait_ms).map_err(|_| hang("3D", us(Instant::now()), true))?;
                let d3_us = us(Instant::now());
                if d3_us > hang_us {
                    dev.poison(Error::FenceTimeout("render signalled after the hang limit"));
                    return Err(hang("3D", d3_us, false));
                }
                Timing { ta_us, d3_us }
            };
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            imports.invalidate_all()?;
            read(target);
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
            drop(mem);
            Ok(timing)
        }
    }
}

pub use draw::classify;
pub use draw::job::Timing;

/// Metal's pixel formats the executor renders to.
const BGRA8: u64 = 80;
const RGBA8: u64 = 70;
const LOAD_CLEAR: u64 = 2;
const TRIANGLE: u64 = 3;

/// A (vertex, fragment) pair the executor runs with the vendor's `tri.vert`/`tri.frag`, and where the guest keeps
/// the data those programs need.
#[derive(Debug, Clone, PartialEq)]
pub struct KnownPair {
    pub vertex: FnRef,
    pub fragment: FnRef,
    /// Vertex buffer index of the positions: float x, y at `offset + vertex * stride` (Metal NDC, y up).
    pub positions_index: u64,
    pub positions_offset: u64,
    pub positions_stride: u64,
    /// Fragment buffer index of the colour: float4 r, g, b, a at offset 0.
    pub colour_index: u64,
}

/// The run-time shader table. Empty by default: nothing runs until the caller says which functions it may stand in for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnownShaders(pub Vec<KnownPair>);

/// Memory the GPU renders into: a host mapping of the caller's (on the phone a `MAP_SHARED` memfd).
pub struct HostRegion {
    ptr: *mut u8,
    len: usize,
    release: Option<Box<dyn FnOnce() + Send + Sync>>,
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
        HostRegion { ptr, len, release }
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

/// Why a list was not run, or how its run ended. Every refusal is decided before the first bridge call.
#[derive(Debug, Clone, PartialEq)]
pub enum ExecError {
    /// The list has no render pass, more than one, or something besides it (blit, compute).
    NotOneRenderPass { passes: usize, blits: usize, computes: usize },
    /// A gap the translator names (malformed list, render state other than the default).
    Translate(Missing),
    /// A load action other than Clear.
    LoadAction(u64),
    /// No draw, or more than one draw call in the pass.
    DrawCount(usize),
    /// Not a triangle list, or a vertex count that is not 3N (N >= 1).
    Primitive { primitive: u64, count: u64 },
    /// A colour format other than RGBA8 / BGRA8.
    TargetFormat(u64),
    /// A target smelt-cmd refuses (`Desc::check`: unmeasured linear sizes, more than one draw, ...).
    Target(String),
    /// A pipeline function pair the run-time table does not hold.
    Shader { vertex: FnRef, fragment: Option<FnRef> },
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
    /// A fence did not signal in time, or signalled after the hang limit. Nothing was freed.
    Hang { what: &'static str, after_us: u64, timed_out: bool },
    /// An earlier submit hung: the executor runs nothing more.
    Hung,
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
            ExecError::Hang { .. } => "Hang",
            ExecError::Hung => "Hung",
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
}

type TransportFactory = Box<dyn Fn() -> Result<Box<dyn Transport>, String> + Send + Sync>;

struct State {
    hung: bool,
    runs: Vec<Run>,
    /// After a hang: kept for good (never unmapped).
    kept: Vec<std::sync::Arc<HostRegion>>,
}

/// Runs one simple render pass per command buffer on the GPU (module doc).
pub struct PvrExecutor {
    transport: TransportFactory,
    data_dir: PathBuf,
    shaders: KnownShaders,
    region: std::sync::Arc<HostRegion>,
    /// Longest fence wait (ms); default 1000.
    pub wait_ms: i32,
    /// Hang limit after the kick (µs); default 5000.
    pub hang_us: u64,
    state: Mutex<State>,
}

impl PvrExecutor {
    /// `transport` opens a connection per submit (the render node on the phone, a recorder in tests). `data_dir`
    /// holds tri.cmd and tri_va.bin. `region` is the render target memory.
    pub fn new(transport: TransportFactory, data_dir: PathBuf, shaders: KnownShaders, region: HostRegion) -> PvrExecutor {
        PvrExecutor {
            transport,
            data_dir,
            shaders,
            region: std::sync::Arc::new(region),
            wait_ms: 1000,
            hang_us: 5000,
            state: Mutex::new(State { hung: false, runs: Vec::new(), kept: Vec::new() }),
        }
    }
    /// True after a hang: nothing runs any more.
    pub fn hung(&self) -> bool {
        self.state.lock().hung
    }
    /// Every submit so far.
    pub fn runs(&self) -> Vec<Run> {
        self.state.lock().runs.clone()
    }

    /// The Desc a list becomes, or why it is refused. Touches no file and no device.
    pub fn plan(&self, list: &CommandList) -> Result<(Desc, crate::objects::PvrTexture), ExecError> {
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
        if p.draws.len() != 1 {
            return Err(ExecError::DrawCount(p.draws.len()));
        }
        let dr = &p.draws[0];
        if dr.primitive != TRIANGLE || dr.count == 0 || dr.count % 3 != 0 {
            return Err(ExecError::Primitive { primitive: dr.primitive, count: dr.count });
        }
        let format = match p.target.pixel_format {
            RGBA8 => Format::Rgba8,
            BGRA8 => Format::Bgra8,
            other => return Err(ExecError::TargetFormat(other)),
        };
        let pair = self.shaders.0.iter().find(|k| k.vertex == dr.vertex_fn && Some(&k.fragment) == dr.fragment_fn.as_ref())
            .ok_or_else(|| ExecError::Shader { vertex: dr.vertex_fn.clone(), fragment: dr.fragment_fn.clone() })?;
        let vb = dr.vertex_buffers.iter().find(|b| b.0 == pair.positions_index)
            .ok_or_else(|| ExecError::MissingData(format!("vertex buffer {} (positions) not bound", pair.positions_index)))?;
        let fb = dr.fragment_buffers.iter().find(|b| b.0 == pair.colour_index)
            .ok_or_else(|| ExecError::MissingData(format!("fragment buffer {} (colour) not bound", pair.colour_index)))?;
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
        let c: Vec<f32> = (0..4).filter_map(|k| f32_at(&fb.1, 4 * k)).collect();
        if c.len() != 4 {
            return Err(ExecError::MissingData(format!("colour buffer holds {} bytes, 16 needed", fb.1.len())));
        }
        let colour = abgr([c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64]);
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
        Ok((d, tex))
    }

    fn run(&self, list: &CommandList, state: &mut State) -> Run {
        let (d, tex) = match self.plan(list) {
            Ok(x) => x,
            Err(e) => return Run { result: Err(e), desc: None },
        };
        let r = self.run_desc(&d, &tex, state);
        Run { result: r, desc: Some(d) }
    }

    fn run_desc(&self, d: &Desc, tex: &crate::objects::PvrTexture, state: &mut State) -> Result<Timing, ExecError> {
        let mut snap = Snapshot::load_tri(&self.data_dir).map_err(ExecError::VendorData)?;
        let base = Layout::vendor(&Target::new(32, 32));
        if !snap.is_baseline32() || !snap.bufs.iter().any(|b| b.va == base.consts) || snap.bufs.len() != 31 {
            return Err(ExecError::VendorData(format!("{} is not rawtri's 32x32 input (pvr/tools/mktri.py)", self.data_dir.display())));
        }
        snap.relocate(&base, &d.layout);
        if !d.target.fbc() {
            snap.remove(d.layout.fbc_table);
        }
        let geom = snap.parts.get("ctxG").cloned().unwrap_or_default();
        let sync_placeholder = snap.parts.get("TA").and_then(|w| w.get(0xa0 / 4)).copied().unwrap_or(0);
        let built = smelt_cmd::build(d, &geom, sync_placeholder).map_err(|e| ExecError::Target(e.to_string()))?;
        snap.apply(&built).map_err(ExecError::VendorData)?;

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
            unsafe { draw::job::render(&dev, d, &snap, self.region.ptr, self.wait_ms, self.hang_us, &mut copy) }
        };
        match r {
            Ok(t) => match dev.close() {
                Ok(()) => Ok(t),
                Err(e) => Err(ExecError::Kmd(e.to_string())),
            },
            Err(draw::job::JobError::Hang { what, after_us, timed_out }) => {
                // Free nothing: keep the render node open and the target mapped for good.
                std::mem::forget(dev);
                state.kept.push(self.region.clone());
                state.hung = true;
                Err(ExecError::Hang { what, after_us, timed_out })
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
}

impl Executor for PvrExecutor {
    fn submit(&self, list: CommandList) -> Result<(), NsErrorText> {
        let mut st = self.state.lock();
        let run = if st.hung { Run { result: Err(ExecError::Hung), desc: None } } else { self.run(&list, &mut st) };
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

/// unorm8 of each channel, packed ABGR (smelt-cmd's colour word), as the translator packs the clear.
fn abgr(c: [f64; 4]) -> u32 {
    let u = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    u(c[3]) << 24 | u(c[2]) << 16 | u(c[1]) << 8 | u(c[0])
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
