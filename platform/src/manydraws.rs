//! From the vendor's scratch compiles ([`vcown::find`]) to a pass of many draws (`smelt_cmd::multi`): every pipeline's program blocks
//! put once into memory of ours, the words that name them repointed, and the pipeline read out for `multi::build`.
//!
//! `vcown::place_many` cannot do this: it chains whole scratch draws, so two draws of one pipeline share a push block, only one draw's
//! blocks are moved, and it has no vertex buffers, records or scissors. Here nothing of a scratch draw is kept but its programs
//! and what `multi::Pipeline` holds; the draws come from the guest.
//!
//! Nothing here is wired into the live path. The calls to add are in `UI-PASSES-PLAN.md`, "Steps 4 and 5: built".

use std::collections::{BTreeMap, HashMap};

use smelt_cmd::multi;

use crate::vcown::VendorFound;

const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;
const IND: u64 = 0xed_0000_0000;
const GEN: u64 = 0x80_0000_0000;
const STREAM: u64 = 0xeb_0000_2000;
const PDS_PAGE: u64 = 0xda_0002_0000;
/// Blocks keep their address bits below this: 0xed word 1 names code by >> 8, with bit 7 in word 0 bit 31.
const STEP: u64 = 0x100;
/// The ways a USC program ends (`vcown`): the end word, or a last-task word.
const USC_ENDS: [u32; 4] = [0x8000_031c, 0x8000_071c, 0x8000_0b1c, 0x8000_0f1c];

/// Memory of ours for program blocks: PDS code, USC code, and entries of the 0xed table. The caller maps it and keeps it free of
/// anything else, also of the pass's own programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arena {
    pub pds: (u64, u64),
    pub usc: (u64, u64),
    /// First and end index in the 0xed table (12 bits).
    pub entries: (u32, u32),
}

/// The program blocks of a pass's pipelines, each placed once.
#[derive(Clone, Debug)]
pub struct Programs {
    arena: Arena,
    /// What was placed: (the vendor's address, its words and those of every block they name) -> ours. The words alone do not say which
    /// programs a descriptor names: the driver gives an address out again, and in another process it is another program's.
    done: HashMap<(u64, Vec<u32>), u64>,
    /// Blocks to write: address, words. Also those nobody uses any more, until their room is given to others.
    pub blocks: Vec<(u64, Vec<u32>)>,
    /// Another number whenever `blocks` changes, never one used before.
    pub stamp: u64,
    /// The room each block has, by its address.
    rooms: BTreeMap<u64, Room>,
}

/// What a block's place takes up, slots left free after it included, and how many pipelines name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room {
    from: u64,
    end: u64,
    users: u32,
}

/// How an error of [`Programs::add`] begins that [`Programs::release`] of other pipelines may lift.
pub const FULL: &str = "refused: the program areas are full";

/// One compile, ready for `multi::build`.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    pub pipeline: multi::Pipeline,
    /// The scratch draw's push block (64 words): `pushbind::write` keeps some of its words (the zero range's address, the shader's own
    /// samplers, a colour read in place). Empty if no program reads one.
    pub push: Vec<u32>,
    /// Its blocks' addresses, for [`Programs::release`].
    pub places: Vec<u64>,
}

