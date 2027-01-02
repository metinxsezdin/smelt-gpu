//! Memory of finished UI jobs, for the next ones on the same thread. A job is about 1 MB in 40 pieces, and the system's allocator gives pieces of that size back at
//! once: on the phone each job then touched 570 to 900 pages for the first time (sess5), about as long as all the rest of its making.
//!
//! What is not given back ([`give`]) is freed as any other memory, so nothing depends on it.
//!
//! # The last job's memory as the next one's
//! Most of a job is the same in the next: pm4's pages, and every program placed so far. So for the session ([`start`]) the pieces outside the pass's own data keep
//! their words, and only what the last job wrote ([`wrote`]) is put back to what it was: pm4's word, or zero. Programs stay until another is placed
//! (`Programs::stamp`). A job made so must be the one made of copies, word for word; that is looked at in the first jobs and at every power of two
//! ([`holds`]), and if it ever is not, the thread goes back to copies for good.
//!
//! The same list tells the session where a job can differ from the one before ([`changes`]).

use std::cell::RefCell;
use std::collections::BTreeMap;

use smelt_cmd::snap::{Buf, Snapshot};

/// The most pieces and words kept: a few jobs. Larger ones than [`PIECE_MOST`] do not come (`uisession`'s largest buffer).
const PIECES: usize = 256;
const WORDS: usize = 0x80_0000;
const PIECE_MOST: usize = 0x4_0000;

#[derive(Default)]
struct Pool {
    free: Vec<Vec<u32>>,
    words: usize,
}

thread_local!(static POOL: RefCell<Pool> = RefCell::default());

/// `SMELT_UI_FAST=1`: the same jobs and the same checks, with fewer copies on the way (`uipass`): what is compared is compared where it lies, and what is written is not gathered first.
#[cfg(not(test))]
pub fn fast() -> bool {
    crate::ways::FAST.on()
}
#[cfg(test)]
thread_local!(pub(crate) static FAST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) });
/// In tests also by thread, over what the environment says.
#[cfg(test)]
pub fn fast() -> bool {
    FAST.get().unwrap_or_else(|| std::env::var("SMELT_UI_FAST").is_ok_and(|v| v == "1"))
}

/// An empty vector with room for `n` words: the smallest kept one that has it, but none that wastes more than it holds.
pub fn room(n: usize) -> Vec<u32> {
    let kept = POOL.with_borrow_mut(|p| {
        let i = (0..p.free.len()).filter(|&i| (n..=2 * n + 0x1000).contains(&p.free[i].capacity())).min_by_key(|&i| p.free[i].capacity())?;
        let mut v = p.free.swap_remove(i);
        p.words -= v.capacity();
        v.clear();
        Some(v)
    });
    // Whole pages of 4 KB, so that jobs a little larger or smaller fit each other's.
    kept.unwrap_or_else(|| Vec::with_capacity(n.next_multiple_of(0x400)))
}

pub fn zeros(n: usize) -> Vec<u32> {
    let mut v = room(n);
    v.resize(n, 0);
    v
}

/// `s.clone()`, its buffers' words in kept memory.
pub fn copy(s: &Snapshot) -> Snapshot {
    let bufs = s.bufs.iter().map(|b| {
        let mut words = room(b.words.len());
        words.extend_from_slice(&b.words);
        Buf { va: b.va, flags: b.flags, words }
    }).collect();
    let s = Snapshot { parts: s.parts.clone(), bufs };
    fresh(&s);
    s
}

/// Where the pass's own data lies (`uipass::DATA_VA`): new in every job.
const DATA: std::ops::Range<u64> = 0x80_1100_0000..0x80_4000_0000;

#[derive(Default)]
struct Work {
    /// pm4's buffers and pages of ours, by address, as the last job left them; pages it did not use are zero.
    kept: BTreeMap<u64, Vec<u32>>,
    /// What the job being made, or made last, wrote: address, words.
    log: Vec<(u64, u32)>,
    /// That job: where its first buffer's words are.
    job: usize,
    /// The base and the programs `kept` has.
    of: Option<(usize, u64)>,
    /// The programs and the base's buffers of the job made last.
    stamp: u64,
    base: Vec<u64>,
    /// [`copied`]: a job on the side, made of copies.
    aside: bool,
    /// The programs are in the job as they stand.
    placed: bool,
    jobs: u64,
    /// A job was not what it should be: copies from now on.
    off: bool,
}

