//! The vendor-compiled programs from inside gpu-host (option (a) of the 2026-12-18 plan): the vendor Vulkan driver
//! that rt/metal2vulkan already drives runs one tiny draw per new pipeline into a scratch target (as pvr/captrim2v.c
//! does), and its GPU memory is read the way pvr/vadump2.c reads it: by following the bridge ioctls the driver itself
//! makes (6.8 allocate, 6.16 map PMR at a VA, 6.31 reserve, 6.33 map pages into a reservation) and, at the 3D kick
//! (130.10), mapping the CPU-readable PMRs through the same fd. The snapshot goes to `vcown::find`; the result is
//! cached per `ProgKey`.
//!
//! Every byte offset below is vadump2.c's (phone-proven by vcomp/vcomp2); nothing new is decoded here.
//! Option (b) (reading the program heaps through smelt-kmd's own mappings) is not taken: the vendor's heaps are
//! mapped in the vendor driver's device context, not ours, and `find` needs the job's whole reach, not the heaps.
//!
//! Not built here (needs the phone): the ioctl interposer in gpu-host that calls [`IoctlLog::on_call`] and the PMR
//! reader over the vendor's fd ([`PmrMem`] impl doing vadump2's `mmap(fd, pmr << 12)`), and the scratch draw
//! ([`VendorDraw`]). Until then [`GrabCompiler`] with no draw runner refuses like `VulkanCompiler`.
use std::sync::Arc;

use smelt_cmd::snap::{Buf, Snapshot};

use crate::hybrid::{ProgKey, Program, Step, VendorCompiler, VendorPrograms};
use crate::vcown::{self, VendorFound};

/// The bridge ioctl (struct c { u32 g, f; u64 in, out; u32 is, os } in vadump2.c).
pub const BRIDGE_REQ: u32 = 0xc020_6440;
/// 130.10: the 3D kick; vadump2 dumps `.ta3d` just before it is issued.
pub const KICK_3D: (u32, u32) = (130, 10);

fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()))
}

#[derive(Clone, Debug, Default)]
struct Mapped { va: u64, fl: u64, len: u64, pmr: u64 }
#[derive(Clone, Debug, Default)]
struct Alloc { pmr: u64, fl: u64, len: u64 }
#[derive(Clone, Debug, Default)]
struct Resv { h: u64, base: u64 }
#[derive(Clone, Debug, Default)]
struct Pages { pmr: u64, resv: u64, cnt: u32, poff: u32, vidx: u32 }

/// The bridge calls that place vendor memory at GPU VAs (vadump2's M/A/R/P tables).
#[derive(Clone, Debug, Default)]
pub struct IoctlLog {
    m: Vec<Mapped>,
    a: Vec<Alloc>,
    r: Vec<Resv>,
    p: Vec<Pages>,
    /// Lines vadump2 prints to stderr (NOREAD/NORESV/NOALLOC): what the snapshot lacks.
    pub skipped: Vec<String>,
}

/// CPU-readable vendor PMR pages. Phone: mmap of the vendor's PVR fd at `pmr << 12`, `PROT_READ`, only after the
/// 6.8 flags showed bit 0x10 (vadump2: a GPU-only PMR could SIGBUS).
pub trait PmrMem {
    /// `len` bytes at byte `off` of PMR `pmr` (allocation flags `fl`, `alloc_len` bytes). An impl must refuse
    /// (`None`, nothing mapped) where `fl` lacks 0x10.
    fn read(&self, pmr: u64, fl: u64, alloc_len: u64, off: u64, len: u64) -> Option<Vec<u32>>;
}

impl IoctlLog {
    /// Measurement only (smelt-surface lines): 6.16 maps `(va, flags, len, pmr)` and 6.8 allocations
    /// `(pmr, flags, len)` of at least `min` bytes, newest first, at most `n` of each. Nothing links them to a
    /// swapchain image; they are candidates by size only.
    pub fn at_least(&self, min: u64, n: usize) -> (Vec<(u64, u64, u64, u64)>, Vec<(u64, u64, u64)>) {
        let m = self.m.iter().rev().filter(|x| x.len >= min).take(n).map(|x| (x.va, x.fl, x.len, x.pmr)).collect();
        let a = self.a.iter().rev().filter(|x| x.len >= min).take(n).map(|x| (x.pmr, x.fl, x.len)).collect();
        (m, a)
    }

