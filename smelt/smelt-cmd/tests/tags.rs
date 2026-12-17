//! No vendor data needed: every non-zero built word has a name, and size/draw changes touch only the words the
//! notes say they do.

use smelt_cmd::{build, Desc, Draw, Error, Format, Target, Tiling};

fn geom() -> Vec<u32> {
    // Stand-in for the caller's geometry context data: any non-zero values, so input words are counted.
    (1..=62).collect()
}

fn all(b: &smelt_cmd::Built) -> Vec<&smelt_cmd::Block> {
    let mut v: Vec<_> = b.commands().into_iter().collect();
    v.extend(b.mem.iter().map(|p| &p.block));
    v
}

#[test]
fn every_nonzero_word_is_named() {
    let mut targets: Vec<Target> = [32, 64, 128, 256].map(|n| Target::new(n, n)).to_vec();
    targets.push(Target::new(100, 36));
    targets.push(Target { tiling: Tiling::Linear, ..Target::new(32, 32) });
    targets.push(Target { tiling: Tiling::Linear, format: Format::Bgra8, ..Target::new(100, 36) });
    targets.push(Target { format: Format::Bgra8, ..Target::new(64, 32) });
    for t in targets {
        let b = build(&Desc::new(t), &geom(), 0x40da_6010).unwrap();
        for blk in all(&b) {
            assert_eq!(blk.coverage().untagged, 0, "{} has untagged words", blk.name);
        }
    }
}

#[test]
fn size_32_to_64_changes_49_words() {
    let a = build(&Desc::baseline(32), &geom(), 0).unwrap();
    let b = build(&Desc::baseline(64), &geom(), 0).unwrap();
    let mut n = 0;
    for (x, y) in all(&a).into_iter().zip(all(&b)) {
        n += x.words.iter().zip(&y.words).filter(|(p, q)| p != q).count();
    }
    n += a.bits.iter().zip(&b.bits).filter(|(p, q)| p.value != q.value).count();
    // TARGET-NOTES.md: 14 words in the commands, 35 in buffers (mksize.py reproduces all 49).
    assert_eq!(n, 49);
    let moved: Vec<u64> = a.mem.iter().zip(&b.mem).filter(|(p, q)| p.va != q.va).map(|(p, _)| p.va).collect();
    assert_eq!(moved, [0x80_0037_5000, 0x80_0039_5000], "only the constants and the TDM stream move");
}

#[test]
fn draws_and_sizes_are_checked() {
    // 9 tiles: no USC words measured for that count.
    let mut d = Desc::baseline(96);
    assert!(matches!(build(&d, &geom(), 0).err(), Some(Error::Unmeasured(_))));
    d.force = true;
    assert!(build(&d, &geom(), 0).is_ok());
    // Measured tile counts are accepted (48: 4 tiles, 100x36: 8 tiles), linear by exact captured size.
    assert!(build(&Desc::baseline(48), &geom(), 0).is_ok());
    assert!(build(&Desc::new(Target::new(100, 36)), &geom(), 0).is_ok());
    let lin = |w, h| Desc::new(Target { tiling: Tiling::Linear, ..Target::new(w, h) });
    assert!(build(&lin(100, 36), &geom(), 0).is_ok());
    assert!(build(&lin(64, 64), &geom(), 0).is_ok());
    // Linear: the exact sizes of smelt_cmd::size (cap12 + cap16), full screen included; 4096 wide is not measured.
    assert!(build(&lin(256, 32), &geom(), 0).is_ok() && build(&lin(1080, 2410), &geom(), 0).is_ok());
    assert!(matches!(build(&lin(4096, 64), &geom(), 0).err(), Some(Error::Unmeasured(_))));
    // FBC entry: measured at 256x256 only past 128.
    assert!(build(&Desc::baseline(256), &geom(), 0).is_ok());
    assert!(matches!(build(&Desc::new(Target::new(256, 128)), &geom(), 0).err(), Some(Error::Unmeasured(_))));
    assert_eq!(build(&Desc::baseline(0), &geom(), 0).err(), Some(Error::Size { width: 0, height: 0 }));
    let mut d = Desc::baseline(32);
    d.draws.push(d.draws[0]);
    assert_eq!(build(&d, &geom(), 0).err(), Some(Error::Draws(2)));
    d.draws = vec![Draw { vertices: 4, ..d.draws[0] }];
    assert_eq!(build(&d, &geom(), 0).err(), Some(Error::Vertices(4)));
    assert_eq!(build(&Desc::baseline(32), &[0; 3], 0).err(), Some(Error::GeomInput(3)));
}

#[test]
fn linear_has_no_fbc_entry_and_bgra_swaps() {
    let lin = Desc::new(Target { tiling: Tiling::Linear, ..Target::new(32, 32) });
    let b = build(&lin, &geom(), 0).unwrap();
    assert!(b.mem.iter().all(|p| p.va != lin.layout.fbc_table));
    assert!(build(&Desc::baseline(32), &geom(), 0).unwrap().mem.iter().any(|p| p.va == lin.layout.fbc_table));
    let t = Target { format: Format::Bgra8, ..Target::new(32, 32) };
    assert_eq!(t.pixel(0xff00_00ff), 0xffff_0000);
    assert_eq!(t.pixel(Desc::CLEAR_WORD), 0xff00_0040);
}
