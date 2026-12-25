// ui_inplace: may the GPU read iOS's buffers where they lie, instead of a copy in the job's memory? Three questions, iOS off, nothing of Vulkan's:
// does it read memory of this process right that we wrapped (22.0), and as fast; must the CPU's writes be cleaned out of its caches first; and what does a wrap, a clean, a copy cost.
//
//   ui_inplace [--dry] PM4DIR JOBDIR
//
// JOBDIR: a recorded pass of iOS's into 780x1740 BGRA8 that came out equal (`SMELT_UI_DUMP`), with before.bgra and vulkan.bgra. Its vertices, indices and constants are cut out of the job and laid into
// a MAP_SHARED memfd, in the middle of a larger one, as iOS's rings are; the wrap takes the place they had, so no word of the job changes. Every picture is compared with Vulkan's.
//
// Two sessions, each one address space for all its jobs: OWN has the whole job, WRAPPED has the memfd. Submits, in this order, each after the one before is done and looked at:
//   6 times: OWN, zeros, KERNEL, OWN, zeros, BYHAND     then up to 6 times: zeros, NOT
// zeros: all of the memfd is zero and was cleaned: every triangle is a point, nothing may be drawn. It is the old content for the job behind it, which the GPU saw at the very same addresses.
// KERNEL, BYHAND, NOT: the right bytes, written by the CPU as the last thing before the kick; then the lines are written back by the kernel's cache call (13.1), by our own instructions (dc cvac), or
// not at all. Of NOT the first wrong picture is the answer, and the last submit. At anything else that is not as it must be nothing more is sent.
// Before all that, without a GPU job: the time of a wrap and its end, 4 KB to 16 MB, and of a clean and a copy, 4 KB to 1 MB.
//
// At most 48 submits, no retry; the limits of 5 and 20 ms are the executor's. A hang: nothing is freed, exit 4.
// Exit: 0 measured (what it shows the lines say: README.txt of the package has the bars), 2 refused, nothing sent, 3 refused or kernel error, 4 hang, 5 a picture is wrong where it must be right.

use smelt_kmd::{CacheOp, Device, MemContext, Place, Transport};
use smelt_platform::iosgpu::{IosBase, ReplayKicker};
use smelt_platform::pvrexec::ExecError;
use smelt_platform::uipass::{BGRA8, TARGET};
use smelt_platform::uireplay::{self, BYTES, ROW};
use smelt_platform::uisession::{Beside, Host, Job, Settings};
use smelt_platform::{HostRegion, PvrExecutor};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const ROUNDS: usize = 6;
/// Where the job's bytes lie in the memfd, and how much more of it there is.
const FROM: usize = 0x9_0000;
const RING: usize = 32 << 20;

type End<T> = Result<T, (i32, String)>;