    /// After a bridge call `(g, f)` returned 0, with its in/out buffers (vadump2's post-syscall branch).
    pub fn on_call(&mut self, g: u32, f: u32, i: &[u8], o: &[u8]) {
        match (g, f) {
            (6, 16) => {
                if let (Some(va), Some(fl), Some(len), Some(pmr)) = (u64_at(i, 0), u64_at(i, 8), u64_at(i, 16), u64_at(i, 32)) {
                    self.m.push(Mapped { va, fl, len, pmr });
                }
            }
            (6, 8) if i.len() >= 16 && o.len() >= 16 => {
                self.a.push(Alloc { fl: u64_at(i, 0).unwrap(), len: u64_at(i, 8).unwrap(), pmr: u64_at(o, 8).unwrap() })
            }
            (6, 31) if i.len() >= 16 && o.len() >= 8 => self.r.push(Resv { base: u64_at(i, 0).unwrap(), h: u64_at(o, 0).unwrap() }),
            (6, 33) if i.len() >= 36 => self.p.push(Pages {
                pmr: u64_at(i, 8).unwrap(),
                resv: u64_at(i, 16).unwrap(),
                cnt: u32_at(i, 24).unwrap(),
                poff: u32_at(i, 28).unwrap(),
                vidx: u32_at(i, 32).unwrap(),
            }),
            _ => {}
        }
    }

    /// The newest mapping that holds the `len` bytes at `va`: its PMR, flags and length, and `va`'s offset in it.
    pub fn place(&self, va: u64, len: u64) -> Option<(u64, u64, u64, u64)> {
        self.m.iter().rev().find(|m| m.va <= va && va + len <= m.va + m.len).map(|m| (m.pmr, m.fl, m.len, va - m.va))
    }

    /// Up to `max` bytes of the newest mapping that holds `va`, from `va`'s page on; or why not. For single addresses a
    /// draw names inside buffers too big for the snapshot's budget.
    pub fn read_at(&self, mem: &dyn PmrMem, va: u64, max: u64) -> Result<Buf, String> {
        let m = self.m.iter().rev().find(|m| m.va <= va && va < m.va + m.len).ok_or_else(|| format!("{va:#x} in no 6.16 mapping"))?;
        let at = va & !0xfff;
        let len = max.min(m.va + m.len - at);
        let words = mem.read(m.pmr, m.fl, m.len, at - m.va, len)
            .ok_or_else(|| format!("{va:#x}: mapping {:#x}+{:#x} flags {:#x} not readable", m.va, m.len, m.fl))?;
        Ok(Buf { va: at, flags: m.fl, words })
    }

    /// The GPU memory as vadump2's `dump` writes it (same records, same flags, same order).
    pub fn snapshot(&mut self, mem: &dyn PmrMem) -> Snapshot {
        self.snapshot_within(mem, u64::MAX)
    }

