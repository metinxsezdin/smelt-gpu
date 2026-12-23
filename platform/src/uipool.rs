//! Memory of finished UI jobs, for the next ones on the same thread. A job is about 1 MB in 40 pieces, and the system's allocator gives pieces of that size back at
//! once: on the phone each job then touched 570 to 900 pages for the first time (sess5), about as long as all the rest of its making.
//!
//! What is not given back ([`give`]) is freed as any other memory, so nothing depends on it.

use std::cell::RefCell;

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
    Snapshot { parts: s.parts.clone(), bufs }
}

/// The memory of a job that is done with.
pub fn give(s: Snapshot) {
    POOL.with_borrow_mut(|p| for b in s.bufs {
        let n = b.words.capacity();
        if n > 0 && n <= PIECE_MOST + 0x400 && p.free.len() < PIECES && p.words + n <= WORDS {
            p.words += n;
            p.free.push(b.words);
        }
    });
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
}
