// luma: a compute kick of ours for iOS's two UI kernels (compute_average_luma, compute_sum_luma), or for our own two of the same shapes, without Vulkan.
//
//   luma prepare CAPDIR NAME JOBDIR [2]  on the Mac: makes the job out of a vendor capture (packages capluma: NAME ios; lumaios: NAME l_*)
//   luma run JOBDIR [--dry]           on the phone, with iOS shut down: sends it once, compares. --dry: no driver, nothing compared
//
// The capture gives the memory: the kernels' programs and their data, the driver's constants and its context programs. Ours: the control stream and the
// shared-data programs (smelt_cmd::compute, first shown equal to the capture's word for word, then placed at addresses of our own), the firmware's command,
// and new input (another picture, another box), so that the capture's own results would be wrong. JOBDIR holds vendor code, and for lumaios iOS's: never in git.
// One kick, no retry. Limits as rawtri's: a fence later than 5 ms after the kick call or 20 ms in all, or none in 1 s, is a hang.
// Exit: 0 every word right, 2 usage or refused (nothing sent), 3 kernel error, 4 hang (nothing is freed; the kernel cleans up as the process ends), 5 a wrong word.

use smelt_cmd::compute::{self, Asked, Kernel, Shared};
use smelt_cmd::snap::{Buf, Snapshot};
use smelt_kmd::{BufferSet, ComputeContext, Device, Error, MemContext, Place, TextureStateHeap, Timeline, Transport};
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