thread_local!(static WORK: RefCell<Work> = RefCell::default());
// Jobs that are not made here but kept (`uikeep`), while their memory is on its way: where its words lie, and what [`changes`] is to say of them.
thread_local!(static LENT: RefCell<Vec<(Vec<usize>, Changes)>> = RefCell::default());

fn lies(s: &Snapshot) -> Vec<usize> {
    s.bufs.iter().map(|b| b.words.as_ptr() as usize).collect()
}

/// `s` is a kept job on its way to a slot: it differs from its base where `c` says.
pub fn lent(s: &Snapshot, c: Changes) {
    LENT.with_borrow_mut(|l| l.push((lies(s), c)));
}

/// It is back.
pub fn returned(s: &Snapshot) {
    let at = lies(s);
    LENT.with_borrow_mut(|l| l.retain(|(x, _)| *x != at));
}

/// New memory at these places: what was said of a job that never came back is not true of the one that lies there now.
fn fresh(s: &Snapshot) {
    LENT.with_borrow_mut(|l| l.retain(|(x, _)| !x.iter().any(|a| s.bufs.iter().any(|b| b.words.as_ptr() as usize == *a))));
}

fn first(s: &Snapshot) -> usize {
    s.bufs.first().map_or(0, |b| b.words.as_ptr() as usize)
}

/// `base` for a job: [`copy`], or the last job's own memory put back. `stamp`: the programs'.
pub fn start(base: &Snapshot, stamp: u64) -> Snapshot {
    if WORK.with_borrow(|w| w.aside) {
        return copy(base);
    }
    let kept = WORK.with_borrow_mut(|w| {
        let log = std::mem::take(&mut w.log);
        w.jobs += 1;
        w.placed = false;
        if w.off || w.of.take() != Some((first(base), stamp)) {
            w.kept.clear();
            return None;
        }
        for (va, n) in log {
            let (a, words) = w.kept.range_mut(..=va).next_back()?;
            let at = ((va - a) / 4) as usize;
            let to = words.get_mut(at..at + n as usize)?;
            match base.find(va, n as usize) {
                Some((i, k)) => to.copy_from_slice(&base.bufs[i].words[k..k + n as usize]),
                None => to.fill(0),
            }
        }
        let bufs = base.bufs.iter().map(|b| Some(Buf { va: b.va, flags: b.flags, words: w.kept.remove(&b.va)? })).collect::<Option<Vec<_>>>()?;
        w.placed = true;
        Some(Snapshot { parts: base.parts.clone(), bufs })
    });
    let s = kept.unwrap_or_else(|| {
        WORK.with_borrow_mut(|w| w.kept.clear());
        copy(base)
    });
    fresh(&s);
    WORK.with_borrow_mut(|w| {
        (w.job, w.stamp) = (first(&s), stamp);
        w.base.clear();
        w.base.extend(base.bufs.iter().map(|b| b.va));
    });
    s
}

/// `f`, whose jobs are made of copies and leave no trace here.
pub fn copied<T>(f: impl FnOnce() -> T) -> T {
    WORK.with_borrow_mut(|w| w.aside = true);
    let r = f();
    WORK.with_borrow_mut(|w| w.aside = false);
    r
}

/// `n` words of a page of ours at `va`: zero, but for the programs if they are [`placed`].
pub fn page(va: u64, n: usize) -> Vec<u32> {
    match WORK.with_borrow_mut(|w| if w.aside || w.job == 0 { None } else { w.kept.remove(&va) }) {
        Some(mut v) => {
            v.resize(n, 0);
            v
        }
        None => zeros(n),
    }
}

/// Whether the job has the programs already.
pub fn placed() -> bool {
    WORK.with_borrow(|w| w.placed && !w.aside)
}

/// Runs `f`, which places the programs: what it writes stays for the next job, so it is not [`wrote`].
pub fn placing<T>(f: impl FnOnce() -> T) -> T {
    let n = WORK.with_borrow(|w| w.log.len());
    let r = f();
    WORK.with_borrow_mut(|w| w.log.truncate(n));
    r
}

