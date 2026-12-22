//! The caller's data (and captures to compare with): the five command/context blobs and GPU buffers by address.
//! Readers for `tri.cmd` + `tri_va.bin` (pvr/tools/mktri.py, mksize.py) and for fulllog_gfx captures
//! (log + CPU dumps, matched to GPU addresses as pvr/tools/capmap.py does). Vendor data: read at run time only.

use crate::build::{Built, CTX_FRAG_BYTES, CTX_GEOM_BYTES, D3_BYTES, TA_BYTES, TDM_BYTES};
use crate::desc::Layout;
use crate::Block;
use std::collections::HashMap;
use std::path::Path;

/// Names and sizes of the five blobs of tri.cmd, in file order.
pub const PARTS: [(&str, usize); 5] =
    [("ctxF", CTX_FRAG_BYTES), ("ctxG", CTX_GEOM_BYTES), ("TA", TA_BYTES), ("3D", D3_BYTES), ("TDM", TDM_BYTES)];

/// One GPU buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buf {
    pub va: u64,
    pub flags: u64,
    pub words: Vec<u32>,
}

/// Commands by part name, buffers by address.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub parts: HashMap<&'static str, Vec<u32>>,
    pub bufs: Vec<Buf>,
}

fn words(b: &[u8]) -> Vec<u32> {
    b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap_or([0; 8]))).unwrap_or(0)
}
fn hex(s: &str) -> Option<Vec<u8>> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

impl Snapshot {
    /// `dir/tri.cmd` and `dir/tri_va.bin`.
    pub fn load_tri(dir: &Path) -> Result<Snapshot, String> {
        let c = std::fs::read(dir.join("tri.cmd")).map_err(|e| format!("tri.cmd: {e}"))?;
        let total: usize = PARTS.iter().map(|p| p.1).sum();
        if c.len() != total {
            return Err(format!("tri.cmd: {} bytes, expected {total}", c.len()));
        }
        let mut s = Snapshot::default();
        let mut at = 0;
        for (name, n) in PARTS {
            s.parts.insert(name, words(&c[at..at + n]));
            at += n;
        }
        let v = std::fs::read(dir.join("tri_va.bin")).map_err(|e| format!("tri_va.bin: {e}"))?;
        s.read_bufs(&v).map_err(|e| format!("tri_va.bin: {e}"))?;
        Ok(s)
    }

    /// Writes what [`Snapshot::load_tri`] reads: `dir/tri.cmd` (a missing part as zeros) and `dir/tri_va.bin`.
    pub fn save_tri(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut c = Vec::new();
        for (name, n) in PARTS {
            let end = c.len() + n;
            c.extend(self.parts.get(name).into_iter().flatten().flat_map(|w| w.to_le_bytes()));
            c.resize(end, 0);
        }
        let mut v = Vec::new();
        for b in &self.bufs {
            for x in [b.va, 4 * b.words.len() as u64, b.flags] {
                v.extend(x.to_le_bytes());
            }
            v.extend(b.words.iter().flat_map(|w| w.to_le_bytes()));
        }
        std::fs::write(dir.join("tri.cmd"), c).map_err(|e| format!("tri.cmd: {e}"))?;
        std::fs::write(dir.join("tri_va.bin"), v).map_err(|e| format!("tri_va.bin: {e}"))
    }

    /// A vadump_gfx dump (`NAME.va`, the tri_va.bin format: va, length, flags, bytes per buffer); no commands.
    pub fn load_va(path: &Path) -> Result<Snapshot, String> {
        let v = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut s = Snapshot::default();
        s.read_bufs(&v)?;
        Ok(s)
    }

    fn read_bufs(&mut self, v: &[u8]) -> Result<(), String> {
        let mut at = 0;
        while at + 24 <= v.len() {
            let (va, len, flags) = (u64_at(v, at), u64_at(v, at + 8) as usize, u64_at(v, at + 16));
            at += 24;
            let data = v.get(at..at + len).ok_or(format!("record at {va:#x} cut short"))?;
            self.bufs.push(Buf { va, flags, words: words(data) });
            at += len;
        }
        Ok(())
    }

    /// True if the commands are rawtri's 32x32 baseline (TA +0x84 and 3D +0x68 = 0x001f001f, as rawtri checks).
    pub fn is_baseline32(&self) -> bool {
        let at = |p: &str, off: usize| self.parts.get(p).and_then(|w| w.get(off / 4)).copied();
        at("TA", 0x84) == Some(0x001f_001f) && at("3D", 0x68) == Some(0x001f_001f)
    }

