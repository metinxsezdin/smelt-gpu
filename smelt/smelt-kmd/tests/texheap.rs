//! Texture-state heap on the recording transport (pvr/TEXTURE-NOTES 13): packets as the vendor's (k00L/k02L seq 117-128),
//! a 13.1 clean after every write, and no release packets for the reservation (never captured).

use smelt_kmd::{Device, MemContext, Recorder, TextureStateHeap};

fn u32_at(b: &[u8], o: usize) -> u32 { u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) }
fn u64_at(b: &[u8], o: usize) -> u64 { u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }

#[test]
fn reservation_pages_clean_and_no_release() {
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let dev = Device::connect(Box::new(rec)).unwrap();
    {
        let mem = MemContext::new(&dev).unwrap();
        for i in 0..16 { mem.open_heap(i).unwrap(); }
        let start = log.borrow().len();
        let t = TextureStateHeap::new(&mem).unwrap();
        let p = log.borrow()[start..].to_vec();
        assert_eq!(p.iter().map(|p| (p.group, p.func)).collect::<Vec<_>>(), [(6, 31), (6, 8), (6, 33), (6, 8), (6, 33)]);
        // 6.31: base, size (heap handle masked)
        assert_eq!((u64_at(&p[0].input, 0), u64_at(&p[0].input, 8), p[0].input.len()), (0xf0_0001_0000, 0x4000_0000, 24));
        for (a, m, idx) in [(1, 2, 0x3ffffu32), (3, 4, 0)] {
            assert_eq!((u64_at(&p[a].input, 0), u64_at(&p[a].input, 8), u32_at(&p[a].input, 32)), (0x1833, 0x1000, 17), "6.8 flags, size, annotation length");
            assert_eq!(p[m].input.len(), 36);
            assert_eq!((u64_at(&p[m].input, 0), u32_at(&p[m].input, 24), u32_at(&p[m].input, 28), u32_at(&p[m].input, 32)), (0x301, 1, 0, idx));
            assert_ne!(u64_at(&p[m].input, 16), 0, "maps into the reservation");
        }
        // write = words + 13.1 clean (op 1) of that page
        let n = log.borrow().len();
        t.write(0xf0_0001_0020, &[0x1806029c, 0xc00, 0x0037_1000, 0x4000_c080]).unwrap();
        let c = log.borrow()[n..].to_vec();
        assert_eq!(c.iter().map(|p| (p.group, p.func)).collect::<Vec<_>>(), [(13, 1)]);
        assert_eq!((u64_at(&c[0].input, 16), u32_at(&c[0].input, 32)), (0x1000, 1));
        assert_eq!(u64_at(&c[0].input, 24), u64_at(&p[4].input, 8), "image page PMR");
        assert_eq!(u64_at(&p[2].input, 16), u64_at(&p[4].input, 16), "one reservation");
        assert_eq!(t.read(0xf0_0001_0028), Some(0x0037_1000));
        t.write(0xf0_4000_ffe0, &[0xfff, 0, 2, 0]).unwrap();
        assert!(t.write(0xf0_0001_0ffc, &[1, 2]).is_err(), "crosses the page end");
        assert!(t.write(0xf0_0002_0000, &[1]).is_err(), "unmapped page");
    }
    dev.close().unwrap();
    let all: Vec<(u32, u32)> = log.borrow().iter().map(|p| (p.group, p.func)).collect();
    assert!(!all.iter().any(|&g| g == (6, 32) || g == (6, 34)), "no guessed release packets");
    assert_eq!(all.iter().filter(|&&g| g == (6, 12)).count(), 15, "heap 12 kept for the disconnect");
    assert!(!all.contains(&(6, 10)), "memory context left to the disconnect");
    assert_eq!(*all.last().unwrap(), (1, 1));
}
