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

/// Memory of the vendor's at a GPU address: `len` bytes at `va`, from byte `off` of PMR `pmr` (flags `fl`, `size` bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rec { va: u64, len: u64, pmr: u64, fl: u64, size: u64, off: u64, pages: bool }
impl Rec {
    fn end(&self) -> u64 {
        self.va + self.len
    }
}
#[derive(Clone, Debug, Default)]
struct Alloc { pmr: u64, fl: u64, len: u64 }
#[derive(Clone, Debug, Default)]
struct Resv { h: u64, base: u64 }

/// The bridge calls that place vendor memory at GPU VAs (vadump2's M/A/R/P tables), in the order they were made. The driver's unmap calls
/// are not followed (6.17 and 6.34; the second was never captured): an address belongs to the newest call that covers it, and a call all
/// of whose addresses were given out again since is dropped.
#[derive(Clone, Debug, Default)]
pub struct IoctlLog {
    recs: Vec<Rec>,
    a: Vec<Alloc>,
    r: Vec<Resv>,
    /// 6.33 calls whose reservation or allocation was not seen.
    lost: Vec<String>,
    /// Lines vadump2 prints to stderr (NOREAD/NORESV/NOALLOC): what the snapshot lacks.
    pub skipped: Vec<String>,
}

/// Records up to this long are read whole: `vcown` looks at a buffer's ends. Of longer ones (textures, the descriptor arrays) only what is
/// asked for.
const WHOLE: u64 = 0x4_0000;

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
        let m = self.recs.iter().rev().filter(|x| !x.pages && x.len >= min).take(n).map(|x| (x.va, x.fl, x.len, x.pmr)).collect();
        let a = self.a.iter().rev().filter(|x| x.len >= min).take(n).map(|x| (x.pmr, x.fl, x.len)).collect();
        (m, a)
    }

    fn put(&mut self, new: Rec) {
        self.recs.retain(|o| o.va < new.va || new.end() < o.end());
        self.recs.push(new);
    }

    /// After a bridge call `(g, f)` returned 0, with its in/out buffers (vadump2's post-syscall branch).
    pub fn on_call(&mut self, g: u32, f: u32, i: &[u8], o: &[u8]) {
        match (g, f) {
            (6, 16) => {
                if let (Some(va), Some(fl), Some(len), Some(pmr)) = (u64_at(i, 0), u64_at(i, 8), u64_at(i, 16), u64_at(i, 32)) {
                    self.put(Rec { va, len, pmr, fl, size: len, off: 0, pages: false });
                }
            }
            (6, 8) if i.len() >= 16 && o.len() >= 16 => {
                // Of two with one handle the newest is meant (a handle is free again once its memory is).
                let a = Alloc { fl: u64_at(i, 0).unwrap(), len: u64_at(i, 8).unwrap(), pmr: u64_at(o, 8).unwrap() };
                self.a.retain(|x| x.pmr != a.pmr);
                self.a.push(a);
            }
            (6, 31) if i.len() >= 16 && o.len() >= 8 => {
                let r = Resv { base: u64_at(i, 0).unwrap(), h: u64_at(o, 0).unwrap() };
                self.r.retain(|x| x.h != r.h);
                self.r.push(r);
            }
            (6, 33) if i.len() >= 36 => {
                let (pmr, resv) = (u64_at(i, 8).unwrap(), u64_at(i, 16).unwrap());
                let [cnt, poff, vidx] = [24, 28, 32].map(|at| u32_at(i, at).unwrap() as u64 * 4096);
                let Some(r) = self.r.iter().find(|r| r.h == resv) else {
                    return self.lose(format!("NORESV pmr {pmr:#x} resv {resv:#x}"));
                };
                let va = r.base + vidx;
                let Some(a) = self.a.iter().find(|a| a.pmr == pmr).filter(|a| poff + cnt <= a.len) else {
                    return self.lose(format!("NOALLOC va {va:#x} pmr {pmr:#x}"));
                };
                let (fl, size) = (a.fl, a.len);
                self.put(Rec { va, len: cnt, pmr, fl, size, off: poff, pages: true });
            }
            _ => {}
        }
    }

    fn lose(&mut self, what: String) {
        if self.lost.len() < 1000 {
            self.lost.push(what);
        }
    }

    fn newest(&self, va: u64) -> Option<usize> {
        self.recs.iter().rposition(|r| r.va <= va && va < r.end())
    }

    /// The newest mapping of `va`, where it holds the `len` bytes there: its PMR, flags and length, and `va`'s offset in it.
    pub fn place(&self, va: u64, len: u64) -> Option<(u64, u64, u64, u64)> {
        let r = &self.recs[self.newest(va)?];
        (va + len <= r.end()).then_some((r.pmr, r.fl, r.size, r.off + va - r.va))
    }

    fn buf(r: &Rec, lo: u64, hi: u64, mem: &dyn PmrMem) -> Option<Buf> {
        if r.fl & 0x10 == 0 {
            return None;
        }
        // The flag's top bit marks pages of a reservation (vadump2's records).
        Some(Buf { va: lo, flags: r.fl | (r.pages as u64) << 63, words: mem.read(r.pmr, r.fl, r.size, r.off + lo - r.va, hi - lo)? })
    }

    /// The buffer that holds `va`, as it is now: whole up to [`WHOLE`] bytes, of a longer one the pages of the `len` bytes there, and nothing
    /// of it that was mapped anew since. None where there is nothing the CPU can read.
    pub fn read(&self, mem: &dyn PmrMem, va: u64, len: u64) -> Option<Buf> {
        let at = self.newest(va)?;
        let r = &self.recs[at];
        let (mut lo, mut hi) = if r.len <= WHOLE { (r.va, r.end()) } else { ((va & !0xfff).max(r.va), (va + len).next_multiple_of(0x1000).min(r.end())) };
        for n in &self.recs[at + 1..] {
            if n.end() <= va {
                lo = lo.max(n.end());
            } else {
                hi = hi.min(n.va);
            }
        }
        Self::buf(r, lo, hi, mem)
    }

    /// The memory of the kick with the commands `parts` that `find` asks for, and what `find` gives ([`vcown::find_reading`]).
    pub fn read_for(&self, mem: &dyn PmrMem, parts: Parts, find: Find) -> (Snapshot, Result<VendorFound, String>) {
        let mut s = Snapshot { parts, ..Default::default() };
        let record = vcown::ta_record_va(&s).and_then(|va| Some((va, self.read(mem, va, 16)?)));
        if let Some((va, b)) = record {
            let word = b.words.get(((va - b.va) / 4) as usize).copied().unwrap_or(0);
            // No command names the draw's stream. A command buffer of its own has it at the start of a buffer (25 of 25 grabs of four boots), so
            // the starts are looked at, and all of the streams only where none of them is it.
            let eb: Vec<&Rec> = self.recs.iter().enumerate().filter(|(i, r)| r.va >> 32 == 0xeb && self.newest(r.va) == Some(*i)).map(|(_, r)| r).collect();
            let starts = eb.iter().filter_map(|r| Self::buf(r, r.va, r.va + vcown::STREAM_BYTES.min(r.len), mem));
            let mut ours: Vec<u64> = starts.filter(|b| vcown::names_kick(b, word)).map(|b| b.va).collect();
            if ours.is_empty() {
                ours = eb.iter().filter(|r| self.read(mem, r.va, r.len).is_some_and(|b| vcown::names_kick(&b, word))).map(|r| r.va).collect();
            }
            s.bufs = ours.iter().filter_map(|&va| self.read(mem, va, 4)).collect();
            s.bufs.push(b);
        }
        let r = vcown::find_reading(&mut s, find, &mut |va, len| self.read(mem, va, len));
        (s, r)
    }

    /// The GPU memory as vadump2's `dump` writes it (same records, same flags, same order: the 6.16 ones, then the pages).
    pub fn snapshot(&mut self, mem: &dyn PmrMem) -> Snapshot {
        let mut s = Snapshot::default();
        self.skipped = self.lost.clone();
        for r in self.recs.iter().filter(|r| !r.pages).chain(self.recs.iter().filter(|r| r.pages)) {
            match Self::buf(r, r.va, r.end(), mem) {
                Some(b) => s.bufs.push(b),
                None if r.fl & 0x10 == 0 => self.skipped.push(format!("NOREAD va {:#x} len {:#x} flags {:#x}", r.va, r.len, r.fl)),
                None => self.skipped.push(format!("NOMAP va {:#x}", r.va)),
            }
        }
        s
    }

    /// The records kept: how many, how many of them the CPU can read, and the bytes of all.
    pub fn counts(&self) -> (usize, usize, u64) {
        (self.recs.len(), self.recs.iter().filter(|r| r.fl & 0x10 != 0).count(), self.recs.iter().map(|r| r.len).sum())
    }
}