/// Where our stream and our shared-data programs go: past everything of the captures.
pub const STREAM: u64 = 0x80_0100_0000;
pub const PROGRAMS: u64 = 0xda_0010_0000;
/// RGXCreateComputeContext's data in all logs: PDS offsets of the context-switch programs in the vendor's buffer 0xda00010000.
pub const CONTEXT: [u32; 30] = [0x10330, 0x10301, 0x8100_0083, 0, 0x103b0, 0x103a1, 0x8040_0081, 0, 0x103f0, 0x103c0, 0x10380, 0x10351, 0x10430, 0x10400, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// ZERO_ON_ALLOC. The CPU cannot read or fill the GPU-only buffers, so the kernel must clear them, as in `draw` and rawcompute (all but the spill buffer).
pub const ZEROED: u64 = 0x8000_0000;
const SPARSE: (u64, u64, u64) = (0x80_0012_3000, 0x24_0000, 0x4_0303);

/// What must be in memory afterwards: words, or floats within a part of their value.
#[derive(Clone, Debug, PartialEq)]
pub enum Want { Words(u64, Vec<u32>), Floats(u64, Vec<f64>, f64) }

#[derive(Clone, Debug, Default)]
pub struct Job {
    pub snap: Snapshot,
    pub stream: u64,
    pub fw: compute::FwWords,
    /// Buffers only the GPU uses: address, bytes, flags.
    pub hidden: Vec<(u64, u64, u64)>,
    pub want: Vec<Want>,
}

fn no(e: impl std::fmt::Display) -> String { format!("refused: luma: {e}") }

/// Words at `va`, over as many buffers as they lie in.
fn put(s: &mut Snapshot, va: u64, w: &[u32]) -> Result<(), String> {
    for (i, &x) in w.iter().enumerate() {
        let a = va + 4 * i as u64;
        let (b, k) = s.find(a, 1).ok_or_else(|| no(format!("{a:#x} is not in the job")))?;
        s.bufs[b].words[k] = x;
    }
    Ok(())
}
fn get(s: &Snapshot, va: u64, n: usize) -> Option<Vec<u32>> {
    (0..n).map(|i| s.find(va + 4 * i as u64, 1).map(|(b, k)| s.bufs[b].words[k])).collect()
}
/// The one place of the application's memory, on 16 bytes, that holds the whole picture: `rows`, `pitch` bytes apart. (Its first texels alone come again in it.)
fn find(s: &Snapshot, rows: &[Vec<u32>], pitch: u64) -> Result<u64, String> {
    let mut at = vec![];
    for b in s.bufs.iter().filter(|b| b.va >> 32 == 0x80 && b.flags >> 32 != 0) {
        let holds = |i: usize| rows.iter().enumerate().all(|(y, r)| b.words.get(i + y * pitch as usize / 4..).and_then(|w| w.get(..r.len())) == Some(&r[..]));
        at.extend((0..b.words.len()).step_by(4).filter(|&i| holds(i)).map(|i| b.va + 4 * i as u64));
    }
    match at[..] { [a] => Ok(a), _ => Err(no(format!("the picture is at {} places", at.len()))) }
}

/// k / 64 as a half float, 0 to 64.
pub fn half64(k: u32) -> u16 {
    if k == 0 { return 0 }
    let e = 31 - k.leading_zeros();
    ((e + 9) << 10 | (k << (10 - e)) & 0x3ff) as u16
}
fn seed(i: u32) -> u32 {
    let mut i = (i + 1).wrapping_mul(0x9E37_79B1);
    i ^= i >> 15;
    i = i.wrapping_mul(0x85EB_CA77);
    i ^ i >> 13
}
/// Words of a row's bytes.
fn words(b: &[u8]) -> Vec<u32> { b.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect() }

/// Makes the job of capture `name` of the package `cap`.
/// `picture`: 1 or, for iOS's kernels, 2 ([`new_level`]).
pub fn prepare(cap: &Path, name: &str, picture: u32) -> Result<Job, String> {
    if ![1, 2].contains(&picture) { return Err(no("picture 1 or 2")) }
    let read = |p: std::path::PathBuf| std::fs::read(&p).map_err(|e| no(format!("{}: {e}", p.display())));
    let text = |p| read(p).map(|b| String::from_utf8_lossy(&b).into_owned());
    let jobs = text(cap.join("jobs.txt"))?;
    let line = jobs.lines().find(|l| l.split(' ').next() == Some(name)).filter(|l| l.split(' ').nth(1) == Some("va")).ok_or_else(|| no(format!("no va job {name}")))?;
    let of = |k: &str| line.split(' ').find_map(|a| a.strip_prefix(k)?.strip_prefix('=')).map(str::to_owned);
    let list = |k: &str, d: &[u32]| -> Result<Vec<u32>, String> { of(k).map_or(Ok(d.to_vec()), |v| v.split(',').map(|x| x.parse().map_err(|_| no(format!("{k}={v}")))).collect()) };
    let out = text(cap.join("out").join(format!("{name}.out")))?;
    if !out.contains("RESULT PASS") { return Err(no(format!("{name} did not pass"))) }
    let ios = line.contains("dir=tex/ios") && of("two").is_none();
    if !ios && (of("two").is_none() || of("tex").as_deref() != Some("1")) { return Err(no(format!("{name} has not the two kernels and a picture in rows"))) }
    let s = Snapshot::load_va(&cap.join("out").join(format!("{name}.va")))?;

    // The kick: made again by our rules it must be the vendor's.
    let g = if ios { list("g", &[2])?[0] } else { list("g", &[1, 1, 1])?[0] };
    if !ios && (list("l", &[])? != [32, 32, 1] || list("g", &[])? != [g, 1, 1] || list("sh", &[])? != [4096] || g != 2) { return Err(no(format!("{name} has another shape"))) }
    // Which unified size a kernel has is its compile's: the capture's stream says it.
    let ask = |u: [u32; 2]| [Asked { size: [32, 32, 1], groups: [g, 1, 1], local_bytes: 16384, after_barrier: false, kernel: Kernel { unified: u[0], counted: true } },
        Asked { size: [1, 1, 1], groups: [1, 1, 1], local_bytes: 16, after_barrier: true, kernel: Kernel { unified: u[1], counted: true } }];
    let at = compute::read(&s, &ask([0, 0])).map_err(no)?.0;
    let k0 = |i: u64| get(&s, at + 32 * i, 1).map(|w| w[0] >> 12 & 0x7f).ok_or_else(|| no("the stream is cut short"));
    let (_, mut kick) = compute::read(&s, &ask([k0(1)?, k0(5)?])).map_err(no)?;
    let theirs = compute::stream(&kick).map_err(no)?;
    if get(&s, at, theirs.words.len()).as_ref() != Some(&theirs.words) { return Err(no("the stream made by our rules is not the capture's")) }
    for d in &kick.dispatches {
        let (c, w) = compute::shared_program(&d.shared);
        if (get(&s, d.shared.code, c.len()), get(&s, d.shared.data, w.len())) != (Some(c), Some(w)) { return Err(no("a shared-data program made by our rules is not the capture's")) }
    }

    // The vendor's stream goes, and with it the shared-data programs; ours lie elsewhere.
    let mut job = Job { snap: s, stream: STREAM, ..Default::default() };
    put(&mut job.snap, at, &vec![0; theirs.words.len()])?;
    let page = |va| Buf { va, flags: 0x333, words: vec![0; 0x400] };
    job.snap.bufs.extend([page(STREAM), page(PROGRAMS)]);
    let mut done: Vec<Shared> = vec![];
    for (i, d) in kick.dispatches.iter_mut().enumerate() {
        let (c, w) = compute::shared_program(&d.shared);
        for (a, n) in [(d.shared.code, c.len()), (d.shared.data, w.len())] { if !done.iter().any(|x| x.code == a) { put(&mut job.snap, a, &vec![0; n])? } }
        done.push(d.shared.clone());
        (d.shared.code, d.shared.data) = (PROGRAMS + 0x100 * i as u64, PROGRAMS + 0x100 * i as u64 + 0x80);
        let (c, w) = compute::shared_program(&d.shared);
        // Each has 0x80 bytes for its code and 0x80 for its data.
        if c.len() > 32 || w.len() > 32 { return Err(no("a shared-data program is longer than its place")) }
        put(&mut job.snap, d.shared.code, &c)?;
        put(&mut job.snap, d.shared.data, &w)?;
    }
    put(&mut job.snap, STREAM, &compute::stream(&kick).map_err(no)?.words)?;

    // The two words of the firmware's command that are not decoded: by the log of the same job, else of the package's job of the same shape.
    let logs = [format!("{name}_log"), if ios { "l_16f_log" } else { "ios_log" }.into()];
    let log = logs.iter().find_map(|n| std::fs::read(cap.join("out").join(format!("{n}.log"))).ok()).ok_or_else(|| no("no log of such a kick"))?;
    let log = String::from_utf8_lossy(&log);
    let hex = log.lines().find_map(|l| l.strip_prefix("PTR 129.8 +40 ")?.split(' ').nth(1)).filter(|h| h.len() >= 240).ok_or_else(|| no("the log has no kick"))?;
    let w: Vec<u32> = hex.as_bytes()[..240].chunks(8).map(|c| u32::from_str_radix(std::str::from_utf8(c).unwrap_or(""), 16).map(u32::swap_bytes)).collect::<Result<_, _>>().map_err(no)?;
    job.fw = compute::FwWords::of(&w.try_into().unwrap()).map_err(no)?;

    // What the driver has mapped and the CPU cannot read: the parameter memory of the 3D jobs (0xfa) is not for compute.
    for l in out.lines().filter_map(|l| l.strip_prefix("NOREAD va ")) {
        let v: Vec<u64> = l.split(' ').filter_map(|x| u64::from_str_radix(x.strip_prefix("0x")?, 16).ok()).collect();
        let [va, n, f] = v[..] else { return Err(no(format!("NOREAD {l}"))) };
        if va >> 32 != 0xfa && !job.hidden.contains(&(va, n, f)) { job.hidden.push((va, n, f)) }
    }

    apart(&job)?;

    // New input, and what must come of it.
    let row = |l: &str| out.lines().find_map(|x| x.strip_prefix(l)).map(str::to_owned).ok_or_else(|| no(format!("no {l}")));
    let pitch: u64 = row("PICTURE offset 0 row ")?.parse().map_err(no)?;
    if ios { luma(&mut job, &out, pitch, g, &list("t", &[280, 12])?, of("fmt").as_deref() != Some("8"), picture)? } else if picture == 2 { return Err(no("picture 2 is for iOS's kernels")) } else { shapes(&mut job, &kick, pitch, g)? }
    check(&job, &kick)?;
    Ok(job)
}

/// No two buffers of the job overlap: our two pages lie where the capture has nothing.
pub fn apart(j: &Job) -> Result<(), String> {
    let mut all: Vec<(u64, u64)> = j.snap.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64)).chain(j.hidden.iter().map(|h| (h.0, h.1))).collect();
    all.sort();
    match all.windows(2).find(|w| w[0].0 + w[0].1 > w[1].0) { Some(w) => Err(no(format!("{:#x}+{:#x} and {:#x} overlap", w[0].0, w[0].1, w[1].0))), None => Ok(()) }
}

