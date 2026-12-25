//! Our program of iOS's luma_boost: that it differs from the captured one in register numbers alone, and that it is given to iOS's function in its state alone. Without the files these tests say SKIP.
use smelt_shaderc::ir::Op;
use smelt_shaderc::isel::{Blend, BlockWord, ColourState, Made};
use smelt_shaderc::lumafrag::{self, BLOCK_REG, LENGTH};
use smelt_shaderc::{captured, lower, matrixfrag, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("PVRSP").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/idroid-build/pvr-scratchpad-2026-12-17")).join(p)
}

#[test]
fn the_captured_one_but_for_the_registers() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    let groups = |w: &[u32]| w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
    let ours = lumafrag::program().unwrap();
    let (a, b) = (groups(&ours), groups(&captured::get("luma-boost").unwrap()));
    assert_eq!((a.len(), b.len()), (18, 18));
    let other: Vec<usize> = (0..18).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(other, [5, 6, 7, 8, 9, 10, 11]);
    // Read back by a list of the bits written out here: the operand A of the six, the image and the sampler of the curve's; no other bit differs.
    let field = |g: &[u32], l: &[u32]| l.iter().enumerate().fold(0u32, |v, (i, b)| v | (g.get((b / 32) as usize).copied().unwrap_or(0) >> (b % 32) & 1) << i);
    let without = |g: &[u32], l: &[u32]| { let mut g = g.to_vec(); for b in l { if let Some(w) = g.get_mut((b / 32) as usize) { *w &= !(1 << (b % 32)) } } g };
    let operand = [6, 12, 20, 19, 29, 28, 46];
    for (i, was, is) in [(5, 14, 4), (6, 15, 5), (7, 16, 6), (8, 0, 2), (9, 17, 7), (11, 1, 3)] {
        assert_eq!((field(&b[i], &operand), field(&a[i], &operand)), (was, is), "group {i}");
        assert_eq!(without(&a[i], &operand), without(&b[i], &operand), "group {i}");
    }
    let (image, sampler) = ([20, 11, 7, 9], [19, 14, 8, 10]);
    assert_eq!([field(&b[10], &image), field(&b[10], &sampler), field(&a[10], &image), field(&a[10], &sampler)], [2, 3, 0, 1]);
    let both = [image, sampler].concat();
    assert_eq!(without(&a[10], &both), without(&b[10], &both));
    if let Ok(d) = std::env::var("LUMA_OUT") { std::fs::write(format!("{d}/luma.words"), ours.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

#[test]
fn for_the_function_alone() {
    let (Ok(b), true) = (std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")), captured::for_tests()) else { return println!("SKIP: no library, or no $PVRSP/captured") };
    let read = |name: &str| lower::specialize_with(&b, name, &[]).and_then(|e| lower::lower(&e)).and_then(|f| passes::optimise(&f)).unwrap();
    let state = |format, write_mask, tile_word| ColourState { format, blend: None, write_mask, tile_word };
    let targets = || vec![(0, state("BGRA8Unorm", 15, 2)), (1, state("RGBA16Float", 0, 0))];
    let f = read("luma_boost_lph");
    let p = lumafrag::select(&f, &targets()).unwrap_or_else(|e| panic!("{e}; its mark is {:016x}", matrixfrag::mark(&f)));
    assert_eq!((p.block.len(), p.block_reg, p.doutu_hi), (LENGTH, BLOCK_REG, 6));
    assert_eq!(p.words, lumafrag::program().unwrap());
    // the block has every half that the function reads, and no other
    let at = |v: u32| match &f.insts[v as usize].op { Op::Const(c) => c[0].unwrap(), o => panic!("{o:?}") };
    let mut reads: Vec<(u32, u32)> = f.insts.iter().filter_map(|i| match i.op { Op::LoadHalf { binding, offset } => Some((binding, at(offset))), Op::LoadBuf { .. } => panic!("a whole word"), _ => None }).collect();
    reads.sort();
    reads.dedup();
    let mut has: Vec<(u32, u32)> = p.block.iter().flat_map(|w| match *w { BlockWord::HalfToF32 { binding, byte } => vec![(binding, byte)], BlockWord::Made { binding, made: Made::Product(bytes) } => bytes.map(|b| (binding, b)).to_vec(), BlockWord::Bits(_) => vec![], ref o => panic!("{o:?}") }).collect();
    has.sort();
    assert_eq!(reads, has);
    // and every number of the block is one of the function's, but for the curve's scale, which it has as well
    for w in &p.block { if let BlockWord::Bits(b) = w { assert!(f.insts.iter().any(|i| matches!(&i.op, Op::Const(c) if c[0] == Some(*b))), "{b:08x}") } }
    // another function, another state
    assert!(lumafrag::select(&read("variable_blur_downsample_frag_lph"), &targets()).is_err());
    let refused = |change: &dyn Fn(&mut Vec<(u32, ColourState<'static>)>)| { let mut t = targets(); change(&mut t); lumafrag::select(&f, &t).is_err() };
    assert!(refused(&|t| t[0].1.write_mask = 7) && refused(&|t| t[0].1.tile_word = 0) && refused(&|t| t[0].1.blend = Some(Blend::PREMUL_OVER)) && refused(&|t| t[1].1.write_mask = 15) && refused(&|t| { t.remove(0); }));
}
