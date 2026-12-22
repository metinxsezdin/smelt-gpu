//! One capture: its job line, what captri printed, its commands and its buffers by GPU address.

use smelt_cmd::snap::{Buf, Snapshot};
use std::collections::HashMap;
use std::path::Path;

/// The job's captri options that matter here.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub name: String,
    kv: HashMap<String, String>,
}

impl Job {
    /// `NAME log key=value ...`; None for comments and jobs without commands (va mode).
    pub fn parse(line: &str) -> Option<Job> {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 || f[0].starts_with('#') || f[1] != "log" {
            return None;
        }
        let kv = f[2..].iter().filter_map(|a| a.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect();
        Some(Job { name: f[0].into(), kv })
    }
    pub fn str(&self, k: &str) -> &str {
        self.kv.get(k).map_or("", |s| s)
    }
    pub fn num(&self, k: &str) -> Option<u32> {
        let s = self.kv.get(k)?;
        s.strip_prefix("0x").map_or_else(|| s.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
    }
    pub fn size(&self) -> (u32, u32) {
        let s = self.num("size").unwrap_or(32);
        (self.num("width").unwrap_or(s), self.num("height").unwrap_or(s))
    }
    pub fn tex_size(&self) -> (u32, u32) {
        (self.num("texw").unwrap_or(1), self.num("texh").unwrap_or(1))
    }
    pub fn has(&self, k: &str) -> bool {
        !matches!(self.str(k), "" | "0")
    }
    /// Colour 0's format under captri's names.
    pub fn format(&self) -> &str {
        match (self.str("fmt0"), self.str("format")) {
            ("", "") => "rgba8",
            ("", f) | (f, _) => f,
        }
    }
    pub fn rows_target(&self) -> bool {
        self.has("ahb") || self.str("tiling") == "linear"
    }
    pub fn rows_source(&self) -> bool {
        self.has("tex") && (self.has("texahb") || self.str("textiling") == "linear")
    }
}

/// One mapping (6.16) or reservation (6.31) of GPU addresses, in call order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub va: u64,
    pub len: u64,
    pub flags: u64,
}

pub struct Cap {
    pub job: Job,
    pub result: String,
    /// Bytes per row of colour 0 and of the texture as captri printed them (None: not in rows, or not printed).
    pub target_row: Option<u32>,
    pub texture_row: Option<u32>,
    pub snap: Snapshot,
    pub maps: Vec<Mapping>,
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap()))
}
fn u32_at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()) as u64)
}
fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map_while(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}
/// The number after `key` in a line of words.
fn after(l: &str, key: &str) -> Option<u32> {
    let f: Vec<&str> = l.split_whitespace().collect();
    let s = f.get(f.iter().position(|x| *x == key)? + 1)?;
    s.strip_prefix("0x").map_or_else(|| s.parse().ok(), |h| u32::from_str_radix(h, 16).ok())
}

impl Cap {
    pub fn load(out: &Path, job: Job) -> Result<Cap, String> {
        let text = std::fs::read_to_string(out.join(format!("{}.out", job.name))).map_err(|_| "not run".to_string())?;
        let line = |start: &str| text.lines().find(|l| l.starts_with(start)).unwrap_or("");
        let result = line("RESULT").split_whitespace().nth(1).unwrap_or("none").to_string();
        let target_row = after(line("LAYOUT"), "rowPitch").or(after(line("AHB target"), "bytes"));
        let texture_row = after(line("TEXLAYOUT"), "rowPitch").or(after(line("AHB texture"), "bytes"));
        let mut snap = Snapshot::load_capture(out, &job.name)?;
        let log = std::fs::read_to_string(out.join(format!("{}.log", job.name))).map_err(|e| e.to_string())?;
        let (pmr, maps) = mappings(&log);
        snap.bufs = buffers(out, &job.name, &log, &pmr)?;
        Ok(Cap { job, result, target_row, texture_row, snap, maps })
    }
    /// `n` words at `va`, empty if the dump has no such buffer.
    pub fn words(&self, va: u64, n: usize) -> &[u32] {
        self.snap.find(va, n).map_or(&[], |(i, k)| &self.snap.bufs[i].words[k..k + n])
    }
    pub fn part(&self, name: &str) -> &[u32] {
        self.snap.parts.get(name).map_or(&[], |w| w)
    }
    /// The mapping `va` lies in.
    pub fn mapping(&self, va: u64) -> Option<&Mapping> {
        self.maps.iter().find(|m| m.va <= va && va < m.va + m.len)
    }
}