fn stamp() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Programs {
    pub fn new(arena: Arena) -> Programs {
        Programs { arena, done: HashMap::new(), blocks: Vec::new(), stamp: stamp(), rooms: BTreeMap::new() }
    }

    /// A pipeline is not used any more ([`Compiled::places`]). Its blocks stay as they are, and a pipeline of the same programs finds them again, until the
    /// areas are full: then others get the room. A job made before that has its own copy; `uisession` never runs another program where a slot had one.
    pub fn release(&mut self, places: &[u64]) {
        for a in places {
            if let Some(r) = self.rooms.get_mut(a) { r.users = r.users.saturating_sub(1) }
        }
    }

    /// The smallest run of rooms next to each other that nobody uses with `bytes` in it, taken out: where it starts and ends.
    fn reuse(&mut self, heap: u64, bytes: u64) -> Option<(u64, u64)> {
        let mut runs: Vec<(u64, u64)> = Vec::new();
        let mut free: Vec<(u64, u64)> = self.rooms.iter().filter(|(a, r)| *a >> 32 == heap >> 32 && r.users == 0).map(|(_, r)| (r.from, r.end)).collect();
        free.sort();
        for (a, e) in free {
            match runs.last_mut() {
                Some(r) if r.1 == a => r.1 = e,
                _ => runs.push((a, e)),
            }
        }
        let (from, end) = runs.into_iter().filter(|r| r.1 - r.0 >= bytes).min_by_key(|r| r.1 - r.0)?;
        // What is not needed stays a room of its own, without a block.
        let to = from + bytes;
        let gone: Vec<u64> = self.rooms.iter().filter(|(a, r)| *a >> 32 == heap >> 32 && r.users == 0 && r.from < to && from < r.end).map(|(a, _)| *a).collect();
        let last = gone.iter().map(|a| self.rooms[a].end).max()?;
        for a in &gone { self.rooms.remove(a); }
        self.done.retain(|_, a| !gone.contains(a));
        self.blocks.retain(|(a, _)| !gone.contains(a));
        self.stamp = stamp();
        if to < last { self.rooms.insert(to, Room { from: to, end: last, users: 0 }); }
        debug_assert!(last <= end);
        Some((from, to))
    }

    /// Whole pages to the end of the PDS and USC programs placed so far, and a page more where the arena has one.
    pub fn ends(&self) -> (u64, u64) {
        let of = |r: (u64, u64)| (r.0.next_multiple_of(0x1000) + 0x1000).min(r.1);
        (of(self.arena.pds), of(self.arena.usc))
    }

    fn take(&mut self, a: u64, bytes: u64) -> Result<u64, String> {
        let usc = a >> 32 == USC >> 32;
        let r = if usc { &mut self.arena.usc } else { &mut self.arena.pds };
        let from = r.0.next_multiple_of(STEP);
        // A USC program keeps a slot after it free: the hardware fetches past the end word.
        let size = (a % STEP + bytes + if usc { STEP } else { 0 }).next_multiple_of(STEP);
        let (from, end) = if from + size <= r.1 {
            r.0 = from + size;
            (from, from + size)
        } else {
            let most = r.1;
            self.reuse(a, size).ok_or_else(|| format!("{FULL}: {bytes:#x} bytes at {from:#x} (ends at {most:#x})"))?
        };
        self.rooms.insert(from + a % STEP, Room { from, end, users: 1 });
        Ok(from + a % STEP)
    }

    /// Puts a block of ours beside them, never shared, at the low address bits of `like` (`uiown`).
    pub(crate) fn place(&mut self, like: u64, words: Vec<u32>) -> Result<u64, String> {
        let to = self.take(like, 4 * words.len() as u64)?;
        self.blocks.push((to, words));
        self.stamp = stamp();
        Ok(to)
    }

    /// Starts further on in the arena, clear of a recorded job of ours that lies at its start and is read as a compile.
    #[cfg(test)]
    pub(crate) fn skip(&mut self) {
        self.arena.pds.0 += 0x1_0000;
        self.arena.usc.0 += 0x10_0000;
        self.arena.entries.0 += 0x40;
    }

    /// The rooms somebody uses.
    #[cfg(test)]
    pub(crate) fn used(&self) -> Vec<u64> {
        self.rooms.iter().filter(|(_, r)| r.users > 0).map(|(a, _)| *a).collect()
    }

    /// The next free 0xed entry, with these words.
    pub(crate) fn place_entry(&mut self, words: [u32; 4]) -> Result<u64, String> {
        let to = self.entry()?;
        self.blocks.push((to, words.to_vec()));
        self.stamp = stamp();
        Ok(to)
    }

    fn entry(&mut self) -> Result<u64, String> {
        let i = self.arena.entries.0;
        let to = if i < self.arena.entries.1 && i <= 0xfff {
            self.arena.entries.0 += 1;
            IND + 16 * i as u64
        } else {
            self.reuse(IND, 16).ok_or_else(|| format!("{FULL}: no free 0xed entry below {:#x}", self.arena.entries.1))?.0
        };
        self.rooms.insert(to, Room { from: to, end: to + 16, users: 1 });
        Ok(to)
    }

    /// Places `f`'s programs (those not yet there) and gives its pipeline, naming them where they are now.
    /// On an error nothing is kept of `f`.
    pub fn add(&mut self, f: &VendorFound) -> Result<Compiled, String> {
        let saved = self.clone();
        self.add_all(f).inspect_err(|_| *self = saved)
    }

    fn add_all(&mut self, f: &VendorFound) -> Result<Compiled, String> {
        // The program blocks, as the words that name them say.
        let mut starts: Vec<(u64, u64)> = f.links.iter().filter(|l| l.end > l.start).map(|l| (l.start, l.end)).collect();
        starts.sort();
        starts.dedup();
        if let Some(w) = starts.windows(2).find(|w| w[1].0 < w[0].1) {
            // The end is the first end word found (`vcown`), so one not known yet makes the first block run into the second: then both end at the same
            // place, and the last words before the second are the first one's end.
            let before = Memory::of(f).strict(w[1].0 - 32, 8);
            let by: Vec<_> = f.links.iter().filter(|l| [w[0].0, w[1].0].contains(&l.start)).map(|l| format!("{:#x} names {:#x}", l.ptr, l.start)).collect();
            return Err(format!("refused: program blocks {:#x}..{:#x} and {:#x}..{:#x} overlap; before the second {before:08x?}; {}", w[0].0, w[0].1, w[1].0, w[1].1, by.join(", ")));
        }
        let mut m = Memory::of(f);
        // A block's words, then those of the blocks named by words in it.
        fn whole(f: &VendorFound, m: &Memory, a: u64, e: u64, depth: u32, out: &mut Vec<u32>) -> Option<()> {
            out.extend(m.strict(a, ((e - a) / 4) as usize)?);
            let mut named: Vec<_> = f.links.iter().filter(|l| l.end > l.start && a <= l.ptr && l.ptr < e && l.start != a).map(|l| (l.ptr, l.start, l.end)).collect();
            named.sort();
            named.dedup();
            // Entry, descriptor or code, program: three steps.
            for (_, s, e) in named {
                out.extend([s as u32, (s >> 32) as u32, (e - s) as u32]);
                if depth == 0 {
                    return None;
                }
                whole(f, m, s, e, depth - 1, out)?;
            }
            Some(())
        }
        let key = |m: &Memory, a: u64, e: u64| {
            let mut w = Vec::new();
            whole(f, m, a, e, 8, &mut w).map(|()| (a, w)).ok_or_else(|| format!("refused: a program {a:#x} names is not in the compile"))
        };
        let mut moves: Vec<(u64, u64, u64)> = Vec::new();
        let mut fresh = Vec::new();
        for &(a, e) in &starts {
            let w = m.strict(a, ((e - a) / 4) as usize).ok_or_else(|| format!("refused: program {a:#x}..{e:#x} is not in the compile"))?;
            if a >> 32 == USC >> 32 && !w.last().is_some_and(|x| USC_ENDS.contains(x)) {
                return Err(format!("refused: USC program {a:#x} has no end word in its {:#x} bytes (find reads 2 KiB)", e - a));
            }
            let key = key(&m, a, e)?;
            let to = match self.done.get(&key) {
                Some(&to) => {
                    self.rooms.get_mut(&to).ok_or("refused: a program without a place")?.users += 1;
                    to
                }
                None => {
                    let to = self.take(a, e - a)?;
                    fresh.push((to, e - a));
                    self.done.insert(key, to);
                    to
                }
            };
            moves.push((a, to, e - a));
        }
        // The 0xed entry: one per pipeline, the state names it by index.
        let st = f.state_block;
        let bytes = (f.vdm.get(19).ok_or("refused: compile without a stream")? >> 12 & 0xfff) as usize;
        let header = m.strict(st, bytes / 4).ok_or("refused: state block not in the compile")?;
        if header[0] != 0x00ff_0d87 {
            return Err(format!("refused: compile's state header {:08x} (00ff0d87 in every scratch draw)", header[0]));
        }
        let old = (header[5] & 0xfff) as u64;
        m.strict(IND + 16 * old, 4).ok_or("refused: 0xed entry not in the compile")?;
        let ekey = key(&m, IND + 16 * old, IND + 16 * old + 16)?;
        let entry = match self.done.get(&ekey) {
            Some(&to) => {
                self.rooms.get_mut(&to).ok_or("refused: an entry without a place")?.users += 1;
                to
            }
            None => {
                let to = self.entry()?;
                fresh.push((to, 16));
                self.done.insert(ekey, to);
                to
            }
        };
        moves.push((IND + 16 * old, entry, 16));
        let to = |a: u64| moves.iter().find(|m| m.0 <= a && a < m.0 + m.2).map_or(a, |m| a - m.0 + m.1);
        let read = |m: &Memory| moves.iter().map(|&(a, _, len)| m.strict(a, (len / 4) as usize)).collect::<Option<Vec<_>>>().ok_or("refused: a program is not in the compile");
        let as_compiled = read(&m)?;
        // Everything named by a link is repointed, in the block's old place; then the blocks go to their new one.
        for l in &f.links {
            if l.end == l.start {
                continue;
            }
            let heap = if l.start >> 32 == USC >> 32 { USC } else { PDS };
            let (was, now) = (((l.start - heap) >> l.shift) as u32, ((to(l.start) - heap) >> l.shift) as u32);
            let x = m.strict(l.ptr, 1).ok_or_else(|| format!("refused: the word at {:#x} that names {:#x} is not in the compile", l.ptr, l.start))?[0];
            // A block two links name through one word is done after the first.
            if x & l.mask == now & l.mask && was != now {
                continue;
            }
            if x & l.mask != was {
                return Err(format!("refused: the word at {:#x} ({x:#x}) does not name {:#x}", l.ptr, l.start));
            }
            m.put(l.ptr, x & !l.mask | now);
        }
        m.put(st + 4 * 5, header[5] & !0xfff | ((entry - IND) / 16) as u32);
        // All of them are read before the first is put down: the driver's own places reach into our arena once a process has compiled enough (0xe000400000
        // on), and a block read after another was put there had that one's words in it (step3h: a pixel program with this pipeline's vertex program inside).
        let blocks = read(&m)?;
        for ((&(a, n, len), w), was) in moves.iter().zip(blocks).zip(&as_compiled) {
            // Nothing but the words that name a block may have changed.
            if let Some(i) = (0..w.len()).find(|&i| w[i] != was[i] && a + 4 * i as u64 != st + 4 * 5 && !f.links.iter().any(|l| l.ptr == a + 4 * i as u64)) {
                return Err(format!("refused: program {a:#x}: word {i} is {:08x}, compiled as {:08x}", w[i], was[i]));
            }
            if fresh.contains(&(n, len)) {
                self.blocks.push((n, w.clone()));
                self.stamp = stamp();
            }
            m.add(n, w);
        }
        let r = multi::read(&|a, n| m.read(a, n), STREAM)?;
        // The compile's constants start its own buffer, the push block first (every live and captri compile).
        if r.at.consts != st & !0xfff {
            return Err(format!("refused: push block at {:#x}, the compile's constants start at {:#x}", r.at.consts, st & !0xfff));
        }
        let (mut pipes, mut draws) = (r.pass.pipes, r.pass.draws);
        if pipes.len() != 1 || draws.len() != 1 {
            return Err(format!("refused: {} draws in one compile", draws.len()));
        }
        Ok(Compiled { pipeline: pipes.remove(0), push: draws.remove(0).push.unwrap_or_default(), places: moves.iter().map(|m| m.1).collect() })
    }
}

