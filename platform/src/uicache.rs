//! The vendor's compiles of iOS's UI pipelines, kept on disk between runs (`SMELT_UI_CACHE=dir`): a pipeline seen in an earlier run needs no
//! scratch draw. The files hold vendor code: they stay on the phone, never in git.
//!
//! **What names a compile.** All of it is in the file and compared in full; the file's name is only its hash.
//! - The pipeline: the whole of `RecPipeline` as it prints (`Debug` is derived, so a field added later is in it): library hash, function names
//!   and constants, colour formats, blending, write masks, vertex layout with its steps, sample count, depth and stencil formats, and
//!   metal2vulkan's push block. One without a library hash is not kept.
//! - The translator (`build.rs`), and the variables it reads (`M2V_*`, `REIMS_*`).
//! - The vendor's driver: its libraries as this process has them loaded, by their bytes, and the vendor image's fingerprint.
//!
//! Not in it, because `RecPipeline` does not say: alpha to coverage and to one, rasterization off, the input topology, vertex amplification,
//! linked functions, Apple's private render state, tessellation. Two pipelines that differ in one of those alone are one to `uilive` already.
//!
//! **What belongs to the process, and what becomes of it.**
//! - Program and data addresses: kept as they were. They only tie the words of one compile together; `manydraws::Programs` gives each block a
//!   place of ours, also where another compile has the same address ([`crate::manydraws`]).
//! - The sampler arrays: not kept. A shader's own sampler is an element of them whose number differs by boot; its three entries describe the
//!   sampler alone. Those are kept, and get an element of [`OWN`], the same for the same sampler, so that compiles of two boots can share a pass.
//! - The scratch draw's buffers, textures and samplers: not kept, nothing of ours reads them.
//! - The driver's constants (`manydraws::needs`) and the zero range's address: kept. A pass whose compiles disagree on a constant is refused
//!   (`uipass::build`).
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use reims_vgpu_vulkan::offload::RecPipeline;
use sha2::{Digest, Sha256};
use smelt_cmd::snap::Buf;

use crate::manydraws::{self, Compiled, Programs};
use crate::pushbind::{Kind, Push};
use crate::uipass::{ARENA, NO_SAMPLER, Pipes};
use crate::vcown::{Link, Range, SAMPLER_ARRAYS, VendorFound};

type Grab = Box<dyn FnMut(&Arc<RecPipeline>) -> Result<VendorFound, String> + Send>;

macro_rules! say { ($($t:tt)*) => { eprintln!("smelt-hybrid: ui-cache: {}", format_args!($($t)*)) } }

/// Start of a file, with the version of what follows. One more for a change in what `vcown` finds or in what is kept.
const MAGIC: &[u8; 8] = b"SMELTUI1";
const END: &str = ".smeltui";
/// The most bytes of one file, and of all; past it the oldest go.
const FILE_MOST: u64 = 1 << 20;
const ALL_MOST: u64 = 64 << 20;
/// Elements for the samplers of kept compiles: above those a pass numbers itself, below those metal2vulkan gives out (0xf00 and up).
const OWN: std::ops::Range<u32> = 0x800..0xe00;

/// A shader's own sampler: its entry in each of [`SAMPLER_ARRAYS`].
type Entries = [[u32; 4]; 3];

/// The names of the files there are, and what they start from, once the cache is open.
static KNOWN: Mutex<Option<(String, BTreeSet<String>)>> = Mutex::new(None);

/// Whether an earlier run left a file for `p`: then it needs no scratch draw, if the file is good. None: the cache is off, or not open yet.
/// Not for a thread of iOS's: it prints and hashes the whole pipeline.
pub fn has(p: &RecPipeline) -> Option<bool> {
    let known = KNOWN.lock().unwrap_or_else(|p| p.into_inner());
    known.as_ref().map(|(by, files)| key(p).is_some_and(|k| files.contains(&file_of(by, &k))))
}

/// `grab` with the compiles of earlier runs before it, where `SMELT_UI_CACHE` names a folder. `SMELT_UI_CACHE_CHECK=1`: every kept compile
/// used is also made anew and compared.
pub fn before(grab: Grab) -> Grab {
    let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let Some(dir) = var("SMELT_UI_CACHE") else { return grab };
    let check = var("SMELT_UI_CACHE_CHECK").as_deref() == Some("1");
    with(grab, check, move || made_by().and_then(|by| Cache::open(Path::new(&dir), by)))
}

/// `open` is called for the first pipeline, not at the start: the driver's libraries are loaded by then.
fn with(mut grab: Grab, check: bool, open: impl Fn() -> Result<Cache, String> + Send + 'static) -> Grab {
    let mut cache: Option<Option<Cache>> = None;
    Box::new(move |p| {
        let cache = cache.get_or_insert_with(|| match open() {
            Ok(c) => {
                *KNOWN.lock().unwrap_or_else(|p| p.into_inner()) = Some((c.made_by.clone(), c.files.keys().cloned().collect()));
                Some(c)
            }
            Err(e) => {
                say!("off: {e}");
                None
            }
        });
        let Some(c) = cache else { return grab(p) };
        let name = name_of(p);
        if let Some(kept) = c.get(p) {
            say!("{name}: kept from an earlier run");
            if check {
                match grab(p) {
                    Ok(new) => match differs(&kept, &new, &crate::bridge::push(p.push.as_ref().unwrap())) {
                        None => say!("check {name}: as compiled now"),
                        Some(why) => {
                            say!("check {name}: DIFFERENT from what is compiled now: {why}; its file goes, and none is written for it in this run");
                            c.forget(p);
                            return Ok(new);
                        }
                    },
                    Err(e) => say!("check {name}: not made ({e})"),
                }
            }
            return Ok(kept);
        }
        let new = grab(p)?;
        match c.put(p, &new) {
            Ok(bytes) => say!("{name}: kept, {} KiB ({} files, {} KiB in all)", bytes >> 10, c.files.len(), c.bytes() >> 10),
            Err(e) => say!("{name}: not kept: {e}"),
        }
        Ok(new)
    })
}

