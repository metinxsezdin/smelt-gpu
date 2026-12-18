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

    /// The GPU memory as vadump2's `dump` writes it (same records, same flags, same order).
    pub fn snapshot(&mut self, mem: &dyn PmrMem) -> Snapshot {
        let mut s = Snapshot::default();
        let mut skipped = Vec::new();
        fn put(s: &mut Snapshot, skipped: &mut Vec<String>, va: u64, fl: u64, words: Option<Vec<u32>>) {
            match words {
                Some(words) => s.bufs.push(Buf { va, flags: fl, words }),
                None => skipped.push(format!("NOMAP va {va:#x}")),
            }
        }
        for m in &self.m {
            if m.fl & 0x10 == 0 {
                skipped.push(format!("NOREAD va {:#x} len {:#x} flags {:#x}", m.va, m.len, m.fl));
            } else {
                put(&mut s, &mut skipped, m.va, m.fl, mem.read(m.pmr, m.fl, m.len, 0, m.len));
            }
        }
        for p in &self.p {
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
pub struct GrabCompiler {
    pub draw: Option<Box<dyn VendorDraw>>,
    cache: Vec<(ProgKey, Result<Arc<VendorFound>, String>)>,
    pub draws_run: u64,
    /// Retries per key so far: after [`MAX_RETRIES`] the retry refusal is kept like any other.
    retries: Vec<(ProgKey, u32)>,
}

/// Scratch draws per key that may end in a retry refusal before it is cached (each is a vendor draw).
pub const MAX_RETRIES: u32 = 3;

impl GrabCompiler {
    pub fn new(draw: Option<Box<dyn VendorDraw>>) -> GrabCompiler {
        GrabCompiler { draw, cache: Vec::new(), draws_run: 0, retries: Vec::new() }
    }
}

impl VendorCompiler for GrabCompiler {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step> {
        let name = || format!("{} + {}", key.vertex.function, key.fragment.function);
        let hit = match self.cache.iter().find(|(k, _)| k == key) {
            Some((_, r)) => r.clone(),
            None => {
                let Some(d) = self.draw.as_mut() else {
                    return Err(Step::Refuse(format!("{}: no vendor scratch draw in gpu-host yet", name())));
                };
                self.draws_run += 1;
                let r = d.run(key).and_then(|s| vcown::find(&s)).map(Arc::new);
                // A run that may go otherwise next time (no interposer yet, two kicks in the window) is not kept.
                let retry = matches!(&r, Err(e) if e.starts_with(RETRY));
                let tries = if retry {
                    match self.retries.iter_mut().find(|(k, _)| k == key) {
                        Some((_, n)) => { *n += 1; *n }
                        None => { self.retries.push((key.clone(), 1)); 1 }
                    }
                } else { 0 };
                if !retry || tries >= MAX_RETRIES {
                    self.cache.push((key.clone(), r.clone()));
                }
                r
            }
        };
        let f = hit.map_err(|e| Step::Refuse(format!("{}: {e}", name())))?;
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
    use reims_vgpu_vulkan::offload::{self, Mode};
    if Mode::parse(std::env::var("SMELT_HYBRID").ok().as_deref()) == Mode::Off {
        return None;
    }
    offload::set_before_device(crate::vgrab_phone::install_interposer);
    Some(Box::new(PhoneDraw))
}

struct PhoneDraw;

fn same_fn(k: &crate::objects::FnRef, r: &reims_vgpu_vulkan::offload::RecFn) -> bool {
    r.library_hash == Some(k.library_hash) && r.name == k.function && r.constants == k.constants
}

impl VendorDraw for PhoneDraw {
    fn run(&mut self, key: &ProgKey) -> Result<Snapshot, String> {
        use crate::vgrab_phone as ph;
        if ph::patched() == 0 {
            return Err(format!("{RETRY}no vendor ioctl slot patched"));
        }
        let which = |p: &reims_vgpu_vulkan::offload::RecPipeline| {
            same_fn(&key.vertex, &p.vertex) && p.fragment.as_deref().is_some_and(|f| same_fn(&key.fragment, f)) && p.colors == key.colors
        };
        ph::arm();
        let r = reims_vgpu_vulkan::offload::scratch_draw(&which);
        let mut snaps = ph::disarm();
        match r {
            None => Err(format!("{RETRY}no live pipeline of these functions and colours")),
            Some(Err(e)) => Err(e),
            Some(Ok(())) if snaps.len() == 1 => Ok(snaps.pop().unwrap()),
            Some(Ok(())) => Err(format!("{RETRY}{} 3D kicks in the scratch draw's window", snaps.len())),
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
        ProgKey { vertex: f.clone(), fragment: f, colors: vec![(0, 80)] }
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
            let p = g.programs(&key()).unwrap();
            assert_eq!(p.placed.as_deref(), Some(&*want.found), "{j}");
            g.programs(&key()).unwrap();
            assert_eq!(g.draws_run, 1, "{j}: cached");
        }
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
