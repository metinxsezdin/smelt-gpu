//! Program cache: guest render pipeline -> vendor pipeline handle.
//!
//! The vendor compiler path (2026-12-18, PHONE-RUNS.md "vcomp"): metal2vulkan turns the guest's AIR into SPIR-V,
//! the vendor Vulkan driver compiles that at runtime. Both steps are slow, so they are cached:
//! - in memory: `ProgramKey` -> vendor handle (opaque, from `VendorCompiler`, so hybrid supplies the Vulkan side);
//! - on disk: SPIR-V per key under `dir/<id>.<stage>.spv`, listed in `dir/index.txt` (`<id>\t<stages>\t<summary>`).
//!   A disk hit skips the translation; the vendor compile still runs once per process.
//!
//! The key holds everything that changes the code: library blob hash, function names, function-constant values,
//! vertex layout, colour attachment formats/blend/write masks, depth/stencil formats, sample count.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One function: SHA-256 of its library bytes, entry name, constants as (index, MTLDataType, value bytes), sorted.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FunctionKey {
    pub library: [u8; 32],
    pub name: String,
    pub constants: Vec<(u32, u32, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VertexLayout {
    pub buffer: u32,
    pub stride: u32,
    pub step_function: u32,
    pub step_rate: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VertexAttribute {
    pub location: u32,
    pub format: u32,
    pub offset: u32,
    pub buffer: u32,
}

/// MTLRenderPipelineColorAttachmentDescriptor, raw Metal enum values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorTarget {
    pub index: u32,
    pub pixel_format: u32,
    pub blending: bool,
    /// src rgb, dst rgb, rgb op, src alpha, dst alpha, alpha op
    pub blend: [u32; 6],
    pub write_mask: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProgramKey {
    pub vertex: FunctionKey,
    pub fragment: Option<FunctionKey>,
    pub layouts: Vec<VertexLayout>,
    pub attributes: Vec<VertexAttribute>,
    pub colors: Vec<ColorTarget>,
    pub depth_format: u32,
    pub stencil_format: u32,
    pub sample_count: u32,
}

impl ProgramKey {
    /// Sort the order-free lists so equal pipelines give equal keys.
    pub fn canonical(mut self) -> Self {
        for f in std::iter::once(&mut self.vertex).chain(self.fragment.as_mut()) {
            f.constants.sort();
        }
        self.layouts.sort_by_key(|l| l.buffer);
        self.attributes.sort_by_key(|a| a.location);
        self.colors.sort_by_key(|c| c.index);
        self
    }

    /// Stable byte encoding (the disk id is its SHA-256).
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        let u = |b: &mut Vec<u8>, x: u32| b.extend_from_slice(&x.to_le_bytes());
        let func = |b: &mut Vec<u8>, f: &FunctionKey| {
            b.extend_from_slice(&f.library);
            u(b, f.name.len() as u32);
            b.extend_from_slice(f.name.as_bytes());
            u(b, f.constants.len() as u32);
            for (i, t, v) in &f.constants {
                u(b, *i);
                u(b, *t);
                u(b, v.len() as u32);
                b.extend_from_slice(v);
            }
        };
        b.extend_from_slice(b"PK1");
        func(&mut b, &self.vertex);
        match &self.fragment {
            Some(f) => {
                b.push(1);
                func(&mut b, f)
            }
            None => b.push(0),
        }
        u(&mut b, self.layouts.len() as u32);
        for l in &self.layouts {
            for x in [l.buffer, l.stride, l.step_function, l.step_rate] {
                u(&mut b, x)
            }
        }
        u(&mut b, self.attributes.len() as u32);
        for a in &self.attributes {
            for x in [a.location, a.format, a.offset, a.buffer] {
                u(&mut b, x)
            }
        }
        u(&mut b, self.colors.len() as u32);
        for c in &self.colors {
            for x in [c.index, c.pixel_format, c.blending as u32, c.write_mask] {
                u(&mut b, x)
            }
            for x in c.blend {
                u(&mut b, x)
            }
        }
        for x in [self.depth_format, self.stencil_format, self.sample_count] {
            u(&mut b, x)
        }
        b
    }

    /// Hex SHA-256 of `encode()`: the file stem on disk.
    pub fn id(&self) -> String {
        let h = Sha256::digest(self.encode());
        let mut s = String::with_capacity(64);
        for x in h.iter() {
            let _ = write!(s, "{x:02x}");
        }
        s
    }

    fn summary(&self) -> String {
        format!(
            "{} + {} | {}",
            self.vertex.name,
            self.fragment.as_ref().map_or("-", |f| f.name.as_str()),
            self.colors
                .iter()
                .map(|c| format!("c{}:{}{}", c.index, c.pixel_format, if c.blending { "+blend" } else { "" }))
                .collect::<Vec<_>>()
                .join(" ")
        )
    }
}

/// One SPIR-V module per stage; `stage` is a short name ("vert", "frag").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpirvStage {
    pub stage: String,
    pub words: Vec<u8>,
}