/// The words of `blocks` (each: its address, and each word or none), written into `there`, a piece of the job at `at`, and told as [`wrote`] would be told of each run of them. False, and nothing
/// was written, if the block does not lie in it whole.
pub fn write_block<X>(at: u64, there: &mut [u32], va: u64, words: &[Option<(u32, X)>]) -> bool {
    let Some(from) = va.checked_sub(at).filter(|x| x % 4 == 0).map(|x| (x / 4) as usize) else { return false };
    let Some(there) = there.get_mut(from..).and_then(|t| t.get_mut(..words.len())) else { return false };
    WORK.with_borrow_mut(|w| {
        let (tell, mut run) = (w.job != 0 && !w.aside, 0);
        for (i, (to, x)) in there.iter_mut().zip(words).enumerate() {
            match x {
                Some((x, _)) => { *to = *x; run += 1 }
                None => { if run > 0 && tell { w.log.push((va + 4 * (i - run) as u64, run as u32)) } run = 0 }
            }
        }
        if run > 0 && tell { w.log.push((va + 4 * (words.len() - run) as u64, run as u32)) }
    });
    true
}

/// `n` words at `va` were written into the job being made.
pub fn wrote(va: u64, n: usize) {
    WORK.with_borrow_mut(|w| if w.job != 0 && !w.aside { w.log.push((va, n as u32)) });
}

/// Where a job differs from its base: two jobs of the same `stamp` (programs) are the same in the buffers `base` and in the program areas, but for the `wrote` of both.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    pub wrote: Vec<(u64, u32)>,
    pub stamp: u64,
    pub base: Vec<u64>,
    /// Of a kept job also: what its last patches changed.
    pub since: Option<Since>,
}

/// Which kept job it is, as its how manyeth patch left it, and where each of the last patches changed a word, the newest last. A slot that has this very job of some patches ago differs only there.
#[derive(Clone, Debug, Default)]
pub struct Since {
    /// Of no other kept job in this process.
    pub job: u64,
    pub patch: u64,
    pub spans: std::collections::VecDeque<std::sync::Arc<Vec<(u64, u32)>>>,
}

/// As many patches are remembered: a row ahead in as many slots as a job can be in, and some more.
pub const PATCHES: usize = 8;

impl Since {
    /// Where the job differs from what it was at `old`, or None: another job, or too long ago.
    pub fn from<'a>(&'a self, old: &Since) -> Option<impl Iterator<Item = &'a (u64, u32)> + use<'a>> {
        let n = self.patch.checked_sub(old.patch).filter(|n| self.job == old.job && *n <= self.spans.len() as u64)?;
        Some(self.spans.iter().skip(self.spans.len() - n as usize).flat_map(|s| s.iter()))
    }

    /// One more patch, which changed `spans`.
    pub fn patched(&mut self, spans: Vec<(u64, u32)>) {
        self.patch += 1;
        if self.spans.len() == PATCHES { self.spans.pop_front(); }
        self.spans.push_back(std::sync::Arc::new(spans));
    }
}

/// Ranges closer than this, in bytes, are looked at as one: finding the next costs more than comparing the words between.
const NEAR: u64 = 0x100;

/// `wrote` in order, what overlaps or lies close together as one, so that a slot looks up tens of places and not thousands: a kept job is laid with the same list each time. Every word of the list is in
/// what comes out; a word between is the base's or a program's, the same in both jobs, and to compare it changes nothing. Never over the end of a buffer of `s`: a range is looked up in one.
pub fn joined(mut wrote: Vec<(u64, u32)>, s: &Snapshot) -> Vec<(u64, u32)> {
    wrote.sort_unstable();
    let mut all: Vec<(u64, u32)> = Vec::new();
    for (va, n) in wrote {
        if let Some(l) = all.last_mut() && va <= l.0 + 4 * l.1 as u64 + NEAR {
            let both = ((va + 4 * n as u64).max(l.0 + 4 * l.1 as u64) - l.0) / 4;
            if (va - l.0) % 4 == 0 && s.find(l.0, both as usize).is_some() { l.1 = both as u32; continue }
        }
        all.push((va, n));
    }
    all
}