/// PMR -> GPU address, and the mappings in order. As pvr/tools/capmap.py: `snap.rs` leaves out the page index of 6.33, so it
/// cannot tell the two texture-state pages apart.
fn mappings(log: &str) -> (HashMap<u64, u64>, Vec<Mapping>) {
    let (mut pmr, mut maps, mut resv, mut last) = (HashMap::new(), Vec::new(), HashMap::new(), 0);
    for l in log.lines() {
        let Some((_, l)) = l.split_once(" BR ") else { continue };
        let field = |k: &str| l.split_whitespace().find_map(|x| x.strip_prefix(k)).map(hex).unwrap_or_default();
        match l.split_whitespace().next() {
            Some("6.16") => {
                let i = field("IN=");
                pmr.entry(u64_at(&i, 32)).or_insert(u64_at(&i, 0));
                maps.push(Mapping { va: u64_at(&i, 0), flags: u64_at(&i, 8), len: u64_at(&i, 16) });
            }
            Some("6.31") => {
                let i = field("IN=");
                last = u64_at(&i, 0);
                maps.push(Mapping { va: last, flags: 0, len: u64_at(&i, 8) });
                resv.insert(u64_at(&field("OUT="), 0), last);
            }
            Some("6.33") => {
                let i = field("IN=");
                let base = *resv.get(&u64_at(&i, 16)).unwrap_or(&last);
                pmr.entry(u64_at(&i, 8)).or_insert(base.wrapping_add(u32_at(&i, 32).wrapping_sub(u32_at(&i, 28)).wrapping_mul(4096)));
            }
            _ => {}
        }
    }
    (pmr, maps)
}

/// The dump at the render submit, then buffers only the last dump has (the copy's stream).
fn buffers(out: &Path, name: &str, log: &str, pmr: &HashMap<u64, u64>) -> Result<Vec<Buf>, String> {
    let mut bufs: Vec<Buf> = Vec::new();
    for (file, mark) in [(format!("{name}.map.ta3d"), "SUBMIT_DUMP_TA3D"), (format!("{name}.map"), "SUBMIT_DUMP")] {
        let mut place = HashMap::new(); // CPU address -> PMR, of the last dump of this kind
        let mut on = false;
        for l in log.lines() {
            if l.starts_with("SUBMIT_DUMP") {
                on = l.trim() == mark;
                if on {
                    place.clear();
                }
            } else if on && l.starts_with("MAPS ") && l.contains("renderD") {
                let f: Vec<&str> = l.split_whitespace().collect();
                let cpu = f[1].split('-').next().and_then(|x| u64::from_str_radix(x, 16).ok());
                if let (Some(c), Ok(off)) = (cpu, u64::from_str_radix(f[3], 16)) {
                    place.insert(c, off >> 12);
                }
            }
        }
        let d = std::fs::read(out.join(&file)).map_err(|e| format!("{file}: {e}"))?;
        let mut at = 0;
        while at + 16 <= d.len() {
            let (cpu, len) = (u64_at(&d, at), u64_at(&d, at + 8) as usize);
            let data = d.get(at + 16..at + 16 + len).ok_or(format!("{file}: cut short"))?;
            at += 16 + len;
            let Some(&va) = place.get(&cpu).and_then(|p| pmr.get(p)) else { continue };
            if !bufs.iter().any(|b| b.va == va) {
                bufs.push(Buf { va, flags: 0, words: data.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect() });
            }
        }
    }
    Ok(bufs)
}
