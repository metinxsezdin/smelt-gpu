//! The guest-memory import layer on the recorder: sub-page ranges, one wrap per region, overlap refusal, the cache
//! operations, and the clean-up order (wraps in reverse, then their addresses given back).

use smelt_kmd::import::{Imports, GUEST_WINDOW, WRAP_FLAGS};
use smelt_kmd::{Device, MemContext, Recorder};

fn block(len: usize) -> (*mut u8, std::alloc::Layout) {
    let l = std::alloc::Layout::from_size_align(len, 4096).unwrap();
    // SAFETY: nonzero size.
    (unsafe { std::alloc::alloc_zeroed(l) }, l)
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

#[test]
fn imports_reuse_offsets_cache_ops_and_order() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let (p, l) = block(0x4000);
    {
        let dev = Device::connect(Box::new(rec)).unwrap();
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let mut im = Imports::new(&mem, GUEST_WINDOW, WRAP_FLAGS);
        // SAFETY: our own block, alive past the Device; only the recorder sees the addresses.
        let (a, b, c) = unsafe {
            let a = im.import(p.add(0x10), 0x20).unwrap(); // sub-page: wraps page 0
            let b = im.import(p.add(0x800), 0x100).unwrap(); // same page: reused
            let c = im.import(p.add(0x2ff0), 0x20).unwrap(); // crosses pages 2-3: a second wrap of 2 pages
            (a, b, c)
        };
        assert_eq!((a.region, b.region, c.region), (0, 0, 1));
        assert_eq!(a.gpu, GUEST_WINDOW.0 + 0x10);
        assert_eq!(b.gpu, GUEST_WINDOW.0 + 0x800);
        assert_eq!(c.gpu, GUEST_WINDOW.0 + 0x1000 + 0xff0);
        assert_eq!(im.buffer(1).unwrap().size(), 0x2000);
        // Pages 0-1: overlaps wrap 0 without being inside it.
        assert!(unsafe { im.import(p.add(0xff0), 0x20) }.is_err());
        assert_eq!(im.len(), 2);
        im.clean_all().unwrap();
        im.invalidate_all().unwrap();
        drop(im);
        drop(mem);
        dev.close().unwrap();
    }
    let pk = log.borrow();
    let ids: Vec<(u32, u32)> = pk.iter().map(|k| (k.group, k.func)).collect();
    let wraps: Vec<usize> = ids.iter().enumerate().filter(|(_, x)| **x == (22, 0)).map(|(i, _)| i).collect();
    assert_eq!(wraps.len(), 2, "{ids:?}");
    // 22.0 input: cpu_va, flags, size.
    assert_eq!(u64_at(&pk[wraps[0]].input, 0), p as u64);
    assert_eq!(u64_at(&pk[wraps[0]].input, 8), WRAP_FLAGS);
    assert_eq!(u64_at(&pk[wraps[0]].input, 16), 0x1000);
    assert_eq!(u64_at(&pk[wraps[1]].input, 0), p as u64 + 0x2000);
    assert_eq!(u64_at(&pk[wraps[1]].input, 16), 0x2000);
    // 13.1: clean both, then invalidate both (op at +32).
    let ops: Vec<u32> = pk.iter().filter(|k| (k.group, k.func) == (13, 1))
        .map(|k| u32::from_le_bytes(k.input[32..36].try_into().unwrap())).collect();
    assert_eq!(ops, vec![1, 1, 2, 2]);
    // Drop: the second wrap's unreserve comes first (reverse order), each followed by its PMR unref.
    let frees: Vec<(u32, u32)> = ids.iter().copied().filter(|x| *x == (6, 17) || *x == (6, 7)).collect();
    assert_eq!(frees, vec![(6, 17), (6, 7), (6, 17), (6, 7)]);
    let unres: Vec<u64> = pk.iter().filter(|k| (k.group, k.func) == (6, 17)).map(|k| u64_at(&k.input, 0)).collect();
    assert!(unres[0] > unres[1], "reverse order: the later reservation handle first");
    // SAFETY: allocated above with this layout; the device is gone.
    unsafe { std::alloc::dealloc(p, l) };
}

#[test]
fn import_all_merges_first_and_import_at_keeps_the_page_offset() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let (p, l) = block(0x4000);
    {
        let dev = Device::connect(Box::new(rec)).unwrap();
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let mut im = Imports::new(&mem, GUEST_WINDOW, WRAP_FLAGS);
        // SAFETY: as above.
        let s = unsafe { im.import_all(&[(p.add(0xff0), 0x20), (p.add(0x10), 0x10), (p.add(0x3000), 4)]) }.unwrap();
        assert_eq!(im.len(), 2, "pages 0-1 merged, page 3 alone");
        assert_eq!(s.iter().map(|x| x.region).collect::<Vec<_>>(), vec![0, 0, 1]);
        assert_eq!(s[0].gpu, s[1].gpu + 0xfe0);
        let mut fixed = Imports::new(&mem, GUEST_WINDOW, WRAP_FLAGS);
        assert!(unsafe { fixed.import_at(0x80_0100_0010, p.add(0x2020), 4) }.is_err(), "page offsets differ");
        let f = unsafe { fixed.import_at(0x80_0100_0020, p.add(0x2020), 4) }.unwrap();
        assert_eq!(f.gpu, 0x80_0100_0020);
        drop(fixed);
        drop(im);
        drop(mem);
        dev.close().unwrap();
    }
    assert_eq!(log.borrow().iter().filter(|k| (k.group, k.func) == (22, 0)).count(), 3);
    // SAFETY: as above.
    unsafe { std::alloc::dealloc(p, l) };
}
