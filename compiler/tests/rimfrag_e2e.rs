//! Our programs of iOS's four rims: that they differ from the captured ones in the registers of the constants alone, and that they are given to iOS's two functions in their state alone, with every condition. Without
//! the files these tests say SKIP.
use smelt_shaderc::ir::{Func, Op};
use smelt_shaderc::isel::{Blend, BlockWord, ColourState, Made};
use smelt_shaderc::rimfrag::{self, conditions, Outline, Part};
use smelt_shaderc::{captured, lower, matrixfrag, passes};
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

/// The function of a pipeline of the list.
fn function(id: &str) -> Option<Func> {
    let t = std::fs::read_to_string(local("hybrid/vert/livefrag/matrix.tsv")).ok()?;
    let b = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")).ok()?;
    let l: Vec<&str> = t.lines().find(|l| l.starts_with(id))?.split('\t').collect();
    let consts: Vec<(u32, u32, Vec<u8>)> = l[2].split(',').filter(|x| !x.is_empty()).map(|x| { let p: Vec<&str> = x.split(':').collect(); (p[0].parse().unwrap(), p[1].parse().unwrap(), (0..p[2].len() / 2).map(|i| u8::from_str_radix(&p[2][2 * i..2 * i + 2], 16).unwrap()).collect()) }).collect();
    Some(lower::specialize_with(&b, l[1], &consts).and_then(|e| lower::lower(&e)).and_then(|f| passes::optimise(&f)).unwrap())
}

fn targets(masks: [u8; 3]) -> Vec<(u32, ColourState<'static>)> {
    [("BGRA8Unorm", 2), ("RGBA16Float", 0), ("R32Float", 3)].iter().zip(masks).zip(0..).map(|((&(format, tile_word), write_mask), i)| (i, ColourState { format, blend: None, write_mask, tile_word })).collect()
}

#[test]
fn for_the_two_functions_alone() {
    let (Some(a), Some(b), Some(other), true) = (function("b20a27"), function("80d4bb"), function("89802d"), captured::for_tests()) else { return println!("SKIP: no library, or no $PVRSP/captured") };
    // both marks at once, for whoever must write them down
    println!("marks {:016x} {:016x}", matrixfrag::mark(&a), matrixfrag::mark(&b));
    assert!(rimfrag::select(&other, &targets([15, 0, 0])).is_err());
    for (f, of) in [(a, Outline::Box), (b, Outline::Corner)] {
        let (p, c) = rimfrag::select(&f, &targets([15, 0, 0])).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((p.words, p.block.as_slice(), c), (rimfrag::program(of).unwrap(), of.block(), conditions()));
        for masks in [[0, 15, 0], [15, 15, 0], [7, 0, 0]] { assert!(rimfrag::select(&f, &targets(masks)).is_err()) }
        let mut t = targets([15, 0, 0]);
        t[0].1.blend = Some(Blend::PREMUL_OVER);
        assert!(rimfrag::select(&f, &t).is_err());
        let mut t = targets([15, 0, 0]);
        t[0].1.tile_word = 0;
        assert!(rimfrag::select(&f, &t).is_err());
        // Every byte of the buffer that the function reads is given to the program or is a condition, but for five it reads and does not need: the colours' red, green and blue.
        let at = |v: u32| match &f.insts[v as usize].op { Op::Const(c) => c[0].unwrap(), o => panic!("{o:?}") };
        let reads: BTreeSet<u32> = f.insts.iter().flat_map(|i| match i.op { Op::LoadHalf { binding: 1, offset } => { let b = at(offset); b..b + 2 } Op::LoadBuf { binding: 1, offset } => { let b = at(offset); b..b + 4 } Op::LoadHalf { .. } | Op::LoadBuf { .. } => panic!("another buffer"), _ => 0..0 }).collect();
        let mut has: BTreeSet<u32> = conditions().iter().flat_map(|c| c.byte..c.byte + c.bits as u32 / 8).collect();
        for w in of.block() {
            has.extend(match *w {
                BlockWord::F32 { byte, .. } => byte..byte + 4,
                BlockWord::HalfToF32 { byte, .. } | BlockWord::Made { made: Made::Over(byte) | Made::OverRest(byte) | Made::OneMore(byte), .. } => byte..byte + 2,
                BlockWord::Made { made: Made::CornerReach(byte) | Made::OverCornerReach(byte) | Made::CornerInset(byte), .. } => byte..byte + 12,
                _ => 0..0,
            });
        }
        assert_eq!(reads.difference(&has).collect::<Vec<_>>(), Vec::<&u32>::new(), "{of:?}: read by the function, unknown to us");
        println!("{of:?}: ours alone has the bytes {:?}", has.difference(&reads).collect::<Vec<_>>());
    }
}
