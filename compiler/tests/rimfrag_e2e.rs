//! Our programs of iOS's four rims: that they differ from the captured ones in the registers of the constants alone, and that they are given in iOS's state alone, with every constant that iOS's functions need. Without
//! the files these tests say SKIP.
use smelt_shaderc::isel::{Blend, BlockWord, ColourState, Made};
use smelt_shaderc::rimfrag::{self, conditions, Outline, Part};
use smelt_shaderc::captured;
use std::collections::BTreeSet;

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("PVRSP").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/idroid-build/pvr-scratchpad-2026-12-17")).join(p)
}

#[test]
fn the_captured_ones_but_for_the_constants() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    let groups = |w: &[u32]| w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
    let long = |g: &[u32]| { let mut v = g.to_vec(); if v.len() < 3 { *v.last_mut().unwrap() &= !(1 << 31); v.extend(&[0x0040_0808, 0x8000_0400][v.len() - 1..]) } v };
    // The bits that may differ, written out here once more: number, whole or half, which half; of A the 128 as well.
    let field = |o: char| -> Vec<u32> { match o { 'A' => vec![6, 12, 20, 19, 29, 28, 46, 9, 81, 64], 'B' => vec![22, 32, 38, 40, 50, 58, 71, 10, 80], _ => vec![14, 21, 25, 27, 37, 39, 51, 26, 79] } };
    for (of, name, n) in [(Outline::Box, "rims-box", 316), (Outline::Corner, "rims-corner", 449)] {
        let (ours, was) = (rimfrag::program(of).unwrap(), captured::get(name).unwrap());
        assert_eq!(was.len(), n);
        let (a, b) = (groups(&ours), groups(&was));
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            let may: Vec<u32> = of.reads().iter().filter(|r| r.0 == i).flat_map(|r| field(r.1)).collect();
            if may.is_empty() { assert_eq!(x, y, "{of:?}, group {i}"); continue }
            let mask = may.iter().fold([0u32; 3], |mut m, b| { m[*b as usize / 32] |= 1 << (b % 32); m });
            assert!(long(x).iter().zip(long(y)).zip(mask).all(|((p, q), m)| (p ^ q) & !m == 0), "{of:?}, group {i}");
        }
        // every word of the block is read, a word of the matrix in both halves, and nothing behind it
        let mut read: BTreeSet<(u8, u8)> = BTreeSet::new();
        for r in of.reads() { read.insert((r.3, match r.4 { Part::Whole => 0, Part::Low => 1, Part::High => 2 })); }
        let want: BTreeSet<(u8, u8)> = of.block().iter().zip(0u8..).flat_map(|(w, i)| if matches!(w, BlockWord::F32 { byte: 96..136, .. }) { vec![(i, 1), (i, 2)] } else { vec![(i, 0)] }).collect();
        assert_eq!(read, want, "{of:?}");
        println!("{of:?}: {} words, {} constants, {} of them the shader's own", ours.len(), of.block().len(), of.numbers());
        if let Ok(d) = std::env::var("RIM_OUT") { std::fs::write(format!("{d}/{name}.words"), ours.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
    }
}

fn targets(masks: [u8; 3]) -> Vec<(u32, ColourState<'static>)> {
    [("BGRA8Unorm", 2), ("RGBA16Float", 0), ("R32Float", 3)].iter().zip(masks).zip(0..).map(|((&(format, tile_word), write_mask), i)| (i, ColourState { format, blend: None, write_mask, tile_word })).collect()
}

/// The bytes of buffer 1 that iOS's two modules read and need, as they were read (SOLVER-NOTES: "the four rims"): the floats at 0, 4, 12 and 16 to 31, of the corner those at 32 to 43 too; the matrix; both limits; the
/// scales; the rims' halves with light, softness, inset and flag; of the two colours their alpha.
fn needed(of: Outline) -> BTreeSet<u32> {
    let mut l: BTreeSet<u32> = [0..8, 12..32, 96..140, 148..152, 208..224, 228..246, 254..256, 262..264].into_iter().flatten().collect();
    if of == Outline::Corner { l.extend(32..44) }
    l
}

#[test]
fn in_their_state_alone_and_with_every_constant() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    for of in [Outline::Box, Outline::Corner] {
        let (p, c) = rimfrag::select(of, &targets([15, 0, 0])).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.words, p.block.as_slice(), c), (rimfrag::program(of).unwrap(), of.block(), conditions()));
        for masks in [[0, 15, 0], [15, 15, 0], [7, 0, 0]] { assert!(rimfrag::select(of, &targets(masks)).is_err()) }
        let mut t = targets([15, 0, 0]);
        t[0].1.blend = Some(Blend::PREMUL_OVER);
        assert!(rimfrag::select(of, &t).is_err());
        let mut t = targets([15, 0, 0]);
        t[0].1.tile_word = 0;
        assert!(rimfrag::select(of, &t).is_err());
        assert!(rimfrag::select(of, &targets([15, 0, 0])[..2]).is_err());
        // Every byte that iOS's function needs is given to the program or is a condition, and nothing else is either.
        let mut has: BTreeSet<u32> = conditions().iter().flat_map(|c| c.byte..c.byte + c.bits as u32 / 8).collect();
        for w in of.block() {
            has.extend(match *w {
                BlockWord::F32 { byte, .. } => byte..byte + 4,
                BlockWord::HalfToF32 { byte, .. } | BlockWord::Made { made: Made::Over(byte) | Made::OverRest(byte) | Made::OneMore(byte), .. } => byte..byte + 2,
                BlockWord::Made { made: Made::CornerReach(byte) | Made::OverCornerReach(byte) | Made::CornerInset(byte), .. } => byte..byte + 12,
                _ => 0..0,
            });
        }
        assert_eq!(has, needed(of), "{of:?}");
    }
}
