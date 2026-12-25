//! Outside memory on the recording transport: wrap, dma-buf import/export, cache ops (pvr/MEMSHARE-NOTES.md).

use smelt_kmd::{abi, CacheOp, Device, Error, MemContext, Place, Recorder};

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

const RW: u64 = 0x33; // GPU r/w + CPU r/w

#[test]
fn wrap_host_packets_and_cleanup() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    // Stand-in for a MAP_SHARED view of the guest's memfd: 3 pages, page aligned.
    let layout = std::alloc::Layout::from_size_align(0x3000, 0x1000).unwrap();
    let host = unsafe { std::alloc::alloc_zeroed(layout) };
    {
        let mem = MemContext::new(&dev).unwrap();
        let h = mem.open_heap(1).unwrap();
        let start = log.borrow().len();
        // SAFETY: `host` is our own page-aligned allocation, freed only after the device is closed; no GPU job runs.
        let b = unsafe { mem.wrap_host(Place::Heap { index: 1, align: 0x1000 }, host, 0x3000, RW) }.unwrap();
        assert_eq!(b.va(), h.base + h.reserved);
        assert!(!b.is_cpu_mapped(), "the host keeps its own mapping");
        let p = log.borrow()[start..].to_vec();
        assert_eq!(p.iter().map(|p| (p.group, p.func)).collect::<Vec<_>>(), [(22, 0), (6, 16)]);
        assert_eq!(p[0].input.len(), 24);
        assert_eq!((u64_at(&p[0].input, 0), u64_at(&p[0].input, 8), u64_at(&p[0].input, 16)), (host as u64, RW, 0x3000));
        // the map names the wrapped PMR
        assert_eq!(u64_at(&p[1].input, 32), b.pmr());
        b.cache_op(CacheOp::Clean, host, 0, 0x3000).unwrap();
        let c = log.borrow().last().unwrap().clone();
        assert_eq!((c.group, c.func, c.input.len()), (13, 1, 36));
        assert_eq!(u32::from_le_bytes(c.input[32..36].try_into().unwrap()), 1);
        assert_eq!(b.cache_op(CacheOp::Invalidate, host, 0x2000, 0x2000), Err(Error::BadRange { va: b.va() + 0x2000, size: 0x2000 }));
    }
    dev.close().unwrap();
    let v: Vec<(u32, u32)> = log.borrow().iter().map(|p| (p.group, p.func)).collect();
    assert_eq!(&v[v.len() - 5..], &[(6, 17), (6, 7), (6, 12), (6, 10), (1, 1)], "unreserve, unref, heap, ctx, disconnect");
    unsafe { std::alloc::dealloc(host, layout) };
}

/// Memory of iOS's: made as every wrap, mapped without the GPU's right to write, and nothing else changed.
#[test]
fn wrap_host_to_read_maps_without_the_right_to_write() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    let layout = std::alloc::Layout::from_size_align(0x2000, 0x1000).unwrap();
    let host = unsafe { std::alloc::alloc_zeroed(layout) };
    {
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let start = log.borrow().len();
        let place = || Place::Heap { index: 1, align: 0x1000 };
        // SAFETY: `host` is our own page-aligned allocation, freed only after the device is closed; no GPU job runs.
        let (a, b) = unsafe { (mem.wrap_host(place(), host, 0x2000, 0x1833).unwrap(), mem.wrap_host_to_read(place(), host, 0x2000, 0x1833).unwrap()) };
        let p = log.borrow()[start..].to_vec();
        assert_eq!(p.iter().map(|p| (p.group, p.func)).collect::<Vec<_>>(), [(22, 0), (6, 16), (22, 0), (6, 16)]);
        assert_eq!(p[0].input, p[2].input, "the memory is made alike");
        assert_eq!((u64_at(&p[1].input, 8), u64_at(&p[3].input, 8)), (0x1833, 0x1831), "the map's flags");
        assert_eq!((u64_at(&p[3].input, 0), u64_at(&p[3].input, 32)), (b.va(), b.pmr()));
        assert_ne!(a.va(), b.va());
        // SAFETY: refused before any use.
        assert!(matches!(unsafe { mem.wrap_host_to_read(place(), 0x1234 as *mut u8, 0x1000, RW) }, Err(Error::Input(_))));
    }
    dev.close().unwrap();
    unsafe { std::alloc::dealloc(host, layout) };
}

#[test]
fn wrap_host_refuses_unaligned_without_a_call() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    let mem = MemContext::new(&dev).unwrap();
    mem.open_heap(1).unwrap();
    let n = log.borrow().len();
    let place = Place::Heap { index: 1, align: 0x1000 };
    // SAFETY: these pointers are refused (unaligned address or size, null) before they are used or sent.
    unsafe {
        assert!(matches!(mem.wrap_host(place, 0x1234 as *mut u8, 0x1000, RW), Err(Error::Input(_))));
        assert!(matches!(mem.wrap_host(place, 0x1000 as *mut u8, 0x1800, RW), Err(Error::Input(_))));
        assert!(matches!(mem.wrap_host(place, std::ptr::null_mut(), 0x1000, RW), Err(Error::Input(_))));
    }
    assert_eq!(log.borrow().len(), n);
    assert!(!dev.is_poisoned());
    // the refused ranges were given back: the next buffer still starts at the heap's first free address
    let b = mem.alloc(place, 0x1000, RW, "x").unwrap();
    let h = smelt_kmd::abi::HEAP_BASES[1];
    assert_eq!(b.va(), h);
}

#[test]
fn dmabuf_import_export() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    {
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let place = Place::Heap { index: 1, align: 0x1000 };
        // the recorder's dma-buf holds 1 MiB
        let a = mem.import_dmabuf(place, 7, 0x10_0000, RW, "guest-surface").unwrap();
        let p = log.borrow().iter().rev().nth(1).unwrap().clone();
        assert_eq!((p.group, p.func, p.input.len()), (11, 0, 24));
        assert_eq!(i32::from_le_bytes(p.input[16..20].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(p.input[20..24].try_into().unwrap()), 14, "name with its NUL");
        assert_eq!(a.size(), 0x10_0000);
        assert_eq!(a.kernel_size(), 0x10_0000);
        // Any other size than the dma-buf's: the PMR is unreferenced, no map (the kernel refuses a part of one), device fine
        for size in [0x4000, 0xf_f000, 0x20_0000] {
            let n = log.borrow().len();
            assert!(matches!(mem.import_dmabuf(place, 7, size, RW, "part"), Err(Error::Input(_))));
            let v: Vec<(u32, u32)> = log.borrow()[n..].iter().map(|p| (p.group, p.func)).collect();
            assert_eq!(v, [(11, 0), (6, 7)]);
        }
        assert!(!dev.is_poisoned());
        assert!(matches!(mem.import_dmabuf(place, -1, 0x1000, RW, "x"), Err(Error::Input(_))));
        // the reverse way: our allocation exported for ikernel
        let b = mem.alloc(place, 0x4000, RW, "surface-ram").unwrap();
        let fd = b.export_dmabuf().unwrap();
        assert!(fd >= 0);
        let e = log.borrow().last().unwrap().clone();
        assert_eq!((e.group, e.func), (11, 1));
        assert_eq!(u64_at(&e.input, 0), b.pmr());
    }
    dev.close().unwrap();
}

#[test]
fn new_calls_are_listed_for_packet_masks() {
    for (g, f) in [(22, 0), (11, 0), (11, 1), (13, 1)] {
        assert!(abi::call_by_id(g, f).is_some(), "{g}.{f}");
    }
}
