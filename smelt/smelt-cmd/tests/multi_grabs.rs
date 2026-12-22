//! iOS's own render passes, as the vendor's driver wrote them, read into a draw list (`multi::read`), built again
//! (`multi::build`) and compared word for word. Recordings: $PVRSP/hybrid/shadow1/kick/shadow101..104/smelt-grab (never in git);
//! skipped without them. `cargo test --test multi_grabs -- --nocapture` prints the score.

use smelt_cmd::multi::{self, Part};
use smelt_cmd::snap::Snapshot;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

fn grabs() -> Vec<PathBuf> {
    let Ok(p) = std::env::var("PVRSP") else { return vec![] };
    let mut v = Vec::new();
    for s in ["shadow101", "shadow102", "shadow103", "shadow104"] {
        let d = PathBuf::from(&p).join("hybrid/shadow1/kick").join(s).join("smelt-grab");
        v.extend(std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d.join("tri_va.bin").exists()));
    }
    v.sort();
    v
}

fn rd(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
    s.find(a, n).map(|(i, at)| s.bufs[i].words[at..at + n].to_vec())
}

/// Reads `n` words from `a`, or as many as the buffer has (zeros after): small records may end a buffer.
fn rd0(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
    let b = s.bufs.iter().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64)?;
    let at = ((a - b.va) / 4) as usize;
    let mut v = b.words[at..(at + n).min(b.words.len())].to_vec();
    v.resize(n, 0);
    (a % 4 == 0).then_some(v)
}

struct Stream {
    name: String,
    va: u64,
    words: usize,
    r: Result<multi::Recorded, String>,
}

/// Every stream of a grab: a VDM buffer (0xeb) is a row of streams, each on a 2 KiB step.
fn streams(s: &Snapshot, name: &str) -> Vec<Stream> {
    let mut out = Vec::new();
    let r = |a: u64, n: usize| rd0(s, a, n);
    for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
        let mut next = 0;
        for o in (0..b.words.len()).step_by(512) {
            if o < next || b.words[o..o + 2] == [0, 0] {
                continue;
            }
            let va = b.va + 4 * o as u64;
            let r = multi::read(&r, va);
            // Without a parse the stream still ends at its end word.
            let words = match &r {
                Ok(x) => x.stream_words,
                Err(_) => b.words[o..].iter().position(|&x| x == 0x0100_c020).map_or(2, |p| p + 1),
            };
            next = o + words;
            out.push(Stream { name: format!("{name} {va:#x}"), va, words, r });
        }
    }
    out
}

#[derive(Default)]
struct Score {
    streams: usize,
    whole: usize,
    draws: usize,
    most: usize,
    pipes: usize,
    /// (part) -> equal by origin (rule, pipeline, draw), different, unwritten by the rules
    parts: BTreeMap<Part, [usize; 5]>,
    diff: BTreeMap<(Part, usize), (usize, String)>,
}

impl Score {
    fn print(&self, t: &str) {
        println!("{t}: {} streams ({} whole), {} draws (most {}), pipelines at most {}", self.streams, self.whole, self.draws, self.most, self.pipes);
        println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", "part", "rule", "pipeline", "draw", "differ", "padding");
        let mut sum = [0; 5];
        for (p, n) in &self.parts {
            println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", format!("{p:?}"), n[0], n[1], n[2], n[3], n[4]);
            sum.iter_mut().zip(n).for_each(|(a, b)| *a += b);
        }
        println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", "all", sum[0], sum[1], sum[2], sum[3], sum[4]);
        for ((p, i), (n, e)) in &self.diff {
            println!("  differ {p:?} word {i}: {n}, e.g. {e}");
        }
    }
    fn differ(&self) -> usize {
        self.parts.values().map(|n| n[3]).sum()
    }
}