fn name_of(p: &RecPipeline) -> String {
    format!("{}+{} {:?}", p.vertex.name, p.fragment.as_ref().map_or("", |f| f.name.as_str()), p.colors)
}

/// What names `p`'s compile, but for the driver and the translator. None: not everything it depends on is known.
fn key(p: &RecPipeline) -> Option<String> {
    let known = p.vertex.library_hash.is_some() && p.fragment.as_ref().is_none_or(|f| f.library_hash.is_some()) && p.push.is_some();
    // Without a texture of two planes a pipeline has the name it had before the hook knew of them, so its file stays good.
    known.then(|| format!("{p:?}").replace(", planes: []", ""))
}

fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The translator and the driver of this process.
fn made_by() -> Result<String, String> {
    let mut s = format!("translator {}\n", env!("SMELT_TRANSLATOR"));
    let mut vars: Vec<_> = std::env::vars().filter(|(k, _)| k.starts_with("M2V_") || k.starts_with("REIMS_")).collect();
    vars.sort();
    for v in vars {
        s += &format!("{v:?}\n");
    }
    let libs = vendor_libraries();
    let (ours, others): (Vec<_>, Vec<_>) = libs.iter().partition(|l| is_driver(l));
    let others: Vec<_> = others.iter().filter(|l| !l.starts_with("/apex/")).collect();
    say!("the driver's libraries: {ours:?}; other vendor ones: {others:?}");
    let image = property("ro.vendor.build.fingerprint");
    if !ours.iter().any(|l| l.contains("srv_um")) || image.is_empty() {
        return Err(format!("nothing names the driver: image {image:?}, libraries {libs:?}"));
    }
    if !ours.iter().any(|l| l.contains("vulkan")) {
        say!("no Vulkan driver among them: the vendor image's fingerprint alone stands for it");
    }
    for l in ours {
        s += &format!("{l} {}\n", hex(Sha256::digest(std::fs::read(l).map_err(|e| format!("{l}: {e}"))?)));
    }
    s += &format!("{image:?}\n");
    Ok(s)
}

/// Libraries of the GPU driver, by name: the Vulkan driver, the services layer, the compiler.
fn is_driver(path: &str) -> bool {
    let n = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    ["vulkan", "srv_um", "pvr", "powervr", "usc", "glslcompiler", "rogue", "volcanic"].iter().any(|k| n.contains(k))
}

#[cfg(target_os = "android")]
fn vendor_libraries() -> Vec<String> {
    use std::ffi::{CStr, c_char, c_int, c_void};
    #[repr(C)]
    struct Info { addr: usize, name: *const c_char }
    unsafe extern "C" {
        fn dl_iterate_phdr(cb: unsafe extern "C" fn(*const Info, usize, *mut c_void) -> c_int, d: *mut c_void) -> c_int;
    }
    unsafe extern "C" fn each(i: *const Info, _: usize, d: *mut c_void) -> c_int {
        // SAFETY: `d` is the set below; the linker gives a name that lives as long as the call.
        let (i, set) = unsafe { (&*i, &mut *(d as *mut BTreeSet<String>)) };
        if !i.name.is_null() {
            let n = unsafe { CStr::from_ptr(i.name) }.to_string_lossy().into_owned();
            if ["/vendor/", "/apex/", "/odm/"].iter().any(|d| n.starts_with(d)) {
                set.insert(n);
            }
        }
        0
    }
    let mut set = BTreeSet::<String>::new();
    // SAFETY: `each` only reads what it is given and writes to `set`.
    unsafe { dl_iterate_phdr(each, &mut set as *mut _ as *mut c_void) };
    set.into_iter().collect()
}
#[cfg(not(target_os = "android"))]
fn vendor_libraries() -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "android")]
fn property(name: &str) -> String {
    use std::ffi::{CString, c_char, c_int};
    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }
    // PROP_VALUE_MAX is 92.
    let (mut b, name) = ([0u8; 128], CString::new(name).unwrap());
    // SAFETY: the name ends in a zero, the buffer is longer than any value.
    let n = unsafe { __system_property_get(name.as_ptr(), b.as_mut_ptr().cast()) };
    String::from_utf8_lossy(&b[..n.clamp(0, 127) as usize]).into_owned()
}
#[cfg(not(target_os = "android"))]
fn property(_: &str) -> String {
    String::new()
}

fn file_of(made_by: &str, key: &str) -> String {
    let mut h = Sha256::new();
    h.update((made_by.len() as u64).to_le_bytes());
    h.update(made_by);
    h.update(key);
    hex(h.finalize()) + END
}

/// The folder, for one driver and one translator.
pub struct Cache {
    dir: PathBuf,
    made_by: String,
    /// Our files there: when each was written, and its length.
    files: BTreeMap<String, (std::time::SystemTime, u64)>,
    most: u64,
    /// The elements given to samplers so far.
    own: HashMap<Entries, u32>,
    /// Files of pipelines that were compiled otherwise than what was kept: their key lacks something.
    not: BTreeSet<String>,
}