/// AIR -> SPIR-V (metal2vulkan in the real build).
pub trait SpirvSource {
    fn translate(&self, key: &ProgramKey) -> Result<Vec<SpirvStage>, String>;
}

/// SPIR-V -> vendor pipeline (the Vulkan side, supplied by hybrid). The handle is opaque to the cache.
pub trait VendorCompiler {
    type Handle;
    fn compile(&self, key: &ProgramKey, stages: &[SpirvStage]) -> Result<Self::Handle, String>;
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub memory_hits: u64,
    pub disk_hits: u64,
    pub translations: u64,
    pub vendor_compiles: u64,
    pub failures: u64,
}

pub struct ProgramCache<S: SpirvSource, V: VendorCompiler> {
    source: S,
    vendor: V,
    dir: Option<PathBuf>,
    map: HashMap<ProgramKey, Arc<V::Handle>>,
    /// Keys refused before: not retried (translation or vendor compile is deterministic).
    refused: HashMap<ProgramKey, String>,
    pub stats: Stats,
}

impl<S: SpirvSource, V: VendorCompiler> ProgramCache<S, V> {
    /// `dir`: on-disk SPIR-V index (created when missing); None = memory only.
    pub fn new(source: S, vendor: V, dir: Option<&Path>) -> std::io::Result<Self> {
        if let Some(d) = dir {
            std::fs::create_dir_all(d)?;
        }
        Ok(Self { source, vendor, dir: dir.map(Path::to_path_buf), map: HashMap::new(), refused: HashMap::new(), stats: Stats::default() })
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The vendor handle for `key` (canonicalised here), compiling on first use.
    pub fn get(&mut self, key: ProgramKey) -> Result<Arc<V::Handle>, String> {
        let key = key.canonical();
        if let Some(h) = self.map.get(&key) {
            self.stats.memory_hits += 1;
            return Ok(h.clone());
        }
        if let Some(e) = self.refused.get(&key) {
            return Err(e.clone());
        }
        let r = self.build(&key);
        match r {
            Ok(h) => {
                let h = Arc::new(h);
                self.map.insert(key, h.clone());
                Ok(h)
            }
            Err(e) => {
                self.stats.failures += 1;
                self.refused.insert(key, e.clone());
                Err(e)
            }
        }
    }

    fn build(&mut self, key: &ProgramKey) -> Result<V::Handle, String> {
        let stages = match self.load(key) {
            Some(s) => {
                self.stats.disk_hits += 1;
                s
            }
            None => {
                self.stats.translations += 1;
                let s = self.source.translate(key)?;
                self.store(key, &s);
                s
            }
        };
        self.stats.vendor_compiles += 1;
        self.vendor.compile(key, &stages)
    }

    fn index(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("index.txt"))
    }