/// Every address the stream and the shared-data programs name is mapped.
fn check(j: &Job, k: &compute::Kick) -> Result<(), String> {
    let held = |a: u64, n: u64| j.snap.bufs.iter().map(|b| (b.va, 4 * b.words.len() as u64)).chain(j.hidden.iter().map(|h| (h.0, h.1))).any(|(b, m)| b <= a && a + n <= b + m);
    let mut all = vec![(j.stream, 0x140), (compute::FW_BUFFERS[0], 0x1000), (compute::FW_BUFFERS[1], 0x1000), (0xda_0001_0000, 0x9000), (0x80_0002_0700, 32), (SPARSE.0, SPARSE.1)];
    for d in &k.dispatches {
        all.extend(d.shared.dmas.iter().map(|m| (m.src, 4 * m.words as u64)).chain([(d.kernel_data, 32), (d.kernel_code, 32)]));
        all.extend(d.shared.usc.map(|u| (u.0, 16)));
    }
    match all.iter().find(|a| !held(a.0, a.1)) { Some(a) => Err(no(format!("{:#x}+{:#x} is not mapped", a.0, a.1))), None => Ok(()) }
}

/// capluma's own kernels (pvr/tools/gencapluma.py): word i = 3i + 1, the neighbour's 5j + 7 through the group's memory, the texel; word 4096 the sum of 64.
fn shapes(j: &mut Job, k: &compute::Kick, pitch: u64, g: u32) -> Result<(), String> {
    // The buffer's descriptor is what the shared data ends with: {address, bytes}.
    let d = k.dispatches[0].shared.dmas.iter().find(|d| d.ao == 0).ok_or_else(|| no("no descriptor"))?;
    let d = get(&j.snap, d.src, 3).ok_or_else(|| no("no descriptor"))?;
    let data = d[0] as u64 | (d[1] as u64) << 32;
    if d[2] != 0x8000 { return Err(no(format!("a buffer of {:#x} bytes", d[2]))) }
    let (tw, th) = (64u32, 32u32);
    let new = |x: u32, y: u32| [(7 * x + 11 * y + 5) as u8, (13 * x) as u8 ^ y as u8, (3 * y + x) as u8, 200 - y as u8];
    let old: Vec<Vec<u32>> = (0..th).map(|y| (0..tw).map(|x| u32::from_le_bytes(capluma_texel(x, y))).collect()).collect();
    let picture = find(&j.snap, &old, pitch)?;
    for y in 0..th { put(&mut j.snap, picture + pitch * y as u64, &(0..tw).map(|x| u32::from_le_bytes(new(x, y))).collect::<Vec<_>>())? }
    let mut mem: Vec<u32> = (0..8192).map(|i| !seed(i)).collect();
    put(&mut j.snap, data, &mem)?;
    shaped(&mut mem, g, &new);
    j.want.push(Want::Words(data, mem));
    Ok(())
}