impl Cache {
    pub fn open(dir: &Path, made_by: String) -> Result<Cache, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut files = BTreeMap::new();
        for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") && name.contains(END) {
                // A write that did not end.
                let _ = std::fs::remove_file(e.path());
            } else if let (true, Ok(m)) = (name.ends_with(END), e.metadata()) {
                files.insert(name, (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
            }
        }
        let c = Cache { dir: dir.to_owned(), made_by, files, most: ALL_MOST, own: HashMap::new(), not: BTreeSet::new() };
        say!("{}: {} files, {} KiB; this driver and translator are {}", dir.display(), c.files.len(), c.bytes() >> 10, &hex(Sha256::digest(&c.made_by))[..12]);
        Ok(c)
    }

    fn bytes(&self) -> u64 {
        self.files.values().map(|f| f.1).sum()
    }

    fn file(&self, key: &str) -> String {
        file_of(&self.made_by, key)
    }

    /// `p`'s compile of an earlier run. A file that is not as it was written, or whose compile does not make `p`'s pipeline, is as none.
    pub fn get(&mut self, p: &RecPipeline) -> Option<VendorFound> {
        let key = key(p)?;
        let file = self.file(&key);
        self.files.get(&file)?;
        let got = self.read(&file, &key).and_then(|mut k| {
            let push = crate::bridge::push(p.push.as_ref().unwrap());
            k.number(&mut self.own)?;
            Pipes::default().add(&k.found, push).map(|_| k.found)
        });
        got.map_err(|e| say!("ignored {file}: {e}")).ok()
    }

    fn read(&self, file: &str, key: &str) -> Result<Kept, String> {
        let b = std::fs::read(self.dir.join(file)).map_err(|e| e.to_string())?;
        let rest = b.strip_prefix(MAGIC).ok_or("another version, or not one of ours")?;
        let (body, sum) = rest.split_last_chunk::<32>().ok_or("cut short")?;
        if Sha256::digest(body)[..] != sum[..] {
            return Err("cut short or changed".into());
        }
        let mut r = Reader(body);
        if r.text()? != self.made_by {
            return Err("made by another driver or translator".into());
        }
        if r.text()? != key {
            return Err("another pipeline's".into());
        }
        let k = r.kept()?;
        if !r.0.is_empty() {
            return Err(format!("{} bytes left over", r.0.len()));
        }
        Ok(k)
    }

    fn forget(&mut self, p: &RecPipeline) {
        let Some(file) = key(p).map(|k| self.file(&k)) else { return };
        let _ = std::fs::remove_file(self.dir.join(&file));
        self.files.remove(&file);
        self.not.insert(file);
    }

    /// Keeps `p`'s compile `f`, where it is one that `uipass` takes; the length of its file.
    pub fn put(&mut self, p: &RecPipeline, f: &VendorFound) -> Result<u64, String> {
        let key = key(p).ok_or("its libraries' hashes or its push block are not known")?;
        if self.not.contains(&self.file(&key)) {
            return Err("it was compiled otherwise before".into());
        }
        let push = crate::bridge::push(p.push.as_ref().unwrap());
        let kept = keep(f, &push)?;
        let mut w = Vec::new();
        w.text(&self.made_by);
        w.text(&key);
        w.kept(&kept);
        let sum = Sha256::digest(&w);
        let b = [&MAGIC[..], &w, &sum[..]].concat();
        let len = b.len() as u64;
        if len > FILE_MOST {
            return Err(format!("{len} bytes"));
        }
        // Past the bound the oldest go, whoever's.
        while self.bytes() + len > self.most {
            let Some(old) = self.files.iter().min_by_key(|(_, f)| f.0).map(|(n, _)| n.clone()) else { break };
            std::fs::remove_file(self.dir.join(&old)).map_err(|e| format!("{old}: {e}"))?;
            self.files.remove(&old);
        }
        let file = self.file(&key);
        let part = self.dir.join(format!("{file}.part"));
        let write = || {
            use std::io::Write;
            let mut o = std::fs::File::create(&part)?;
            o.write_all(&b)?;
            o.sync_all()?;
            std::fs::rename(&part, self.dir.join(&file))
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("{}: {e}", part.display())
        })?;
        self.files.insert(file, (std::time::SystemTime::now(), len));
        Ok(len)
    }
}

/// A compile without its process: `found` has no sampler arrays, and `own` says where in the push block (word) which sampler of the shader's own
/// is named.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    found: VendorFound,
    own: Vec<(u32, Entries)>,
}

/// Sampler arrays that hold `own` and nothing else.
fn arrays(own: &[(u32, Entries)]) -> Vec<Buf> {
    let n = own.iter().map(|o| o.0 as usize + 1).max().unwrap_or(1);
    (0..3).map(|a| {
        let mut words = [NO_SAMPLER[0], NO_SAMPLER[1], 0, 0].repeat(n);
        for (i, e) in own {
            words[4 * *i as usize..][..4].copy_from_slice(&e[a]);
        }
        Buf { va: SAMPLER_ARRAYS[a], flags: 0x333, words }
    }).collect()
}

/// Of `f` what `uipass::Pipes::add` reads. Whether that makes the same pipeline is tried here.
fn keep(f: &VendorFound, push: &Push) -> Result<Kept, String> {
    if f.colour0.is_none() {
        return Err("where colour 0 lies in the tile is not in it".into());
    }
    let placed = |f: &VendorFound| -> Result<_, String> {
        let mut pr = Programs::new(ARENA);
        let c = pr.add(f)?;
        Ok((c, pr.blocks))
    };
    let (whole, blocks) = placed(f)?;
    let needs = manydraws::needs(&whole.pipeline);
    let mut own = Vec::new();
    for d in push.fields.iter().filter(|d| d.kind == Kind::ConstexprSampler) {
        let at = d.offset / 4;
        let element = *whole.push.get(at as usize).ok_or("its push block is short")? as usize;
        let mut e = Entries::default();
        for (a, e) in e.iter_mut().enumerate() {
            let b = f.samplers.iter().find(|b| b.va == SAMPLER_ARRAYS[a]).ok_or("the sampler arrays are not in it")?;
            e.copy_from_slice(b.words.get(4 * element..4 * element + 4).ok_or("a sampler past the arrays")?);
        }
        if e[0][..2] == NO_SAMPLER {
            return Err(format!("no sampler at element {element:#x}"));
        }
        own.push((at, e));
    }
    // Of the buffers the pages with the push block, the literals and the state, and the driver's constants.
    let state = f.state_block & !0xfff;
    let pages: BTreeSet<u64> = (state..f.state_block + 0x400).step_by(0x1000).chain(needs.iter().flat_map(|&(a, n)| [a, a + n as u64 - 1])).map(|a| a & !0xfff).collect();
    let bufs = pages.iter().filter_map(|&va| {
        let b = f.bufs.iter().find(|b| b.va <= va && va + 0x1000 <= b.va + 4 * b.words.len() as u64)?;
        let at = ((va - b.va) / 4) as usize;
        Some(Buf { va, flags: b.flags, words: b.words[at..at + 0x400].to_vec() })
    }).collect();
    let found = VendorFound {
        zeros: Vec::new(),
        bufs,
        pages: f.pages.iter().filter(|p| f.draw.iter().any(|(r, _)| r.start < p.va + 4 * p.words.len() as u64 && p.va < r.end)).cloned().collect(),
        samplers: Vec::new(),
        ..f.clone()
    };
    let (small, same) = placed(&found)?;
    if small != whole || same != blocks || constants(&found, &small) != constants(f, &whole) {
        return Err("what would be kept makes another pipeline".into());
    }
    Pipes::default().add(f, push.clone())?;
    Ok(Kept { found, own })
}