    /// As [`IoctlLog::snapshot`], reading at most `budget` bytes: the newest records first (the scratch draw's own
    /// are the last made), the older ones past it skipped as `BUDGET`; the order of the records kept is the same.
    /// Counts of recorded `(mapped, alloc, resv, pages)` entries.
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (self.m.len(), self.a.len(), self.r.len(), self.p.len())
    }

    pub fn snapshot_within(&mut self, mem: &dyn PmrMem, budget: u64) -> Snapshot {
        let lens: Vec<u64> = self.m.iter().map(|m| m.len).chain(self.p.iter().map(|p| p.cnt as u64 * 4096)).collect();
        // Keep small mappings (VDM stream, PDS, USC, state blocks) before huge textures/render targets.
        let mut left = budget;
        let mut keep = vec![false; lens.len()];
        // First the texture-state heap: the 4 MiB descriptor arrays the draws index (0xf040010000, 0xf040410000).
        for (k, m) in self.m.iter().enumerate() {
            if !keep[k] && m.va >> 32 == 0xf0 && m.len <= left {
                left -= m.len;
                keep[k] = true;
            }
        }
        for (k, &l) in lens.iter().enumerate() {
            if !keep[k] && l <= 0x4_0000 && l <= left {
                left -= l;
                keep[k] = true;
            }
        }
        for (k, &l) in lens.iter().enumerate().rev() {
            if !keep[k] && l <= left {
                left -= l;
                keep[k] = true;
            }
        }
        let (km, kp) = keep.split_at(self.m.len());
        let mut s = Snapshot::default();
        let mut skipped = Vec::new();
        fn put(s: &mut Snapshot, skipped: &mut Vec<String>, va: u64, fl: u64, words: Option<Vec<u32>>) {
            match words {
                Some(words) => s.bufs.push(Buf { va, flags: fl, words }),
                None => skipped.push(format!("NOMAP va {va:#x}")),
            }
        }
        for (m, &k) in self.m.iter().zip(km) {
            if !k {
                skipped.push(format!("BUDGET va {:#x} len {:#x}", m.va, m.len));
                continue;
            }
            if m.fl & 0x10 == 0 {
                skipped.push(format!("NOREAD va {:#x} len {:#x} flags {:#x}", m.va, m.len, m.fl));
            } else {
                put(&mut s, &mut skipped, m.va, m.fl, mem.read(m.pmr, m.fl, m.len, 0, m.len));
            }
        }
        for (p, &k) in self.p.iter().zip(kp) {
            if !k {
                skipped.push(format!("BUDGET pmr {:#x}", p.pmr));
                continue;
            }
            let Some(r) = self.r.iter().rev().find(|r| r.h == p.resv) else {
                skipped.push(format!("NORESV pmr {:#x} resv {:#x}", p.pmr, p.resv));
                continue;
            };
            let (va, off, len) = (r.base + p.vidx as u64 * 4096, p.poff as u64 * 4096, p.cnt as u64 * 4096);
            let a = self.a.iter().rev().find(|a| a.pmr == p.pmr);
            let Some(a) = a.filter(|a| off + len <= a.len) else {
                skipped.push(format!("NOALLOC va {va:#x} pmr {:#x}", p.pmr));
                continue;
            };
            if a.fl & 0x10 == 0 {
                skipped.push(format!("NOREAD va {va:#x} len {len:#x} flags {:#x} (6.33)", a.fl));
                continue;
            }
            put(&mut s, &mut skipped, va, a.fl | 1 << 63, mem.read(p.pmr, a.fl, a.len, off, len));
        }
        self.skipped = skipped;
        s
    }
}

/// Runs the vendor pipeline built for `key` once into a scratch target and returns its GPU memory at the 3D kick
/// (an `IoctlLog::snapshot` taken by the interposer). Phone-side; not built.
pub trait VendorDraw: Send {
    fn run(&mut self, key: &ProgKey) -> Result<Snapshot, String>;
}

/// `VendorCompiler` over the scratch draw: one vendor draw per new key, `vcown::find` on its memory, cached
/// (refusals too, so a pipeline outside vcown's measured layout costs one draw, not one per pass).
///
/// The draw runs on a thread of its own ("smelt-grab"), never on the executor's (shadow6, 2026-12-18: the draw and
/// its snapshot took the executor past the hook's 500 ms answer timeout and the hook turned itself off for the
/// session, silently). A pass that starts a draw waits at most [`GrabCompiler::wait`] for it, then refuses with a
/// retry; one draw is in flight at a time, and while it is every new key refuses with a retry ("busy") that is not
/// counted as a try. A draw in flight for over [`STALL`] is named in the refusal ("stalled").
pub struct GrabCompiler {
    worker: Option<Worker>,
    cache: Vec<(ProgKey, Result<Arc<VendorFound>, String>)>,
    pub draws_run: u64,
    /// Retries per key so far: after [`MAX_RETRIES`] the retry refusal is kept, as a final one.
    retries: Vec<(ProgKey, u32)>,
    /// How long the pass that starts a draw waits for it.
    pub wait: std::time::Duration,
    in_flight: Option<(ProgKey, std::time::Instant)>,
    /// What reads a draw's memory: [`vcown::find`], or [`vcown::find_programs`].
    pub find: Find,
}