    /// Moves the caller's 32x32 input (`from` = its layout) to the layout `to`, as pvr/tools/mksize.py does:
    /// buffers inside the moving window (image .. end of the TDM stream) change address, and so do the pointers
    /// to them: 64-bit pointers (low word, then a word whose low byte is 0x80) in every buffer and in the TDM
    /// command, the >> 2 / >> 3 forms in the VDM stream and >> 3 in the state record page. Record order is kept.
    /// The builders then rewrite every field they know (they cover all pointers at 64x64). Returns the number of
    /// words changed.
    pub fn relocate(&mut self, from: &Layout, to: &Layout) -> usize {
        let keys = |l: &Layout| [l.spm, l.vertex, l.readback, l.consts, l.tdm_stream, l.end()];
        let (k0, k1) = (keys(from), keys(to));
        let (lo, hi) = (from.spm as u32, from.end() as u32);
        let mv = |v: u64| -> u64 {
            let o = v & 0xffff_ffff;
            for i in 0..5 {
                if (k0[i] & 0xffff_ffff) <= o && o < (k0[i + 1] & 0xffff_ffff) {
                    return v.wrapping_add(k1[i]).wrapping_sub(k0[i]);
                }
            }
            v
        };
        let mut n = 0;
        let reloc = |w: &mut [u32], raw: bool, shifts: &[u32], n: &mut usize| {
            for i in 0..w.len() {
                let v = w[i];
                let mut nv = v;
                if raw && lo <= v && v < hi && w.get(i + 1).is_some_and(|x| x & 0xff == 0x80) {
                    nv = mv(v as u64) as u32;
                }
                for &sh in shifts {
                    if lo >> sh <= v && v < hi >> sh {
                        nv = (mv((v as u64) << sh) >> sh) as u32;
                    }
                }
                if nv != v {
                    w[i] = nv;
                    *n += 1;
                }
            }
        };
        if from == to {
            return 0;
        }
        for b in &mut self.bufs {
            if from.spm <= b.va && b.va < from.end() {
                b.va = mv(b.va);
            }
        }
        for b in &mut self.bufs {
            reloc(&mut b.words, true, &[], &mut n);
        }
        let (vdm, sr) = (from.vdm, from.state_record & !0xfff);
        for b in &mut self.bufs {
            if b.va == vdm {
                reloc(&mut b.words, false, &[2, 3], &mut n);
            } else if b.va == sr {
                reloc(&mut b.words, false, &[3], &mut n);
            }
        }
        if let Some(w) = self.parts.get_mut("TDM") {
            reloc(w, true, &[], &mut n);
        }
        n
    }

    /// Removes the buffer at `va` (the FBC table of a linear target); true if there was one.
    pub fn remove(&mut self, va: u64) -> bool {
        let n = self.bufs.len();
        self.bufs.retain(|b| b.va != va);
        self.bufs.len() != n
    }

