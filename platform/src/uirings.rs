//! `SMELT_UI_RINGS=1` (off by default, in the session only; `2`: `ways`): what a pass of iOS's reads as vertices, indices and constants stays where iOS wrote it, and the GPU reads it there, instead of three copies: out of
//! iOS's memory, into the job, into the slot (SHARED-TARGETS.md, "Buffers in place"). iOS's buffers lie in a few blocks of memory of this process; each is mapped for the GPU once and stays mapped
//! ([`crate::uisession`], `Brought`), and only the buffers of the pass are written back out of the CPU's caches before the kick: without that the GPU sees what was there before (hostbuf, 2026-12-24).
//!
//! **Only what iDroid calls final.** What the GPU writes into a buffer of iOS's goes to iDroid's copy of its pages, which `RecBuffer::bytes` reads, and reaches the pages themselves when the command buffer has
//! completed. So a pass reads them in place only where the word at its commit was that nothing under way writes a buffer (`turn::commits`); else its buffers are copied as before.
//!
//! **In a turn only.** By Metal's rule the app does not write a buffer that a committed command buffer uses until that has completed, and in a turn Vulkan, and so the end of the command buffer, waits for
//! our job. A pass drawn beside Vulkan by copies has no such order.
//!
//! **What is checked is not all of what the GPU reads.** An index is held to its vertex buffer's length when the job is made; iOS could write another one after that, though it must not. An index past the
//! end then reads another part of the same block, or faults behind it. Vulkan's own driver stands there no better.

use std::sync::Arc;

use crate::pvrexec::HostRegion;

const PAGE: u64 = 0x1000;

/// A buffer of iOS's where it lies.
#[derive(Clone)]
pub struct Ring {
    /// The memory it is in, whole ([`HostRegion::of_block`]).
    pub block: Arc<HostRegion>,
    pub offset: u64,
    pub len: u64,
}

impl std::fmt::Debug for Ring {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ring({:?} {:#x}+{:#x})", self.block.block(), self.offset, self.len)
    }
}

impl PartialEq for Ring {
    fn eq(&self, o: &Ring) -> bool {
        (self.block.block(), self.block.len(), self.offset, self.len) == (o.block.block(), o.block.len(), o.offset, o.len)
    }
}

impl Ring {
    /// None: it does not lie so that a job may read it there, and is copied. A load the vendor's compiler widened past a buffer's end must find memory, as it finds the page of zeros behind one in a job
    /// (`uipass::Memory::put`); and we have seen addresses of such buffers only at multiples of 16.
    pub fn new(block: Arc<HostRegion>, offset: u64, len: u64) -> Option<Ring> {
        let end = offset.checked_add(len)?.checked_add(PAGE)?;
        let whole = block.block().is_some() && !block.ptr().is_null() && (block.ptr() as u64).is_multiple_of(PAGE) && (block.len() as u64).is_multiple_of(PAGE);
        (whole && len > 0 && offset.is_multiple_of(16) && end <= block.len() as u64).then_some(Ring { block, offset, len })
    }

    /// Where it lies, without a hold of the memory: for who keeps the place and not the bytes, as a kept job does (`uipass::Kept`). iOS's release of its memory waits for every hold there is.
    pub fn place(&self) -> Ring {
        // SAFETY: no address is given; `read` and `clean` take it for none.
        let block = self.block.block().map_or_else(|| Arc::clone(&self.block), |n| Arc::new(unsafe { HostRegion::of_block(std::ptr::null_mut(), self.block.len(), n, ()) }));
        Ring { block, ..self.clone() }
    }

    /// `n` of its bytes from `from` on, as they are now. None: not in it, or its memory is not held ([`place`](Self::place)).
    pub fn read(&self, from: u64, n: u64) -> Option<Vec<u8>> {
        if from.checked_add(n)? > self.len || self.block.ptr().is_null() { return None }
        let mut v = vec![0u8; n as usize];
        // SAFETY: within the block (`new`), which is mapped as long as `block` lives; iOS may write it meanwhile, so it is copied out by a plain copy and looked at only then, as the hook does.
        unsafe { std::ptr::copy_nonoverlapping(self.block.ptr().add((self.offset + from) as usize), v.as_mut_ptr(), n as usize) }
        Some(v)
    }