/// The 0x80 memory a pipeline reads that is neither its push block nor its literals: (address, bytes), for the caller to map with the
/// compile's words (`VendorFound::bufs` holds them).
pub fn needs(p: &multi::Pipeline) -> Vec<(u64, u32)> {
    let mut v: Vec<_> = p.shared_dma.iter().chain(&p.frag_dma).filter_map(|d| match d.src {
        multi::Src::Va(a) => Some((a, 4 * d.words)),
        _ => None,
    }).collect();
    v.sort();
    v.dedup();
    v
}

/// The words of a compile by address; the last one added wins.
struct Memory {
    runs: Vec<(u64, Vec<u32>)>,
}

impl Memory {
    fn of(f: &VendorFound) -> Memory {
        // Whole pages first: a block has gaps that no range names (the per-pixel descriptor's, + 8 to + 0x20).
        let mut runs: Vec<(u64, Vec<u32>)> = f.pages.iter().chain(&f.bufs).map(|b| (b.va, b.words.clone())).collect();
        runs.push((PDS_PAGE, f.pds_page.clone()));
        runs.extend(f.draw.iter().chain(&f.pds_data).filter(|(r, _)| r.start >> 32 != STREAM >> 32).map(|(r, w)| (r.start & !3, w.clone())));
        runs.push((STREAM, f.vdm.clone()));
        Memory { runs }
    }
    fn word(&self, a: u64) -> Option<u32> {
        self.runs.iter().rev().find(|(b, w)| *b <= a && a < b + 4 * w.len() as u64).map(|(b, w)| w[((a - b) / 4) as usize])
    }
    fn strict(&self, a: u64, n: usize) -> Option<Vec<u32>> {
        (0..n as u64).map(|i| self.word(a + 4 * i)).collect()
    }
    /// PDS data is held to its exact length: zeros follow it.
    fn read(&self, a: u64, n: usize) -> Option<Vec<u32>> {
        if a >> 32 == PDS >> 32 && self.word(a).is_some() {
            return Some((0..n as u64).map(|i| self.word(a + 4 * i).unwrap_or(0)).collect());
        }
        self.strict(a, n)
    }
    fn put(&mut self, a: u64, x: u32) {
        for (b, w) in &mut self.runs {
            if *b <= a && a < *b + 4 * w.len() as u64 {
                w[((a - *b) / 4) as usize] = x;
            }
        }
    }
    fn add(&mut self, a: u64, w: Vec<u32>) {
        self.runs.push((a, w));
    }
}

