//! Our program of iOS's variable_blur_downsample: what differs from the captured one it is made of, and that it is given to iOS's function in its state alone. Without the files these tests say SKIP.
use smelt_shaderc::blurfrag::{self, BLOCK_REG, LENGTH};
use smelt_shaderc::ir::Op;
use smelt_shaderc::isel::{Blend, BlockWord, ColourState};
use smelt_shaderc::{captured, lower, matrixfrag, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("PVRSP").unwrap_or_else(|_| std::env::var("HOME").unwrap() + "/idroid-build/pvr-scratchpad-2026-12-17")).join(p)
}

#[test]
fn ours_in_the_captured_one() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    let groups = |w: &[u32]| w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
    let ours = blurfrag::program().unwrap();
    let (a, b) = (groups(&ours), groups(&captured::get("blur-down").unwrap()));
    assert_eq!((b.len(), a.len()), (89, 91));
    let mut l = a.clone();
    l.drain(1..3);
    let other: Vec<usize> = (0..b.len()).filter(|i| l[*i] != b[*i]).collect();
    // the places, the moves of the pixel's own, the texels' pair, the weights
    let want: Vec<usize> = [1, 2, 3, 4, 6, 7, 9, 11, 12, 13, 15, 16, 17, 20, 23, 24].into_iter().chain(25..38).chain(67..75).chain([82, 83, 85]).collect();
    assert_eq!(other, want);
    let mut named: Vec<usize> = blurfrag::changes().unwrap().into_iter().filter(|c| !matches!(c.1, blurfrag::Change::Before(_))).map(|c| c.0).collect();
    named.sort();
    assert_eq!(named, want, "the list names every place, each once");
    assert_eq!(ours.last(), Some(&0x8000_031c));
    if let Ok(d) = std::env::var("BLUR_OUT") { std::fs::write(format!("{d}/blur.words"), ours.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

#[test]
fn for_the_function_alone() {
    let (Ok(t), Ok(b), true) = (std::fs::read_to_string(local("hybrid/vert/livefrag/matrix.tsv")), std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")), captured::for_tests())
        else { return println!("SKIP: no library, or no $PVRSP/captured") };
    let read = |id: &str| {
        let l: Vec<&str> = t.lines().find(|l| l.starts_with(id)).unwrap().split('\t').collect();
        lower::specialize_with(&b, l[1], &[]).and_then(|e| lower::lower(&e)).and_then(|f| passes::optimise(&f)).unwrap()
    };
    let state = |format, write_mask, tile_word| ColourState { format, blend: None, write_mask, tile_word };
    let targets = || vec![(0, state("BGRA8Unorm", 15, 2)), (1, state("RGBA16Float", 0, 0))];
    let f = read("8b2161");
    let p = blurfrag::select(&f, &targets()).unwrap_or_else(|e| panic!("{e}; its mark is {:016x}", matrixfrag::mark(&f)));
    assert_eq!((p.block.len(), p.block_reg, p.doutu_hi), (LENGTH, BLOCK_REG, 0x36));
    assert_eq!(p.words, blurfrag::program().unwrap());
    // the block has every place of the buffer that the function reads, and no other
    let at = |v: u32| match &f.insts[v as usize].op { Op::Const(c) => c[0].unwrap(), o => panic!("{o:?}") };
    let mut reads: Vec<(u32, u32)> = f.insts.iter().filter_map(|i| match i.op { Op::LoadBuf { binding, offset } => Some((binding, at(offset))), Op::LoadHalf { .. } => panic!("a half"), _ => None }).collect();
    reads.sort();
    reads.dedup();
    let mut has: Vec<(u32, u32)> = p.block.iter().filter_map(|w| match *w { BlockWord::F32 { binding, byte } => Some((binding, byte)), BlockWord::Bits(_) => None, ref o => panic!("{o:?}") }).collect();
    has.sort();
    assert_eq!(reads, has);
    // another function, another state
    assert!(blurfrag::select(&read("a1b4e7"), &targets()).is_err());
    let refused = |change: &dyn Fn(&mut Vec<(u32, ColourState<'static>)>)| { let mut t = targets(); change(&mut t); blurfrag::select(&f, &t).is_err() };
    assert!(refused(&|t| t[0].1.write_mask = 7) && refused(&|t| t[0].1.tile_word = 0) && refused(&|t| t[0].1.blend = Some(Blend::PREMUL_OVER)) && refused(&|t| t[1].1.write_mask = 15) && refused(&|t| { t.pop(); }));
}