/// The driver's constants a pipeline loads, as `f` has them.
fn constants(f: &VendorFound, c: &Compiled) -> Vec<(u64, Option<Vec<u32>>)> {
    manydraws::needs(&c.pipeline).into_iter().map(|(a, n)| {
        let b = f.bufs.iter().find(|b| b.va <= a && a + n as u64 <= b.va + 4 * b.words.len() as u64);
        (a, b.map(|b| b.words[((a - b.va) / 4) as usize..][..n as usize / 4].to_vec()))
    }).collect()
}

impl VendorFound {
    /// Word `at` of the scratch draw's push block, which starts the state block's buffer page (`manydraws` checks it).
    fn set_push(&mut self, at: u32, x: u32) -> Result<(), String> {
        let a = (self.state_block & !0xfff) + 4 * at as u64;
        let b = self.bufs.iter_mut().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64).ok_or("its push block is not in it")?;
        b.words[((a - b.va) / 4) as usize] = x;
        Ok(())
    }
}

/// How two compiles of one pipeline differ, past the places they lie in; None: they run the same programs with the same state.
fn differs(a: &VendorFound, b: &VendorFound, push: &Push) -> Option<String> {
    let look = |f: &VendorFound| -> Result<_, String> {
        let mut pr = Programs::new(ARENA);
        let c = pr.add(f)?;
        let mut p = c.pipeline.clone();
        // Where its programs and the guest's buffers lie (`multi::Pipeline`).
        (p.shared[0], p.vertex[2], p.state.ed) = (0, 0, p.state.ed & !0xfff);
        for u in [&mut p.shared_usc, &mut p.frag_usc].into_iter().flatten() {
            u[0] = 0;
        }
        let n = p.vertex_data.len();
        p.vertex_data[n - 2] = 0;
        for (i, _) in p.fetch.written() {
            p.vertex_data[i] = 0;
        }
        let mut usc: Vec<_> = pr.blocks.iter().filter(|(a, _)| a >> 32 == 0xe0).map(|(_, w)| w.clone()).collect();
        usc.sort();
        let own: Vec<_> = push.fields.iter().filter(|d| d.kind == Kind::ConstexprSampler).map(|d| {
            let e = c.push.get(d.offset as usize / 4).copied().unwrap_or(0) as usize;
            f.samplers.iter().map(|s| s.words.get(4 * e..4 * e + 4).map(|w| w.to_vec())).collect::<Vec<_>>()
        }).collect();
        Ok((usc, p, constants(f, &c), own, f.colour0))
    };
    let (x, y) = match (look(a), look(b)) {
        (Ok(x), Ok(y)) => (x, y),
        (x, y) => return Some(format!("{:?} {:?}", x.err(), y.err())),
    };
    let parts = [("the programs", x.0 == y.0), ("the state", x.1 == y.1), ("the driver's constants", x.2 == y.2), ("the shader's own samplers", x.3 == y.3), ("colour 0's place", x.4 == y.4)];
    let not: Vec<_> = parts.iter().filter(|p| !p.1).map(|p| p.0).collect();
    (!not.is_empty()).then(|| not.join(", "))
}