/// What the two kernels of [`shapes`] make of a 64x32 picture, in the buffer that was `mem`.
pub fn shaped(mem: &mut [u32], g: u32, texel: &dyn Fn(u32, u32) -> [u8; 4]) {
    let w = 32 * g;
    for y in 0..32 { for x in 0..w {
        let i = x + w * y;
        let l = (x % 32 + 32 * y + 1) % 1024;
        let n = x / 32 * 32 + l % 32 + w * (l / 32);
        let [b, g, r, a] = texel(x % 64, y);
        mem[i as usize] = (3 * i + 1).wrapping_add(5 * n + 7).wrapping_add(u32::from_le_bytes([r, g, b, a]));
    } }
    mem[4096] = mem[..64].iter().fold(0, |s, &x| s.wrapping_add(x));
}
/// The texels of capluma's own picture.
pub fn capluma_texel(x: u32, y: u32) -> [u8; 4] { [(3 * x + 1) as u8, (5 * y + 2) as u8, (x ^ y) as u8, 255] }

/// The levels of lumaios' own picture, 0 to 64.
pub fn lumaios_level(x: u32, y: u32, c: u32) -> u32 { if c == 3 { 64 } else { (x * (3 + 2 * c) + y * (7 + c) + c) % 65 } }
/// The levels of the pictures the jobs have instead. 1: whole 64ths of every size. 2: four levels a channel whose 255ths a half float misses to one side only (up
/// in red and blue, down in green), so that sums of rounded and of exact texels lie 2 to 4 parts in 10,000 apart in every sum.
pub fn new_level(picture: u32, x: u32, y: u32, c: u32) -> u32 {
    match (picture, c) {
        (_, 3) => 32,
        (1, _) => (x * (11 - c) + y * 5 + 17 * c + 3) % 65,
        _ => [[5, 10, 20, 40], [7, 14, 28, 29], [6, 12, 24, 48]][c as usize][((x + 3 * y + x / 7) % 4) as usize],
    }
}
/// `v` (0 to 1) as the nearest half float, the even one of two.
pub fn half_of(v: f64) -> f64 {
    if v == 0.0 { return 0.0 }
    let q = 2f64.powi(v.log2().floor().max(-14.0) as i32 - 10);
    (v / q).round_ties_even() * q
}
/// What the kernel reads of a level: 64ths in RGBA16F; in BGRA8 three 255ths a level, and alpha 255 for level 64, 128 for another, each rounded to a half
/// float. (The run luma-l_8 and the vendor's own l_8 both say so: exact 255ths are 1.4e-4 off, these are not off at all.)
pub fn texel_value(level: u32, alpha8: bool, half: bool) -> f64 {
    if half { level as f64 / 64.0 } else { half_of(if alpha8 { if level == 64 { 255 } else { 128 } } else { 3 * level } as f64 / 255.0) }
}
/// How far a sum of ours may lie from the kernels': they add in f32, a value at most 20 times in a row (8 texels a thread, 10 levels of the tree over 1024
/// threads, 2 groups), and nothing is below 0. The 64ths need no rounding at all.
pub const NEAR8: f64 = 20.0 / (1 << 24) as f64;
/// The sums of iOS's two kernels over the texels of a box {x0, y0, x1, y1}: one for each of the `g` groups, then all.
pub fn lumas(value: &dyn Fn(u32, u32, u32) -> f64, [x0, y0, x1, y1]: [u32; 4], g: u32) -> Vec<[f64; 4]> {
    let mut want = vec![[0f64; 4]; g as usize + 1];
    for y in y0..y1.min(y0 + 32) { for x in x0..x1.min(x0 + 256 * g) { for c in 0..4 {
        let v = value(x, y, c);
        want[((x - x0) / 256) as usize][c as usize] += v;
        want[g as usize][c as usize] += v;
    } } }
    want
}