/// Shared memory of the process's own, for good.
fn shared(len: usize) -> Result<*mut u8, String> {
    #[cfg(target_os = "android")]
    {
        use std::ffi::{c_char, c_int, c_uint, c_void};
        unsafe extern "C" {
            fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
            fn ftruncate(fd: c_int, len: i64) -> c_int;
            fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
        }
        // SAFETY: a new file and a new mapping; nothing else is touched.
        unsafe {
            let fd = memfd_create(c"ui_inplace".as_ptr(), 1);
            if fd < 0 || ftruncate(fd, len as i64) != 0 { return Err(format!("memfd: {}", std::io::Error::last_os_error())) }
            let p = mmap(std::ptr::null_mut(), len, 3, 1, fd, 0);
            if p as isize == -1 { return Err(format!("mmap: {}", std::io::Error::last_os_error())) }
            Ok(p as *mut u8)
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let p = Box::leak(vec![0u8; len + 0x1000].into_boxed_slice()).as_mut_ptr() as usize;
        Ok(p.next_multiple_of(0x1000) as *mut u8)
    }
}

/// The CPU's lines of `len` bytes at `p` written back to memory, by the CPU's own instruction, which Linux lets every process use.
fn clean(p: *const u8, len: usize) {
    #[cfg(all(target_arch = "aarch64", target_os = "android"))]
    // SAFETY: a live mapping; the instructions change no byte.
    unsafe {
        let ctr: u64;
        std::arch::asm!("mrs {}, ctr_el0", out(reg) ctr);
        // The shortest line of any data cache: 4 bytes times a power of two.
        let line = 4usize << (ctr >> 16 & 15);
        let mut a = p as usize & !(line - 1);
        while a < p as usize + len {
            std::arch::asm!("dc cvac, {}", in(reg) a);
            a += line;
        }
        std::arch::asm!("dsb sy");
    }
    #[cfg(not(all(target_arch = "aarch64", target_os = "android")))]
    let _ = (p, len);
}

fn lay(to: *mut u8, bytes: &[u8]) {
    // SAFETY: the callers give memory of `shared` with room for them, and no job runs.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len()) }
}

/// Median and 90 %.
fn mid(v: &[u64]) -> (u64, u64) {
    let mut v = v.to_vec();
    v.sort();
    if v.is_empty() { return (0, 0) }
    (v[v.len() / 2], v[v.len() * 9 / 10])
}

/// The three costs, in nanoseconds. No GPU job.
fn costs(open: &dyn Fn() -> Result<Box<dyn Transport>, String>, ring: *mut u8) -> Result<(), String> {
    let e = |x: smelt_kmd::Error| x.to_string();
    let dev = Device::connect(open()?).map_err(e)?;
    let mem = MemContext::new(&dev).map_err(e)?;
    for i in 0..16u32 { mem.open_heap(i).map_err(e)?; }
    let at = Place::At(smelt_kmd::import::GUEST_WINDOW.0);
    let ns = |t: Instant| t.elapsed().as_nanos() as u64;
    // Every page is there before anything is timed, as iOS's are.
    // SAFETY: the ring's own bytes.
    unsafe { std::ptr::write_bytes(ring, 1, RING) };
    println!("MAPPED for the GPU to read alone, here and for the jobs: flags {:#x} where the memory was made with {:#x}", smelt_kmd::import::WRAP_FLAGS & !2, smelt_kmd::import::WRAP_FLAGS);
    println!("COST in us, median and 90 %");
    for kb in [4usize, 64, 256, 1024, 4096, 16384] {
        let (mut on, mut off) = (vec![], vec![]);
        for _ in 0..20 {
            let t = Instant::now();
            // SAFETY: memory of `shared`, there for good; no GPU job uses it.
            let b = unsafe { mem.wrap_host_to_read(at, ring.add(FROM), (kb << 10) as u64, smelt_kmd::import::WRAP_FLAGS) }.map_err(e)?;
            on.push(ns(t));
            let t = Instant::now();
            drop(b);
            off.push(ns(t));
        }
        let us = |v: &[u64]| { let (a, b) = mid(v); format!("{:.1} {:.1}", a as f64 / 1000.0, b as f64 / 1000.0) };
        println!("COST wrap {kb} KB: on {}, off {}", us(&on), us(&off));
    }
    let len = 1 << 20;
    // SAFETY: as above; and memory of the GPU's as a session's slots have it.
    let wrap = unsafe { mem.wrap_host_to_read(at, ring.add(FROM), len as u64, smelt_kmd::import::WRAP_FLAGS) }.map_err(e)?;
    let own = mem.alloc(Place::At(smelt_kmd::import::GUEST_WINDOW.0 + 0x1000_0000), len as u64, 0x333, "PMR sub-allocated").map_err(e)?;
    let from: Vec<Vec<u8>> = (0..2u8).map(|k| (0..len).map(|i| (i as u8).wrapping_mul(7) ^ k).collect()).collect();
    for kb in [4usize, 16, 64, 128, 1024] {
        let n = kb << 10;
        let mut t4 = [vec![], vec![], vec![], vec![]];
        for k in 0..60 {
            let b = &from[k % 2][..n];
            // SAFETY: within the wrap; no job.
            let p = unsafe { ring.add(FROM) };
            let t = Instant::now(); lay(p, b); t4[0].push(ns(t));
            let t = Instant::now(); clean(p, n); t4[1].push(ns(t));
            lay(p, &from[(k + 1) % 2][..n]);
            let t = Instant::now(); wrap.cache_op(CacheOp::Clean, p, 0, n as u64).map_err(e)?; t4[2].push(ns(t));
            let t = Instant::now(); if !own.write_bytes(0, b) { return Err("the job's memory was not written".into()) } t4[3].push(ns(t));
        }
        let us = |i: usize| { let (a, b) = mid(&t4[i]); format!("{:.1} {:.1}", a as f64 / 1000.0, b as f64 / 1000.0) };
        println!("COST {kb} KB: write by the CPU {}, clean by hand {}, clean by the kernel {}, copy into the job's memory {}", us(0), us(1), us(2), us(3));
    }
    drop((wrap, own));
    drop(mem);
    dev.close().map_err(e)
}

/// Fence times of an arm's jobs: (kick call, 3D begins to be waited for: TA's end, 3D's end), us from the kick.
type Times = Vec<(u64, u64, u64)>;

struct Side<'a> { exec: &'a PvrExecutor, desc: &'a smelt_cmd::desc::Desc, snap: &'a smelt_cmd::snap::Snapshot, before: Option<&'a [u8]>, pitch: usize }

impl Side<'_> {
    fn draw(&self, host: Option<Host>, ask: &dyn Fn() -> Result<(), String>, times: &mut Times) -> End<Vec<u8>> {
        let ours = |e: ExecError| (if matches!(e, ExecError::Hang { .. }) { 4 } else { 3 }, format!("our job: {e:?}"));
        let job = Job { desc: self.desc, snap: self.snap, fill: Some(0x5a), before: self.before.map(|b| (b, ROW, self.pitch)), after: &[], anew: false, changes: None, source: None, onto: None, unordered: false,
            beside: Beside { host, ask: Some(ask), ..Default::default() } };
        let t = self.exec.ui_send(&job).map_err(ours)?;
        let r = self.exec.ui_wait(t).map_err(ours)?;
        times.push((r.kick_us, r.ta_us, r.d3_us));
        let p = self.exec.ui_picture(t, self.pitch * TARGET.1 as usize).map_err(ours)?;
        self.exec.ui_release(t);
        Ok(p.chunks_exact(self.pitch).flat_map(|r| &r[..ROW]).copied().collect())
    }
}