/// The same pipeline gives these on some boots and a good draw on others (displayPresent, 2026-12-21/22: the snapshot can be another
/// kick's), so they are tried again. So do draws while iOS works the GPU hard: memory of the draw missing from the snapshot, or no stream of it
/// (ui7: 15 pipelines, each lost at its first try; the same pipelines were good in ui3 to ui5).
pub fn may_pass(e: &str) -> bool {
    ["reach: state block not mapped", "reach: 0xed entry not mapped", "vendor: state block", "vendor: no USC program reached"].iter().any(|p| e.starts_with(p))
        || e.starts_with("vendor: 0 streams name the kick's state block") || (e.contains(" words at 0x") && e.ends_with(" not mapped"))
}

pub type Find = fn(&Snapshot) -> Result<VendorFound, String>;

struct Worker {
    to: std::sync::mpsc::Sender<ProgKey>,
    from: std::sync::mpsc::Receiver<(ProgKey, Result<Snapshot, String>)>,
}

/// Scratch draws per key that may end in a retry refusal before it is cached (each is a vendor draw).
pub const MAX_RETRIES: u32 = 4;
/// A draw in flight this long is reported stalled in the refusals (and by the hybrid watchdog's stage).
pub const STALL: std::time::Duration = std::time::Duration::from_secs(5);

impl GrabCompiler {
    pub fn new(draw: Option<Box<dyn VendorDraw>>) -> GrabCompiler {
        let worker = draw.and_then(|mut d| {
            let (to, rx) = std::sync::mpsc::channel::<ProgKey>();
            let (tx, from) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("smelt-grab".into())
                .spawn(move || {
                    while let Ok(k) = rx.recv() {
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.run(&k)))
                            .unwrap_or_else(|_| Err("scratch draw panicked".into()));
                        if tx.send((k, r)).is_err() {
                            break;
                        }
                    }
                })
                .ok()?;
            Some(Worker { to, from })
        });
        GrabCompiler { worker, cache: Vec::new(), draws_run: 0, retries: Vec::new(), wait: std::time::Duration::from_millis(1000), in_flight: None, find: vcown::find }
    }

    /// Takes a finished draw's result into the cache (or the retry count).
    fn take(&mut self, key: ProgKey, r: Result<Snapshot, String>) {
        self.in_flight = None;
        let r = r.and_then(|s| (self.find)(&s)).map(Arc::new).map_err(|e| {
            if may_pass(&e) {
                format!("{RETRY}{e}")
            } else {
                e
            }
        });
        if let Err(ref e) = r {
            static LOGGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 8 {
                eprintln!("smelt-hybrid: vendorgrab-result: {} + {}: {e}", key.vertex.function, key.fragment.function);
            }
        }
        // A run that may go otherwise next time (no interposer yet, two kicks in the window) is kept only after
        // MAX_RETRIES, then without the retry mark so the executor keeps it as a final refusal too.
        let r = match r {
            Err(e) if e.starts_with(RETRY) => {
                let n = match self.retries.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, n)) => { *n += 1; *n }
                    None => { self.retries.push((key.clone(), 1)); 1 }
                };
                eprintln!("smelt-hybrid: vendorgrab: {} + {}: try {n}/{MAX_RETRIES}: {e}", key.vertex.function, key.fragment.function);
                if n < MAX_RETRIES {
                    return;
                }
                Err(format!("refused after {MAX_RETRIES} tries: {}", &e[RETRY.len()..]))
            }
            r => r,
        };
        self.cache.push((key, r));
    }

    /// Polls the draw in flight (waiting at most `wait`).
    fn poll(&mut self, wait: std::time::Duration) {
        let Some(w) = &self.worker else { return };
        if self.in_flight.is_none() {
            return;
        }
        let got = if wait.is_zero() { w.from.try_recv().ok() } else { w.from.recv_timeout(wait).ok() };
        if let Some((k, r)) = got {
            self.take(k, r);
        }
    }

    fn cached(&self, key: &ProgKey) -> Option<Result<Arc<VendorFound>, String>> {
        self.cache.iter().find(|(k, _)| k == key).map(|(_, r)| r.clone())
    }

    /// The result for `key`, starting its draw where none is in flight; `Err(retry)` while it is not known.
    pub fn lookup(&mut self, key: &ProgKey) -> Result<Arc<VendorFound>, String> {
        if let Some(r) = self.cached(key) {
            return r;
        }
        if self.worker.is_none() {
            return Err("no vendor scratch draw in gpu-host yet".into());
        }
        self.poll(std::time::Duration::ZERO);
        if let Some(r) = self.cached(key) {
            return r;
        }
        if let Some((k, t)) = &self.in_flight {
            let ms = t.elapsed().as_millis();
            let what = if t.elapsed() >= STALL { "stalled" } else { "busy" };
            return Err(format!("{RETRY}scratch draw {what}: {} + {} in flight {ms} ms", k.vertex.function, k.fragment.function));
        }
        let w = self.worker.as_ref().unwrap();
        if w.to.send(key.clone()).is_err() {
            self.worker = None;
            return Err("the scratch draw's thread ended".into());
        }
        self.draws_run += 1;
        self.in_flight = Some((key.clone(), std::time::Instant::now()));
        self.poll(self.wait);
        match self.cached(key) {
            Some(r) => r,
            None if self.in_flight.is_some() => Err(format!("{RETRY}scratch draw started, not done in {} ms", self.wait.as_millis())),
            None => {
                let n = self.retries.iter().find(|(k, _)| k == key).map_or(0, |(_, n)| *n);
                Err(format!("{RETRY}scratch draw try {n}/{MAX_RETRIES} not usable"))
            }
        }
    }
}