    /// A fulllog_gfx capture `dir/NAME.log` with its dumps `NAME.map.ta3d` (at 130.10) and `NAME.map` (at the copy).
    /// Buffers come from the 130.10 dump; the copy-time dump adds those that did not exist yet (TDM stream, ...).
    pub fn load_capture(dir: &Path, name: &str) -> Result<Snapshot, String> {
        let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).map_err(|e| format!("{name}.log: {e}"))?;
        let mut s = Snapshot::default();
        for l in log.lines() {
            let t: Vec<&str> = l.split_whitespace().collect();
            let blob = match t.as_slice() {
                ["CMD", "130.10", part, _, h] => part_name(part).map(|p| (p, *h)),
                ["PTR", "130.13", "+16", _, h] => Some(("ctxF", *h)),
                ["PTR", "130.13", "+32", _, h] => Some(("ctxG", *h)),
                ["PTR", "137.4", "+40", _, h] => Some(("TDM", *h)),
                _ => None,
            };
            if let Some((p, h)) = blob {
                let n = PARTS.iter().find(|x| x.0 == p).map(|x| x.1).unwrap_or(0);
                let b = hex(h).ok_or(format!("{name}.log: bad hex"))?;
                if b.len() >= n && !s.parts.contains_key(p) {
                    s.parts.insert(p, words(&b[..n]));
                }
            }
        }
        let pmr_va = allocs(&log);
        for (dump, ta3d) in [(format!("{name}.map.ta3d"), true), (format!("{name}.map"), false)] {
            let d = std::fs::read(dir.join(&dump)).map_err(|e| format!("{dump}: {e}"))?;
            let maps = maps_block(&log, ta3d);
            let mut at = 0;
            while at + 16 <= d.len() {
                let (cpu, len) = (u64_at(&d, at), u64_at(&d, at + 8) as usize);
                at += 16;
                let data = d.get(at..at + len).ok_or(format!("{dump}: cut short"))?;
                at += len;
                let Some(va) = maps.get(&cpu).and_then(|off| pmr_va.get(&(off >> 12))) else { continue };
                if !s.bufs.iter().any(|b| b.va == *va) {
                    s.bufs.push(Buf { va: *va, flags: 0, words: words(data) });
                }
            }
        }
        Ok(s)
    }

    /// The buffer holding [va, va + 4 * n), and the word index of va in it.
    pub fn find(&self, va: u64, n: usize) -> Option<(usize, usize)> {
        self.bufs.iter().enumerate().find_map(|(i, b)| {
            let end = b.va + 4 * b.words.len() as u64;
            (va >= b.va && va + 4 * n as u64 <= end && va % 4 == 0).then(|| (i, ((va - b.va) / 4) as usize))
        })
    }

    /// Writes every built block into the snapshot. Returns (words written, words that changed); fails if a
    /// placed block has no buffer to go into.
    pub fn apply(&mut self, b: &Built) -> Result<(usize, usize), String> {
        let (mut n, mut changed) = (0, 0);
        for (name, blk) in PARTS.iter().map(|p| p.0).zip(b.commands()) {
            let w = self.parts.get_mut(name).ok_or(format!("no {name} in the input"))?;
            changed += w.iter().zip(&blk.words).filter(|(a, b)| a != b).count();
            n += blk.words.len();
            w.clone_from(&blk.words);
        }
        for p in &b.mem {
            let (i, at) = self.find(p.va, p.block.words.len()).ok_or(format!("{}: no buffer at {:#x}", p.block.name, p.va))?;
            let dst = &mut self.bufs[i].words[at..at + p.block.words.len()];
            changed += dst.iter().zip(&p.block.words).filter(|(a, b)| a != b).count();
            n += dst.len();
            dst.copy_from_slice(&p.block.words);
        }
        for bp in &b.bits {
            let (i, at) = self.find(bp.va, 1).ok_or(format!("{}: no buffer at {:#x}", bp.src.name, bp.va))?;
            let w = &mut self.bufs[i].words[at];
            let new = (*w & !bp.mask) | (bp.value & bp.mask);
            changed += (new != *w) as usize;
            n += 1;
            *w = new;
        }
        Ok((n, changed))
    }

    /// Word-by-word comparison of the built blocks with this snapshot: one line per block.
    /// `skip`: (part name, byte offset) pairs not compared (run-time values).
    pub fn compare(&self, b: &Built, skip: &[(&str, usize)]) -> Vec<Cmp> {
        let mut out = Vec::new();
        for (name, blk) in PARTS.iter().map(|p| p.0).zip(b.commands()) {
            let truth = self.parts.get(name).map(|w| w.as_slice());
            out.push(cmp_block(blk, truth, |off| skip.contains(&(name, off))));
        }
        for p in &b.mem {
            let truth = self.find(p.va, p.block.words.len()).map(|(i, at)| &self.bufs[i].words[at..at + p.block.words.len()]);
            out.push(cmp_block(&p.block, truth, |_| false));
        }
        for bp in &b.bits {
            let mut c = Cmp { block: bp.src.name, missing: false, ..Cmp::empty(bp.src.name) };
            match self.find(bp.va, 1) {
                Some((i, at)) => {
                    let w = self.bufs[i].words[at] & bp.mask;
                    c.total = 1;
                    c.field_total = 1;
                    if w == bp.value & bp.mask {
                        c.right = 1;
                        c.field_right = 1;
                    } else {
                        c.wrong.push((0, bp.value & bp.mask, w));
                    }
                }
                None => c.missing = true,
            }
            out.push(c);
        }
        out
    }
}

fn part_name(p: &str) -> Option<&'static str> {
    match p {
        "TA" => Some("TA"),
        "3D" => Some("3D"),
        _ => None,
    }
}