fn compare(sc: &mut Score, s: &Snapshot, name: &str, rec: &multi::Recorded) -> Result<usize, String> {
    let b = multi::build(&rec.pass, &rec.at)?;
    sc.streams += 1;
    sc.draws += rec.pass.draws.len();
    sc.most = sc.most.max(rec.pass.draws.len());
    sc.pipes = sc.pipes.max(rec.pass.pipes.len());
    let mut bad = 0;
    for bl in &b.blocks {
        let n = sc.parts.entry(bl.part).or_default();
        let t = rd(s, bl.va, bl.words.len());
        for (i, w) in bl.words.iter().enumerate() {
            let Some((x, o)) = *w else { n[4] += 1; continue };
            let v = t.as_ref().map(|t| t[i]);
            if v == Some(x) {
                n[o as usize] += 1;
            } else {
                n[3] += 1;
                bad += 1;
                let e = sc.diff.entry((bl.part, i)).or_insert_with(|| (0, format!("{name} draw {} at {:#x}: {x:08x}, recorded {v:08x?}", bl.draw, bl.va)));
                e.0 += 1;
            }
        }
    }
    sc.whole += (bad == 0) as usize;
    Ok(bad)
}

#[test]
fn ios_streams_built_again() {
    let g = grabs();
    if g.is_empty() {
        return println!("SKIP: no recorded grabs under $PVRSP");
    }
    let mut seen = HashSet::new();
    let mut sets = [Score::default(), Score::default()];
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for d in &g {
        let s = Snapshot::load_tri(d).unwrap();
        let held = d.to_string_lossy().contains("shadow103") || d.to_string_lossy().contains("shadow104");
        let name = d.iter().rev().take(3).map(|x| x.to_string_lossy().chars().take(9).collect::<String>()).collect::<Vec<_>>();
        for x in streams(&s, &format!("{}/{}", name[2], name[0])) {
            if !seen.insert(rd(&s, x.va, x.words).unwrap()) {
                continue;
            }
            let r = x.r.and_then(|r| compare(&mut sets[held as usize], &s, &x.name, &r));
            if let Err(e) = r {
                let k: String = if e.starts_with("memory") { "memory reused".into() } else { e.chars().take(60).collect() };
                out.entry(k).or_insert((0, format!("{}: {e}", x.name))).0 += 1;
            }
        }
    }
    sets[0].print("shadow101, 102 (rules read from these)");
    sets[1].print("shadow103, 104 (held out)");
    for (k, (n, e)) in &out {
        println!("not built: {n} {k}, e.g. {e}");
    }
    println!("different words: {} and {}", sets[0].differ(), sets[1].differ());
}

/// The same rules on the vendor captures of other jobs (captri: 32x32 and up, vertex formats, strides, firstIndex, base vertex,
/// viewports, up to 300 draws): what they were not read from.
#[test]
fn vendor_captures_built_again() {
    let Ok(p) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
    let mut sc = Score::default();
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for set in ["cap4", "cap5", "cap11", "cap17", "cap17/blind", "cap24", "cap24/blind", "vcomp", "vcomp2", "caphome1", "caphome2", "caphome3", "capimg1", "capst", "capmix2", "cap23"] {
        let mut v: Vec<_> = std::fs::read_dir(PathBuf::from(&p).join(set).join("out")).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|f| f.to_string_lossy().ends_with(".va.ta3d")).collect();
        v.sort();
        for f in v {
            let name = format!("{set}/{}", f.file_name().unwrap().to_string_lossy().trim_end_matches(".va.ta3d"));
            let s = Snapshot::load_va(&f).unwrap();
            let before = sc.differ();
            let r = multi::read(&|a, n| rd0(&s, a, n), 0xeb_0000_2000).and_then(|r| compare(&mut sc, &s, &name, &r));
            if let Err(e) = r {
                out.entry(e.chars().filter(|c| !c.is_ascii_digit()).take(60).collect()).or_insert((0, format!("{name}: {e}"))).0 += 1;
            } else if sc.differ() > before {
                println!("  {name}: {} words", sc.differ() - before);
            }
        }
    }
    sc.print("vendor captures");
    for (k, (n, e)) in &out {
        println!("not built: {n} {k}, e.g. {e}");
    }
}