/// iOS's kernels (pvr/lumaios.c says what they do): the sums of the texels in a box, group by group and in all.
fn luma(j: &mut Job, out: &str, pitch: u64, g: u32, t: &[u32], half: bool, picture: u32) -> Result<(), String> {
    let base = out.lines().find_map(|l| l.strip_prefix("BDA 0x")).and_then(|x| u64::from_str_radix(x, 16).ok()).ok_or_else(|| no("no BDA"))?;
    let (tw, th) = (t[0], t[1]);
    let new = |x: u32, y: u32, c: u32| new_level(picture, x, y, c);
    let row = |f: &dyn Fn(u32, u32, u32) -> u32, y: u32, n: u32| -> Vec<u32> {
        let b: Vec<u8> = (0..n).flat_map(|x| if half { (0..4).flat_map(|c| half64(f(x, y, c)).to_le_bytes()).collect::<Vec<u8>>() }
            else { [2, 1, 0, 3].iter().map(|&c| if c == 3 { if f(x, y, 3) == 64 { 255 } else { 128 } } else { (3 * f(x, y, c)) as u8 }).collect() }).collect();
        words(&b)
    };
    let picture = find(&j.snap, &(0..th).map(|y| row(&lumaios_level, y, tw)).collect::<Vec<_>>(), pitch)?;
    for y in 0..th { put(&mut j.snap, picture + pitch * y as u64, &row(&new, y, tw))? }
    let (x0, y0, x1, y1) = (5, 1, tw - 9, (th - 1).min(33));
    let (params, sums, all) = (base, base + 256, base + 512);
    if get(&j.snap, params + 8, 2) != Some(vec![g, g]) { return Err(no("the parameters are not where the program says")) }
    put(&mut j.snap, params, &[x0 | y0 << 16, x1 | y1 << 16, g, g])?;
    for a in [sums, all] { put(&mut j.snap, a, &[0x5a5a_5a5a; 16])? }
    let want = lumas(&|x, y, c| texel_value(new(x, y, c), c == 3 && !half, half), [x0, y0, x1, y1], g);
    let near = if half { 0.0 } else { NEAR8 };
    j.want.push(Want::Floats(sums, want[..g as usize].concat(), near));
    j.want.push(Want::Floats(all, want[g as usize].to_vec(), near));
    j.want.push(Want::Words(sums + 16 * g as u64, vec![0x5a5a_5a5a; 16 - 4 * g as usize]));
    j.want.push(Want::Words(all + 16, vec![0x5a5a_5a5a; 12]));
    Ok(())
}

