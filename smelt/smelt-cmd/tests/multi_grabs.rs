//! iOS's own render passes, as the vendor's driver wrote them, read into a draw list (`multi::read`), built again
//! (`multi::build`) and compared word for word. Recordings: $PVRSP/hybrid/shadow1/kick/shadow101..104/smelt-grab (never in git);
//! skipped without them. `cargo test --test multi_grabs -- --nocapture` prints the score.

use smelt_cmd::draws::Rect;
use smelt_cmd::multi::{self, Part, Place, Viewport};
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
    /// Draws by viewport form, and whether their vertex program has the position alone.
    viewports: BTreeMap<(&'static str, bool), usize>,
    /// Draws whose pipeline came from an earlier draw of the pass: their pipeline words are predicted, not copied.
    repeats: usize,
    /// (part) -> equal by origin (rule, pipeline, draw), different, unwritten by the rules
    parts: BTreeMap<Part, [usize; 5]>,
    diff: BTreeMap<(Part, usize), (usize, String)>,
    /// Distinct values of each field the caller sets, in passes that came out whole.
    values: BTreeMap<&'static str, std::collections::BTreeSet<i64>>,
}

impl Score {
    fn print(&self, t: &str) {
        println!("{t}: {} streams ({} whole), {} draws (most {}; {} with an earlier draw's pipeline), pipelines at most {}", self.streams, self.whole, self.draws, self.most, self.repeats, self.pipes);
        println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", "part", "rule", "pipeline", "draw", "differ", "padding");
        let mut sum = [0; 5];
        for (p, n) in &self.parts {
            println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", format!("{p:?}"), n[0], n[1], n[2], n[3], n[4]);
            sum.iter_mut().zip(n).for_each(|(a, b)| *a += b);
        }
        println!("  {:<14}{:>10}{:>10}{:>10}{:>8}{:>10}", "all", sum[0], sum[1], sum[2], sum[3], sum[4]);
        println!("  viewports (form, position only): {:?}", self.viewports);
        for (f, v) in &self.values {
            println!("  {f}: {} values, {:?}", v.len(), v.iter().take(24).collect::<Vec<_>>());
        }
        for ((p, i), (n, e)) in &self.diff {
            println!("  differ {p:?} word {i}: {n}, e.g. {e}");
        }
    }
    fn differ(&self) -> usize {
        self.parts.values().map(|n| n[3]).sum()
    }
}

/// The pass built somewhere else: at places equal mod 2 KiB only the words that name an address change, each by its own shift; at other
/// places the blocks fall differently, and reading them back gives the same pass.
fn moved(s: &Snapshot, name: &str, rec: &multi::Recorded, b: &multi::Built) -> Result<(), String> {
    if rec.pass.prologue.is_some() {
        return Ok(());
    }
    let d = Place { stream: 0x10_0000, consts: 0x4000_0000, pds_data: 0x80_0000 };
    let to = Place { stream: rec.at.stream + d.stream, consts: rec.at.consts + d.consts, pds_data: rec.at.pds_data + d.pds_data };
    let m = multi::build(&rec.pass, &to)?;
    assert_eq!(m.blocks.len(), b.blocks.len());
    let shifts = [d.consts, d.consts >> 2, d.consts >> 3, d.pds_data, d.stream >> 3];
    for (x, y) in b.blocks.iter().zip(&m.blocks) {
        assert!([d.stream, d.consts, d.pds_data].contains(&(y.va - x.va)), "{name} {:?}", x.part);
        for (i, (p, q)) in x.words.iter().zip(&y.words).enumerate() {
            let (Some((p, _)), Some((q, o))) = (p, q) else { assert_eq!(p, q); continue };
            assert!(p == q || *o == multi::Origin::Rule && shifts.contains(&(q.wrapping_sub(*p) as u64)), "{name} {:?} word {i}: {p:08x} -> {q:08x}", x.part);
        }
    }
    let to = Place { stream: 0xeb_1000_0000, consts: 0x83_0000_0000, pds_data: 0xda_1000_0000 };
    let mut n = Snapshot::default();
    for (va, words) in [(to.stream, 0x4_0000), (to.consts, 0x10_0000), (to.pds_data, 0x4_0000)] {
        n.bufs.push(smelt_cmd::snap::Buf { va, flags: 0, words: vec![0; words] });
    }
    for bl in &multi::build(&rec.pass, &to)?.blocks {
        let (i, at) = n.find(bl.va, bl.words.len()).unwrap();
        for (k, w) in bl.words.iter().enumerate() {
            let old = std::mem::replace(&mut n.bufs[i].words[at + k], w.map_or(0, |w| w.0));
            assert_eq!(old, 0, "{name}: {:?} written over another block", bl.part);
        }
    }
    let r = multi::read(&|a, k| rd0(&n, a, k).or_else(|| rd0(s, a, k)), to.stream).map_err(|e| format!("moved: {e}"))?;
    // A push block nobody reads is not found again.
    assert_eq!((r.pass.draws.len(), &r.pass.pipes), (rec.pass.draws.len(), &rec.pass.pipes), "{name}");
    assert!(r.pass == rec.pass && r.at == to, "{name}: another pass at another place");
    Ok(())
}

