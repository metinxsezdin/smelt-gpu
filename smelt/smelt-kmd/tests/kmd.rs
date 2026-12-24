//! Behaviour on the recording transport (no driver, no vendor data).

use smelt_kmd::{After, Device, Error, MemContext, Place, Recorder, SpillBuffer, Timeline, TransferContext};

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

/// A file of another driver's is waited for by its number, and only while it is open: one that is done is none, one that ended with an error or is no fence an error.
#[test]
fn another_drivers_file_is_waited_for_while_it_is_open() {
    use std::os::fd::{AsFd, AsRawFd};
    let file = std::fs::File::open("/dev/null").unwrap();
    let of = |r: Recorder| { let dev = Device::connect(Box::new(r)).unwrap(); After::another_drivers_file(&dev, file.as_fd()).map(|a| a.map(|a| a.count)) };
    assert_eq!(of(Recorder::new(false).ended_with(0)), Ok(Some(1)));
    assert_eq!(of(Recorder::new(false).ended_with(1)), Ok(None));
    assert_eq!(of(Recorder::new(false).ended_with(-5)), Err(Error::Fence { what: "another driver's", errno: -5 }));
    assert!(matches!(of(Recorder::new(false)), Err(Error::Input(e)) if e.contains(&file.as_raw_fd().to_string())));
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

/// The spill buffer's three calls, 6.8, 6.15 and 130.1, byte for byte the vendor's in capui2 `x_1000` but for handles, pointers and the process.
#[test]
fn the_spill_buffer_s_calls_are_the_vendors() {
    let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
    let Ok(log) = std::fs::read(format!("{sp}/capui2/out/x_1000.log")) else { return println!("SKIP: no capui2") };
    let log = String::from_utf8_lossy(&log);
    let theirs: Vec<(u32, u32, Vec<u8>)> = log.lines().filter_map(|l| {
        let (_, l) = l.split_once(" BR ")?;
        let (g, f) = l.split(' ').next()?.split_once('.')?;
        let x = l.split("IN=").nth(1)?.split(' ').next()?;
        Some((g.parse().ok()?, f.parse().ok()?, (0..x.len() / 2).map(|i| u8::from_str_radix(&x[2 * i..2 * i + 2], 16).unwrap()).collect()))
    }).collect();
    let at = theirs.iter().position(|c| (c.0, c.1) == (130, 1)).unwrap();
    let theirs = &theirs[at - 2..=at];
    let va = u64::from_le_bytes(theirs[1].2[..8].try_into().unwrap());
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    let before;
    {
        let mem = MemContext::new(&dev).unwrap();
        mem.open_heap(0).unwrap();
        mem.open_heap(1).unwrap();
        before = log.borrow().len();
        SpillBuffer::new(&mem, va, 0x200_0000).unwrap();
        // The range is taken: nothing of ours can be put there.
        assert!(mem.alloc(Place::At(va + 0x1000), 0x1000, 0x33, "x").is_err());
    }
    let ours: Vec<_> = log.borrow()[before..before + 3].iter().map(|p| (p.group, p.func, p.input.clone())).collect();
    for (a, b) in ours.iter().zip(theirs) {
        assert_eq!((a.0, a.1), (b.0, b.1));
        let mask = |v: &[u8]| smelt_kmd::abi::mask_packet(a.0, a.1, v, true);
        assert_eq!(mask(&a.2), mask(&b.2), "{}.{}", a.0, a.1);
    }
    // Its release was never captured: the heap and the context stay until the disconnect.
    assert!(!log.borrow()[before + 3..].iter().any(|p| (p.group, p.func) == (6, 10)));
}
