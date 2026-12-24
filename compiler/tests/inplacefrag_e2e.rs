//! iOS's two functions that read the picture in place, against the vendor's compile of our own shaders of them (capkeep). Captures and library stay on this Mac; without them these tests say SKIP.
use smelt_shaderc::inplacefrag::{self, copy_program, shape_program, CAPTURED, COPY, SHAPE};
use smelt_shaderc::ir::Op;
use smelt_shaderc::isel::{Blend, BlockWord, ColourState};
use smelt_shaderc::{lower, matrixfrag, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("PVRSP").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/idroid-build/pvr-scratchpad-2026-12-17")).join(p)
}

/// The words of a program in a dump of `capown.c`: its start lies at one place in all of them.
fn captured(name: &str) -> Option<Vec<u32>> {
    let b = std::fs::read(local(&format!("capkeep/out/{name}.va.ta3d"))).ok()?;
    let n = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let mut l = vec![];
    let mut i = 0;
    while i + 24 <= b.len() { l.push((n(i), &b[i + 24..i + 24 + n(i + 8) as usize])); i += 24 + n(i + 8) as usize }
    let at = |va: u64| l.iter().find(|(a, b)| (*a..a + b.len() as u64).contains(&va)).map(|(a, b)| b[(va - a) as usize..].chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).collect::<Vec<_>>()).unwrap();
    let w = at(0xe0_0000_0000 + 4 * at(0xda_0001_d780)[0] as u64);
    let end = w.iter().position(|x| *x == 0x8000_031c).unwrap();
    Some(w[..=end].to_vec())
}

fn out(name: &str, w: &[u32]) {
    if let Ok(d) = std::env::var("INPLACE_OUT") { std::fs::write(format!("{d}/{name}.words"), w.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

/// Built from their fields the programs are the captured ones, word for word; for our draws the shape has its constants in other registers and is the same in all else.
#[test]
fn they_are_the_captured_programs() {
    let (Some(copy), Some(shape), true) = (captured("cp_k1"), captured("rr_k1"), smelt_shaderc::captured::for_tests()) else { return println!("SKIP: no capkeep, or no $PVRSP/captured") };
    assert_eq!(copy_program(&COPY).unwrap(), copy);
    assert_eq!(shape_program(&CAPTURED).unwrap(), shape);
    let ours = shape_program(&SHAPE).unwrap();
    let groups = |w: &[u32]| w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
    let (a, b) = (groups(&ours), groups(&shape));
    assert_eq!(a.len(), b.len());
    // The short form of a group is the long one with these words behind it.
    let long = |g: &[u32]| { let mut v = g.to_vec(); if v.len() < 3 { *v.last_mut().unwrap() &= !(1 << 31); v.extend(&[0x0040_0808, 0x8000_0400][v.len() - 1..]) } v };
    // The bits of a shared register's number in A and C (`pathfrag`).
    let number = [6u32, 12, 20, 19, 29, 28, 46, 14, 21, 25, 27, 37, 39, 51].iter().fold([0u32; 3], |mut m, b| { m[*b as usize / 32] |= 1 << (b % 32); m });
    let mut moved = 0;
    for (i, (x, y)) in a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y) {
        let (x, y) = (long(x), long(y));
        assert!(x[0] & 1 == 1 && x.iter().zip(&y).zip(number).all(|((p, q), m)| (p ^ q) & !m == 0), "group {i}: {x:08x?} {y:08x?}");
        moved += 1;
    }
    println!("copy {} words, shape {} words, {moved} of {} groups with a constant in another register", copy.len(), ours.len(), a.len());
    out("copy", &copy);
    out("shape", &ours);
}

fn targets(masks: [u8; 3]) -> Vec<(u32, ColourState<'static>)> {
    [("BGRA8Unorm", 2), ("RGBA16Float", 0), ("R32Float", 3)].iter().zip(masks).zip(0..).map(|((&(format, tile_word), write_mask), i)| (i, ColourState { format, blend: None, write_mask, tile_word })).collect()
}

/// iOS's functions of 4d2ac5 and 3f294e have them, each in its state alone; the constants of the block are those the functions read.
#[test]
fn for_the_two_functions_alone() {
    let read = |id: &str| -> Option<lower::When<smelt_shaderc::ir::Func>> {
        let t = std::fs::read_to_string(local("hybrid/vert/livefrag/matrix.tsv")).ok()?;
        let b = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")).ok()?;
        let l: Vec<&str> = t.lines().find(|l| l.starts_with(id))?.split('\t').collect();
        let consts: Vec<(u32, u32, Vec<u8>)> = l[2].split(',').map(|x| { let p: Vec<&str> = x.split(':').collect(); (p[0].parse().unwrap(), p[1].parse().unwrap(), (0..p[2].len() / 2).map(|i| u8::from_str_radix(&p[2][2 * i..2 * i + 2], 16).unwrap()).collect()) }).collect();
        Some(lower::specialize_with(&b, l[1], &consts).and_then(|e| lower::lower_when(&e)?.and_then(|f| passes::optimise(&f))).unwrap())
    };
    let (Some(copy), Some(shape), true) = (read("4d2ac5"), read("3f294e"), smelt_shaderc::captured::for_tests()) else { return println!("SKIP: no library, or no $PVRSP/captured") };
    for (w, masks, words, regs) in [(copy, [0, 15, 0], 25, 2), (shape, [15, 0, 0], 142, 18)] {
        assert!(!w.conditions().is_empty());
        let (_, f) = w.parts();
        let p = inplacefrag::select(&f, &targets(masks)).unwrap_or_else(|e| panic!("{e}; its mark is {:016x}", matrixfrag::mark(&f)));
        assert_eq!((p.words.len(), p.block.len(), p.block_reg), (words, regs, 0));
        for other in [[15, 0, 0], [0, 15, 0], [15, 15, 0], [0, 0, 8]] { if other != masks { assert!(inplacefrag::select(&f, &targets(other)).is_err()) } }
        let mut t = targets(masks);
        t.iter_mut().filter(|t| t.1.write_mask != 0).for_each(|t| t.1.blend = Some(Blend::PREMUL_OVER));
        assert!(inplacefrag::select(&f, &t).is_err());
        let mut t = targets(masks);
        t[0].1.tile_word = 0;
        assert!(inplacefrag::select(&f, &t).is_err());
        let at = |v: u32| match &f.insts[v as usize].op { Op::Const(c) => c[0].unwrap(), o => panic!("{o:?}") };
        let mut reads: Vec<(u32, u32, bool)> = f.insts.iter().filter_map(|i| match i.op { Op::LoadHalf { binding, offset } => Some((binding, at(offset), true)), Op::LoadBuf { binding, offset } => Some((binding, at(offset), false)), _ => None }).collect();
        let mut block: Vec<(u32, u32, bool)> = p.block.iter().filter_map(|w| match *w { BlockWord::HalfToF32 { binding, byte } => Some((binding, byte, true)), BlockWord::F32 { binding, byte } => Some((binding, byte, false)), _ => None }).collect();
        for l in [&mut reads, &mut block] { l.sort(); l.dedup() }
        assert_eq!(reads, block, "every place the function reads, and no other");
    }
}