/// Little-endian, lengths first.
trait Write {
    fn u32(&mut self, x: u32);
    fn u64(&mut self, x: u64);
    fn words(&mut self, w: &[u32]);
    fn text(&mut self, t: &str);
    fn bufs(&mut self, b: &[Buf]);
    fn ranges(&mut self, r: &[(Range, Vec<u32>)]);
    fn kept(&mut self, k: &Kept);
}
impl Write for Vec<u8> {
    fn u32(&mut self, x: u32) {
        self.extend(x.to_le_bytes());
    }
    fn u64(&mut self, x: u64) {
        self.extend(x.to_le_bytes());
    }
    fn words(&mut self, w: &[u32]) {
        self.u32(w.len() as u32);
        w.iter().for_each(|&x| self.u32(x));
    }
    fn text(&mut self, t: &str) {
        self.u32(t.len() as u32);
        self.extend(t.as_bytes());
    }
    fn bufs(&mut self, b: &[Buf]) {
        self.u32(b.len() as u32);
        for b in b {
            self.u64(b.va);
            self.u64(b.flags);
            self.words(&b.words);
        }
    }
    fn ranges(&mut self, r: &[(Range, Vec<u32>)]) {
        self.u32(r.len() as u32);
        for (r, w) in r {
            self.u64(r.start);
            self.u64(r.end);
            self.text(&r.why);
            self.words(w);
        }
    }
    fn kept(&mut self, k: &Kept) {
        // Every field by name: a new one of `VendorFound` does not compile until it is dealt with here.
        let VendorFound { draw, links, zeros, pds_data, pds_page, shared, vdm, state_block, bg_src, ta_record, ta_targets, out_word, bufs, pages, vertex, fragment,
            tex_state_va, samplers, colour0 } = &k.found;
        debug_assert!(zeros.is_empty() && samplers.is_empty());
        self.ranges(draw);
        self.u32(links.len() as u32);
        for l in links {
            [l.start, l.end, l.ptr, l.shift as u64, l.mask as u64].iter().for_each(|&x| self.u64(x));
        }
        self.ranges(pds_data);
        self.words(pds_page);
        self.u64(shared.0);
        self.u64(shared.1 as u64);
        self.words(vdm);
        [*state_block, bg_src[0], bg_src[1]].iter().for_each(|&x| self.u64(x));
        self.words(ta_record);
        self.words(&ta_targets[0]);
        self.words(&ta_targets[1]);
        self.u32(*out_word);
        self.bufs(bufs);
        self.bufs(pages);
        for (a, w) in [vertex, fragment] {
            self.u64(*a);
            self.words(w);
        }
        self.u64(tex_state_va.unwrap_or(0));
        self.u32(colour0.map_or(u32::MAX, |c| c));
        self.u32(k.own.len() as u32);
        for (at, e) in &k.own {
            self.u32(*at);
            e.iter().flatten().for_each(|&x| self.u32(x));
        }
    }
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (a, rest) = self.0.split_first_chunk::<N>().ok_or("cut short")?;
        self.0 = rest;
        Ok(*a)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    /// A count of things of at least `each` bytes.
    fn count(&mut self, each: usize) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > self.0.len() / each { Err(format!("a count of {n}")) } else { Ok(n) }
    }
    fn words(&mut self) -> Result<Vec<u32>, String> {
        (0..self.count(4)?).map(|_| self.u32()).collect()
    }
    fn text(&mut self) -> Result<String, String> {
        let n = self.count(1)?;
        let (a, rest) = self.0.split_at(n);
        self.0 = rest;
        String::from_utf8(a.to_vec()).map_err(|e| e.to_string())
    }
    fn bufs(&mut self) -> Result<Vec<Buf>, String> {
        (0..self.count(20)?).map(|_| Ok(Buf { va: self.u64()?, flags: self.u64()?, words: self.words()? })).collect()
    }
    fn ranges(&mut self) -> Result<Vec<(Range, Vec<u32>)>, String> {
        (0..self.count(24)?).map(|_| Ok((Range { start: self.u64()?, end: self.u64()?, why: self.text()? }, self.words()?))).collect()
    }
    fn kept(&mut self) -> Result<Kept, String> {
        let fixed = |w: Vec<u32>| <[u32; 4]>::try_from(w).map_err(|_| "a record of another length".to_string());
        let found = VendorFound {
            draw: self.ranges()?,
            links: (0..self.count(40)?).map(|_| Ok(Link { start: self.u64()?, end: self.u64()?, ptr: self.u64()?, shift: self.u64()? as u32, mask: self.u64()? as u32 }))
                .collect::<Result<_, String>>()?,
            zeros: Vec::new(),
            pds_data: self.ranges()?,
            pds_page: self.words()?,
            shared: (self.u64()?, self.u64()? as usize),
            vdm: self.words()?,
            state_block: self.u64()?,
            bg_src: [self.u64()?, self.u64()?],
            ta_record: fixed(self.words()?)?,
            ta_targets: [self.words()?, self.words()?],
            out_word: self.u32()?,
            bufs: self.bufs()?,
            pages: self.bufs()?,
            vertex: (self.u64()?, self.words()?),
            fragment: (self.u64()?, self.words()?),
            tex_state_va: Some(self.u64()?).filter(|&a| a != 0),
            samplers: Vec::new(),
            colour0: Some(self.u32()?).filter(|&c| c != u32::MAX),
        };
        let own = (0..self.count(52)?).map(|_| {
            let at = self.u32()?;
            let mut e = Entries::default();
            for x in e.iter_mut().flatten() {
                *x = self.u32()?;
            }
            Ok((at, e))
        }).collect::<Result<_, String>>()?;
        Ok(Kept { found, own })
    }
}

/// Of every file in `dir`, whoever made it: the pipeline as it prints, the vendor's fragment program and where colour 0 lies.
#[cfg(test)]
pub(crate) fn kept_files(dir: &Path) -> Vec<(String, Vec<u32>, Option<u32>)> {
    kept_compiles(dir).into_iter().map(|(key, f)| (key, f.fragment.1, f.colour0)).collect()
}

impl Kept {
    /// The shader's own samplers get their elements: the same for the same sampler, `own` having those given so far.
    fn number(&mut self, given: &mut HashMap<Entries, u32>) -> Result<(), String> {
        let mut own = Vec::new();
        for (at, e) in &self.own {
            let next = OWN.start + given.len() as u32;
            let element = *given.entry(*e).or_insert(next);
            if element >= OWN.end {
                return Err("no element left for its sampler".into());
            }
            self.found.set_push(*at, element)?;
            own.push((element, *e));
        }
        self.found.samplers = arrays(&own);
        Ok(())
    }
}