impl VendorCompiler for GrabCompiler {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step> {
        let f = self.lookup(key).map_err(|e| Step::Refuse(format!("{} + {}: {e}", key.vertex.function, key.fragment.function)))?;
        Ok(VendorPrograms {
            vertex: Program { va: f.vertex.0, words: f.vertex.1.clone() },
            fragment: Program { va: f.fragment.0, words: f.fragment.1.clone() },
            placed: Some(f),
            // The scratch draw's buffers are the vendor job's, never the guest's (iosgpu refuses at the kick).
            data_is_the_jobs: false,
        })
    }
}

/// Refusals of [`VendorDraw::run`] starting with this are not cached.
pub const RETRY: &str = "retry: ";

/// The phone's draw runner (off unless `SMELT_HYBRID` is set): the interposer is installed just before gpu-host's
/// Vulkan device is made (`offload::before_device`), the draw is gpu-host's own `offload::scratch_draw`.
pub fn phone_draw() -> Option<Box<dyn VendorDraw>> {
    phone_draw_for(vcown::find)
}

/// [`phone_draw`] for a [`GrabCompiler`] that reads with `find`: of several kicks, the first it takes.
pub fn phone_draw_for(find: Find) -> Option<Box<dyn VendorDraw>> {
    use reims_vgpu_vulkan::offload::{self, Mode};
    if Mode::parse(std::env::var("SMELT_HYBRID").ok().as_deref()) == Mode::Off {
        return None;
    }
    offload::set_before_device(crate::vgrab_phone::install_interposer);
    Some(Box::new(PhoneDraw(find)))
}

struct PhoneDraw(Find);

fn same_fn(k: &crate::objects::FnRef, r: &reims_vgpu_vulkan::offload::RecFn) -> bool {
    r.library_hash == Some(k.library_hash) && r.name == k.function && r.constants == k.constants
}

/// Whether `p` is a pipeline the vendor compiles as `key`'s.
fn same_pipeline(key: &ProgKey, p: &reims_vgpu_vulkan::offload::RecPipeline) -> bool {
    same_fn(&key.vertex, &p.vertex) && p.fragment.as_deref().is_some_and(|f| same_fn(&key.fragment, f))
        && key.same_state(&p.colors, &p.blends, p.vertex_layout.as_ref().map(|(l, a)| (&l[..], &a[..])))
}

impl VendorDraw for PhoneDraw {
    fn run(&mut self, key: &ProgKey) -> Result<Snapshot, String> {
        grab(self.0, &format!("{}-{}", key.vertex.function, key.fragment.function), &|p| same_pipeline(key, p))
    }
}