/// `b`'s words as writes, the padding left out: what goes over the base's memory next to [`Programs::blocks`].
pub fn writes(b: &multi::Built) -> Vec<(u64, Vec<u32>)> {
    let mut v = Vec::new();
    for bl in &b.blocks {
        let mut run: Option<(u64, Vec<u32>)> = None;
        for (i, w) in bl.words.iter().enumerate() {
            match (w, &mut run) {
                (Some((x, _)), Some(r)) => r.1.push(*x),
                (Some((x, _)), None) => run = Some((bl.va + 4 * i as u64, vec![*x])),
                (None, _) => v.extend(run.take()),
            }
        }
        v.extend(run);
    }
    v
}

/// The TA +0x18 state record's words 0 and 2 for this pass: the first chunk pair >> 3 and the count word less 2 (DRAWS-NOTES rules 4 and 14:
/// cap17 and cap24 up to 300 draws in `smelt-cmd/tests/draws17.rs`, `draws24.rs`; the kicks of the live grabs in the test below).
///
/// The first chunk pair is the stream's own {offset / 8, length / 8}: `vcown::place` step 6, which writes the base's words over it, must
/// not run on a pass of ours. A one-draw length there would cut the stream.
pub fn state_record(b: &multi::Built) -> [u32; 2] {
    [((b.term + 0x10 - GEN) >> 3) as u32, (b.term + 4 * (b.count_word as u64 - 2)) as u32]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vcown;
    use smelt_cmd::multi::{Draw, Index, Pass, Pipeline, Place, Topology, Viewport};
    use smelt_cmd::draws::Rect;
    use smelt_cmd::snap::{Buf, Snapshot};
    use smelt_cmd::vfetch::Buffer;
    use std::path::PathBuf;

    const ARENA: Arena = Arena { pds: (0xda_0010_0000, 0xda_0011_0000), usc: (0xe0_0040_0000, 0xe0_0050_0000), entries: (0x400, 0x440) };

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
        let b = s.bufs.iter().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64)?;
        let at = ((a - b.va) / 4) as usize;
        let mut v = b.words[at..(at + n).min(b.words.len())].to_vec();
        v.resize(n, 0);
        (a % 4 == 0).then_some(v)
    }

    /// A USC program's words from a start word (address >> 2) to its end word.
    fn usc(r: &dyn Fn(u64, usize) -> Option<Vec<u32>>, start: u32) -> Option<Vec<u32>> {
        let a = USC + ((start as u64) << 2);
        let mut w = Vec::new();
        while w.len() < 0x1000 {
            let x = r(a + 4 * w.len() as u64, 1)?[0];
            w.push(x);
            if USC_ENDS.contains(&x) {
                return Some(w);
            }
        }
        None
    }

    /// The vertex and the per-pixel program of a pipeline.
    fn programs(r: &dyn Fn(u64, usize) -> Option<Vec<u32>>, p: &Pipeline) -> Option<[Vec<u32>; 2]> {
        let e = r(IND + 16 * (p.state.ed & 0xfff) as u64, 1)?[0] & !(1 << 31);
        let d = r(PDS + ((e as u64) << 4), 1)?[0];
        Some([usc(r, p.vertex_data[p.vertex_data.len() - 2])?, usc(r, d)?])
    }

    /// The compiles of all boots in one session, in both orders: each pipeline runs the programs of its own compile, whatever else has the same
    /// addresses. (Before the key held what a block names, an equal descriptor of another boot was taken with its programs.)
    #[test]
    fn compiles_of_several_boots_keep_their_own_programs() {
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let found: Vec<_> = g.iter().filter_map(|d| vcown::find_programs(&Snapshot::load_tri(d).unwrap()).ok()).collect();
        let wide = Arena { entries: (0x100, 0x1a9), ..ARENA };
        let read = |blocks: &[(u64, Vec<u32>)], p: &Pipeline| programs(&|a, n| blocks.iter().find(|(b, w)| *b <= a && a + 4 * n as u64 <= b + 4 * w.len() as u64).map(|(b, w)| w[((a - b) / 4) as usize..][..n].to_vec()), p).unwrap();
        for order in [(0..found.len()).collect::<Vec<_>>(), (0..found.len()).rev().collect()] {
            let mut all = Programs::new(wide);
            let made: Vec<_> = order.iter().map(|&i| (i, all.add(&found[i]).unwrap())).collect();
            for (i, c) in &made {
                let mut alone = Programs::new(wide);
                let own = alone.add(&found[*i]).unwrap();
                assert_eq!(read(&all.blocks, &c.pipeline), read(&alone.blocks, &own.pipeline), "{:?}", g[*i]);
            }
        }
        // Two compiles alike but for the pixel program, at the same addresses, as a process of its own may have them.
        let a = &found[0];
        let mut b = a.clone();
        let l = a.links.iter().find(|l| l.start == a.fragment.0).unwrap();
        for (r, w) in b.draw.iter_mut().filter(|(r, _)| r.start <= l.start && l.start < r.end) {
            w[((l.start - (r.start & !3)) / 4) as usize] ^= 1 << 20;
        }
        for p in b.pages.iter_mut().chain(&mut b.bufs).filter(|p| p.va <= l.start && l.start < p.va + 4 * p.words.len() as u64) {
            p.words[((l.start - p.va) / 4) as usize] ^= 1 << 20;
        }
        let mut both = Programs::new(wide);
        let (pa, pb) = (both.add(a).unwrap(), both.add(&b).unwrap());
        let (ua, ub) = (read(&both.blocks, &pa.pipeline), read(&both.blocks, &pb.pipeline));
        assert_eq!((ua[0] == ub[0], ua[1][0] ^ ub[1][0]), (true, 1 << 20), "the second runs its own pixel program");
        println!("{} compiles of four boots, {} blocks", found.len(), both.blocks.len());
    }

    /// The driver gives back the memory of the process's first jobs at some point (all3, all7). A compile whose own data lies elsewhere is the same without
    /// those pages; one that has its data there is refused, as is the single draw's `find`, which takes the pages along.
    #[test]
    fn a_compile_does_not_need_the_first_jobs_pages() {
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let (mut same, mut there) = (0, 0);
        for d in &g {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let s = Snapshot::load_tri(d).unwrap();
            let Ok(f) = vcown::find_programs(&s) else { continue };
            for gone in [vec![0xda_0001_f000u64], vec![PDS_PAGE], vec![0xda_0001_f000, PDS_PAGE]] {
                let mut t = s.clone();
                t.bufs = s.bufs.iter().flat_map(|b| {
                    let page = |i: usize| b.va + 0x1000 * i as u64;
                    if !gone.iter().any(|a| b.va <= *a && *a < b.va + 4 * b.words.len() as u64) { return vec![b.clone()] }
                    b.words.chunks(0x400).enumerate().filter(|(i, _)| !gone.contains(&page(*i))).map(|(i, w)| Buf { va: page(i), flags: b.flags, words: w.to_vec() }).collect()
                }).collect();
                assert!(gone.iter().all(|a| t.find(*a, 1).is_none()), "{n}");
                // Where the draw itself has something in the pages, nothing may stand in for it.
                let own = f.draw.iter().chain(&f.pds_data).any(|(r, _)| gone.iter().any(|a| r.start < a + 0x1000 && *a < r.end)) || gone.contains(&PDS_PAGE) && f.shared.0 < 0x1000;
                match vcown::find_programs(&t) {
                    Ok(h) if !own => {
                        assert_eq!(h.pds_page.is_empty(), gone.contains(&PDS_PAGE), "{n}");
                        let add = |f: &VendorFound| { let mut p = Programs::new(ARENA); p.add(f).map(|c| (c, p.blocks)) };
                        assert!(add(&f) == add(&h), "{n}: another compile without {gone:x?}");
                        same += 1;
                    }
                    Err(e) if own => { assert!(e.contains("not mapped"), "{n}: {e}"); there += 1 }
                    r => panic!("{n} without {gone:x?}: own {own}, {:?}", r.map(drop)),
                }
                assert!(vcown::find(&t).is_err(), "{n}: the single draw takes the pages along");
            }
        }
        println!("{same} compiles without the first jobs' pages, {there} that have their data there");
        assert!(same > 0);
    }

    /// A compile needs no memory but what its own draw reaches. The driver gives the buffers of the process's first jobs back one after the other, and each that the
    /// reader still wanted ended the grabs of a process for good: the PDS data page, the word of the vertex output (all3, all7), the first stream (set6, planes1). So
    /// the reader is given what it asks for, as on the phone, but for one page: the compile stays the same, or the page is the draw's own. The first stream in every
    /// grab, every page it asks for in two of them; in all it takes eight minutes and was right (2026-12-24).
    #[cfg(feature = "hybrid")]
    #[test]
    fn a_compile_needs_only_what_its_draw_reaches() {
        const STREAM: u64 = 0xeb_0000_2000;
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let end = |b: &Buf| b.va + 4 * b.words.len() as u64;
        let (mut pages, mut own, mut streams, mut swept, mut bad) = (0, 0, 0, 0, Vec::new());
        for d in &g {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let s = Snapshot::load_tri(d).unwrap();
            let compile = |f: &VendorFound| { let mut p = Programs::new(ARENA); p.add(f).map(|c| (c, p.blocks)) };
            let Some(want) = vcown::find_programs(&s).ok().and_then(|f| compile(&f).ok()) else { continue };
            // The streams and the kick's record are there from the start (`IoctlLog::read_for`).
            let record = vcown::ta_record_va(&s).unwrap() & !0xfff;
            let read = |find: crate::vendorgrab::Find, gone: u64| {
                let mut asked = std::collections::BTreeSet::new();
                let mut give = |b: &Buf, lo: u64, hi: u64| {
                    asked.extend((lo & !0xfff..hi).step_by(0x1000));
                    Buf { va: lo, flags: b.flags, words: b.words[((lo - b.va) / 4) as usize..((hi - b.va) / 4) as usize].to_vec() }
                };
                let mut t = Snapshot { parts: s.parts.clone(), ..Default::default() };
                for b in &s.bufs {
                    let whole = b.va >> 32 == STREAM >> 32;
                    for p in (b.va..end(b)).step_by(0x1000).filter(|p| (whole || *p == record) && *p != gone) {
                        t.bufs.push(give(b, p, (p + 0x1000).min(end(b))));
                    }
                }
                let r = vcown::find_reading(&mut t, find, &mut |va, len, had| {
                    let b = s.bufs.iter().find(|b| b.va <= va && va < end(b))?;
                    let lo = had.map_or(va & !0xfff, |h| h.0.min(va & !0xfff)).max(b.va);
                    let hi = va.saturating_add(len).next_multiple_of(0x1000).min(end(b));
                    let hi = if (lo..hi).contains(&gone) { gone } else { hi };
                    (hi > va && had.is_none_or(|h| hi > h.1)).then(|| give(b, lo, hi))
                });
                (r, asked)
            };
            let (f, asked) = read(vcown::find_programs, 0);
            let f = f.unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(compile(&f).as_ref() == Ok(&want), "{n}: read as asked for, another compile");
            // What the kick's own commands name: its state record, and the PDS data of its background and end-of-tile programs with these.
            let mut named = vec![record, f.state_block, f.state_block + 0x90, f.state_block & !0xfff];
            for a in s.parts.values().flatten().filter(|w| **w != 0).map(|w| PDS + *w as u64) {
                named.push(a);
                named.extend(rd(&s, a, 12).into_iter().flatten().filter(|w| *w != 0).map(|w| USC + ((w as u64) << 2)));
            }
            let reached = |p: u64| named.iter().any(|a| a & !0xfff == p) || p >> 32 == IND >> 32
                || f.links.iter().any(|l| l.ptr & !0xfff == p || l.start < p + 0x1000 && p < l.end.max(l.start + 1))
                || f.draw.iter().chain(&f.pds_data).any(|(r, _)| r.start < p + 0x1000 && p < r.end);
            swept += 1;
            for &p in asked.iter().filter(|p| swept <= 2 || **p == STREAM) {
                pages += 1;
                match read(vcown::find_programs, p).0 {
                    Ok(h) if compile(&h).as_ref() == Ok(&want) => if p == STREAM {
                        assert!(read(vcown::find, p).0.is_err_and(|e| e.contains("no buffer at 0xeb00002000")), "{n}: the single draw goes on without it");
                        streams += 1;
                    },
                    _ if reached(p) => own += 1,
                    // The page its own stream lies in.
                    Err(e) if p >> 32 == STREAM >> 32 && e.contains("0 streams name") => own += 1,
                    r => bad.push(format!("{n} {p:#x}: {}", r.map_or_else(|e| e, |_| "another compile".into()))),
                }
            }
        }
        println!("{} grabs, {pages} pages taken away, {own} of them the draw's own; {streams} compiles without the first stream", g.len());
        assert!(streams > 0 && own > 0);
        assert!(bad.is_empty(), "{} pages: {bad:#?}", bad.len());
    }

    /// What lies behind a program's end word is not looked at: with an older program's code there, up to the next block, every compile stays the same (own8).
    #[test]
    fn leftovers_behind_a_program_are_not_its_own() {
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let (mut filled, mut before) = (0, 0);
        for d in &g {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let mut s = Snapshot::load_tri(d).unwrap();
            let Ok(f) = vcown::find_programs(&s) else { continue };
            let compile = |f: &VendorFound| { let mut p = Programs::new(ARENA); p.add(f).map(|c| (c, p.blocks)) };
            let Ok(want) = compile(&f) else { continue };
            let mut blocks: Vec<(u64, u64)> = f.links.iter().filter(|l| l.end > l.start && l.start >> 32 == USC >> 32).map(|l| (l.start, l.end)).collect();
            blocks.sort();
            blocks.dedup();
            for (i, &(_, end)) in blocks.iter().enumerate() {
                let next = blocks.get(i + 1).map_or(u64::MAX, |b| b.0);
                for a in (end..end.next_multiple_of(0x100).min(next)).step_by(4) {
                    let Some((b, k)) = s.find(a, 1) else { break };
                    s.bufs[b].words[k] = 0x5892_4c80;
                    filled += 1;
                }
                before += (next == end.next_multiple_of(0x100)) as u32;
            }
            let h = vcown::find_programs(&s).unwrap_or_else(|e| panic!("{n}: {e}"));
            assert!(compile(&h).as_ref() == Ok(&want), "{n}: another compile with leftovers behind its programs");
        }
        println!("{filled} words of leftovers behind the programs of {} grabs; {before} programs with the next one right behind", g.len());
        assert!(filled > 0 && before > 0);
    }

    /// The driver's places of a compile's programs may lie where ours go: every block must still arrive whole (step3h, 2026-12-23: 66 pictures wrong).
    #[test]
    fn programs_arrive_whole_where_the_drivers_lie_in_the_arena() {
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let (mut tried, mut over) = (0, 0);
        for d in &g {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let Ok(f) = vcown::find_programs(&Snapshot::load_tri(d).unwrap()) else { continue };
            let mut usual = Programs::new(ARENA);
            if usual.add(&f).is_err() { continue }
            let of = |p: &Programs, heap: u64| p.blocks.iter().filter(|b| b.0 >> 32 == heap >> 32).map(|b| b.1.clone()).collect::<Vec<_>>();
            let theirs = |heap: u64| {
                let r: Vec<(u64, u64)> = f.links.iter().filter(|l| l.end > l.start && l.start >> 32 == heap >> 32).map(|l| (l.start, l.end)).collect();
                (r.iter().map(|r| r.0).min().unwrap() & !0xff, r)
            };
            // Our arena from 4 KiB below the driver's lowest program to 4 KiB above it; USC and PDS each, the other where it is.
            for heap in [USC, PDS] {
                let (low, all) = theirs(heap);
                for k in -16i64..16 {
                    let from = low.wrapping_add_signed(0x100 * k);
                    let arena = if heap == USC { Arena { usc: (from, from + 0x20_0000), ..ARENA } } else { Arena { pds: (from, from + 0x10_0000), ..ARENA } };
                    let mut p = Programs::new(arena);
                    p.add(&f).unwrap_or_else(|e| panic!("{n}, ours from {from:#x}: {e}"));
                    // USC words name no place; PDS words name USC ones, which are the usual then.
                    assert!(of(&p, heap) == of(&usual, heap), "{n}, ours from {from:#x}: a block is not as compiled");
                    tried += 1;
                    over += p.blocks.iter().any(|b| all.iter().any(|r| b.0 < r.1 && r.0 < b.0 + 4 * b.1.len() as u64)) as u32;
                }
            }
        }
        println!("{tried} placings, {over} of them over the driver's own places");
        assert!(over > 0);
    }

    /// Each scratch compile gives a pipeline, its programs are placed once, and the pipeline equals the one iOS's own
    /// passes in the same memory use for the same programs: literals, DMAs, sizes, vertex data, state.
    #[test]
    fn a_scratch_compile_gives_the_live_pipeline() {
        let g = grabs();
        if g.is_empty() {
            return println!("SKIP: no recorded grabs under $PVRSP");
        }
        let (mut read, mut same, mut diff) = (0, 0, 0);
        for d in &g {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let s = Snapshot::load_tri(d).unwrap();
            let f = match vcown::find_programs(&s) {
                Ok(f) => f,
                Err(e) => { println!("{n}: find: {e}"); continue }
            };
            let mut pr = Programs::new(ARENA);
            let c = match pr.add(&f) {
                Ok(c) => c,
                Err(e) => { println!("{n}: {e}"); continue }
            };
            read += 1;
            // The kick's own TA record names this stream's term block.
            let r = multi::read(&|a, k| if a >= STREAM && a < STREAM + 136 { f.vdm.get(((a - STREAM) / 4) as usize..).and_then(|w| w.get(..k)).map(|w| w.to_vec()) } else { rd(&s, a, k) }, STREAM).unwrap();
            let b = multi::build(&r.pass, &r.at).unwrap();
            assert_eq!([f.ta_record[0], f.ta_record[2]], state_record(&b), "{n}");
            assert_eq!(c.push, r.pass.draws[0].push.clone().unwrap(), "{n}");
            let p = c.pipeline.clone();
            let (blocks, end) = (pr.blocks.clone(), pr.arena);
            assert_eq!(pr.add(&f).as_ref(), Ok(&c), "{n}: the same pipeline twice");
            assert_eq!((&pr.blocks, pr.arena), (&blocks, end), "{n}: placed twice");
            let ours = |a: u64, k: usize| -> Option<Vec<u32>> {
                let (b, w) = blocks.iter().find(|(b, w)| *b <= a && a < b + 4 * w.len() as u64)?;
                let at = ((a - b) / 4) as usize;
                w.get(at..at + k).map(|x| x.to_vec())
            };
            let live = |a: u64, k: usize| rd(&s, a, k);
            let mine = programs(&ours, &p).unwrap_or_else(|| panic!("{n}: a program is not placed"));
            // The live passes of this grab.
            let mut seen = Vec::new();
            for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
                for o in (0..b.words.len()).step_by(512) {
                    let Ok(r) = multi::read(&live, b.va + 4 * o as u64) else { continue };
                    // Not the scratch draw itself (16x16).
                    if r.pass.draws[0].scissor == (Rect { x: 0, y: 0, w: 16, h: 16 }) {
                        continue;
                    }
                    for q in r.pass.pipes {
                        if programs(&live, &q).as_ref() == Some(&mine) && !seen.contains(&q) {
                            seen.push(q);
                        }
                    }
                }
            }
            for q in &seen {
                // Program places and the guest's buffers apart.
                let mut a = p.clone();
                (a.shared[0], a.vertex[2], a.state.ed) = (q.shared[0], q.vertex[2], q.state.ed & 0xfff | a.state.ed & !0xfff);
                for (x, y) in [(&mut a.shared_usc, q.shared_usc), (&mut a.frag_usc, q.frag_usc)] {
                    if let (Some(x), Some(y)) = (x, y) { x[0] = y[0] }
                }
                let u = a.vertex_data.len() - 2;
                a.vertex_data[u] = q.vertex_data[u];
                for (i, _) in q.fetch.written() { a.vertex_data[i] = q.vertex_data[i] }
                if a == *q { same += 1 } else {
                    diff += 1;
                    println!("{n}: compile and live pipeline differ: lits {} dma {} {} state {:x?} {:x?} fetch {} data {} words {}", a.lits == q.lits,
                        a.shared_dma == q.shared_dma, a.frag_dma == q.frag_dma, a.state, q.state, a.fetch == q.fetch, a.vertex_data == q.vertex_data, a.vertex == q.vertex);
                }
            }
            println!("{n}: {} literal blocks, {} fetches, needs {:x?}, live pipelines of the same programs {}", p.lits.len(), p.fetch.fetches.len(), needs(&p), seen.len());
        }
        println!("{read} compiles read, live pipelines equal {same}, different {diff}");
        assert_eq!(diff, 0);
    }

    /// Areas far too small for all recorded compiles: the oldest make room. What a pipeline still in use names stays as it was, no block lies over another, and
    /// one that comes back while nobody had its room lies where it did.
    #[test]
    fn old_pipelines_make_room() {
        let fs: Vec<VendorFound> = grabs().iter().filter_map(|d| vcown::find(&Snapshot::load_tri(d).unwrap()).ok()).collect();
        if fs.len() < 8 {
            return println!("SKIP: no recorded compiles");
        }
        let small = Arena { pds: (ARENA.pds.0, ARENA.pds.0 + 0x2000), usc: (ARENA.usc.0, ARENA.usc.0 + 0x8000), entries: (ARENA.entries.0, ARENA.entries.0 + 5) };
        let (mut pr, mut live, mut full, mut most) = (Programs::new(small), std::collections::VecDeque::<(Compiled, Vec<Vec<u32>>)>::new(), 0, 0);
        let words = |pr: &Programs, a: u64| pr.blocks.iter().find(|b| b.0 == a).map(|b| b.1.clone());
        for f in fs.iter().chain(&fs) {
            let c = loop {
                match pr.add(f) {
                    Ok(c) => break c,
                    Err(e) => {
                        assert!(e.starts_with(FULL), "{e}");
                        full += 1;
                        pr.release(&live.pop_front().unwrap_or_else(|| panic!("{e}")).0.places);
                    }
                }
            };
            let w = c.places.iter().map(|&a| words(&pr, a).unwrap()).collect();
            live.push_back((c, w));
            most = most.max(live.len());
            for (c, w) in &live {
                assert_eq!(&c.places.iter().map(|&a| words(&pr, a).unwrap()).collect::<Vec<_>>(), w);
            }
            let mut at: Vec<(u64, u64)> = pr.blocks.iter().map(|(a, w)| (*a, *a + 4 * w.len() as u64)).collect();
            at.sort();
            assert!(at.windows(2).all(|w| w[0].1 <= w[1].0), "blocks overlap");
            assert!(at.iter().all(|&(a, e)| [small.pds, small.usc, (IND + 16 * small.entries.0 as u64, IND + 16 * small.entries.1 as u64)].iter().any(|r| r.0 <= a && e <= r.1)));
        }
        println!("{} compiles, {full} made room, {most} at once", 2 * fs.len());
        assert!(full > 10);
        let mut pr = Programs::new(ARENA);
        let first = pr.add(&fs[0]).unwrap();
        pr.release(&first.places);
        assert_eq!(pr.add(&fs[0]).unwrap(), first);
    }

    /// Compiles of two pipelines, three guest draws (the first pipeline twice): built, written, and followed by two readers: `multi::read`
    /// gives the same draws, and `vcown::draw_ranges` (the port of gfxreach.py) reaches only what we wrote or the draw's own data.
    #[test]
    fn two_compiles_three_draws() {
        let mut fs = Vec::new();
        for d in grabs() {
            if let Ok(f) = vcown::find(&Snapshot::load_tri(&d).unwrap()) {
                let mut one = Programs::new(ARENA);
                let Ok(Compiled { pipeline: p, .. }) = one.add(&f) else { continue };
                if fs.iter().all(|(_, q): &(VendorFound, Pipeline)| q.vertex_data.len() != p.vertex_data.len()) {
                    fs.push((f, p));
                }
            }
        }
        if fs.len() < 2 {
            return println!("SKIP: no two recorded compiles");
        }
        let mut pr = Programs::new(ARENA);
        let pipes: Vec<Pipeline> = fs.iter().map(|(f, _)| pr.add(f).unwrap().pipeline).collect();
        for (i, (a, w)) in pr.blocks.iter().enumerate() {
            assert!(pr.blocks[..i].iter().all(|(b, v)| a + 4 * w.len() as u64 <= *b || b + 4 * v.len() as u64 <= *a), "blocks overlap");
        }
        let draw = |pipe: usize, k: u32| Draw {
            pipe,
            push: Some((0..64).map(|i| 0x100 * k + i).collect()),
            buffers: pipes[pipe].fetch.bindings.iter().map(|_| Buffer { stride: 48, va: 0x80_4000_0000 + 0x1000 * k as u64 + 64, size: 0xfc0 }).collect(),
            topology: Topology::Triangles,
            index: Some(Index { va: 0x80_4000_0000 + 0x1000 * k as u64 + 6, bits: 16 }),
            count: 6,
            instances: 1,
            first: 0,
            base_vertex: 0,
            scissor: Rect { x: 0, y: 40 * k, w: 780, h: 100 },
            viewport: Viewport::flipped(780, 1740),
        };
        // `read` counts the target in whole tiles.
        let mut p = Pass { draws: vec![draw(0, 1), draw(1, 2), draw(0, 3)], pipes: pipes.clone(), width: 800, height: 1760, samples: 1, pass_words: vec![], prologue: None };
        let at = Place { stream: STREAM, consts: 0x80_5000_0000, pds_data: 0xda_0020_0000 };
        let b = multi::build(&p, &at).unwrap();
        let mut n = Snapshot::default();
        for (va, words) in [(STREAM, 0x400), (at.consts, 0x4000), (at.pds_data, 0x1000), (ARENA.pds.0, 0x4000), (ARENA.usc.0, 0x4_0000), (IND, 0x4000)] {
            n.bufs.push(smelt_cmd::snap::Buf { va, flags: 0, words: vec![0; words] });
        }
        for (a, w) in pr.blocks.iter().cloned().chain(writes(&b)) {
            let (i, k) = n.find(a, w.len()).unwrap_or_else(|| panic!("{a:#x} not mapped"));
            n.bufs[i].words[k..k + w.len()].copy_from_slice(&w);
        }
        let r = multi::read(&|a, k| rd(&n, a, k), STREAM).unwrap();
        // (The pipelines read back hold the first draw's buffers where the compile's were.)
        assert_eq!((&r.pass.draws, r.at), (&p.draws, at));
        assert!(multi::build(&r.pass, &r.at).unwrap() == b);
        let reached = vcown::draw_ranges(&n).unwrap();
        let usc: Vec<_> = reached.iter().filter(|r| r.start >> 32 == 0xe0).collect();
        assert!(usc.len() >= 3 && usc.iter().all(|r| pr.blocks.iter().any(|(a, w)| *a == r.start && a + 4 * w.len() as u64 == r.end)), "{usc:x?}");
        for (change, why) in [(0, "no such pipeline"), (1, "nothing to draw"), (2, "empty scissor"), (3, "viewport and pipeline"), (4, "vertex buffers")] {
            let mut q = p.clone();
            let d = &mut q.draws[1];
            match change {
                0 => d.pipe = 9,
                1 => d.count = 0,
                2 => d.scissor.w = 0,
                3 => d.viewport = Viewport::flipped(100, 100),
                _ => d.buffers.push(Buffer { stride: 4, va: 4, size: 4 }),
            }
            let e = multi::build(&q, &at).unwrap_err();
            assert!(e.starts_with("refused") && e.contains(why), "{e}");
        }
        p.draws[1].topology = Topology::Strip;
        p.draws[1].index = Some(Index { va: 0x80_4000_0000, bits: 32 });
        assert!(multi::build(&p, &at).unwrap_err().contains("32-bit"));
    }
}
