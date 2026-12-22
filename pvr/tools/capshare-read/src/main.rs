//! Compares captures of pictures in rows (pvr/sh/gencapshare.py, or any captri log-mode package) with what smelt-cmd builds today, and
//! prints per cell of EXTERNAL-MEMORY.md: CONFIRMED, CONTRADICTED (which words), or OPEN (why).
//!
//!   capshare-read CAPDIR... [NAME...]  a CAPDIR holds jobs.txt and out/; without names every job on a picture in rows. Several packages
//!                                      count together
//!   -v                                 all wrong words, not the first 12 of a job
//!   -q                                 the cells only
//! Needs $PVRSP (sz32/, the 32x32 input smelt-cmd's own tests start from). CAPSHARE_FLIP=0xVA flips bit 0 of the word at VA in every
//! capture (a test of this tool).
//!
//! The words of a verdict:
//!   smelt      smelt-cmd builds this today without being forced
//!   candidate  smelt-cmd refuses it; the words come from its own rules with the refusal lifted, or, for an sRGB source, from BGRA8's
//!              entry. A candidate that is right everywhere is still not in smelt-cmd.
//! A cell is CONFIRMED only if every one of its captures has the right picture, no wrong word, and the sizes or rows took 3 or more values.

mod cap;
mod pair;
mod source;
mod target;

use cap::{Cap, Job};
use smelt_cmd::snap::Snapshot;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use target::Diff;

#[derive(Default)]
struct Cell {
    jobs: usize,
    missing: Vec<String>,
    bad_picture: Vec<String>,
    refused: BTreeSet<String>,
    values: BTreeSet<String>,
    /// place -> (job, built, captured)
    wrong: BTreeMap<String, Vec<(String, u32, u32)>>,
    row: BTreeMap<String, usize>,
}

fn target_cell(j: &Job, longer: bool) -> String {
    let f = j.format().to_uppercase().replace("BGRA8SRGB", "BGRA8 sRGB");
    let n = j.num("natt").unwrap_or(1);
    let load = if j.num("ldmask").unwrap_or(0) & 1 == 1 { "LOAD" } else { "CLEAR" };
    let what = if n > 1 { format!("{n} attachments, c0 {f} {load}") } else { format!("{f} target {load}") };
    what + if longer { ", rows longer than the width" } else { "" }
}

fn source_cell(j: &Job, longer: bool) -> String {
    let f = match j.str("texfmt") { "" => "RGBA8".into(), f => f.to_uppercase().replace("BGRA8SRGB", "BGRA8 sRGB") };
    format!("{f} source{}", if longer { ", rows longer than the width" } else { "" })
}