/// Result of comparing one block.
#[derive(Clone, Debug)]
pub struct Cmp {
    pub block: &'static str,
    pub right: usize,
    pub total: usize,
    /// Of these: non-zero words (built or truth) of named fields and UNKNOWN_* constants ...
    pub field_right: usize,
    pub field_total: usize,
    /// ... and words taken from the caller's input (program offsets, geometry context words). The rest are zeros.
    pub input_right: usize,
    pub input_total: usize,
    /// (byte offset, built, truth)
    pub wrong: Vec<(usize, u32, u32)>,
    /// The truth does not hold this block (buffer not in the dump).
    pub missing: bool,
}

impl Cmp {
    fn empty(block: &'static str) -> Cmp {
        Cmp { block, right: 0, total: 0, field_right: 0, field_total: 0, input_right: 0, input_total: 0, wrong: Vec::new(), missing: true }
    }
}

fn cmp_block(blk: &Block, truth: Option<&[u32]>, skip: impl Fn(usize) -> bool) -> Cmp {
    let mut c = Cmp { missing: truth.is_none(), ..Cmp::empty(blk.name) };
    if let Some(t) = truth {
        for (i, (a, b)) in blk.words.iter().zip(t).enumerate() {
            if skip(4 * i) {
                continue;
            }
            c.total += 1;
            let ok = a == b;
            if blk.src[i].map(|s| s.kind) == Some(crate::Kind::Input) {
                c.input_total += 1;
                c.input_right += ok as usize;
            } else if *a != 0 || *b != 0 {
                c.field_total += 1;
                c.field_right += ok as usize;
            }
            if ok {
                c.right += 1;
            } else {
                c.wrong.push((4 * i, *a, *b));
            }
        }
    }
    c
}

fn field<'a>(t: &[&'a str], key: &str) -> Option<&'a str> {
    t.iter().find_map(|x| x.strip_prefix(key))
}

/// PMR handle -> GPU address, from the 6.16 (map) and 6.31/6.33 (reserve + map) calls of the log.
fn allocs(log: &str) -> HashMap<u64, u64> {
    let mut out = HashMap::new();
    let mut last = None;
    let mut resv = HashMap::new();
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as u64);
    for l in log.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        let Some(br) = t.iter().position(|x| *x == "BR") else { continue };
        let (Some(call), Some(i)) = (t.get(br + 1), field(&t, "IN=").and_then(hex)) else { continue };
        match *call {
            "6.16" => {
                out.entry(u64_at(&i, 32)).or_insert(u64_at(&i, 0));
            }
            "6.31" => {
                last = Some(u64_at(&i, 0));
                if let Some(o) = field(&t, "OUT=").and_then(hex) {
                    resv.insert(u64_at(&o, 0), u64_at(&i, 0));
                }
            }
            // +16 the reservation, +28 the first PMR page, +32 the page of the reservation it goes to (pvr/tools/capmap.py)
            "6.33" => {
                if let Some(r) = resv.get(&u64_at(&i, 16)).copied().or(last) {
                    out.entry(u64_at(&i, 8)).or_insert(r + (u32_at(&i, 32).wrapping_sub(u32_at(&i, 28)) as u32 as u64) * 4096);
                }
            }
            _ => {}
        }
    }
    out
}

/// CPU start -> renderD128 file offset, from the MAPS lines after the last wanted SUBMIT_DUMP line.
fn maps_block(log: &str, ta3d: bool) -> HashMap<u64, u64> {
    let mut sel = HashMap::new();
    let mut cur: Option<(bool, HashMap<u64, u64>)> = None;
    let flush = |c: Option<(bool, HashMap<u64, u64>)>, sel: &mut HashMap<u64, u64>| {
        if let Some((t, m)) = c {
            if t == ta3d {
                *sel = m;
            }
        }
    };
    for l in log.lines() {
        if l.starts_with("SUBMIT_DUMP") {
            flush(cur.take(), &mut sel);
            cur = Some((l.trim() == "SUBMIT_DUMP_TA3D", HashMap::new()));
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.first() == Some(&"MAPS") && l.contains("renderD") {
            let start = t.get(1).and_then(|r| r.split('-').next()).and_then(|x| u64::from_str_radix(x, 16).ok());
            let off = t.get(3).and_then(|x| u64::from_str_radix(x, 16).ok());
            if let (Some((_, m)), Some(s), Some(o)) = (cur.as_mut(), start, off) {
                m.insert(s, o);
            }
        }
    }
    flush(cur, &mut sel);
    sel
}