fn run() -> End<i32> {
    let u = |e: String| (2, e);
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // Without the jobs whose bytes are not cleaned: what they show is known since 2026-12-24.
    let cleaned = args.iter().position(|a| a == "--cleaned").map(|i| args.remove(i)).is_some();
    let is_dry = args.first().is_some_and(|a| a == "--dry");
    let [pm4, job] = &args[is_dry as usize..] else { return Err(u("ui_inplace [--dry] [--cleaned] PM4DIR JOBDIR".into())) };
    let (pm4, job) = (Path::new(pm4), Path::new(job));
    let mut base = IosBase::load_pm4(pm4).map_err(u)?;
    base.size = TARGET;
    let mut whole = smelt_cmd::snap::Snapshot::load_tri(job).map_err(u)?;
    smelt_platform::kickopts::table(&mut whole).map_err(u)?;
    let make = || if is_dry { dry(pm4, &base) } else { ReplayKicker::for_pm4(pm4, &base) }.map_err(u);
    let (mut own, mut wrapped) = (make()?, make()?);
    let mut say = |l: String| println!("{l}");
    let known = uireplay::known(&mut own, &whole, BGRA8, &mut say).ok_or_else(|| u("the job is not one this kicker finished: nothing sent".into()))?;
    uireplay::known(&mut wrapped, &whole, BGRA8, &mut say).ok_or_else(|| u("nor the other".into()))?;
    let picture = |n: &str| std::fs::read(job.join(n)).map_err(|e| u(format!("{n}: {e}"))).and_then(|b| if b.len() == BYTES { Ok(b) } else { Err(u(format!("{n}: {} bytes", b.len()))) });
    let theirs = picture("vulkan.bgra")?;
    let before = if known.load { Some(picture("before.bgra")?) } else { None };
    // Where the pass begins: what a job that draws nothing leaves.
    let Some(before) = before else { return Err(u("refused: the pass does not load its target: a job that draws nothing would not show".into())) };
    let changed = uireplay::apart(&theirs, &before);
    if changed < 10_000 { return Err(u(format!("refused: Vulkan changed {changed} pixels: too few to tell"))) }
    let (va, len) = uireplay::buffers(&whole).map_err(u)?;
    let bytes = uireplay::held(&whole, va, len as usize).ok_or_else(|| u("the buffers' bytes".into()))?;
    let cut = uireplay::without(&whole, va, len).map_err(u)?;
    let named = uireplay::addresses(&bytes, &whole, &known.desc);
    if !named.is_empty() { return Err(u(format!("refused: {} places in the buffers could be addresses, first {:x?}: they may not be seen half written", named.len(), named[0]))) }
    println!("job: {} draws, Vulkan changed {changed} pixels; its buffers {va:#x}+{len:#x} ({} bytes not zero) go into the memfd, {} buffers stay", known.desc.draws.len(), bytes.iter().filter(|&&b| b != 0).count(), cut.bufs.len());

    let ring = shared(RING).map_err(|e| (3, e))?;
    let open: Box<dyn Fn() -> Result<Box<dyn Transport>, String>> = if is_dry { Box::new(|| Ok(Box::new(smelt_kmd::Recorder::new(false)) as Box<dyn Transport>)) } else { opener() };
    costs(&*open, ring).map_err(|e| (3, format!("the costs: {e}")))?;

    // SAFETY: inside the ring, which is there for good.
    let place = unsafe { ring.add(FROM) };
    // SAFETY: as above.
    let memory = Arc::new(unsafe { HostRegion::new(place, len as usize, None) });
    let zeros = vec![0u8; len as usize];
    for k in [&own, &wrapped] { k.exec.ui_with(Settings { slots: 1, tails: true, look: true, append: false, timelines: false, fences: false }) }
    let pitch = known.desc.target.row_pitch() as usize;
    let a = Side { exec: &own.exec, desc: &known.desc, snap: &whole, before: Some(&before), pitch };
    let b = Side { exec: &wrapped.exec, desc: &known.desc, snap: &cut, before: Some(&before), pitch };
    let host = |clean| Some(Host { va, memory: &memory, clean });
    let nothing = || Ok(());
    let mut t: std::collections::BTreeMap<&str, Times> = Default::default();
    let mut n = 0;
    // Whether a picture is right. A dry run has none.
    let mut judge = |what: &str, want: &[u8], got: &[u8]| -> bool {
        n += 1;
        let bad = uireplay::apart(want, got);
        let as_before = uireplay::apart(&before, got);
        println!("submit {n}: {what}: {}", if bad == 0 { "EQUAL".into() } else { format!("{bad} of {changed} drawn pixels are not right, {as_before} are not as before the pass") });
        bad == 0 || is_dry
    };
    let zero = |t: &mut Times| b.draw(host(true), &|| { lay(place, &zeros); clean(place, len as usize); Ok(()) }, t);
    for round in 0..ROUNDS {
        for (arm, by_kernel) in [("KERNEL", true), ("BYHAND", false)] {
            let p = a.draw(None, &nothing, t.entry(if by_kernel { "OWN" } else { "OWN again" }).or_default())?;
            if !judge("OWN", &theirs, &p) { println!("RESULT: OWN is wrong in round {round}: the job is not right by itself, nothing is learned"); return Ok(5) }
            let p = zero(t.entry("zeros").or_default())?;
            if !judge("zeros", &before, &p) { println!("RESULT: zeros drew something, or the GPU saw older bytes"); return Ok(5) }
            let p = b.draw(host(by_kernel), &|| { lay(place, &bytes); if !by_kernel { clean(place, len as usize) } Ok(()) }, t.entry(arm).or_default())?;
            if !judge(arm, &theirs, &p) { println!("RESULT: {arm} is wrong in round {round}: the GPU does not see what the CPU wrote and cleaned"); return Ok(5) }
        }
    }
    let mut stale = None;
    for round in 0..if cleaned { 0 } else { ROUNDS } {
        let p = zero(t.entry("zeros").or_default())?;
        if !judge("zeros", &before, &p) { println!("RESULT: zeros drew something, or the GPU saw older bytes"); return Ok(5) }
        let p = b.draw(host(false), &|| { lay(place, &bytes); Ok(()) }, t.entry("NOT").or_default())?;
        if !judge("NOT cleaned", &theirs, &p) { stale = Some(round + 1); break }
    }
    for (arm, v) in &t {
        let (gpu, d3): (Vec<u64>, Vec<u64>) = v.iter().map(|x| (x.2.saturating_sub(x.0), x.2.saturating_sub(x.1))).unzip();
        println!("TIME {arm:9} {} jobs: from the kick's return to the end {:?} us, 3D behind the TA {:?} (median, 90 %); all {gpu:?}", v.len(), mid(&gpu), mid(&d3));
    }
    println!("RESULT: read right where it lies: KERNEL {ROUNDS} of {ROUNDS}, BYHAND {ROUNDS} of {ROUNDS}; NOT cleaned: {}; {n} submits",
        if cleaned { "not sent".into() } else { stale.map_or(format!("right {ROUNDS} times, which is no proof that it may be left out"), |r| format!("wrong at the {r}. time: it must be cleaned")) });
    Ok(0)
}