fn compare(sc: &mut Score, s: &Snapshot, name: &str, rec: &multi::Recorded) -> Result<usize, String> {
    let b = multi::build(&rec.pass, &rec.at)?;
    sc.streams += 1;
    sc.draws += rec.pass.draws.len();
    sc.most = sc.most.max(rec.pass.draws.len());
    sc.pipes = sc.pipes.max(rec.pass.pipes.len());
    for d in &rec.pass.draws {
        let r = d.viewport.rect.map(|x| [x & 0xffff, x >> 16]);
        let v = |x: Viewport| x == d.viewport;
        let form = if v(Viewport::flipped(r[0][1], r[1][1] / 2)) {
            "flipped"
        } else if v(Viewport::of(Rect { x: r[0][0], y: r[1][0], w: r[0][1] - r[0][0], h: r[1][1] - r[1][0] })) {
            "upright"
        } else {
            "neither"
        };
        let st = rec.pass.pipes[d.pipe].state;
        *sc.viewports.entry((form, st.outputs >> 24 == 4)).or_default() += 1;
    }
    let mut bad = 0;
    for w in b.blocks.iter().filter(|x| matches!(x.part, Part::StreamVertex) && x.draw > 0) {
        sc.repeats += rec.pass.draws[..w.draw].iter().any(|d| d.pipe == rec.pass.draws[w.draw].pipe) as usize;
    }
    moved(s, name, rec, &b)?;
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
    if bad == 0 {
        let p = &rec.pass;
        for (k, d) in p.draws.iter().enumerate() {
            let mut v = |f, x: i64| sc.values.entry(f).or_default().insert(x);
            if let Some(i) = d.index {
                v("index bits", i.bits as i64);
                v("index address mod 256", i.va as i64 & 0xff);
                v("first index", d.first as i64);
                v("base vertex", d.base_vertex as i64);
            } else {
                v("first vertex", d.first as i64);
                v("fourth word without indices", d.base_vertex as i64);
            }
            v("instances", d.instances as i64);
            v("scissors", (d.scissor.x as i64) << 48 | (d.scissor.y as i64) << 32 | (d.scissor.w as i64) << 16 | d.scissor.h as i64);
            v("bindings", d.buffers.len() as i64);
            d.buffers.iter().for_each(|b| { v("stride", b.stride as i64); });
            p.pipes[d.pipe].fetch.fetches.iter().for_each(|f| { v("attribute offset", f.offset as i64); });
            if k > 0 && p.draws[k - 1].viewport != d.viewport {
                v("draws with a new viewport", k as i64);
            }
        }
        sc.values.entry("pipelines in a pass").or_default().insert(p.pipes.len() as i64);
    }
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
    let (mut fetches, mut ends, mut strides) = (0, HashSet::new(), HashSet::new());
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for d in &g {
        let s = Snapshot::load_tri(d).unwrap();
        let second = d.to_string_lossy().contains("shadow103") || d.to_string_lossy().contains("shadow104");
        let name = d.iter().rev().take(3).map(|x| x.to_string_lossy().chars().take(9).collect::<String>()).collect::<Vec<_>>();
        let all = streams(&s, &format!("{}/{}", name[2], name[0]));
        // Memory of the streams that read whole, to see who reused the others'.
        let mut used = Vec::new();
        for r in all.iter().filter_map(|x| x.r.as_ref().ok()) {
            if let Ok(b) = multi::build(&r.pass, &r.at) {
                for v in r.pass.draws.iter().flat_map(|d| &d.buffers) {
                    fetches += 1;
                    ends.insert(v.va + v.size as u64);
                    strides.insert(v.stride);
                }
                used.extend([(r.at.consts, b.consts_bytes), (r.at.pds_data, b.pds_bytes)]);
            }
        }
        for x in all {
            if !seen.insert(rd(&s, x.va, x.words).unwrap()) {
                continue;
            }
            let r = x.r.and_then(|r| compare(&mut sets[second as usize], &s, &x.name, &r));
            if let Err(e) = r {
                let k: String = if e.starts_with("memory") {
                    let w = rd(&s, x.va, x.words).unwrap();
                    let mut a: Vec<u64> = w.windows(2).filter(|w| w[1] & 0xff00_0fff == 0x0100_0020).map(|w| 0x80_0000_0000 + ((w[0] as u64) << 2)).collect();
                    a.extend(w.windows(6).filter(|w| w[1] == 0x0402_7e00 || w[..2] == [0x0800_0000, 0x0480_0000]).map(|w| 0xda_0000_0000 + w[4] as u64));
                    let taken = a.iter().any(|&a| used.iter().any(|&(b, n)| b <= a && a < b + n));
                    let e: Vec<&str> = e.split_whitespace().skip(1).take(3).filter(|w| w.starts_with("0xed") || w.chars().all(|c| c.is_alphabetic())).collect();
                    format!("memory, {}: {}", if taken { "now another stream's" } else { "owner not known" }, e.join(" "))
                } else {
                    e.chars().take(60).collect()
                };
                out.entry(k).or_insert((0, format!("{}: {e}", x.name))).0 += 1;
            }
        }
    }
    sets[0].print("shadow101, 102");
    sets[1].print("shadow103, 104");
    for (k, (n, e)) in &out {
        println!("not built: {n} {k}, e.g. {e}");
    }
    println!("different words: {} and {}", sets[0].differ(), sets[1].differ());
    println!("vertex buffers: {fetches} bound, strides {strides:x?}, all end at one of {ends:x?}");
    // The size word runs to the end of the buffer: thousands of addresses, a handful of ends, each on a page.
    assert!(fetches > 100 * ends.len() && ends.iter().all(|e| e % 0x1000 == 0));
    // Two passes start with a draw that reuses the last pass's fragment data block (DRAWS-NOTES, multi.rs): 39 words.
    assert!(sets[0].differ() + sets[1].differ() <= 39 && sets[0].streams + sets[1].streams - sets[0].whole - sets[1].whole <= 2);
}

/// The same rules on the vendor captures of other jobs (captri: 32x32 and up, vertex formats, strides, firstIndex, base vertex,
/// viewports, up to 300 draws): what they were not read from.
#[test]
fn vendor_captures_built_again() {
    let Ok(p) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
    let mut sc = Score::default();
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut sets: Vec<String> = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("cap") || n.starts_with("vcomp")).flat_map(|n| [format!("{n}/blind"), n]).collect();
    sets.sort();
    for set in sets {
        let mut v: Vec<_> = std::fs::read_dir(PathBuf::from(&p).join(&set).join("out")).into_iter().flatten().flatten().map(|e| e.path())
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
    assert_eq!(sc.differ(), 0);
}