pub fn save(j: &Job, dir: &Path) -> Result<(), String> {
    let mut v = vec![];
    for b in &j.snap.bufs {
        for x in [b.va, 4 * b.words.len() as u64, b.flags] { v.extend(x.to_le_bytes()) }
        v.extend(b.words.iter().flat_map(|w| w.to_le_bytes()));
    }
    let mut t = format!("stream {:x}\nfw {:x} {:x}\n", j.stream, j.fw.w10, j.fw.w16);
    for h in &j.hidden { let _ = writeln!(t, "hidden {:x} {:x} {:x}", h.0, h.1, h.2); }
    for w in &j.want { let _ = match w {
        Want::Words(a, w) => writeln!(t, "words {a:x} {}", w.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(" ")),
        Want::Floats(a, f, near) => writeln!(t, "floats {a:x} {near:e} {}", f.iter().map(|x| format!("{:x}", x.to_bits())).collect::<Vec<_>>().join(" ")),
    }; }
    let e = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(e)?;
    std::fs::write(dir.join("job.va"), v).map_err(e)?;
    std::fs::write(dir.join("job.txt"), t).map_err(e)
}

pub fn load(dir: &Path) -> Result<Job, String> {
    let mut j = Job { snap: Snapshot::load_va(&dir.join("job.va"))?, ..Default::default() };
    let t = std::fs::read_to_string(dir.join("job.txt")).map_err(|e| no(format!("job.txt: {e}")))?;
    for l in t.lines() {
        let f: Vec<&str> = l.split(' ').collect();
        let bad = || no(format!("job.txt: {}", f[0]));
        let x = |i: usize| f.get(i).and_then(|v| u64::from_str_radix(v, 16).ok()).ok_or_else(bad);
        match f[0] {
            "stream" => j.stream = x(1)?,
            "fw" => j.fw = compute::FwWords { w10: x(1)? as u32, w16: x(2)? as u32 },
            "hidden" => j.hidden.push((x(1)?, x(2)?, x(3)?)),
            "words" => j.want.push(Want::Words(x(1)?, (2..f.len()).map(|i| x(i).map(|v| v as u32)).collect::<Result<_, _>>()?)),
            "floats" => j.want.push(Want::Floats(x(1)?, (3..f.len()).map(|i| x(i).map(f64::from_bits)).collect::<Result<_, _>>()?, f.get(2).and_then(|v| v.parse().ok()).ok_or_else(bad)?)),
            _ => return Err(bad()),
        }
    }
    if j.stream == 0 || j.fw.w10 == 0 || j.want.is_empty() { return Err(no("job.txt names no stream, no command words or no result")) }
    Ok(j)
}

