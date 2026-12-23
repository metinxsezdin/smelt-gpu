//! Behaviour on the recording transport (no driver, no vendor data).

use smelt_kmd::{Device, Error, MemContext, Place, Recorder, Timeline, TransferContext};

fn ids(r: &std::rc::Rc<std::cell::RefCell<Vec<smelt_kmd::Packet>>>) -> Vec<(u32, u32)> {
    r.borrow().iter().map(|p| (p.group, p.func)).collect()
}

#[test]
fn va_allocator_and_cleanup_order() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    {
        let mem = MemContext::new(&dev).unwrap();
        let h = mem.open_heap(1).unwrap();
        let a = mem.alloc(Place::At(h.base + 0x10000), 0x2000, 0x8000_0033, "a").unwrap();
        assert_eq!(mem.alloc(Place::At(h.base + 0x11000), 0x1000, 0x33, "b").err(), Some(Error::BadRange { va: h.base + 0x11000, size: 0x1000 }));
        let b = mem.alloc(Place::Heap { index: 1, align: 0x1000 }, 0x3000, 0x33, "b").unwrap();
        assert_eq!(b.va(), h.base + h.reserved);
        let c = mem.alloc(Place::Heap { index: 1, align: 0x1000 }, 0x10000, 0x33, "c").unwrap();
        assert_eq!(c.va(), h.base + 0x12000, "first fit skips the fixed range");
        assert!(a.write(1, 7) && a.read(1) == Some(7) && a.read(0x800).is_none());
        assert!(matches!(mem.alloc(Place::At(0x10), 0x1000, 0x33, "x"), Err(Error::NoHeap(_))));
    }
    dev.close().unwrap();
    let v = ids(&log);
    // the failed allocations sent nothing; frees: c, b, a (unreserve then unref), heap, context, disconnect
    assert_eq!(&v[v.len() - 9..], &[(6, 17), (6, 7), (6, 17), (6, 7), (6, 17), (6, 7), (6, 12), (6, 10), (1, 1)]);
    // the three unreserves name c, b, a: reservation handles in descending order
    let res: Vec<u64> = log.borrow().iter().filter(|p| (p.group, p.func) == (6, 17))
        .map(|p| u64::from_le_bytes(p.input[..8].try_into().unwrap())).collect();
    assert!(res.len() == 3 && res[0] > res[1] && res[1] > res[2], "{res:x?}");
}

/// A fence that ended with an error is signalled for poll. The job did not end as it should, so it counts as one that never did.
#[test]
fn a_fence_that_ended_with_an_error_is_no_signal() {
    for (status, good) in [(1, true), (0, true), (-5, false), (-125, false)] {
        let dev = Device::connect(Box::new(Recorder::new(false).ended_with(status))).unwrap();
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let tl = Timeline::new(&dev, "t").unwrap();
        let tctx = TransferContext::new(&mem, 1, 4, 0xffff_ffff, 0x10).unwrap();
        let f = tctx.submit(&[0u8; 56], &tl, 1, 0, "TDM").unwrap();
        assert_eq!(f.wait(10), if good { Ok(()) } else { Err(Error::Fence { what: "TDM", errno: status }) });
        assert_eq!((dev.is_poisoned(), f.status()), (!good, Some(status)));
    }
}

#[test]
fn nothing_freed_after_unsignalled_fence() {
    let rec = Recorder::new(false).unsignalled();
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    {
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(1).unwrap();
        let _buf = mem.alloc(Place::Heap { index: 1, align: 0x1000 }, 0x1000, 0x33, "dst").unwrap();
        let tl = Timeline::new(&dev, "t").unwrap();
        let tctx = TransferContext::new(&mem, 1, 4, 0xffff_ffff, 0x10).unwrap();
        let f = tctx.submit(&[0u8; 56], &tl, 1, 0, "TDM").unwrap();
        assert_eq!(f.wait(10), Err(Error::FenceTimeout("TDM")));
        assert!(dev.is_poisoned());
    }
    let last = *ids(&log).last().unwrap();
    assert_eq!(last, (137, 4), "no destroy, unref or disconnect after the submit");
    assert_eq!(dev.close(), Err(Error::FenceTimeout("TDM")));
    assert_eq!(*ids(&log).last().unwrap(), (137, 4));
}