/// The whole compiles, as [`Cache::get`] gives them.
#[cfg(test)]
pub(crate) fn kept_compiles(dir: &Path) -> Vec<(String, VendorFound)> {
    let mut names: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(END)).collect();
    names.sort();
    let mut given = HashMap::new();
    names.iter().map(|p| {
        let b = std::fs::read(p).unwrap();
        let (body, sum) = b.strip_prefix(MAGIC).unwrap().split_last_chunk::<32>().unwrap();
        assert_eq!(Sha256::digest(body)[..], sum[..], "{}", p.display());
        let mut r = Reader(body);
        let (_, key) = (r.text().unwrap(), r.text().unwrap());
        let mut k = r.kept().unwrap();
        k.number(&mut given).unwrap();
        (key, k.found)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pushbind::{self, Binding, Stage};
    use reims_vgpu_vulkan::offload::{PushFieldAt, PushFields, PushValue, RecFn};
    use smelt_cmd::snap::Snapshot;

    /// A folder of this test's own, gone at its end.
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let d = std::env::temp_dir().join(format!("smelt-uicache-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            Folder(d)
        }
        fn open(&self) -> Cache {
            Cache::open(&self.0, "driver 1, translator 1".into()).unwrap()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fields(p: &Push) -> PushFields {
        let value = |k| match k {
            Kind::Buffer { slot, mask } => PushValue::Buffer { slot, mask },
            Kind::Bounds { slot } => PushValue::Bounds { slot },
            Kind::Texture { slot } => PushValue::Texture { slot },
            Kind::Sampler { slot } => PushValue::Sampler { slot },
            Kind::ZeroAddress => PushValue::ZeroAddress,
            Kind::ConstexprSampler => PushValue::ConstexprSampler,
            Kind::FetchedColor { color } => PushValue::FetchedColor { color },
            Kind::Other(n) => PushValue::Other(n),
        };
        PushFields { len: p.len, ranges: p.ranges, blocks: [None; 2], bindings: p.bindings.iter().map(|b| (b.binding, b.slot, b.stride)).collect(),
            fields: p.fields.iter().map(|f| PushFieldAt { stage: (f.stage == Stage::Fragment) as usize, offset: f.offset, in_block: false, value: value(f.kind) }).collect() }
    }

    fn function(name: &str, k: u8) -> Arc<RecFn> {
        Arc::new(RecFn { library_hash: Some([k; 32]), name: name.into(), constants: vec![(0, 53, vec![1])] })
    }

    /// A pipeline without two planes keeps the name it had before the hook had a field for them, and its other lowering has one of its own.
    #[cfg(feature = "planes")]
    #[test]
    fn two_planes_name_another_compile() {
        let plain = pipeline("rects", 1, &Push::default());
        let name = key(&plain).unwrap();
        assert!(!name.contains("planes") && name.ends_with(" }"), "{name}");
        let of = |planes: Vec<(u32, u32)>| key(&RecPipeline { planes, ..plain.clone() }).unwrap();
        assert!(of(vec![(1, 0)]) != name && of(vec![(1, 0)]) != of(vec![(1, 1)]) && of(vec![(1, 0)]).contains("planes: [(1, 0)]"));
        assert_eq!(of(vec![]), name);
    }

    fn pipeline(name: &str, k: u8, push: &Push) -> RecPipeline {
        RecPipeline { vertex: function(name, k), fragment: Some(function("pixels", k)), colors: vec![(0, 80), (1, 115)], blends: vec![(0, [1, 5, 0, 1, 5, 0, 15])],
            vertex_layout: Some((vec![(1, 48)], vec![(0, 31, 0, 1), (1, 29, 16, 1)])), raster_sample_count: 1, depth_pixel_format: 0, stencil_pixel_format: 0,
            write_masks: vec![(0, 15), (1, 15)], steps: vec![(1, 1, 1)], push: Some(fields(push)), ..Default::default() }
    }

    /// The scratch compiles of four boots that have a description: boot, name, compile, push block.
    fn compiles() -> Vec<(String, String, VendorFound, Push)> {
        let Ok(sp) = std::env::var("PVRSP") else { return vec![] };
        let mut v = Vec::new();
        for boot in ["shadow101", "shadow102", "shadow103", "shadow104"] {
            let Ok(dirs) = std::fs::read_dir(PathBuf::from(&sp).join("hybrid/shadow1/kick").join(boot).join("smelt-grab")) else { continue };
            let mut dirs: Vec<_> = dirs.flatten().map(|e| e.path()).filter(|d| d.join("tri_va.bin").exists()).collect();
            dirs.sort();
            for d in dirs {
                let name = d.file_name().unwrap().to_string_lossy().into_owned();
                let mut f = crate::vcown::find_programs(&Snapshot::load_tri(&d).unwrap()).unwrap();
                f.colour0 = f.colour0.or(Some(if name.contains("displayPresent") { 0 } else { 2 }));
                let Some(mut push) = pushbind::grabs::describe(&Programs::new(ARENA).add(&f).unwrap()) else { continue };
                if !name.contains("displayPresent") {
                    push.bindings = vec![Binding { binding: 0, slot: 1, stride: Some(48) }];
                }
                v.push((boot.to_owned(), name, f, push));
            }
        }
        v
    }

    /// Kept by one run, used by the next: the same programs, state, constants and samplers; the shader's own samplers at elements that no two share.
    #[test]
    fn a_kept_compile_is_the_compile() {
        let all = compiles();
        if all.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let d = Folder::new("kept");
        let mut first = d.open();
        let ps: Vec<_> = all.iter().enumerate().map(|(i, (_, n, _, push))| pipeline(n, i as u8, push)).collect();
        let mut longest = 0;
        for (p, (boot, n, f, _)) in ps.iter().zip(&all) {
            assert!(first.get(p).is_none());
            longest = longest.max(first.put(p, f).unwrap_or_else(|e| panic!("{boot} {n}: {e}")));
        }
        let mut next = d.open();
        // One session of all of them, the compiles of four boots side by side.
        let mut pipes = Pipes::default();
        let (mut own, mut theirs) = (HashMap::<u32, Entries>::new(), BTreeSet::new());
        for (p, (boot, n, f, push)) in ps.iter().zip(&all) {
            let k = next.get(p).unwrap_or_else(|| panic!("{boot} {n}"));
            assert_eq!(differs(f, &k, push), None, "{boot} {n}");
            let made = pipes.add(&k, push.clone()).unwrap();
            let was = Pipes::default().add(f, push.clone()).unwrap();
            assert_eq!(made.colour0, was.colour0);
            let places: BTreeSet<usize> = push.fields.iter().filter(|d| d.kind == Kind::ConstexprSampler).map(|d| d.offset as usize / 4).collect();
            for i in 0..was.compiled.push.len() {
                if !places.contains(&i) {
                    assert_eq!(made.compiled.push[i], was.compiled.push[i], "{boot} {n}: push word {i}");
                    continue;
                }
                let e = made.compiled.push[i];
                assert!(OWN.contains(&e));
                theirs.insert(was.compiled.push[i]);
                let entries: Entries = std::array::from_fn(|a| k.samplers[a].words[4 * e as usize..][..4].try_into().unwrap());
                assert_eq!(*own.entry(e).or_insert(entries), entries, "one element, one sampler");
            }
        }
        // A compile of now and a kept one can share a pass.
        assert!(theirs.iter().all(|e| !OWN.contains(e)), "{theirs:x?}");
        let all_own: BTreeSet<_> = own.values().collect();
        assert_eq!(all_own.len(), own.len(), "one sampler, one element");
        println!("UICACHE {} compiles kept, at most {} KiB; own samplers: elements {theirs:x?} of the processes, {} here", all.len(), longest >> 10, own.len());
    }

    /// What the cache rests on: a pipeline compiled in another boot is compiled the same. Of the recorded compiles those of two boots with the same
    /// programs also have the same constants, samplers and place of colour 0; and none has a word of its process in its programs.
    #[test]
    fn boots_compile_alike() {
        let all = compiles();
        let (mut pairs, mut kinds) = (0, BTreeSet::new());
        for (i, a) in all.iter().enumerate() {
            for b in all[..i].iter().filter(|b| b.0 != a.0 && (&b.2.vertex.1, &b.2.fragment.1, &b.3) == (&a.2.vertex.1, &a.2.fragment.1, &a.3)) {
                let d = differs(&a.2, &b.2, &a.3);
                assert_eq!(d, None, "{} {} and {} {}", a.0, a.1, b.0, b.1);
                pairs += 1;
                kinds.insert(&a.2.fragment.1);
            }
        }
        println!("UICACHE {pairs} pairs of two boots compiled alike, {} pixel programs", kinds.len());
        assert!(all.is_empty() || (pairs >= 3 && kinds.len() >= 3));
    }

    /// Two runs: the first makes each compile and keeps it, the second makes none; with the check it makes each again, and a kept one that is not what
    /// is compiled now is not used.
    #[test]
    fn a_second_run_needs_no_scratch_draw() {
        use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
        let all = compiles();
        let Some((a, b)) = all.iter().find_map(|a| Some((a, all.iter().find(|b| b.3 == a.3 && differs(&a.2, &b.2, &a.3).is_some())?))) else { return println!("SKIP: no recorded grabs under $PVRSP") };
        let d = Folder::new("runs");
        let (p, made) = (Arc::new(pipeline("v", 1, &a.3)), Arc::new(AtomicU32::new(0)));
        let run = |f: &VendorFound, check: bool| {
            let (f, n, dir) = (f.clone(), made.clone(), d.0.clone());
            let grab: Grab = Box::new(move |_| {
                n.fetch_add(1, SeqCst);
                Ok(f.clone())
            });
            with(grab, check, move || Cache::open(&dir, "driver 1, translator 1".into()))
        };
        assert_eq!(run(&a.2, false)(&p).unwrap(), a.2);
        assert_eq!(made.load(SeqCst), 1);
        assert_eq!(differs(&run(&a.2, false)(&p).unwrap(), &a.2, &a.3), None);
        assert_eq!(made.load(SeqCst), 1, "none in the second run");
        assert_eq!(differs(&run(&a.2, true)(&p).unwrap(), &a.2, &a.3), None);
        assert_eq!(made.load(SeqCst), 2, "the check makes it");
        // The driver now compiles it otherwise (`b`): seen, and the new one is taken.
        assert_eq!(run(&b.2, true)(&p).unwrap(), b.2);
        // What the check refused is not there for a run without it.
        let n = made.load(SeqCst);
        assert_eq!((run(&b.2, false)(&p).unwrap() == b.2, made.load(SeqCst)), (true, n + 1));
        // Without a folder that can be made the grabs go on as before.
        let n = made.load(SeqCst);
        let mut off = with(Box::new(|_| Err("a grab".into())), false, || Err("no folder".into()));
        assert_eq!((off(&p).unwrap_err(), made.load(SeqCst)), ("a grab".into(), n));
    }

    fn small() -> Option<(VendorFound, Push)> {
        compiles().into_iter().find(|c| c.3.fields.iter().any(|f| f.kind == Kind::ConstexprSampler)).map(|c| (c.2, c.3))
    }

    /// Two pipelines that differ in one thing are two files, and neither gives the other's.
    #[test]
    fn one_difference_is_another_entry() {
        let Some((f, push)) = small() else { return println!("SKIP: no recorded grabs under $PVRSP") };
        let d = Folder::new("key");
        let mut c = d.open();
        let base = pipeline("v", 1, &push);
        c.put(&base, &f).unwrap();
        type Change = fn(&mut RecPipeline);
        fn f_of(p: &mut RecPipeline) -> &mut RecFn { Arc::make_mut(p.fragment.as_mut().unwrap()) }
        fn v_of(p: &mut RecPipeline) -> &mut RecFn { Arc::make_mut(&mut p.vertex) }
        fn push_of(p: &mut RecPipeline) -> &mut PushFields { p.push.as_mut().unwrap() }
        let changes: Vec<(&str, Change)> = vec![
            ("vertex library", |p| v_of(p).library_hash.as_mut().unwrap()[31] ^= 1), ("pixel library", |p| f_of(p).library_hash.as_mut().unwrap()[0] ^= 1),
            ("vertex function", |p| v_of(p).name.push('x')), ("pixel function", |p| f_of(p).name.push('x')), ("no pixel function", |p| p.fragment = None),
            ("a constant's value", |p| f_of(p).constants[0].2[0] = 0), ("its type", |p| f_of(p).constants[0].1 = 29), ("its index", |p| v_of(p).constants[0].0 = 1),
            ("one constant more", |p| f_of(p).constants.push((1, 53, vec![1]))), ("a colour format", |p| p.colors[0].1 = 70), ("a colour more", |p| p.colors.push((2, 55))),
            ("a colour's index", |p| p.colors[1].0 = 2), ("blend factor", |p| p.blends[0].1[0] = 4), ("blend operation", |p| p.blends[0].1[2] = 1), ("no blending", |p| p.blends.clear()),
            ("write mask", |p| p.write_masks[1].1 = 0), ("stride", |p| p.vertex_layout.as_mut().unwrap().0[0].1 = 32), ("attribute format", |p| p.vertex_layout.as_mut().unwrap().1[0].1 = 30),
            ("attribute offset", |p| p.vertex_layout.as_mut().unwrap().1[1].2 = 12), ("no vertex layout", |p| p.vertex_layout = None), ("step function", |p| p.steps[0].1 = 2), ("step rate", |p| p.steps[0].2 = 2),
            ("samples", |p| p.raster_sample_count = 4), ("depth format", |p| p.depth_pixel_format = 252), ("stencil format", |p| p.stencil_pixel_format = 253),
            ("push length", |p| push_of(p).len += 4), ("a push field's place", |p| push_of(p).fields[0].offset += 8), ("a push field gone", |p| { push_of(p).fields.pop(); }),
            ("its slot", |p| push_of(p).fields[0].value = PushValue::Texture { slot: 9 }), ("push range", |p| push_of(p).ranges[0] = None), ("a binding", |p| push_of(p).bindings.push((7, 7, Some(16)))), ("a block in memory", |p| push_of(p).blocks[1] = Some((64, 0))),
        ];
        let mut names = BTreeSet::from([c.file(&key(&base).unwrap())]);
        for (what, change) in &changes {
            let mut p = base.clone();
            change(&mut p);
            assert_ne!(p, base, "{what}");
            assert!(names.insert(c.file(&key(&p).unwrap())), "{what}");
            assert!(c.get(&p).is_none(), "{what}");
        }
        assert!(c.get(&base).is_some());
        // Another driver or translator: not even under the same name.
        let mut other = Cache::open(&d.0, "driver 2, translator 1".into()).unwrap();
        assert!(other.get(&base).is_none());
        std::fs::rename(d.0.join(c.file(&key(&base).unwrap())), d.0.join(other.file(&key(&base).unwrap()))).unwrap();
        let mut other = Cache::open(&d.0, "driver 2, translator 1".into()).unwrap();
        assert_eq!(other.read(&other.file(&key(&base).unwrap()), &key(&base).unwrap()).unwrap_err(), "made by another driver or translator");
        assert!(other.get(&base).is_none());
        // Without a library's hash nothing names the function.
        let mut p = base.clone();
        v_of(&mut p).library_hash = None;
        assert!(key(&p).is_none() && c.put(&p, &f).is_err());
        println!("UICACHE {} single differences, as many files", changes.len());
    }

    /// A file cut anywhere or with any byte changed is not used, and the next compile takes its place.
    #[test]
    fn a_spoiled_file_is_ignored() {
        let Some((f, push)) = small() else { return println!("SKIP: no recorded grabs under $PVRSP") };
        let d = Folder::new("spoiled");
        let p = pipeline("v", 1, &push);
        let mut c = d.open();
        c.put(&p, &f).unwrap();
        let file = c.file(&key(&p).unwrap());
        let good = std::fs::read(d.0.join(&file)).unwrap();
        let mut tries = 0;
        let mut bad = |b: &[u8]| {
            std::fs::write(d.0.join(&file), b).unwrap();
            assert!(d.open().read(&file, &key(&p).unwrap()).is_err());
            tries += 1;
        };
        for n in (0..good.len()).step_by(997).chain([7, 8, 9, 39, 40, good.len() - 1]) {
            bad(&good[..n]);
        }
        for n in (0..good.len()).step_by(499) {
            let mut b = good.clone();
            b[n] ^= 0x10;
            bad(&b);
        }
        bad(&[&good[..], &[0]].concat());
        // One whose sum is right but whose lengths are not cannot make us read past it.
        for n in (8..good.len() - 32).step_by(499) {
            let mut body = good[8..good.len() - 32].to_vec();
            body[n - 8] ^= 0x80;
            let _ = Reader(&body[..]).kept();
        }
        assert!(d.open().get(&p).is_none());
        let mut c = d.open();
        c.put(&p, &f).unwrap();
        assert!(d.open().get(&p).is_some());
        // A write that did not end leaves nothing.
        std::fs::write(d.0.join(format!("{file}.part")), &good[..100]).unwrap();
        d.open();
        assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
        println!("UICACHE {tries} spoiled files, none used");
    }

    #[test]
    fn the_folder_is_bounded() {
        let Some((f, push)) = small() else { return println!("SKIP: no recorded grabs under $PVRSP") };
        let d = Folder::new("bound");
        std::fs::create_dir_all(&d.0).unwrap();
        std::fs::write(d.0.join("not-ours.txt"), [0; 100]).unwrap();
        let mut c = d.open();
        let len = c.put(&pipeline("v0", 0, &push), &f).unwrap();
        c.most = 3 * len + 100;
        for k in 1..8 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            c.put(&pipeline(&format!("v{k}"), k, &push), &f).unwrap();
            assert!(c.bytes() <= c.most);
        }
        let left: Vec<bool> = (0..8).map(|k| c.get(&pipeline(&format!("v{k}"), k, &push)).is_some()).collect();
        assert_eq!(left, [false, false, false, false, false, true, true, true], "the oldest went");
        assert!(d.0.join("not-ours.txt").exists());
    }

    #[test]
    fn the_drivers_libraries_by_name() {
        assert!(["/vendor/lib64/libsrv_um.so", "/vendor/lib64/hw/vulkan.powervr.so", "/vendor/lib64/libusc.so"].iter().all(|l| is_driver(l)));
        assert!(!["/vendor/lib64/libdrm.so", "/vendor/lib64/libcutils.so", "/vendor/lib64/libdmabufheap.so"].iter().any(|l| is_driver(l)));
        assert_eq!(env!("SMELT_TRANSLATOR").len(), 64);
    }
}