/// How many of the results are right, and how many there are; the first wrong ones in words.
pub fn judge(want: &[Want], rd: &dyn Fn(u64) -> Option<u32>) -> (usize, usize, Vec<String>) {
    let (mut good, mut all, mut wrong) = (0, 0, vec![]);
    for w in want {
        let (a, n) = match w { Want::Words(a, w) => (*a, w.len()), Want::Floats(a, f, _) => (*a, f.len()) };
        for i in 0..n {
            let got = rd(a + 4 * i as u64);
            let (ok, say) = match (w, got) {
                (_, None) => (false, "cannot be read".into()),
                (Want::Words(_, w), Some(g)) => (g == w[i], format!("{g:08x}, not {:08x}", w[i])),
                (Want::Floats(_, f, near), Some(g)) => { let g = f32::from_bits(g) as f64; ((g - f[i]).abs() <= near * f[i].abs(), format!("{g}, not {}", f[i])) }
            };
            all += 1;
            good += ok as usize;
            if !ok && wrong.len() < 8 { wrong.push(format!("{:#x}: {say}", a + 4 * i as u64)) }
        }
    }
    (good, all, wrong)
}

/// The flags a buffer of the capture gets: its own. The high word is the driver's label. The application's buffers are 0x33, uncached for the GPU and the CPU
/// (smelt-cmd's `draw` says the same of its readback buffer); with the driver's 0x333 the CPU could read results that are still in the GPU's cache.
pub fn mapped(b: &Buf) -> u64 { b.flags & 0xffff_ffff }

/// `Hang` with its results where the fence came, but after the limit.
pub enum End { Done { kick_us: u64, done_us: u64, good: usize, all: usize, wrong: Vec<String> }, Hang(String, Option<(usize, usize, Vec<String>)>) }

