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
use std::collections::{BTreeMap, HashMap};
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

/// Memory of the vendor's at a GPU address: `len` bytes at `va`, from byte `off` of PMR `pmr` (flags `fl`, `size` bytes). `res`: what its 6.16
/// gave back, which its unmap call names (0 for pages). `n`: which call made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rec { va: u64, len: u64, pmr: u64, fl: u64, size: u64, off: u64, pages: bool, res: u64, n: u64 }
impl Rec {
    fn end(&self) -> u64 {
        self.va + self.len
    }
    /// The part of it from `lo` to `hi`.
    fn part(&self, lo: u64, hi: u64) -> Rec {
        Rec { va: lo, len: hi - lo, off: self.off + lo - self.va, ..*self }
    }
}

/// The bridge calls that place vendor memory at GPU VAs (vadump2's M/A/R/P tables), less what was unmapped (6.17, 6.34) or freed (6.7)
/// since. An address belongs to the newest call that covers it.
#[derive(Clone, Debug, Default)]
pub struct IoctlLog {
    /// By address; no two overlap.
    recs: BTreeMap<u64, Rec>,
    /// Where a PMR is, or was, mapped, and where the mapping of a 6.16 is.
    of_pmr: HashMap<u64, Vec<u64>>,
    of_res: HashMap<u64, u64>,
    /// 6.8: flags and length by PMR.
    a: HashMap<u64, (u64, u64)>,
    /// 6.31: base by reservation.
    r: HashMap<u64, u64>,
    calls: u64,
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
        let m = self.by_call().into_iter().rev().filter(|x| !x.pages && x.len >= min).take(n).map(|x| (x.va, x.fl, x.len, x.pmr)).collect();
        // Handles count up.
        let mut a: Vec<_> = self.a.iter().filter(|(_, x)| x.1 >= min).map(|(&pmr, x)| (pmr, x.0, x.1)).collect();
        a.sort_by_key(|x| std::cmp::Reverse(x.0));
        a.truncate(n);
        (m, a)
    }

    /// The records in the order of their calls.
    fn by_call(&self) -> Vec<&Rec> {
        let mut v: Vec<&Rec> = self.recs.values().collect();
        v.sort_by_key(|r| (r.n, r.va));
        v
    }

    /// Nothing is mapped from `lo` to `hi` any more.
    fn clear(&mut self, lo: u64, hi: u64) {
        while let Some(old) = self.recs.range(..hi).next_back().map(|(_, r)| *r).filter(|r| r.end() > lo) {
            self.recs.remove(&old.va);
            for part in [(old.va < lo).then(|| old.part(old.va, lo)), (hi < old.end()).then(|| old.part(hi, old.end()))].into_iter().flatten() {
                if part.va != old.va {
                    self.of_pmr.entry(part.pmr).or_default().push(part.va);
                }
                self.recs.insert(part.va, part);
            }
        }
    }

    fn put(&mut self, new: Rec) {
        self.clear(new.va, new.end());
        self.calls += 1;
        self.of_pmr.entry(new.pmr).or_default().push(new.va);
        if new.res != 0 {
            self.of_res.insert(new.res, new.va);
        }
        self.recs.insert(new.va, Rec { n: self.calls, ..new });
    }

    /// After a bridge call `(g, f)` returned 0, with its in/out buffers (vadump2's post-syscall branch).
    pub fn on_call(&mut self, g: u32, f: u32, i: &[u8], o: &[u8]) {
        match (g, f) {
            (6, 16) => {
                if let (Some(va), Some(fl), Some(len), Some(pmr)) = (u64_at(i, 0), u64_at(i, 8), u64_at(i, 16), u64_at(i, 32)) {
                    self.put(Rec { va, len, pmr, fl, size: len, off: 0, pages: false, res: u64_at(o, 0).unwrap_or(0), n: 0 });
                }
            }
            (6, 8) if i.len() >= 16 && o.len() >= 16 => {
                let pmr = u64_at(o, 8).unwrap();
                self.free(pmr);
                self.a.insert(pmr, (u64_at(i, 0).unwrap(), u64_at(i, 8).unwrap()));
            }
            // Unmap and free: a handle in, an error out. In 207 captures 6.17 names what a 6.16 gave (308 of 308 calls), and 6.7 a PMR that is mapped
            // no more.
            (6, 17) if u32_at(o, 0) == Some(0) => {
                if let Some(h) = u64_at(i, 0)
                    && let Some(va) = self.of_res.remove(&h)
                    && self.recs.get(&va).is_some_and(|r| r.res == h)
                {
                    self.recs.remove(&va);
                }
            }
            (6, 7) if u32_at(o, 0) == Some(0) => {
                if let Some(h) = u64_at(i, 0) {
                    self.free(h);
                }
            }
            // Unmap pages: reservation, how many, the first one's index (18 calls in 6 captures, three pairs; each covers what 6.33 mapped).
            (6, 34) if i.len() >= 16 && u32_at(o, 0) == Some(0) => {
                if let Some(base) = u64_at(i, 0).and_then(|h| self.r.get(&h).copied()) {
                    let [len, at] = [8, 12].map(|x| u32_at(i, x).unwrap() as u64 * 4096);
                    self.clear(base + at, base + at + len);
                }
            }
            // Give a reservation back.
            (6, 32) if u32_at(o, 0) == Some(0) => {
                if let Some(h) = u64_at(i, 0) {
                    self.r.remove(&h);
                }
            }
            (6, 31) if i.len() >= 16 && o.len() >= 8 => {
                self.r.insert(u64_at(o, 0).unwrap(), u64_at(i, 0).unwrap());
            }
            (6, 33) if i.len() >= 36 => {
                let (pmr, resv) = (u64_at(i, 8).unwrap(), u64_at(i, 16).unwrap());
                let [len, off, at] = [24, 28, 32].map(|at| u32_at(i, at).unwrap() as u64 * 4096);
                let Some(va) = self.r.get(&resv).map(|base| base + at) else {
                    return self.lose(format!("NORESV pmr {pmr:#x} resv {resv:#x}"));
                };
                let Some(&(fl, size)) = self.a.get(&pmr).filter(|a| off + len <= a.1) else {
                    return self.lose(format!("NOALLOC va {va:#x} pmr {pmr:#x}"));
                };
                self.put(Rec { va, len, pmr, fl, size, off, pages: true, res: 0, n: 0 });
            }
            _ => {}
        }
    }

    /// PMR `pmr` has gone: its handle may name other memory from now on, so nothing mapped of it is read any more.
    fn free(&mut self, pmr: u64) {
        self.a.remove(&pmr);
        for va in self.of_pmr.remove(&pmr).unwrap_or_default() {
            if let Some(r) = self.recs.get_mut(&va).filter(|r| r.pmr == pmr) {
                r.fl &= !0x10;
            }
        }
    }

    fn lose(&mut self, what: String) {
        if self.lost.len() < 1000 {
            self.lost.push(what);
        }
    }

    fn at(&self, va: u64) -> Option<&Rec> {
        self.recs.range(..=va).next_back().map(|(_, r)| r).filter(|r| va < r.end())
    }

    /// The mapping of `va`, where it holds the `len` bytes there: its PMR, flags and length, and `va`'s offset in it.
    pub fn place(&self, va: u64, len: u64) -> Option<(u64, u64, u64, u64)> {
        let r = self.at(va)?;
        (va + len <= r.end()).then_some((r.pmr, r.fl, r.size, r.off + va - r.va))
    }

    /// The records alone: what a grab reads by, for use off the lock.
    pub fn records(&self) -> IoctlLog {
        IoctlLog { recs: self.recs.clone(), ..Default::default() }
    }

    fn buf(r: &Rec, lo: u64, hi: u64, mem: &dyn PmrMem) -> Option<Buf> {
        if r.fl & 0x10 == 0 {
            return None;
        }
        // The flag's top bit marks pages of a reservation (vadump2's records).
        Some(Buf { va: lo, flags: r.fl | (r.pages as u64) << 63, words: mem.read(r.pmr, r.fl, r.size, r.off + lo - r.va, hi - lo)? })
    }

    /// The buffer that holds `va`, as it is now: whole up to [`WHOLE`] bytes or `len`, of a longer one the pages of the `len` bytes there. None where there is nothing the CPU can read.
    pub fn read(&self, mem: &dyn PmrMem, va: u64, len: u64) -> Option<Buf> {
        self.read_more(mem, va, len, None)
    }

    /// [`Self::read`], where `had` (start, end) of it was read before: that and more, or None where there is no more.
    fn read_more(&self, mem: &dyn PmrMem, va: u64, len: u64, had: Option<(u64, u64)>) -> Option<Buf> {
        let r = self.at(va)?;
        let (mut lo, hi) = if r.len <= WHOLE.max(len) { (r.va, r.end()) } else { ((va & !0xfff).max(r.va), (va + len).next_multiple_of(0x1000).min(r.end())) };
        if let Some((start, end)) = had {
            if hi <= end {
                return None;
            }
            lo = lo.min(start);
        }
        Self::buf(r, lo, hi, mem)
    }

    /// Why nothing was read at `va`.
    fn why(&self, va: u64) -> String {
        match self.at(va) {
            None => format!("{va:#x} in no record"),
            Some(r) if r.fl & 0x10 == 0 => format!("{va:#x} not for the CPU, or freed ({:#x}+{:#x} flags {:#x})", r.va, r.len, r.fl),
            Some(r) => format!("{va:#x} not mapped by the kernel ({:#x}+{:#x} flags {:#x})", r.va, r.len, r.fl),
        }
    }

    /// The memory of the kick with the commands `parts` that `find` asks for, and what `find` gives ([`vcown::find_reading`]); with a refusal,
    /// why the first addresses that it asked for in vain were not read.
    pub fn read_for(&self, mem: &dyn PmrMem, parts: Parts, find: Find) -> (Snapshot, Result<VendorFound, String>, String) {
        let mut s = Snapshot { parts, ..Default::default() };
        let record = vcown::ta_record_va(&s).and_then(|va| Some((va, self.read(mem, va, 16)?)));
        if let Some((va, b)) = record {
            let word = b.words.get(((va - b.va) / 4) as usize).copied().unwrap_or(0);
            // No command names the draw's stream. A command buffer of its own has it at the start of a buffer (25 of 25 grabs of four boots), so
            // the starts are looked at, and all of the streams only where none of them is it.
            let eb: Vec<&Rec> = self.recs.range(0xeb_0000_0000..0xec_0000_0000).map(|(_, r)| r).collect();
            let starts = eb.iter().filter_map(|r| Self::buf(r, r.va, r.va + vcown::STREAM_BYTES.min(r.len), mem));
            let mut ours: Vec<u64> = starts.filter(|b| vcown::names_kick(b, word)).map(|b| b.va).collect();
            if ours.is_empty() {
                ours = eb.iter().filter(|r| self.read(mem, r.va, r.len).is_some_and(|b| vcown::names_kick(&b, word))).map(|r| r.va).collect();
            }
            s.bufs = ours.iter().filter_map(|&va| self.read(mem, va, 4)).collect();
            s.bufs.push(b);
        }
        let mut vain = Vec::new();
        let r = vcown::find_reading(&mut s, find, &mut |va, len, had| {
            let b = self.read_more(mem, va, len, had);
            if b.is_none() && had.is_none() && vain.len() < 4 {
                vain.push(va);
            }
            b
        });
        let why = if r.is_ok() { String::new() } else { vain.iter().map(|&a| self.why(a)).collect::<Vec<_>>().join(", ") };
        (s, r, why)
    }

    /// The GPU memory as vadump2's `dump` writes it (same records, same flags, same order: the 6.16 ones, then the pages).
    pub fn snapshot(&mut self, mem: &dyn PmrMem) -> Snapshot {
        let mut s = Snapshot::default();
        self.skipped = self.lost.clone();
        let all = self.by_call();
        let mut skipped = Vec::new();
        for r in all.iter().filter(|r| !r.pages).chain(all.iter().filter(|r| r.pages)) {
            match Self::buf(r, r.va, r.end(), mem) {
                Some(b) => s.bufs.push(b),
                None if r.fl & 0x10 == 0 => skipped.push(format!("NOREAD va {:#x} len {:#x} flags {:#x}", r.va, r.len, r.fl)),
                None => skipped.push(format!("NOMAP va {:#x}", r.va)),
            }
        }
        self.skipped.extend(skipped);
        s
    }

    /// The records kept: how many, how many of them the CPU can read, and the bytes of all.
    pub fn counts(&self) -> (usize, usize, u64) {
        (self.recs.len(), self.recs.values().filter(|r| r.fl & 0x10 != 0).count(), self.recs.values().map(|r| r.len).sum())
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
        || (e.starts_with("vendor: ") && e.contains(" streams name the kick's state block")) || (e.contains(" words at 0x") && e.ends_with(" not mapped"))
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
    grab_by(find, name, &|| reims_vgpu_vulkan::offload::scratch_draw(which))
}

