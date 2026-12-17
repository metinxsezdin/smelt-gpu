//! One assembler for a whole rawtri/rawtex input (commands + every GPU buffer) from our own parts, shared by HM1
//! (examples/hm_assemble.rs) and phone_present (second caller). No capture base is patched: the buffers start zeroed
//! at the allocator's addresses, the driver's page-0 buffers come from an external local file (never in git), and
//! everything else is written from our builders (build.rs commands and memory, fixed::all_blocks, size.rs, draws.rs
//! layout_prog_opt objects, compiled programs, the caller's data).
use crate::snap::{Buf, Snapshot, PARTS};
use crate::{Built, Placed};
use std::path::Path;

/// Driver page-0 buffers (same list as platform pvrpresent::DRIVER_BUFS): external input, refused by name if missing.
pub const PAGE0: [u64; 7] = [
    0x80_0000_0000,
    0x80_0002_1000,
    0x80_0002_2000,
    0x80_0012_0000,
    0xda_0000_0000,
    0xe0_0000_0000,
    0xf0_0000_0000,
];

/// The allocator's buffers: (va, bytes, flags).
#[derive(Clone, Debug, Default)]
pub struct Alloc {
    pub bufs: Vec<(u64, u64, u64)>,
}

impl Alloc {
    /// Text file, one buffer per line: `va bytes flags` (hex).
    pub fn load(path: &Path) -> Result<Alloc, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let h = |s: &str| {
            u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| format!("{s}: {e}"))
        };
        let mut bufs = Vec::new();
        for l in t
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() != 3 {
                return Err(format!("alloc line `{l}`: va bytes flags expected"));
            }
            bufs.push((h(f[0])?, h(f[1])?, h(f[2])?));
        }
        Ok(Alloc { bufs })
    }
}

/// External vendor input (a tri_va.bin-format file outside git): the page-0 buffers whole, and the program code
/// ranges the render still reads from the caller's file (fixed::NEEDED), copied only where the file has them.
pub struct Page0(pub Vec<Buf>, pub Snapshot);

impl Page0 {
    pub fn load(path: &Path) -> Result<Page0, String> {
        let s = Snapshot::load_va(path)?;
        let mut v = Vec::new();
        for va in PAGE0 {
            let b = s.bufs.iter().find(|b| b.va == va).ok_or(format!(
                "page-0 buffer {va:#x} missing from {}",
                path.display()
            ))?;
            v.push(b.clone());
        }
        Ok(Page0(v, s))
    }
}

/// Builds the input: zeroed allocator buffers, page-0 overlay, then `built` (commands, memory, bit patches), then
/// `blocks` (fixed programs, draw objects, programs, data) in order. Fails if a block has no buffer.
pub fn assemble(
    built: &Built,
    blocks: &[Placed],
    alloc: &Alloc,
    page0: &Page0,
) -> Result<Snapshot, String> {
    let mut s = Snapshot::default();
    for (name, n) in PARTS {
        s.parts.insert(name, vec![0; n / 4]);
    }
    for &(va, n, flags) in &alloc.bufs {
        let words = match page0.0.iter().find(|b| b.va == va) {
            Some(b) if 4 * b.words.len() as u64 == n => b.words.clone(),
            Some(b) => {
                return Err(format!(
                    "page-0 buffer {va:#x}: {} bytes, allocator {n}",
                    4 * b.words.len()
                ))
            }
            None => vec![0; n as usize / 4],
        };
        s.bufs.push(Buf { va, flags, words });
    }
    for b in &page0.0 {
        if !alloc.bufs.iter().any(|a| a.0 == b.va) {
            return Err(format!(
                "page-0 buffer {:#x} not in the allocator's list",
                b.va
            ));
        }
    }
    for &(va, len, what) in &crate::fixed::NEEDED {
        let n = len as usize / 4;
        if PAGE0.iter().any(|p| *p == va & !0xfff) {
            continue;
        }
        let w = page0
            .1
            .find(va, n)
            .map(|(i, at)| page0.1.bufs[i].words[at..at + n].to_vec())
            .ok_or(format!(
                "needed vendor code {va:#x} ({what}) missing from the external file"
            ))?;
        let (i, at) = s.find(va, n).ok_or(format!(
            "needed vendor code {va:#x} ({what}): no allocator buffer"
        ))?;
        s.bufs[i].words[at..at + n].copy_from_slice(&w);
    }
    s.apply(built)?;
    for p in blocks {
        let (i, at) = s
            .find(p.va, p.block.words.len())
            .ok_or(format!("{}: no buffer at {:#x}", p.block.name, p.va))?;
        s.bufs[i].words[at..at + p.block.words.len()].copy_from_slice(&p.block.words);
    }
    Ok(s)
}

/// Every differing word: (where, ours, reference). Commands as `PART+off`, memory as the VA.
pub fn diff(ours: &Snapshot, r: &Snapshot) -> Vec<(String, u32, u32)> {
    let mut d = Vec::new();
    for (name, _) in PARTS {
        for (k, (a, b)) in ours.parts[name].iter().zip(&r.parts[name]).enumerate() {
            if a != b {
                d.push((format!("{name}+{:#x}", 4 * k), *a, *b));
            }
        }
    }
    for b in &r.bufs {
        match ours
            .bufs
            .iter()
            .find(|o| o.va == b.va && o.words.len() == b.words.len())
        {
            None => d.push((format!("buffer {:#x} missing or other size", b.va), 0, 0)),
            Some(o) => {
                for (k, (x, y)) in o.words.iter().zip(&b.words).enumerate() {
                    if x != y {
                        d.push((format!("{:#x}", b.va + 4 * k as u64), *x, *y));
                    }
                }
            }
        }
    }
    d
}

/// Differences grouped by buffer (or command part): (name, count, first).
pub fn by_buffer(r: &Snapshot, dd: &[(String, u32, u32)]) -> Vec<(String, usize, String)> {
    let mut by: Vec<(String, usize, String)> = Vec::new();
    for (w, x, y) in dd {
        let key = u64::from_str_radix(w.trim_start_matches("0x"), 16)
            .ok()
            .and_then(|v| {
                r.bufs
                    .iter()
                    .find(|b| v >= b.va && v < b.va + 4 * b.words.len() as u64)
            })
            .map_or(w.split('+').next().unwrap_or("").to_string(), |b| {
                format!("{:#x}", b.va)
            });
        match by.iter_mut().find(|e| e.0 == key) {
            Some(e) => e.1 += 1,
            None => by.push((key, 1, format!("{w} ours {x:08x} ref {y:08x}"))),
        }
    }
    by
}

/// Writes `dir/tri.cmd` and `dir/tri_va.bin`.
pub fn write_tri(s: &Snapshot, out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut c = Vec::new();
    for (name, _) in PARTS {
        c.extend(s.parts[name].iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri.cmd"), c).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    for b in &s.bufs {
        v.extend(b.va.to_le_bytes());
        v.extend((4 * b.words.len() as u64).to_le_bytes());
        v.extend(b.flags.to_le_bytes());
        v.extend(b.words.iter().flat_map(|x| x.to_le_bytes()));
    }
    std::fs::write(out.join("tri_va.bin"), v).map_err(|e| e.to_string())
}