    /// Writes the CPU's lines of it back to memory.
    pub fn clean(&self) {
        if self.block.ptr().is_null() { return }
        // SAFETY: within the block, as above.
        clean(unsafe { self.block.ptr().add(self.offset as usize) }, self.len as usize)
    }
}

/// The CPU's lines of `len` bytes at `p`, a live mapping, written back to memory by the CPU's own instruction, which Linux lets every process use.
pub fn clean(p: *const u8, len: usize) {
    #[cfg(all(target_arch = "aarch64", target_os = "android"))]
    // SAFETY: a live mapping; the instructions change no byte.
    unsafe {
        let ctr: u64;
        std::arch::asm!("mrs {}, ctr_el0", out(reg) ctr);
        // The shortest line of any data cache: 4 bytes times a power of two.
        let line = 4usize << (ctr >> 16 & 15);
        let mut a = p as usize & !(line - 1);
        while a < p as usize + len {
            std::arch::asm!("dc cvac, {}", in(reg) a);
            a += line;
        }
        std::arch::asm!("dsb sy");
    }
    #[cfg(not(all(target_arch = "aarch64", target_os = "android")))]
    let _ = (p, len);
}

#[cfg(not(test))]
pub fn on() -> bool { crate::ways::RINGS.on() && crate::uisession::on() }
/// Whether any job may read them there.
pub fn ever() -> bool { crate::ways::RINGS.ever() && crate::uisession::on() }
#[cfg(test)]
thread_local!(pub(crate) static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(test)]
pub fn on() -> bool { ON.get() }

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::uipass::keep::tests::{Dice, like, outside, roomy};
    use crate::uipass::{self, Outside, Ui};
    use crate::uipool;
    use crate::uisession::tests::{at, kicker};
    use crate::uisession::{Beside, Job, Settings, TestMaker};

    /// Memory of iOS's: whole pages, and who holds it.
    pub(crate) fn block(number: u64, len: usize) -> (Arc<HostRegion>, std::sync::Weak<()>) {
        let keep = Arc::new(());
        let held = Arc::downgrade(&keep);
        let p = Box::leak(vec![0u64; len / 8 + 2048].into_boxed_slice()).as_mut_ptr() as usize;
        // SAFETY: leaked, so it stays; `len` bytes from the first page on lie in it.
        (Arc::new(unsafe { HostRegion::of_block(p.next_multiple_of(0x4000) as *mut u8, len, number, keep) }), held)
    }

    pub(crate) fn write(b: &HostRegion, at: usize, bytes: &[u8]) {
        assert!(at + bytes.len() <= b.len());
        // SAFETY: within the block, and no job runs.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), b.ptr().add(at), bytes.len()) }
    }

    #[test]
    fn a_buffer_at_the_end_of_its_block_is_copied() {
        let (b, held) = block(7, 0x4000);
        let ok = |offset, len| Ring::new(b.clone(), offset, len).is_some();
        // A page of the block must follow; it begins at a multiple of 16; none is empty.
        assert!(ok(0x40, 0x100) && ok(0, 0x3000) && !ok(0, 0x3001) && !ok(0x3000, 0x10) && !ok(8, 0x100) && !ok(0, 0) && !ok(u64::MAX - 0x10, 0x100));
        // SAFETY: never read.
        assert!(Ring::new(Arc::new(unsafe { HostRegion::new(b.ptr(), 0x4000, None) }), 0, 16).is_none(), "no block");
        write(&b, 0x40, &[1, 2, 3, 4]);
        let r = Ring::new(b.clone(), 0x40, 4).unwrap();
        assert_eq!((r.read(1, 3), r.read(1, 4), r.read(u64::MAX, 2)), (Some(vec![2, 3, 4]), None, None));
        // Its place alone: the same buffer, no bytes, and nobody is kept by it.
        let place = r.place();
        assert!(place == r && place.read(0, 4).is_none() && Ring::new(place.block.clone(), 0x40, 4).is_none());
        place.clean();
        drop((r, b));
        assert_eq!(held.strong_count(), 0);
    }