#[cfg(target_os = "android")]
fn opener() -> Box<dyn Fn() -> Result<Box<dyn Transport>, String>> {
    Box::new(|| smelt_kmd::transport::Ioctl::open().map(|t| Box::new(t) as Box<dyn Transport>).map_err(|e| format!("the kernel driver: errno {e}")))
}
#[cfg(not(target_os = "android"))]
fn opener() -> Box<dyn Fn() -> Result<Box<dyn Transport>, String>> { Box::new(|| Err("on the phone only".into())) }

/// A kicker with no GPU behind it.
fn dry(dir: &Path, base: &IosBase) -> Result<ReplayKicker, String> {
    use smelt_cmd::desc::{Desc, Format, Target, Tiling};
    let len = smelt_platform::uipass::ROOM;
    // SAFETY: for good.
    let region = unsafe { HostRegion::new(shared(len)?, len, None) };
    let make = || Ok(Box::new(smelt_kmd::Recorder::new(false).ended_with(1)) as Box<dyn Transport>);
    let mut exec = PvrExecutor::new(Box::new(make), dir.into(), Default::default(), region);
    (exec.hang_us, exec.total_us) = (u64::MAX, u64::MAX);
    let mut desc = Desc::new(Target { width: base.size.0, height: base.size.1, tiling: Tiling::Linear, format: Format::Bgra8 });
    desc.layout.image = ReplayKicker::target_va_for(base);
    ReplayKicker::new(Arc::new(exec), desc, Default::default(), base)
}

fn main() {
    let code = run().unwrap_or_else(|(c, e)| { println!("ui_inplace: {e}"); c });
    // Nothing is freed after a hang; and after none it need not be.
    std::process::exit(code);
}