/// [`grab`] with a texture of two planes at each of these slots, (1 fragment, slot): the runtime then draws with the functions it lowers for them.
#[cfg(feature = "planes")]
pub fn grab_planes(find: Find, name: &str, which: &dyn Fn(&reims_vgpu_vulkan::offload::RecPipeline) -> bool, planes: &[(u32, u32)]) -> Result<Snapshot, String> {
    grab_by(find, name, &|| reims_vgpu_vulkan::offload::scratch_draw_with(which, planes))
}

fn grab_by(find: Find, name: &str, draw: &dyn Fn() -> Option<Result<(), String>>) -> Result<Snapshot, String> {
    use crate::vgrab_phone as ph;
    use std::sync::atomic::Ordering::Relaxed;
    if ph::patched() == 0 {
        return Err(format!("{RETRY}no vendor ioctl slot patched"));
    }
    std::thread::sleep(until_next());
    let dump = std::env::var_os("SMELT_GRAB_DUMP").filter(|d| !d.is_empty() && DUMPED.load(Relaxed) < DUMPS);
    let start = std::time::Instant::now();
    ph::arm(find, dump.is_some());
    let r = draw();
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
        g.found.as_ref().map_or_else(|e| format!("{e} [{}]", g.why), |_| "usable".into()), ms(held), g.bytes >> 10, bytes >> 20, ms(took), a.others + a.more);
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
pub(crate) use tests::read_recorded;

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

    /// What a grab on the phone finds, with the driver's memory as recorded in `v`: read as `find` asks for it.
    pub(crate) fn read_recorded(v: &Snapshot, find: Find) -> Result<VendorFound, String> {
        replay(v).read_for(&DumpMem(v.clone()), v.parts.clone(), find).1
    }

    /// The bridge calls that would have mapped the dump's buffers (6.16 for plain ones, 6.8+6.31+6.33 for the
    /// top-bit ones), as raw in/out bytes.
    fn replay(v: &Snapshot) -> IoctlLog {
        let mut log = IoctlLog::default();
        replay_into(&mut log, v);
        log
    }

    fn replay_into(log: &mut IoctlLog, v: &Snapshot) {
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
        // Unmapped: gone, and what was there before does not come back.
        log.on_call(6, 16, &le(&[0x1_0000, 0x10, 0x4000, 0, 6]), &le(&[88]));
        assert_eq!(at(&log, 0x1_1000), Some((0x1_0000, 6, 0x4000)));
        log.on_call(6, 17, &le(&[88]), &1u32.to_le_bytes());
        assert!(at(&log, 0x1_1000).is_some(), "the driver's call failed");
        log.on_call(6, 17, &le(&[88]), &[0; 4]);
        assert_eq!((at(&log, 0x1_1000), log.why(0x1_1000)), (None, "0x11000 in no record".into()));
        // Freed: its handle names nothing of ours any more.
        log.on_call(6, 16, &le(&[0x1_0000, 0x10, 0x4000, 0, 7]), &le(&[89]));
        log.on_call(6, 7, &le(&[7]), &[0; 4]);
        assert_eq!(at(&log, 0x1_1000), None);
        // A handle given out again without a free that was seen: the pages mapped by it before are not read through it.
        for (size, page) in [(0x2000, 0), (0x1000, 8)] {
            log.on_call(6, 8, &le(&[0x10, size]), &le(&[0, 77]));
            log.on_call(6, 31, &le(&[0x200_0000]), &[]);
            log.on_call(6, 31, &le(&[0x200_0000, 0x10_0000]), &le(&[9]));
            let mut p = le(&[0, 77, 9]);
            for x in [size as u32 / 4096, 0, page] { p.extend(x.to_le_bytes()) }
            log.on_call(6, 33, &p, &[]);
        }
        assert_eq!(log.read(&Numbered, 0x200_0000, 4), None);
        assert_eq!(log.read(&Numbered, 0x200_8000, 4).map(|b| b.words.len()), Some(0x400));
        // Pages unmapped, as the driver did in pvrsubmit/cap_o: one page at index 8.
        let mut u = le(&[9]);
        for x in [1u32, 8] { u.extend(x.to_le_bytes()) }
        log.on_call(6, 34, &u, &[0; 4]);
        assert_eq!(log.read(&Numbered, 0x200_8000, 4), None);
    }

    /// Of a long record only pages are read; a program that runs on into the next page is read on, not taken as shorter.
    #[test]
    fn a_long_record_is_read_on() {
        struct Count;
        impl PmrMem for Count {
            fn read(&self, _: u64, _: u64, _: u64, off: u64, len: u64) -> Option<Vec<u32>> {
                Some((off / 4..(off + len) / 4).map(|x| x as u32).collect())
            }
        }
        let mut log = IoctlLog::default();
        log.on_call(6, 16, &le(&[0xda_0010_0000, 0x10, 0x40_0000, 0, 5]), &[]);
        let mut s = Snapshot::default();
        let asks = [(0xda_0010_1ff0u64, 32usize), (0xda_0010_0ff8, 8)];
        let mut reads = 0;
        let got = vcown::find_reading(&mut s, |s| Ok(asks.map(|(a, n)| vcown::w(s, a, n))), &mut |a, n, had| {
            reads += 1;
            log.read_more(&Count, a, n, had)
        }).unwrap();
        for ((a, n), w) in asks.iter().zip(got) {
            let first = (a - 0xda_0010_0000) as u32 / 4;
            assert_eq!(w, Some((first..first + *n as u32).collect::<Vec<_>>()), "{a:#x}");
        }
        // At the record's end there is no more, and it is not read again.
        let end = 0xda_0050_0000 - 8;
        assert_eq!(vcown::find_reading(&mut s, |s| Ok(vcown::w(s, end, 32)), &mut |a, n, had| log.read_more(&Count, a, n, had)).unwrap().map(|w| w.len()), Some(2));
    }

    /// The driver's own calls keep their speed however long the process runs.
    #[test]
    fn following_the_driver_is_cheap() {
        for n in [10_000u64, 50_000] {
            let mut log = IoctlLog::default();
            for k in 1..n {
                log.on_call(6, 16, &le(&[0x90_0000_0000 + k * 0x1000, 0x10, 0x1000, 0, k]), &le(&[1 << 40 | k]));
            }
            let start = std::time::Instant::now();
            for k in 0..200 {
                log.on_call(6, 8, &le(&[0x10, 0x1000]), &le(&[0, n + k]));
                log.on_call(6, 16, &le(&[0x80_0000_0000 + k * 0x1000, 0x10, 0x1000, 0, n + k]), &le(&[n + k + 1]));
                log.on_call(6, 17, &le(&[n + k + 1]), &[0; 4]);
                log.on_call(6, 7, &le(&[n + k]), &[0; 4]);
            }
            println!("GRAB {n} records: {:.1} us for an allocation's four calls", start.elapsed().as_secs_f64() * 1e6 / 200.0);
        }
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
        let (mut n, mut same, mut pipelines, mut placed, mut extra) = (0, 0, 0, 0, 0);
        let pm4 = crate::iosgpu::IosBase::load_pm4(&PathBuf::from(&sp).join("ios3pm/pm4")).ok();
        for boot in ["shadow101", "shadow102", "shadow103", "shadow104"] {
            let Ok(dirs) = std::fs::read_dir(PathBuf::from(&sp).join("hybrid/shadow1/kick").join(boot).join("smelt-grab")) else { continue };
            for d in dirs.flatten().map(|e| e.path()).filter(|d| d.join("tri_va.bin").exists()) {
                let v = Snapshot::load_tri(&d).unwrap();
                let whole: u64 = v.bufs.iter().map(|b| 4 * b.words.len() as u64).sum();
                let mut log = IoctlLog::default();
                for k in 0..4096 {
                    log.on_call(6, 16, &le(&[0x90_0000_0000 + k * 0x2_0000, 0x333, 0x2_0000, 0, OLD + k]), &[]);
                }
                replay_into(&mut log, &v);
                let name = d.file_name().unwrap().to_string_lossy().into_owned();
                for find in [vcown::find_programs as Find, vcown::find] {
                    let mem = Aged(&v, Default::default());
                    let start = std::time::Instant::now();
                    let (s, got, _) = log.read_for(&mem, v.parts.clone(), find);
                    let took = start.elapsed();
                    let programs = find as usize == vcown::find_programs as Find as usize;
                    match (find(&v), got) {
                        (Ok(a), Ok(b)) => {
                            // As the UI path takes it: `Pipes::add` with metal2vulkan's description, the driver's constants and the samplers included.
                            let pipe = |f: &VendorFound| {
                                let mut programs = crate::manydraws::Programs::new(crate::uipass::ARENA);
                                let c = programs.add(f)?;
                                let mut push = crate::pushbind::grabs::describe(&c).ok_or("no description")?;
                                if !name.contains("displayPresent") {
                                    push.bindings = vec![crate::pushbind::Binding { binding: 0, slot: 1, stride: Some(48) }];
                                }
                                let p = crate::uipass::Pipes::default().add(f, push)?;
                                Ok::<_, String>((format!("{p:?}"), programs.blocks))
                            };
                            let (pa, pb) = (pipe(&a), pipe(&b));
                            assert!(pa == pb, "{name}: {:?} {:?}", pa.as_ref().err(), pb.as_ref().err());
                            pipelines += (programs && pa.is_ok()) as u32;
                            if !programs {
                                // The single-pass path (`GrabCompiler`) puts it into pm4's pass.
                                if let Some(base) = &pm4 {
                                    let put = |f| vcown::place(&base.snap, base.ispa_slots[0], base.places.bg_data, f).map(|p| (p.snap.parts, p.snap.bufs));
                                    let (qa, qb) = (put(&a), put(&b));
                                    // `find`'s look for a texture of vcomp's layout goes through all memory for any 16x16 image and takes that page along;
                                    // nothing names it (`find_draw` drops the address). It is the only thing left out.
                                    if let (Ok(qa), Ok(qb)) = (&qa, &qb) {
                                        assert_eq!(qa.0, qb.0, "{name}");
                                        let (more, rest): (Vec<_>, Vec<_>) = qa.1.iter().partition(|x| !qb.1.iter().any(|y| y.va == x.va));
                                        assert!(more.len() <= 1 && more.iter().all(|x| x.va >> 32 == 0xf0 && x.words.len() == 0x400), "{name}: {:x?}", more.iter().map(|x| x.va).collect::<Vec<_>>());
                                        let differ: Vec<_> = rest.iter().filter(|x| !qb.1.contains(x)).map(|x| (x.va, x.flags, x.words.len())).collect();
                                        assert!(differ.is_empty() && rest.len() == qb.1.len(), "{name}: {differ:x?}, {} and {}", rest.len(), qb.1.len());
                                        extra += more.len();
                                    } else {
                                        assert_eq!(qa.as_ref().err(), qb.as_ref().err(), "{name}");
                                    }
                                    placed += qa.is_ok() as u32;
                                }
                            }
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
                    assert!(!programs || mem.1.get() < 3 << 20, "{name}: read {} KiB", mem.1.get() >> 10);
                    n += 1;
                }
            }
        }
        println!("GRAB {n} readings, {same} usable, each as from the whole memory; {pipelines} pipelines, {placed} placed in pm4's pass ({extra} without a page nothing names)");
        assert!(n == 0 || pipelines >= 20);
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
            write_masks: vec![], steps: vec![], push: None, #[cfg(feature = "planes")] planes: vec![] };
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