fn show(d: &[Diff], all: bool) {
    let n = if all { d.len() } else { 12 };
    for x in d.iter().take(n) {
        println!("      {}: built {:08x} captured {:08x}", x.at, x.built, x.captured);
    }
    if d.len() > n {
        println!("      ... {} more (-v)", d.len() - n);
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("capshare-read: {e}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let (flags, args): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with('-'));
    let (all, quiet) = (flags.iter().any(|f| f == "-v"), flags.iter().any(|f| f == "-q"));
    let (dirs, names): (Vec<String>, Vec<String>) = args.into_iter().partition(|a| PathBuf::from(a).join("jobs.txt").is_file());
    if dirs.is_empty() {
        return Err("usage: capshare-read CAPDIR... [NAME...] [-v] [-q]   (no folder with a jobs.txt given)".into());
    }
    let sp = std::env::var("PVRSP").map_err(|_| "PVRSP is not set (source env.sh)")?;
    let base = Snapshot::load_tri(&PathBuf::from(sp).join("sz32"))?;
    let flip = std::env::var("CAPSHARE_FLIP").ok().and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok());
    let mut jobs: Vec<(PathBuf, Job)> = Vec::new();
    for d in dirs.iter().map(PathBuf::from) {
        let text = std::fs::read_to_string(d.join("jobs.txt")).map_err(|e| format!("{}: {e}", d.display()))?;
        jobs.extend(text.lines().filter_map(Job::parse).filter(|j| (j.rows_target() && !j.has("tex")) || j.rows_source())
            .filter(|j| names.is_empty() || names.contains(&j.name)).map(|j| {
                // Earlier batches moved their blind runs from out/ to blind/.
                let blind = d.join("blind");
                (if blind.join(format!("{}.log", j.name)).is_file() { blind } else { d.join("out") }, j)
            }));
    }
    if jobs.is_empty() {
        return Err("no log-mode job on a picture in rows".into());
    }

    let mut cells: BTreeMap<String, Cell> = BTreeMap::new();
    let mut caps: Vec<Cap> = Vec::new();
    for (out, j) in jobs {
        let name = j.name.clone();
        let mut c = match Cap::load(&out, j.clone()) {
            Ok(c) => c,
            Err(e) => {
                println!("{name}: {e}");
                let cell = if j.rows_source() { source_cell(&j, j.num("wantpad") == Some(1)) } else { target_cell(&j, j.num("wantpad") == Some(1)) };
                cells.entry(cell).or_default().missing.push(name);
                continue;
            }
        };
        if let Some((i, k)) = flip.and_then(|va| c.snap.find(va, 1)) {
            c.snap.bufs[i].words[k] ^= 1;
        }
        let passed = c.result == "PASS";
        // A textured draw has other programs and one more block: smelt-cmd's 32x32 base input does not describe it.
        if j.rows_target() && !j.has("tex") {
            let (w, h) = j.size();
            let bpp = if j.format() == "rgba16f" { 8 } else { 4 };
            let row = c.target_row.map_or(w, |r| r / bpp);
            let cell = cells.entry(target_cell(&j, row != w)).or_default();
            cell.jobs += 1;
            match target::compare(&c, &base) {
                Err(e) => {
                    println!("{name}: target {w}x{h} not compared: {e}");
                    cell.missing.push(format!("{name} ({e})"));
                }
                Ok(r) => {
                    cell.note(&name, passed, r.refused.as_deref(), format!("{w}x{h} rows of {row}"), &r.wrong);
                    if !r.absent.is_empty() {
                        cell.missing.push(format!("{name} (no words of: {})", r.absent.join(", ")));
                    }
                    for d in &r.follow_row {
                        *cell.row.entry(d.at.clone()).or_default() += 1;
                    }
                    if !quiet {
                        println!("{name}: target {w}x{h}, rows of {row}, picture {}: {} words compared, {} wrong{} [{}]", c.result, r.words, r.wrong.len(),
                            if r.follow_row.is_empty() { String::new() } else { format!(", {} follow the row length", r.follow_row.len()) },
                            r.refused.as_deref().map_or("smelt".into(), |e| format!("candidate; smelt: {e}")));
                        show(&r.wrong, all);
                        if !r.follow_row.is_empty() {
                            println!("    built from the row length instead of the width these are right:");
                            show(&r.follow_row, all);
                        }
                        for m in &r.moved {
                            println!("    address: {m}");
                        }
                        for m in &r.absent {
                            println!("    not in the capture: {m}");
                        }
                    }
                }
            }
        }
        if j.rows_source() {
            let (w, h) = j.tex_size();
            let bpp = match j.str("texfmt") { "rgba16f" => 8, "r8" | "a8" => 1, "rg8" => 2, _ => 4 };
            let row = c.texture_row.map_or(w, |r| r / bpp);
            let cell = cells.entry(source_cell(&j, row != w)).or_default();
            cell.jobs += 1;
            match source::compare(&c) {
                Err(e) => {
                    println!("{name}: source {w}x{h} not compared: {e}");
                    cell.missing.push(format!("{name} ({e})"));
                }
                Ok(r) => {
                    cell.note(&name, passed, r.refused.as_deref(), format!("{w}x{h} rows of {row}"), &r.wrong);
                    if !quiet {
                        println!("{name}: source {w}x{h}, rows of {row}, {} filter, picture {}: W-1 {} H-1 {} row-1 {}, {} wrong [{}]",
                            match j.str("filter") { "" => "nearest", f => f }, c.result, r.fields[0], r.fields[1], r.fields[2], r.wrong.len(),
                            r.refused.as_deref().map_or("smelt".into(), |e| format!("candidate = BGRA8's entry; smelt: {e}")));
                        show(&r.wrong, all);
                        if let Some(m) = &r.address {
                            println!("    address: {m}");
                        }
                    }
                }
            }
        }
        caps.push(c);
    }
    pairs(&caps, all);
    println!("\nCELLS");
    for (n, c) in &cells {
        c.print(n);
    }
    Ok(())
}

impl Cell {
    fn note(&mut self, job: &str, passed: bool, refused: Option<&str>, value: String, wrong: &[Diff]) {
        if !passed {
            self.bad_picture.push(job.into());
        }
        self.refused.extend(refused.map(String::from));
        self.values.insert(value);
        for d in wrong {
            self.wrong.entry(d.at.clone()).or_default().push((job.into(), d.built, d.captured));
        }
    }

    fn print(&self, name: &str) {
        let who = if self.refused.is_empty() { "smelt" } else { "candidate" };
        let mut open = Vec::new();
        if !self.missing.is_empty() {
            open.push(format!("not compared: {}", self.missing.join(", ")));
        }
        if !self.bad_picture.is_empty() {
            open.push(format!("picture not PASS: {}", self.bad_picture.join(", ")));
        }
        if self.values.len() < 3 {
            open.push(format!("{} of 3 values", self.values.len()));
        }
        let verdict = if !self.wrong.is_empty() { "CONTRADICTED" } else if open.is_empty() { "CONFIRMED" } else { "OPEN" };
        println!("{verdict:<13}{name}: {who}, {} captures, {}", self.jobs, self.values.iter().cloned().collect::<Vec<_>>().join("; "));
        for o in &open {
            println!("    open: {o}");
        }
        for (at, v) in self.wrong.iter().take(12) {
            let (j, b, c) = &v[0];
            println!("    wrong in {} of {}: {at}: built {b:08x} captured {c:08x} ({j})", v.len(), self.jobs);
        }
        if self.wrong.len() > 12 {
            println!("    wrong: {} more places", self.wrong.len() - 12);
        }
        for (at, n) in &self.row {
            println!("    follows the row length, not the width, in {n} of {}: {at}", self.jobs);
        }
        for r in &self.refused {
            println!("    smelt today: {r}");
        }
    }
}

/// Captures that differ in one setting only: near/lin (the filter), and plain memory against an AHardwareBuffer whose rows are the width.
fn pairs(caps: &[Cap], all: bool) {
    let by = |n: &str| caps.iter().find(|c| c.job.name == n);
    for a in caps {
        let n = &a.job.name;
        let twin = n.strip_suffix("_near").and_then(|s| by(&format!("{s}_lin"))).map(|b| (b, "filter nearest -> linear"))
            .into_iter().chain(by(&format!("a{n}")).filter(|b| b.target_row == a.target_row && b.texture_row == a.texture_row).map(|b| (b, "plain memory -> AHardwareBuffer")));
        for (b, what) in twin {
            let pixels: Vec<(u64, u64)> = pixel_buffers(a).into_iter().zip(pixel_buffers(b)).filter(|(x, y)| *x != 0 && *y != 0).collect();
            let (d, moved) = pair::diff(a, b, &pixels);
            println!("PAIR {n} | {}: {what}: {} words differ, {moved} more are moved addresses", b.job.name, d.len());
            for (at, x, y) in d.iter().take(if all { d.len() } else { 16 }) {
                println!("      {at}: {x:08x} -> {y:08x}");
            }
        }
    }
}

/// Where a capture's pixels lie: the texture, colour 0 and the readback buffer (0: none).
fn pixel_buffers(c: &Cap) -> [u64; 3] {
    let at = |w: &[u32]| w.first().zip(w.get(1)).map_or(0, |(x, y)| *x as u64 | ((*y & 0xff) as u64) << 32);
    let stream = c.part("TDM").get(0x18 / 4..).map_or(0, at);
    [at(c.words(0xf0_0001_0028, 2)), at(c.words(0xf0_4001_1008, 2)), at(c.words(stream.wrapping_add(0x1c), 2))]
}