/// A scratch draw, on this thread, of the first live pipeline `which` takes (`name` for its dump), and its memory: of several kicks, the
/// first that `find` takes.
pub fn grab(find: Find, name: &str, which: &dyn Fn(&reims_vgpu_vulkan::offload::RecPipeline) -> bool) -> Result<Snapshot, String> {
    {
        use crate::vgrab_phone as ph;
        if ph::patched() == 0 {
            return Err(format!("{RETRY}no vendor ioctl slot patched"));
        }
        ph::arm();
        let r = reims_vgpu_vulkan::offload::scratch_draw(which);
        let (mut snaps, others) = ph::disarm();
        match r {
            None => Err(format!("{RETRY}no live pipeline of these functions, colours, blends and vertex layout")),
            Some(Err(e)) => Err(e),
            Some(Ok(())) if !snaps.is_empty() => {
                // The kicks in the window can be iOS's: of ours, the first snapshot `find` takes, else the first (its refusal is the answer).
                // The scratch target is 16x16 (reims `render_pipeline::scratch_draw`): TA +0x84 = (W-1) | (H-1) << 16.
                let ours = |s: &Snapshot| s.parts.get("TA").and_then(|t| t.get(0x84 / 4)) == Some(&0x000f_000f);
                snaps.retain(ours);
                if snaps.is_empty() {
                    return Err(format!("{RETRY}no 16x16 kick among the snapshots"));
                }
                let k = snaps.iter().position(|s| find(s).is_ok());
                eprintln!("smelt-hybrid: vendorgrab: {} snapshot(s), usable {k:?}", snaps.len());
                // SMELT_GRAB_DUMP=dir: the first eight scratch draws' raw snapshots, one folder per kick, to study off the phone.
                static DUMPED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if let Some(dir) = std::env::var_os("SMELT_GRAB_DUMP").filter(|d| !d.is_empty()) {
                    let g = DUMPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    for (n, s) in snaps.iter().enumerate().filter(|_| g < 8) {
                        let d = std::path::Path::new(&dir).join(format!("{g}-{name}-{n}"));
                        eprintln!("smelt-hybrid: grab-dump {d:?}: {:?}", s.save_tri(&d));
                    }
                }
                Ok(snaps.swap_remove(k.unwrap_or(0)))
            }
            Some(Ok(())) => Err(format!("{RETRY}0 3D kicks ({others} ignored)")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hybrid::DumpCompiler;
    use std::path::PathBuf;

    /// A recorded dump as the PMR source: buffer i is PMR i.
    struct DumpMem(Snapshot);
    impl PmrMem for DumpMem {
        fn read(&self, pmr: u64, _: u64, _: u64, off: u64, len: u64) -> Option<Vec<u32>> {
            let b = self.0.bufs.get(pmr as usize)?;
            b.words.get((off / 4) as usize..((off + len) / 4) as usize).map(|w| w.to_vec())
        }
    }

    /// The bridge calls that would have mapped the dump's buffers (6.16 for plain ones, 6.8+6.31+6.33 for the
    /// top-bit ones), as raw in/out bytes.
    fn replay(v: &Snapshot) -> IoctlLog {
        let mut log = IoctlLog::default();
        let le = |xs: &[u64]| xs.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        for (i, b) in v.bufs.iter().enumerate() {
            let (pmr, len) = (i as u64, 4 * b.words.len() as u64);
            if b.flags >> 63 == 0 {
                log.on_call(6, 16, &le(&[b.va, b.flags, len, 0, pmr]), &[]);
            } else {
                log.on_call(6, 8, &le(&[b.flags & !(1 << 63), len]), &le(&[0, pmr]));
                log.on_call(6, 31, &le(&[b.va, len]), &le(&[0x1000 + pmr]));
                let mut p = le(&[0, pmr, 0x1000 + pmr]);
                p.extend(((len / 4096) as u32).to_le_bytes());
                p.extend([0u8; 8]);
                log.on_call(6, 33, &p, &[]);
            }
        }
        log
    }

    struct Replay(Snapshot);
    impl VendorDraw for Replay {
        fn run(&mut self, _: &ProgKey) -> Result<Snapshot, String> {
            Ok(IoctlLog::snapshot(&mut replay(&self.0), &DumpMem(self.0.clone())))
        }
    }

    fn key() -> ProgKey {
        let f = crate::objects::FnRef { library_hash: [0; 32], function: "m2v_fixed".into(), constants: Vec::new() };
        ProgKey { vertex: f.clone(), fragment: f, colors: vec![(0, 80)], blends: vec![], layout: Default::default() }
    }

    #[test]
    fn grab_path_gives_vcowns_find_on_the_recorded_dumps() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = PathBuf::from(sp);
        for j in ["vcomp/out/m2v_fixed", "vcomp2/out/m2v_tex0", "vcomp2/out/m2v_pad1", "vcomp2/out/m2v_pad2", "vcomp2/out/m2v_pad5"] {
            let d = sp.join(format!("{j}.va.ta3d"));
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            let v = Snapshot::load_va(&d).unwrap();
            let mut log = replay(&v);
            let s = log.snapshot(&DumpMem(v.clone()));
            assert!(log.skipped.is_empty(), "{j}: {:?}", log.skipped);
            assert_eq!(s.bufs.iter().map(|b| (b.va, b.flags, &b.words)).collect::<Vec<_>>(),
                v.bufs.iter().map(|b| (b.va, b.flags, &b.words)).collect::<Vec<_>>(), "{j}");
            let want = DumpCompiler::load(&d, key(), false).unwrap();
            let mut g = GrabCompiler::new(Some(Box::new(Replay(v))));
            g.wait = std::time::Duration::from_secs(30);
            let p = g.programs(&key()).unwrap();
            assert_eq!(p.placed.as_deref(), Some(&*want.found), "{j}");
            g.programs(&key()).unwrap();
            assert_eq!(g.draws_run, 1, "{j}: cached");
        }
    }

    /// Blocks until told, then answers `r`; counts its runs.
    struct Gated(std::sync::mpsc::Receiver<()>, Result<Snapshot, String>, Arc<std::sync::atomic::AtomicU32>);
    impl VendorDraw for Gated {
        fn run(&mut self, _: &ProgKey) -> Result<Snapshot, String> {
            self.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.0.recv();
            self.1.clone()
        }
    }

    fn refusal(r: Result<VendorPrograms, Step>) -> String {
        match r { Err(Step::Refuse(w)) => w, Err(e) => panic!("{e:?}"), Ok(_) => panic!("accepted") }
    }

    #[test]
    fn a_blocked_scratch_draw_never_blocks_the_executor() {
        let (go, rx) = std::sync::mpsc::channel();
        let runs = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let mut g = GrabCompiler::new(Some(Box::new(Gated(rx, Err("scratch: refused".into()), runs.clone()))));
        g.wait = std::time::Duration::from_millis(20);
        let t = std::time::Instant::now();
        let w = refusal(g.programs(&key()));
        assert!(w.contains(RETRY) && w.contains("not done"), "{w}");
        let mut other = key();
        other.colors = vec![(0, 70)];
        let w = refusal(g.programs(&other));
        assert!(w.contains("busy") && w.contains("in flight"), "{w}");
        assert!(t.elapsed() < std::time::Duration::from_secs(1), "the executor waited {:?}", t.elapsed());
        assert_eq!(g.draws_run, 1, "one draw in flight at a time");
        go.send(()).unwrap();
        // The finished draw's (final) refusal is picked up and cached: no second draw for it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let w = loop {
            let w = refusal(g.programs(&key()));
            if !w.contains(RETRY) || std::time::Instant::now() > deadline { break w }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(w.ends_with("scratch: refused"), "{w}");
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn retries_are_bounded_then_final() {
        let (go, rx) = std::sync::mpsc::channel();
        for _ in 0..10 { go.send(()).unwrap() }
        let runs = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let mut g = GrabCompiler::new(Some(Box::new(Gated(rx, Err(format!("{RETRY}2 3D kicks")), runs.clone()))));
        g.wait = std::time::Duration::from_secs(10);
        for n in 1..MAX_RETRIES {
            let w = refusal(g.programs(&key()));
            assert!(w.contains(RETRY) && w.contains(&format!("try {n}/{MAX_RETRIES}")), "{w}");
        }
        let w = refusal(g.programs(&key()));
        assert!(!w.contains(RETRY) && w.contains(&format!("refused after {MAX_RETRIES} tries: 2 3D kicks")), "{w}");
        assert_eq!(refusal(g.programs(&key())), w, "kept");
        assert_eq!((g.draws_run, runs.load(std::sync::atomic::Ordering::SeqCst)), (MAX_RETRIES as u64, MAX_RETRIES));
    }

    #[test]
    fn snapshot_budget_keeps_small_buffers_then_the_newest() {
        let le = |xs: &[u64]| xs.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut v = Snapshot::default();
        for k in 0..3u64 { v.bufs.push(Buf { va: 0x10000 * (k + 1), flags: 0x10, words: vec![k as u32; 0x400] }) }
        let mut log = IoctlLog::default();
        for (i, b) in v.bufs.iter().enumerate() { log.on_call(6, 16, &le(&[b.va, b.flags, 0x1000, 0, i as u64]), &[]) }
        let s = log.snapshot_within(&DumpMem(v), 0x2000);
        // Small buffers go first, in the order they were mapped (shadow16).
        assert_eq!(s.bufs.iter().map(|b| b.va).collect::<Vec<_>>(), vec![0x10000, 0x20000]);
        assert!(log.skipped[0].starts_with("BUDGET va 0x30000"));
    }

    /// The scratch draw is taken of a pipeline with the key's blending, write mask and vertex layout, not of the first one with
    /// its functions.
    #[test]
    fn the_scratch_draw_is_the_keys_own_pipeline() {
        use crate::objects::VertexLayout;
        use reims_vgpu_vulkan::offload::{RecFn, RecPipeline};
        let f = Arc::new(RecFn { library_hash: Some([0; 32]), name: "m2v_fixed".into(), constants: vec![] });
        let p = |blends: Vec<(u64, [u64; 7])>, vertex_layout| RecPipeline { vertex: f.clone(), fragment: Some(f.clone()), colors: vec![(0, 80)], blends,
            vertex_layout, raster_sample_count: 1, depth_pixel_format: 0, stencil_pixel_format: 0,
            #[cfg(feature = "ui")] write_masks: vec![], #[cfg(feature = "ui")] steps: vec![], #[cfg(feature = "ui")] push: None };
        let premul = |mask| vec![(0, [1, 5, 0, 1, 5, 0, mask])];
        let (layouts, attributes) = (vec![(1, 48)], vec![(0, 31, 0, 1)]);
        assert!(same_pipeline(&key(), &p(vec![], None)));
        // No vertex descriptor and an empty one are the same.
        assert!(same_pipeline(&key(), &p(vec![], Some((vec![], vec![])))));
        assert!(!same_pipeline(&key(), &p(premul(15), None)));
        assert!(!same_pipeline(&key(), &p(vec![], Some((layouts.clone(), attributes.clone())))));
        let k = ProgKey { blends: premul(15), layout: VertexLayout { layouts: layouts.clone(), attributes: attributes.clone() }, ..key() };
        assert!(same_pipeline(&k, &p(premul(15), Some((layouts.clone(), attributes.clone())))));
        assert!(!same_pipeline(&k, &p(premul(7), Some((layouts, attributes.clone())))));
        assert!(!same_pipeline(&k, &p(premul(15), Some((vec![(1, 32)], attributes)))));
    }

    #[test]
    fn unreadable_is_skipped_and_no_runner_refuses() {
        let mut log = IoctlLog::default();
        let le = |xs: &[u64]| xs.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        log.on_call(6, 16, &le(&[0xe0_0000_0000, 0x1, 0x1000, 0, 0]), &[]);
        let s = log.snapshot(&DumpMem(Snapshot::default()));
        assert!(s.bufs.is_empty() && log.skipped[0].starts_with("NOREAD"));
        assert!(matches!(GrabCompiler::new(None).programs(&key()), Err(Step::Refuse(_))));
    }
}