    /// iOS's recorded passes with their buffers in two blocks of iOS's memory, changing places and bytes from job to job, made anew and out of kept jobs, through two slots: the job is the one with the
    /// buffers in it but for where they lie; at every kick the GPU finds at each draw's addresses the bytes iOS wrote; a block is mapped once a slot; and once no job names them the memory is let go.
    #[test]
    fn a_job_reads_the_buffers_where_they_are() {
        let Some((dir, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        crate::uikeep::ON.set(true);
        let (k, w) = kicker(&dir, &base);
        k.exec.ui_with(Settings { slots: 2, tails: true, look: false, append: false, timelines: false, fences: false });
        let (mut maker, mut other) = (TestMaker::new(&base), TestMaker::new(&base));
        k.exec.ui_rest(maker.rest.clone());
        let few: Vec<&Ui> = passes.iter().map(|p| &p.1).filter(|u| u.format == uipass::BGRA8 && u.draws.len() > 2).take(4).collect();
        assert!(few.len() > 2);
        let need = few.iter().map(|u| u.buffers.iter().map(|b| b.len().next_multiple_of(0x1000) + 0x3000).sum::<usize>()).max().unwrap();
        let (blocks, held): (Vec<_>, Vec<_>) = [11, 12].map(|n| block(n, (need + 0x10_0000).next_multiple_of(0x4000))).into_iter().unzip();
        const APART: u64 = 0x800_0000;
        let (mut dice, mut jobs, mut smaller, mut last) = (Dice(0x5151_1234_9abc_def1), 0, 0, None);
        for round in 0..12u64 {
            for (i, ui) in few.iter().enumerate() {
                let full = like(ui, dice.of(512), &mut dice);
                let what = format!("round {round}, pass {i}");
                let copied = outside(&full, 0x80_6000_0000);
                // Buffer n goes to block n % 2, behind the one before it there, not at a page's start.
                let (mut to, mut ui, mut o) = ([dice.of(8) * 0x1000; 2], full.clone(), copied.clone());
                for (n, b) in full.buffers.iter().enumerate() {
                    let at = to[n % 2] + 16 * dice.of(200);
                    write(&blocks[n % 2], at as usize, b);
                    to[n % 2] = (at + b.len() as u64).next_multiple_of(0x1000);
                    let r = Ring::new(blocks[n % 2].clone(), at, b.len() as u64).unwrap();
                    o.buffers.insert(n, (0x80_4000_0000 + APART * (n as u64 % 2) + at, r));
                    ui.buffers[n] = Arc::new(vec![]);
                }
                let given: Vec<_> = (0..2u64).map(|n| (0x80_4000_0000 + APART * n, blocks[n as usize].clone())).collect();
                let m = match maker.make(&base, &k, &pipes, &ui, None, &o) {
                    Ok(m) => m,
                    Err(e) => { assert!(uipool::copied(|| other.anew(&base, &k, &pipes, &full, None, &copied)).is_err(), "{what}: {e}"); continue }
                };
                let f = uipool::copied(|| other.anew(&base, &k, &pipes, &ui, None, &o)).unwrap();
                assert!(m.job.snap.bufs == f.job.snap.bufs && m.job.snap.parts == f.job.snap.parts && m.desc == f.desc, "{what}: the kept job is another");
                let c = uipool::copied(|| other.anew(&base, &k, &pipes, &full, None, &copied)).unwrap();
                let bytes = |s: &smelt_cmd::snap::Snapshot| s.bufs.iter().map(|b| b.words.len()).sum::<usize>();
                smaller += (bytes(&f.job.snap) < bytes(&c.job.snap)) as u32;
                let t = k.exec.ui_lay(&Job { desc: &m.desc, snap: &m.job.snap, fill: Some(0x5a), before: None, after: &[], anew: false, changes: uipool::changes(&m.job.snap), source: None, onto: None, unordered: false,
                    beside: Beside { ta: &m.ta, textures: &given, ..Beside::default() } }).unwrap_or_else(|e| panic!("{what}: {e:?}"));
                k.exec.ui_kick(t, None).unwrap();
                k.exec.ui_wait(t).unwrap();
                // The one before keeps its slot until now, so that the two take turns.
                if let Some(t) = last.replace(t) { k.exec.ui_release(t) }
                {
                    let mut w = w.lock().unwrap();
                    let kick = w.kicks.last_mut().unwrap();
                    for (n, (x, y)) in f.job.pass.draws.iter().zip(&c.job.pass.draws).enumerate() {
                        let vertices = x.buffers.iter().zip(&y.buffers).map(|(x, y)| { assert_eq!((x.stride, x.size), (y.stride, y.size)); (x.va, y.va, x.size as usize) });
                        let indices = x.index.as_ref().zip(y.index.as_ref()).map(|(a, b)| (a.va, b.va, x.count as usize * a.bits as usize / 8));
                        for (va, was, len) in vertices.chain(indices) {
                            let there = at(&kick.memory, va, len).unwrap_or_else(|| panic!("{what}: draw {n}: {va:#x} is not mapped"));
                            // What the other job would read, out of that job.
                            let (i, k) = c.job.snap.find(was & !3, 1).unwrap();
                            let words: Vec<u8> = c.job.snap.bufs[i..].iter().flat_map(|b| &b.words).skip(k).take((len + 3).div_ceil(4) + 1).flat_map(|w| w.to_le_bytes()).skip(was as usize & 3).take(len).collect();
                            assert!(there == words, "{what}: draw {n}: {va:#x} holds other bytes");
                        }
                    }
                    kick.memory.clear();
                }
                maker.done(m.job.snap);
                jobs += 1;
            }
        }
        let c = maker.shelf.counts.borrow();
        println!("RINGS {jobs} jobs, {smaller} of them smaller than with their buffers in them; {}", maker.shelf.line());
        assert!(jobs > 30 && smaller == jobs && c.patched > 20 && !maker.shelf.over);
        if let Some(t) = last { k.exec.ui_release(t) }
        // Two blocks, two slots; and none was mapped a second time.
        assert_eq!(w.lock().unwrap().made(22, 0), 4 + 2, "besides each slot's own target");
        let wraps: usize = blocks.iter().map(|b| w.lock().unwrap().wraps(b.ptr() as usize)).sum();
        assert_eq!(wraps, 4);
        // iOS's blocks are mapped for the GPU to read alone, by the mapping itself; what is ours it may write.
        // (Looked at once the lock is free, or a failure here would take the whole process with it.)
        let (theirs, all) = { let w = w.lock().unwrap(); (blocks.iter().map(|b| w.mapped_with(b.ptr() as usize)).collect::<Vec<_>>(), w.seen.clone()) };
        assert!(theirs.iter().all(|f| *f == [0x1831; 2]), "the GPU may write iOS's buffers: {theirs:x?}");
        let ours: Vec<_> = all.into_iter().filter(|s| blocks.iter().all(|b| b.ptr() as usize != s.0)).collect();
        assert!(!ours.is_empty() && ours.iter().all(|s| s.1 == 0x1833), "{ours:x?}");
        drop((blocks, few));
        k.exec.ui_idle();
        assert!(held.iter().all(|h| h.strong_count() == 1), "let go while a job had just named it");
        std::thread::sleep(std::time::Duration::from_millis(2100));
        k.exec.ui_idle();
        assert!(held.iter().all(|h| h.strong_count() == 0), "iOS's memory is still held");
        crate::uikeep::ON.set(false);
        w.lock().unwrap().kicks.clear();
    }

    /// The CPU's hands on memory that the fake GPU draws into, by descriptor.
    #[cfg(feature = "rings")]
    pub(crate) struct Mem(std::collections::BTreeMap<i32, (usize, usize)>);
    #[cfg(feature = "rings")]
    impl Mem {
        pub(crate) fn of(sizes: &[(i32, u64)], w: &std::sync::Mutex<crate::uisession::tests::World>) -> Mem {
            let m = Mem(sizes.iter().map(|&(fd, n)| {
                let p = Box::leak(vec![0u8; n as usize + 0x4000].into_boxed_slice()).as_mut_ptr() as usize;
                (fd, (p.next_multiple_of(0x4000), n as usize))
            }).collect());
            w.lock().unwrap().dmabufs.extend(m.0.iter().map(|(a, b)| (*a, *b)));
            m
        }
        #[allow(clippy::mut_from_ref)]
        pub(crate) fn at(&self, fd: i32) -> &mut [u8] {
            let (p, n) = self.0[&fd];
            // SAFETY: leaked above; one thread at a time, and the GPU is that thread's.
            unsafe { std::slice::from_raw_parts_mut(p as *mut u8, n) }
        }
    }
    #[cfg(feature = "rings")]
    impl crate::uishared::Cpu for Mem {
        fn look(&self, fd: i32, _: u64) -> Option<Vec<u8>> { Some(self.at(fd).to_vec()) }
        fn mark(&self, fd: i32, _: u64, at: &[u64]) -> bool { at.iter().for_each(|&a| self.at(fd)[a as usize..][..4].copy_from_slice(&crate::uishared::MARK)); true }
        fn fill(&self, fd: i32, _: u64, byte: u8) -> bool { self.at(fd).fill(byte); true }
        fn words(&self, fd: i32, _: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> { Some(at.iter().map(|&a| self.at(fd)[a as usize..][..4].try_into().unwrap()).collect()) }
    }

    /// The fake GPU draws a byte made of all that the job reads as vertices. The answer: whether it finds something else in place than the CPU does.
    #[cfg(feature = "rings")]
    pub(crate) fn gpu(w: &std::sync::Mutex<crate::uisession::tests::World>) -> Arc<std::sync::atomic::AtomicBool> {
        let stale = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s = stale.clone();
        w.lock().unwrap().draws = Some(Box::new(move |m| crate::uishared::READS.with_borrow(|r| {
            assert!(!r.is_empty());
            // FNV-1a: with a sum alone four equal changes cancelled each other out.
            let mut v = 0x811c_9dc5u32;
            for &(va, n) in r {
                let there = at(m, va, n as usize).unwrap_or_else(|| panic!("{va:#x} is not mapped"));
                let wrong = (s.load(std::sync::atomic::Ordering::Relaxed) && va >= smelt_kmd::import::GUEST_WINDOW.0) as u8;
                for b in there.iter().chain([&wrong]) { v = (v ^ *b as u32).wrapping_mul(0x0100_0193) }
            }
            (v ^ v >> 8 ^ v >> 16 ^ v >> 24) as u8
        })));
        stale
    }

    /// The buffers of a recorded pass (20: vertices, read from its byte 0x1000 on; 21: indices), in one block of iOS's; what they held is what iDroid's copy holds from now on.
    #[cfg(feature = "rings")]
    pub(crate) fn in_block(rec: &mut reims_vgpu_vulkan::offload::PassRecord, b: &Arc<HostRegion>) {
        use reims_vgpu_vulkan::offload::{RecBuffer, RecPages};
        for (id, x) in &mut rec.buffers {
            let (offset, bytes) = (if *id == 20 { UNUSED as u64 } else { 0x8020 }, x.bytes().unwrap());
            write(b, offset as usize, &bytes);
            let pages = RecPages { block: 11, address: b.ptr() as usize, length: b.len() as u64, offset, keep: Arc::new(()) };
            *x = RecBuffer::new(x.len, move || Some(bytes.clone())).with_pages(Some(pages)).said_over_a_surface(Some(false));
        }
    }
    /// A byte of the vertices that no draw reads, and one that is read.
    #[cfg(feature = "rings")]
    pub(crate) const UNUSED: usize = 0x4010;
    #[cfg(feature = "rings")]
    pub(crate) const USED: usize = UNUSED + 0x1000;

    /// A dry turn whose job reads iOS's buffers in place. The fake GPU draws what it finds at the addresses the job names, into memory of ours and into iOS's image; the CPU's hands are on that memory. A job held
    /// against itself is EQUAL whatever lies there, which is why the first turns of each shape are held against copies: there wrong bytes, stale ones and ones that iOS writes meanwhile all come out as another
    /// picture, and what the CPU found in place says which of them can be ours.
    #[cfg(feature = "rings")]
    #[test]
    fn a_dry_turn_in_place_is_held_against_copies() {
        use crate::uishared::tests::case;
        use crate::uishared::{into, into_against, Bytes, End, Maker, Turn, TurnEnd};
        use std::cell::{Cell, RefCell};
        use std::sync::atomic::Ordering::Relaxed;
        use std::time::Duration;

        if !crate::uisession::tests::as_on_the_phone_with("uirings::tests::a_dry_turn_in_place_is_held_against_copies", &[]) { return }
        /// Does `then` at the `n`th question whether the turn is still ours.
        struct Asked<'a>(Cell<u32>, u32, &'a dyn Fn(), RefCell<Vec<TurnEnd>>);
        impl Turn for Asked<'_> {
            fn vulkan_drew(&self) -> bool { false }
            fn wait(&self, _: Duration) -> Result<(), String> { self.0.set(self.0.get() + 1); if self.0.get() == self.1 { (self.2)() } Ok(()) }
            fn done(&self, end: TurnEnd) { self.3.borrow_mut().push(end) }
        }

        let Some(mut c) = case(100, 36, 128) else { return };
        let (k, w) = kicker(&c.dir, &c.base);
        let mem = Mem::of(&c.sizes(), &w);
        let stale = gpu(&w);
        let (b, _held) = block(11, 0x1_0000);
        in_block(&mut c.rec, &b);
        let kinds = |load: bool, c: &crate::uishared::tests::Case| {
            let (rec, plan, whole) = c.made();
            let ui = Ui { buffers: crate::turn::buffers(&rec, &plan, true).unwrap(), textures: crate::turn::textures(&rec, &plan).unwrap(), ..whole };
            assert!(ui.buffers.iter().all(|b| b.is_empty()), "both lie in the block");
            let m = Maker { rings: true, ..c.maker(&k) };
            let copies = || crate::turn::buffers(&rec, &plan, false);
            // A vertex that is read; one that is not: its buffer goes on in front of where the draws begin.
            let (used, unused) = (USED, UNUSED);
            let (right, wrong) = ([1u8; 4], [9u8; 4]);
            let set = |at: usize, v: &[u8]| write(&b, at, v);
            let dry = |new: bool, asked: u32, then: &dyn Fn()| -> (End, usize) {
                mem.at(30).fill(0x33);
                let t = Asked(Cell::new(0), asked, then, Default::default());
                let before = w.lock().unwrap().kicks.len();
                let end = match new {
                    true => into_against(&m, &rec, &plan, &ui, true, Some(&t), &mem, true, &mut |_| Ok(()), Some(&copies)),
                    false => into(&m, &rec, &plan, &ui, true, Some(&t), &mem, true, &mut |_| Ok(())),
                };
                assert_eq!(*t.3.borrow(), [TurnEnd::Untouched]);
                w.lock().unwrap().kicks[before..].iter_mut().for_each(|k| k.memory.clear());
                let kicks = w.lock().unwrap().kicks.len() - before;
                (end, kicks)
            };
            let none = || ();
            let of = |e: &End| match e { End::Dry(d, _) => (d.pixels, None), End::Against(d, _, b) => (d.pixels, Some(*b)), e => panic!("{e:?}") };
            let clean = |b: Option<Bytes>| b.is_some_and(|b| b.held() && !b.flat);

            // As it should be: equal both ways, two jobs each.
            let (old, new) = (dry(false, 0, &none), dry(true, 0, &none));
            assert_eq!((of(&old.0), of(&new.0).0, old.1, new.1), ((0, None), 0, 2, 2), "load {load}: {old:?} {new:?}");
            assert!(clean(of(&new.0).1));

            // Other bytes in place than iDroid's copy has: held against itself the job is EQUAL, against the copies every pixel differs, and the CPU sees the bytes too.
            set(used, &wrong);
            let (old, new) = (dry(false, 0, &none), dry(true, 0, &none));
            assert_eq!(of(&old.0), (0, None), "load {load}: this is what made the test needed");
            let (pixels, bytes) = of(&new.0);
            let bytes = bytes.unwrap();
            assert!(pixels == 3600 && !bytes.held() && bytes.before == bytes.after && bytes.before.bytes == 4 && bytes.before.first == Some((bytes.before.first.unwrap().0, 0x1000)) && bytes.copy.bytes == 0, "load {load}: {new:?}");
            set(used, &right);

            // The CPU finds the right bytes and the GPU does not (a cache nobody wrote back): only this is surely ours.
            stale.store(true, Relaxed);
            let (old, new) = (dry(false, 0, &none), dry(true, 0, &none));
            stale.store(false, Relaxed);
            assert_eq!(of(&old.0), (0, None));
            assert!(of(&new.0).0 == 3600 && clean(of(&new.0).1), "load {load}: {new:?}");

            // iOS writes after the CPU looked and before the GPU reads: the last question comes right before the kick (the first is asked before any job is sent, the second for ours).
            let last = 4;
            let new = dry(true, last, &|| set(used, &wrong));
            let bytes = of(&new.0).1.unwrap();
            assert!(of(&new.0).0 == 3600 && bytes.before.bytes == 0 && bytes.after.bytes == 4 && !bytes.held(), "load {load}: {new:?}");
            set(used, &right);

            // What no draw reads may change: the pictures are equal, and the bytes are said all the same.
            let new = dry(true, last, &|| set(unused, &wrong));
            let bytes = of(&new.0).1.unwrap();
            assert!(of(&new.0).0 == 0 && bytes.after.bytes == 4, "load {load}: {new:?}");
            set(unused, &right);

            // The copies cannot be read: nothing is sent, and the turn goes back.
            let t = Asked(Cell::new(0), 0, &none, Default::default());
            let end = into_against(&m, &rec, &plan, &ui, true, Some(&t), &mem, true, &mut |_| panic!("submitted"), Some(&|| Err(crate::uilive::No("ui-buffer".into(), "x".into()))));
            assert!(matches!(&end, End::NotDrawn(n) if n.0 == "ui-buffer") && *t.3.borrow() == [TurnEnd::Untouched], "{end:?}");
            // Not dry, or with nothing in place: nothing is held against anything.
            mem.at(30).fill(0x33);
            let t = Asked(Cell::new(0), 0, &none, Default::default());
            assert_eq!(into_against(&m, &rec, &plan, &ui, true, Some(&t), &mem, false, &mut |_| Ok(()), Some(&copies)), End::Drawn);
            let (off, whole) = (Maker { rings: false, ..c.maker(&k) }, Ui { buffers: copies().unwrap(), ..ui.clone() });
            let t = Asked(Cell::new(0), 0, &none, Default::default());
            assert!(matches!(into_against(&off, &rec, &plan, &whole, true, Some(&t), &mem, true, &mut |_| Ok(()), Some(&copies)), End::Dry(d, _) if d.pixels == 0));
        };
        for load in [false, true] {
            if load { c.load() }
            kinds(load, &c);
        }
        println!("KIND in place against copies: right, wrong from the start, stale for the GPU alone, written meanwhile, written where nobody reads");
    }

    /// An index past its vertex buffer is refused as ever, wherever the indices lie.
    #[test]
    fn an_index_past_the_end_is_refused_where_it_lies() {
        let Some((_, base, pipes, passes)) = roomy() else { return println!("SKIP: no pm4 or grabs") };
        let Some((ui, d)) = passes.iter().filter(|p| !p.1.load).find_map(|(_, u)| Some((u, u.draws.iter().find(|d| d.index.is_some())?))) else { return println!("SKIP: no indexed draw") };
        let (at, bits) = d.index.unwrap();
        let bytes = ui.buffers[at.buffer].clone();
        let (b, _) = block(3, bytes.len().next_multiple_of(0x4000) + 0x4000);
        let mut o = Outside::default();
        o.buffers.insert(at.buffer, (0x80_4000_0000, Ring::new(b.clone(), 0, bytes.len() as u64).unwrap()));
        let mut u = ui.clone();
        u.buffers[at.buffer] = Arc::new(vec![]);
        write(&b, 0, &bytes);
        let build = |o: &Outside| uipass::build_beside(&base, &pipes, &u, None, o).map(drop);
        build(&o).unwrap();
        write(&b, at.offset as usize, &vec![0xfe; bits as usize / 8]);
        assert!(build(&o).unwrap_err().contains("ui-vertex"));
    }
}
