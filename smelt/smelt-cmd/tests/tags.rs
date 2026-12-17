//! No vendor data needed: every non-zero built word has a name, and size/draw changes touch only the words the
//! notes say they do.

use smelt_cmd::{build, Desc, Draw, Error};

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
    for size in [32, 64] {
        let b = build(&Desc::baseline(size), &geom(), 0x40da_6010).unwrap();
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
    let mut d = Desc::baseline(48);
    assert_eq!(build(&d, &geom(), 0).err(), Some(Error::Size { width: 48, height: 48 }));
    d.force = true;
    assert!(build(&d, &geom(), 0).is_ok());
    let mut d = Desc::baseline(32);
    d.draws.push(d.draws[0]);
    assert_eq!(build(&d, &geom(), 0).err(), Some(Error::Draws(2)));
    d.draws = vec![Draw { vertices: 4, ..d.draws[0] }];
    assert_eq!(build(&d, &geom(), 0).err(), Some(Error::Vertices(4)));
    assert_eq!(build(&Desc::baseline(32), &[0; 3], 0).err(), Some(Error::GeomInput(3)));
}