    /// Stages listed for `key` in the index, all files present.
    fn load(&self, key: &ProgramKey) -> Option<Vec<SpirvStage>> {
        let dir = self.dir.as_ref()?;
        let id = key.id();
        let text = std::fs::read_to_string(self.index()?).ok()?;
        let line = text.lines().rev().find(|l| l.split('\t').next() == Some(id.as_str()))?;
        let stages = line.split('\t').nth(1)?;
        stages
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| std::fs::read(dir.join(format!("{id}.{s}.spv"))).ok().map(|w| SpirvStage { stage: s.to_string(), words: w }))
            .collect()
    }

    /// Best effort: a failed write only costs a later translation. Files first, index line last.
    fn store(&self, key: &ProgramKey, stages: &[SpirvStage]) {
        let (Some(dir), Some(index)) = (self.dir.as_ref(), self.index()) else { return };
        let id = key.id();
        for s in stages {
            let tmp = dir.join(format!("{id}.{}.spv.tmp", s.stage));
            if std::fs::write(&tmp, &s.words).is_err() || std::fs::rename(&tmp, dir.join(format!("{id}.{}.spv", s.stage))).is_err() {
                return;
            }
        }
        let names: Vec<&str> = stages.iter().map(|s| s.stage.as_str()).collect();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(index) {
            let _ = writeln!(f, "{id}\t{}\t{}", names.join(","), key.summary().replace(['\t', '\n'], " "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct FakeSource {
        calls: Rc<Cell<u32>>,
        refuse: Option<&'static str>,
    }
    impl SpirvSource for FakeSource {
        fn translate(&self, key: &ProgramKey) -> Result<Vec<SpirvStage>, String> {
            self.calls.set(self.calls.get() + 1);
            if let Some(r) = self.refuse {
                if key.vertex.name == r {
                    return Err(format!("refused {r}"));
                }
            }
            let mut v = vec![SpirvStage { stage: "vert".into(), words: key.vertex.name.as_bytes().to_vec() }];
            if let Some(f) = &key.fragment {
                v.push(SpirvStage { stage: "frag".into(), words: f.name.as_bytes().to_vec() });
            }
            Ok(v)
        }
    }

    #[derive(Clone, Default)]
    struct FakeVendor {
        calls: Rc<Cell<u32>>,
    }
    impl VendorCompiler for FakeVendor {
        type Handle = (u32, Vec<SpirvStage>);
        fn compile(&self, _key: &ProgramKey, stages: &[SpirvStage]) -> Result<Self::Handle, String> {
            self.calls.set(self.calls.get() + 1);
            Ok((self.calls.get(), stages.to_vec()))
        }
    }

    fn func(name: &str, c: u8) -> FunctionKey {
        FunctionKey { library: [7; 32], name: name.into(), constants: vec![(3, 49, vec![c]), (0, 53, vec![0])] }
    }
    fn key(v: &str, c: u8, blend: bool) -> ProgramKey {
        ProgramKey {
            vertex: func(v, 0),
            fragment: Some(func("frag", c)),
            layouts: vec![VertexLayout { buffer: 1, stride: 48, step_function: 1, step_rate: 1 }],
            attributes: vec![
                VertexAttribute { location: 1, format: 29, offset: 16, buffer: 1 },
                VertexAttribute { location: 0, format: 31, offset: 0, buffer: 1 },
            ],
            colors: vec![ColorTarget { index: 0, pixel_format: 80, blending: blend, blend: [1, 5, 0, 1, 5, 0], write_mask: 15 }],
            depth_format: 0,
            stencil_format: 0,
            sample_count: 1,
        }
    }
    fn tmpdir(t: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("progcache-{t}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn canonical_order_free() {
        let a = key("v", 1, true);
        let mut b = a.clone();
        b.attributes.reverse();
        b.vertex.constants.reverse();
        assert_eq!(a.clone().canonical(), b.clone().canonical());
        assert_eq!(a.canonical().id(), b.canonical().id());
    }

    #[test]
    fn key_separates_constants_and_blend() {
        let ids = [key("v", 1, true), key("v", 2, true), key("v", 1, false), key("w", 1, true)].map(|k| k.canonical().id());
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                assert_ne!(ids[i], ids[j]);
            }
        }
    }

    #[test]
    fn memory_hit_compiles_once() {
        let (s, v) = (FakeSource::default(), FakeVendor::default());
        let mut c = ProgramCache::new(s.clone(), v.clone(), None).unwrap();
        let h1 = c.get(key("v", 1, true)).unwrap();
        let h2 = c.get(key("v", 1, true)).unwrap();
        assert!(Arc::ptr_eq(&h1, &h2));
        c.get(key("v", 2, true)).unwrap();
        assert_eq!((s.calls.get(), v.calls.get(), c.len()), (2, 2, 2));
        assert_eq!(c.stats.memory_hits, 1);
    }

    #[test]
    fn disk_index_skips_translation() {
        let d = tmpdir("disk");
        let s = FakeSource::default();
        {
            let mut c = ProgramCache::new(s.clone(), FakeVendor::default(), Some(&d)).unwrap();
            c.get(key("v", 1, true)).unwrap();
        }
        let v = FakeVendor::default();
        let mut c = ProgramCache::new(s.clone(), v.clone(), Some(&d)).unwrap();
        let h = c.get(key("v", 1, true)).unwrap();
        assert_eq!(s.calls.get(), 1, "second process reads SPIR-V from disk");
        assert_eq!(v.calls.get(), 1);
        assert_eq!(h.1[1], SpirvStage { stage: "frag".into(), words: b"frag".to_vec() });
        assert_eq!(c.stats.disk_hits, 1);
        let idx = std::fs::read_to_string(d.join("index.txt")).unwrap();
        assert!(idx.starts_with(&key("v", 1, true).canonical().id()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_file_falls_back_to_translation() {
        let d = tmpdir("miss");
        let s = FakeSource::default();
        let k = key("v", 1, true);
        ProgramCache::new(s.clone(), FakeVendor::default(), Some(&d)).unwrap().get(k.clone()).unwrap();
        std::fs::remove_file(d.join(format!("{}.frag.spv", k.clone().canonical().id()))).unwrap();
        ProgramCache::new(s.clone(), FakeVendor::default(), Some(&d)).unwrap().get(k).unwrap();
        assert_eq!(s.calls.get(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refusal_remembered() {
        let s = FakeSource { refuse: Some("bad"), ..Default::default() };
        let v = FakeVendor::default();
        let mut c = ProgramCache::new(s.clone(), v.clone(), None).unwrap();
        assert!(c.get(key("bad", 1, true)).is_err());
        assert!(c.get(key("bad", 1, true)).is_err());
        assert_eq!((s.calls.get(), v.calls.get(), c.stats.failures), (1, 0, 1));
        assert!(c.is_empty());
    }
}