/// Sends the job. After [`End::Hang`] the caller must end the process without freeing anything (`dev` is not closed).
pub fn send(dev: &Device, j: &Job, limits: (u64, u64)) -> Result<End, Error> {
    let mem = MemContext::new(dev)?;
    for i in 0..16u32 {
        let h = mem.open_heap(i)?;
        if h.base != smelt_kmd::abi::HEAP_BASES[i as usize] { return Err(Error::HeapLayout { index: i, base: h.base }) }
    }
    let bufs = BufferSet::new();
    for &(va, n, f) in &j.hidden {
        if (va, n, f) == SPARSE {
            let pages: Vec<u32> = (1..=0x17f).collect();
            bufs.add(mem.alloc_sparse(Place::At(va), n, f, "Spill buffer", 0x240, &pages)?);
        } else { bufs.add(mem.alloc(Place::At(va), n, f | ZEROED, "luma gpu-only")?); }
    }
    let heap = TextureStateHeap::new(&mem)?;
    let input = |e: String| Error::Input(e);
    for b in j.snap.bufs.iter().filter(|b| b.va >> 32 != 0xfa) {
        if b.flags >> 63 != 0 && b.va >> 32 == 0xf0 { heap.write(b.va, &b.words)?; continue }
        let g = bufs.add(mem.alloc(Place::At(b.va), 4 * b.words.len() as u64, mapped(b), "luma")?);
        let bytes: Vec<u8> = b.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        if !g.write_bytes(0, &bytes) || g.read(b.words.len() - 1) != b.words.last().copied() { return Err(input(format!("readback at {:#x}", b.va))) }
    }
    let tl = Timeline::new(dev, "luma")?;
    let bytes = |w: &[u32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let ctx = ComputeContext::new(&mem, 1, &bytes(&CONTEXT), 0, 0xffff_ffff, 0)?;
    let t0 = Instant::now();
    let f = ctx.kick(&bytes(&compute::fw_command(j.stream, j.fw)), &tl, 1, "Compute dispatch")?;
    let kick_us = t0.elapsed().as_micros() as u64;
    // Whoever gets a hang ends the process: these must not be dropped before.
    if let Err(e) = f.wait(1000) {
        std::mem::forget((f, ctx, tl, heap, bufs));
        std::mem::forget(mem);
        return Ok(End::Hang(format!("no fence: {e}"), None));
    }
    let done_us = t0.elapsed().as_micros() as u64;
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    let (good, all, wrong) = judge(&j.want, &|a| bufs.iter().find(|b| b.va() <= a && a < b.va() + b.size()).and_then(|b| b.read(((a - b.va()) / 4) as usize)));
    if done_us - kick_us >= limits.0 || done_us >= limits.1 {
        dev.poison(Error::FenceTimeout("compute, after the limit"));
        std::mem::forget((f, ctx, tl, heap, bufs));
        std::mem::forget(mem);
        return Ok(End::Hang(format!("the fence came {done_us} us after the kick began (its call took {kick_us})"), Some((good, all, wrong))));
    }
    drop(f);
    drop(ctx);
    drop(tl);
    drop(heap);
    drop(bufs);
    drop(mem);
    Ok(End::Done { kick_us, done_us, good, all, wrong })
}

#[allow(dead_code)]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let end = |c: i32, e: String| -> ! { eprintln!("luma: {e}"); std::process::exit(c) };
    let (dir, dry) = match a[..] {
        ["prepare", cap, name, out, ref n @ ..] if n.len() <= 1 => {
            let n = match n { [] => 1, [n, ..] => n.parse().unwrap_or(0) };
            let j = prepare(Path::new(cap), name, n).and_then(|j| save(&j, Path::new(out)).map(|_| j)).unwrap_or_else(|e| end(2, e));
            println!("{name}: {} buffers, {} GPU-only, stream {:#x}, command words {:x?}, {} results; the stream and the shared-data programs made by our rules were the capture's word for word",
                j.snap.bufs.len(), j.hidden.len(), j.stream, j.fw, j.want.iter().map(|w| match w { Want::Words(_, w) => w.len(), Want::Floats(_, f, _) => f.len() }).sum::<usize>());
            return;
        }
        ["run", dir] => (dir, false),
        ["run", dir, "--dry"] | ["run", "--dry", dir] => (dir, true),
        _ => end(2, "luma prepare CAPDIR NAME JOBDIR [2] | luma run JOBDIR [--dry]".into()),
    };
    let j = load(Path::new(dir)).unwrap_or_else(|e| end(2, e));
    let was = judge(&j.want, &|a| j.snap.find(a, 1).map(|(b, i)| j.snap.bufs[b].words[i]));
    println!("before the kick {} of {} results are in memory already", was.0, was.1);
    let t: Box<dyn Transport> = if dry { Box::new(smelt_kmd::Recorder::new(false)) } else {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        { smelt_kmd::transport::Ioctl::open().map(|t| Box::new(t) as Box<dyn Transport>).unwrap_or_else(|e| end(3, format!("open: errno {e}"))) }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        end(2, "only --dry works here".into())
    };
    let dev = Device::connect(t).unwrap_or_else(|e| end(3, e.to_string()));
    match send(&dev, &j, if dry { (u64::MAX, u64::MAX) } else { (5_000, 20_000) }) {
        Ok(End::Hang(e, late)) => {
            if let Some((good, all, wrong)) = late {
                for w in &wrong { println!("WRONG {w}") }
                println!("late, but it ended: {good} of {all} results right");
            }
            println!("RESULT HANG: {e}");
            std::process::exit(4)
        }
        Ok(End::Done { kick_us, done_us, good, all, wrong }) => {
            println!("submit 1 of 1: kick_us={kick_us} done_us={done_us}");
            for w in &wrong { println!("WRONG {w}") }
            println!("RESULT {} {good} of {all} results right{}", if good == all { "PASS" } else { "FAIL" }, if dry { " (dry: nothing ran)" } else { "" });
            if let Err(e) = dev.close() { end(3, e.to_string()) }
            std::process::exit(if good == all || dry { 0 } else { 5 })
        }
        Err(e) => end(3, e.to_string()),
    }
}