// Nanoseconds that this thread spent on laying buffers and texels into jobs since it was asked last.
thread_local!(static LAID_NS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
/// What a pass reads was laid into a job from `began` until now: that takes its time whether the job is made anew or patched.
pub fn data(began: std::time::Instant) { LAID_NS.set(LAID_NS.get() + began.elapsed().as_nanos() as u64) }
/// That time in microseconds, once.
pub fn data_us() -> u64 { LAID_NS.take() / 1000 }

/// Those of `s`. None: it is not the job made last by [`start`] on this thread, nor a kept one ([`lent`]).
pub fn changes(s: &Snapshot) -> Option<Changes> {
    if let Some(c) = LENT.with_borrow(|l| if l.is_empty() { None } else { let at = lies(s); l.iter().find(|(x, _)| *x == at).map(|(_, c)| c.clone()) }) { return Some(c) }
    WORK.with_borrow(|w| (w.job == first(s) && w.job != 0 && !w.off).then(|| Changes { wrote: w.log.clone(), stamp: w.stamp, base: w.base.clone(), since: None }))
}

/// Whether the job made last should be held against one made of copies.
pub fn due() -> bool {
    WORK.with_borrow(|w| !w.off && w.placed && (w.jobs <= 8 || w.jobs.is_power_of_two()))
}

/// Holds job `s` against `other`, made of copies: false, and copies for good, if a word differs.
pub fn holds(s: &Snapshot, other: &Snapshot) -> bool {
    let same = s.bufs.len() == other.bufs.len() && s.parts == other.parts && s.bufs.iter().zip(&other.bufs).all(|(a, b)| a == b);
    if !same {
        let at = s.bufs.iter().zip(&other.bufs).find(|(a, b)| a != b).map(|(a, b)| a.va + 4 * a.words.iter().zip(&b.words).position(|(x, y)| x != y).unwrap_or(0) as u64);
        eprintln!("smelt-hybrid: ui jobs: the last job's memory was not put back whole ({:#x}): each job is copied from now on", at.unwrap_or(0));
        WORK.with_borrow_mut(|w| *w = Work { off: true, ..Work::default() });
    }
    same
}

/// The memory of a job that is done with. `base` and `stamp`: of the job made last by [`start`], whose words stay for the next.
pub fn give(s: Snapshot) {
    give_as(s, None);
}

pub fn give_as(s: Snapshot, of: Option<(&Snapshot, u64)>) {
    let mut rest = s.bufs;
    let last = first_of(&rest);
    WORK.with_borrow_mut(|w| if let Some((base, stamp)) = of.filter(|_| w.job == last && last != 0 && !w.off) {
        let (data, own): (Vec<_>, Vec<_>) = rest.drain(..).partition(|b| DATA.contains(&b.va));
        w.kept.extend(own.into_iter().map(|b| (b.va, b.words)));
        w.of = Some((first(base), stamp));
        w.job = 0;
        rest = data;
    });
    POOL.with_borrow_mut(|p| for b in rest {
        let n = b.words.capacity();
        if n > 0 && n <= PIECE_MOST + 0x400 && p.free.len() < PIECES && p.words + n <= WORDS {
            p.words += n;
            p.free.push(b.words);
        }
    });
}

fn first_of(b: &[Buf]) -> usize {
    b.first().map_or(0, |b| b.words.as_ptr() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jobs_memory_comes_again() {
        let s = Snapshot { parts: Default::default(), bufs: [0x400, 0x2_0000, 0x400].iter().enumerate().map(|(i, &n)| Buf { va: 0x1000 * i as u64, flags: 7, words: vec![i as u32 + 1; n] }).collect() };
        let at = |s: &Snapshot| { let mut v: Vec<_> = s.bufs.iter().map(|b| b.words.as_ptr() as usize).collect(); v.sort(); v };
        let a = copy(&s);
        assert_eq!(a.bufs, s.bufs);
        let first = at(&a);
        give(a);
        let b = copy(&s);
        assert_eq!((&b.bufs, at(&b)), (&s.bufs, first));
        give(b);
        // Zeros are zeros, whatever was there; a piece far too large is left for others.
        assert!(zeros(0x400).iter().all(|&x| x == 0) && zeros(0x3ff).len() == 0x3ff);
        assert!(room(1).capacity() < 0x2_0000);
        // It does not grow without end.
        for _ in 0..2 * PIECES { give(Snapshot { parts: Default::default(), bufs: vec![Buf { va: 0, flags: 0, words: vec![0; PIECE_MOST] }] }) }
        POOL.with_borrow(|p| assert!(p.words <= WORDS && p.free.len() <= PIECES && p.words == p.free.iter().map(Vec::capacity).sum::<usize>()));
    }

    fn snap(bufs: &[(u64, u32, usize)]) -> Snapshot {
        Snapshot { parts: Default::default(), bufs: bufs.iter().map(|&(va, x, n)| Buf { va, flags: 7, words: vec![x; n] }).collect() }
    }

    /// Every word that was in the list is in the joined one, no range leaves its buffer, and what is far apart stays apart.
    #[test]
    fn a_joined_list_leaves_no_word_out() {
        let s = snap(&[(0x1000, 0, 0x400), (0x2000, 0, 0x400), (0x8000, 0, 0x400)]);
        let list = vec![(0x1ff0, 4), (0x1000, 2), (0x1004, 3), (0x1000, 2), (0x1080, 1), (0x2000, 4), (0x8000, 1), (0x8800, 2), (0x8104, 1)];
        let j = joined(list.clone(), &s);
        assert_eq!(j, [(0x1000, 0x21), (0x1ff0, 4), (0x2000, 4), (0x8000, 0x42), (0x8800, 2)]);
        for (va, n) in list { for x in (va..va + 4 * n as u64).step_by(4) { assert!(j.iter().any(|r| (r.0..r.0 + 4 * r.1 as u64).contains(&x)), "{x:#x}") } }
        assert!(j.iter().all(|r| s.find(r.0, r.1 as usize).is_some()) && joined(vec![], &s).is_empty());
        // What no buffer has stays as it was said: whoever looks it up finds nothing there, as before.
        assert_eq!(joined(vec![(0x9000, 1), (0x9004, 1)], &s), [(0x9000, 1), (0x9004, 1)]);
    }

    /// Jobs in one another's memory: what one wrote is not in the next, programs stay until their stamp changes, and a job that failed or never came back costs a copy, not a wrong word.
    #[test]
    fn a_job_leaves_nothing_in_the_next() {
        const OURS: u64 = 0x80_1000_0000;
        let base = snap(&[(0x1000, 1, 0x400), (0x8000, 2, 0x800)]);
        // A job: programs at 0x8100 unless they are there, a word of the base, a page of ours of `n` words with one written.
        let job = |stamp: u64, at: u64, n: usize| {
            let mut s = start(&base, stamp);
            let had = placed();
            if !had { placing(|| { s.bufs[1].words[0x40] = 77; wrote(0x8100, 1) }) }
            s.bufs[0].words[(at / 4) as usize] = 9;
            wrote(0x1000 + at, 1);
            let mut p = page(OURS, n);
            p[n - 1] = 5;
            wrote(OURS + 4 * (n as u64 - 1), 1);
            s.bufs.push(Buf { va: OURS, flags: 7, words: p });
            (s, had)
        };
        let whole = |s: &Snapshot, at: u64, n: usize| {
            let mut w = Snapshot { parts: Default::default(), bufs: base.bufs.clone() };
            (w.bufs[1].words[0x40], w.bufs[0].words[(at / 4) as usize]) = (77, 9);
            w.bufs.push(Buf { va: OURS, flags: 7, words: (0..n).map(|i| if i == n - 1 { 5 } else { 0 }).collect() });
            assert!(holds(s, &w), "at {at:#x}, {n} words");
        };
        // (stamp, where it writes, size of its page, given back) -> made in the last one's memory.
        for (i, (stamp, at, n, back, kept)) in [(1, 0, 0x400, true, false), (1, 8, 0x800, true, true), (1, 16, 0x400, true, true), (1, 0, 0x800, false, true), (1, 4, 0x400, true, false),
            (2, 4, 0x400, true, false), (2, 12, 0x400, true, true)].into_iter().enumerate() {
            let (s, had) = job(stamp, at, n);
            assert_eq!(had, kept, "job {i}");
            whole(&s, at, n);
            let c = changes(&s).unwrap();
            assert_eq!((c.wrote, c.stamp, c.base), (vec![(0x1000 + at, 1), (OURS + 4 * (n as u64 - 1), 1)], stamp, vec![0x1000, 0x8000]));
            // One on the side takes nothing and leaves nothing.
            assert!(copied(|| { let s = start(&base, stamp); wrote(0x1000, 1); !placed() && page(OURS, 4) == [0; 4] && s.bufs == base.bufs }));
            assert_eq!(changes(&s).unwrap().wrote.len(), 2);
            if back { give_as(s, Some((&base, stamp))) }
        }
        assert!(changes(&base).is_none());
        // A word nobody spoke of stays: found, and from then on every job is a copy.
        let (mut s, _) = job(2, 4, 0x400);
        s.bufs[0].words[0x30] = 1234;
        give_as(s, Some((&base, 2)));
        let (s, had) = job(2, 4, 0x400);
        assert!(had && s.bufs[0].words[0x30] == 1234 && !holds(&s, &base));
        give_as(s, Some((&base, 2)));
        for _ in 0..3 {
            let (s, had) = job(2, 4, 0x400);
            assert!(!had && s.bufs[0].words[0x30] == 1 && changes(&s).is_none());
            give_as(s, Some((&base, 2)));
        }
    }
}