/// A kick's commands, as [`Snapshot`] keeps them.
pub type Parts = std::collections::HashMap<&'static str, Vec<u32>>;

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

/// `SMELT_GRAB_DUMP=dir`: the first eight grabs keep all of the driver's memory, one folder each, to study off the phone. Those hold the
/// kick long.
const DUMPS: u32 = 8;
static DUMPED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The least time from the end of one grab to the start of the next (`SMELT_GRAB_GAP_MS` sets it), and how many times as long as the
/// driver's kick was held: iOS's frames wait for that.
const GAP: std::time::Duration = std::time::Duration::from_millis(250);
const REST: u32 = 20;
static NEXT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// How long until the next grab may start.
pub fn until_next() -> std::time::Duration {
    NEXT.lock().unwrap_or_else(|p| p.into_inner()).map_or(Default::default(), |t| t.saturating_duration_since(std::time::Instant::now()))
}

fn gap_after(held: std::time::Duration, least: std::time::Duration) -> std::time::Duration {
    least.max(held * REST)
}

/// A scratch draw, on this thread, of the first live pipeline `which` takes (`name` for its dump and the log), and of its memory what `find`
/// asks for. The scratch target is 16x16 (reims `render_pipeline::scratch_draw`), and only a kick of that size is read. Waits for its turn
/// ([`GAP`]).
pub fn grab(find: Find, name: &str, which: &dyn Fn(&reims_vgpu_vulkan::offload::RecPipeline) -> bool) -> Result<Snapshot, String> {
    use crate::vgrab_phone as ph;
    use std::sync::atomic::Ordering::Relaxed;
    if ph::patched() == 0 {
        return Err(format!("{RETRY}no vendor ioctl slot patched"));
    }
    std::thread::sleep(until_next());
    let dump = std::env::var_os("SMELT_GRAB_DUMP").filter(|d| !d.is_empty() && DUMPED.load(Relaxed) < DUMPS);
    let start = std::time::Instant::now();
    ph::arm(find, dump.is_some());
    let r = reims_vgpu_vulkan::offload::scratch_draw(which);
    let a = ph::disarm();
    let took = start.elapsed();
    let held = a.ours.as_ref().map_or(Default::default(), |g| g.took);
    let least = std::env::var("SMELT_GRAB_GAP_MS").ok().and_then(|v| v.parse().ok()).map_or(GAP, std::time::Duration::from_millis);
    *NEXT.lock().unwrap_or_else(|p| p.into_inner()) = Some(std::time::Instant::now() + gap_after(held, least));
    match r {
        None => return Err(format!("{RETRY}no live pipeline of these functions, colours, blends and vertex layout")),
        Some(Err(e)) => return Err(e),
        Some(Ok(())) => {}
    }
    let Some(g) = a.ours else { return Err(format!("{RETRY}no 16x16 kick ({} others)", a.others)) };
    let ms = |t: std::time::Duration| t.as_secs_f64() * 1e3;
    let (n, readable, bytes) = a.records;
    eprintln!("smelt-hybrid: vendorgrab: {name}: {}; held the kick {:.1} ms for {} KiB (of {n} records, {readable} readable, {} MiB), the draw took {:.1} ms, {} other kicks",
        g.found.as_ref().map_or_else(|e| e.as_str(), |_| "usable"), ms(held), g.bytes >> 10, bytes >> 20, ms(took), a.others + a.more);
    if let Some(dir) = dump {
        let d = std::path::Path::new(&dir).join(format!("{}-{name}-0", DUMPED.fetch_add(1, Relaxed)));
        eprintln!("smelt-hybrid: grab-dump {d:?}: {:?}", g.snap.save_tri(&d));
    }
    if a.more > 0 {
        // A 16x16 pass of iOS's own: nothing says which of the two is the scratch draw's.
        return Err(format!("{RETRY}{} 16x16 kicks in one scratch draw", a.more + 1));
    }
    Ok(g.snap)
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

    fn le(xs: &[u64]) -> Vec<u8> {
        xs.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    /// Memory where PMR n reads as words n.
    struct Numbered;
    impl PmrMem for Numbered {
        fn read(&self, pmr: u64, _: u64, size: u64, off: u64, len: u64) -> Option<Vec<u32>> {
            (off + len <= size).then(|| vec![pmr as u32; (len / 4) as usize])
        }
    }

    /// An address is the newest mapping's, whatever was there before; an older record gives only what no newer one covers.
    #[test]
    fn the_newest_mapping_wins() {
        let mut log = IoctlLog::default();
        let at = |log: &IoctlLog, va| log.read(&Numbered, va, 4).map(|b| (b.va, b.words[0], 4 * b.words.len()));
        log.on_call(6, 16, &le(&[0x1_0000, 0x10, 0x4000, 0, 1]), &[]);
        log.on_call(6, 16, &le(&[0x1_1000, 0x10, 0x1000, 0, 2]), &[]);
        assert_eq!([0x1_0000, 0x1_1ffc, 0x1_2000, 0x1_4000].map(|a| at(&log, a)), [Some((0x1_0000, 1, 0x1000)), Some((0x1_1000, 2, 0x1000)), Some((0x1_2000, 1, 0x2000)), None]);
        // The same place again: the old records are gone.
        log.on_call(6, 16, &le(&[0x1_0000, 0x10, 0x4000, 0, 3]), &[]);
        assert_eq!((log.recs.len(), at(&log, 0x1_1000)), (1, Some((0x1_0000, 3, 0x4000))));
        // One the CPU cannot read hides what was there before.
        log.on_call(6, 16, &le(&[0x1_0000, 0x1, 0x4000, 0, 4]), &[]);
        assert_eq!(at(&log, 0x1_1000), None);
        // Of a long one the pages asked for.
        log.on_call(6, 16, &le(&[0x100_0000, 0x10, 0x40_0000, 0, 5]), &[]);
        assert_eq!(log.read(&Numbered, 0x110_0ffc, 8).map(|b| (b.va, b.words.len())), Some((0x110_0000, 0x800)));
        // A handle given out twice: pages mapped before keep the memory of theirs.
        for (size, page) in [(0x2000, 0), (0x1000, 8)] {
            log.on_call(6, 8, &le(&[0x10, size]), &le(&[0, 77]));
            log.on_call(6, 31, &le(&[0x200_0000]), &[]);
            log.on_call(6, 31, &le(&[0x200_0000, 0x10_0000]), &le(&[9]));
            let mut p = le(&[0, 77, 9]);
            for x in [size as u32 / 4096, 0, page] { p.extend(x.to_le_bytes()) }
            log.on_call(6, 33, &p, &[]);
        }
        assert_eq!(log.read(&Numbered, 0x200_0000, 4).map(|b| b.words.len()), Some(0x800));
        assert_eq!(log.read(&Numbered, 0x200_8000, 4).map(|b| b.words.len()), Some(0x400));
    }

    /// A recorded grab as memory; buffers from [`OLD`] on are old mappings of no use.
    struct Aged<'a>(&'a Snapshot, std::cell::Cell<u64>);
    const OLD: u64 = 1 << 20;
    impl PmrMem for Aged<'_> {
        fn read(&self, pmr: u64, _: u64, _: u64, off: u64, len: u64) -> Option<Vec<u32>> {
            self.1.set(self.1.get() + len);
            if pmr >= OLD {
                return Some(vec![0; (len / 4) as usize]);
            }
            self.0.bufs[pmr as usize].words.get((off / 4) as usize..((off + len) / 4) as usize).map(|w| w.to_vec())
        }
    }

    /// The scratch draws of four boots, each read as its kick asks: the same programs as from all of the driver's memory, from a small part of it,
    /// and still with 512 MiB of older mappings before the draw's own (until ui8 those pushed the draw out of the 64 MiB a grab read, and
    /// every grab after some point of a run was lost).
    #[test]
    fn a_grab_reads_what_the_draw_reaches() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let (mut n, mut same) = (0, 0);
        for boot in ["shadow101", "shadow102", "shadow103", "shadow104"] {
            let Ok(dirs) = std::fs::read_dir(PathBuf::from(&sp).join("hybrid/shadow1/kick").join(boot).join("smelt-grab")) else { continue };
            for d in dirs.flatten().map(|e| e.path()).filter(|d| d.join("tri_va.bin").exists()) {
                let v = Snapshot::load_tri(&d).unwrap();
                let whole: u64 = v.bufs.iter().map(|b| 4 * b.words.len() as u64).sum();
                let mut log = IoctlLog::default();
                for k in 0..4096 {
                    log.on_call(6, 16, &le(&[0x90_0000_0000 + k * 0x2_0000, 0x333, 0x2_0000, 0, OLD + k]), &[]);
                }
                let recent = replay(&v);
                log.recs.extend(recent.recs);
                let name = d.file_name().unwrap().to_string_lossy().into_owned();
                for find in [vcown::find_programs as Find, vcown::find] {
                    let mem = Aged(&v, Default::default());
                    let start = std::time::Instant::now();
                    let (s, got) = log.read_for(&mem, v.parts.clone(), find);
                    let took = start.elapsed();
                    let programs = find as usize == vcown::find_programs as Find as usize;
                    match (find(&v), got) {
                        (Ok(a), Ok(b)) => {
                            let place = |f: &VendorFound| {
                                let mut p = crate::manydraws::Programs::new(crate::uipass::ARENA);
                                let c = p.add(f).map(|c| { let needs = crate::manydraws::needs(&c.pipeline); (c, needs) });
                                (c, p.blocks)
                            };
                            assert_eq!(place(&a), place(&b), "{name}");
                            assert_eq!((a.colour0, a.samplers.len()), (b.colour0, b.samplers.len()), "{name}");
                            assert!(a.samplers.iter().zip(&b.samplers).all(|(a, b)| a.words == b.words), "{name}");
                            assert_eq!((&a.draw, &a.links, &a.vdm, &a.pds_page, &a.pds_data, &a.vertex, &a.fragment), (&b.draw, &b.links, &b.vdm, &b.pds_page, &b.pds_data, &b.vertex, &b.fragment), "{name}");
                            if !programs {
                                assert_eq!((a.tex_state_va, &a.zeros, a.shared, a.bg_src, a.ta_record, &a.ta_targets, a.state_block), (b.tex_state_va, &b.zeros, b.shared, b.bg_src, b.ta_record, &b.ta_targets, b.state_block), "{name}");
                            }
                            // A second reading of what was kept gives the same.
                            assert_eq!(find(&s).unwrap(), b, "{name}");
                            same += 1;
                        }
                        (a, b) => assert_eq!(a.map(drop), b.map(drop), "{name}"),
                    }
                    println!("GRAB {boot} {name} programs {programs}: read {} KiB of {} KiB, {} buffers, {:.1} ms here", mem.1.get() >> 10, whole >> 10, s.bufs.len(), took.as_secs_f64() * 1e3);
                    assert!(mem.1.get() < 3 << 20, "{name}: read {} KiB", mem.1.get() >> 10);
                    n += 1;
                }
            }
        }
        println!("GRAB {n} readings, {same} usable, each as from the whole memory");
    }

    #[test]
    fn a_grab_rests_after_it_held_the_kick() {
        let ms = std::time::Duration::from_millis;
        assert_eq!(gap_after(ms(2), GAP), GAP);
        assert_eq!(gap_after(ms(100), GAP), ms(2000));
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
