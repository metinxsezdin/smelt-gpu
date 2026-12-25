//! Our program of iOS's edr_scale: that it differs from the captured one in the numbers of four registers alone, that every other word of its block lies where it was captured, and that it is for iOS's state alone.
use smelt_shaderc::edrfrag::{self, BLOCK_REG, LENGTH, TABLE, TABLES};
use smelt_shaderc::isel::{Blend, BlockWord, ColourState};
use smelt_shaderc::captured;

#[test]
fn the_captured_one_but_for_four_registers() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    let groups = |w: &[u32]| w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect::<Vec<_>>();
    let ours = edrfrag::program().unwrap();
    let (a, b) = (groups(&ours), groups(&captured::get("edr-scale").unwrap()));
    assert_eq!((a.len(), b.len(), ours.len()), (55, 55, 147));
    assert_eq!((0..55).filter(|&i| a[i] != b[i]).collect::<Vec<_>>(), [3, 17, 20, 21, 33, 35, 36]);
    // Read back by the bits written out here.
    let field = |g: &[u32], l: &[u32]| l.iter().enumerate().fold(0u32, |v, (i, b)| v | (g.get((b / 32) as usize).copied().unwrap_or(0) >> (b % 32) & 1) << i);
    let without = |g: &[u32], l: &[u32]| { let mut g = g.to_vec(); for b in l { if let Some(w) = g.get_mut((b / 32) as usize) { *w &= !(1 << (b % 32)) } } g };
    let operand = [6, 12, 20, 19, 29, 28, 46];
    for (i, was, is) in [(17, 0, 8), (20, 0, 8), (21, 0, 8), (33, 1, 9), (35, 1, 9), (36, 1, 9)] {
        assert_eq!((field(&b[i], &operand), field(&a[i], &operand)), (was, is), "group {i}");
        assert_eq!(without(&a[i], &operand), without(&b[i], &operand), "group {i}");
    }
    let (image, sampler) = ([20, 11, 7, 9], [19, 14, 8, 10]);
    assert_eq!([field(&b[3], &image), field(&b[3], &sampler), field(&a[3], &image), field(&a[3], &sampler)], [8, 9, 0, 1]);
    let both = [image, sampler].concat();
    assert_eq!(without(&a[3], &both), without(&b[3], &both));
    // The address of a load: word 1, bits 11 to 15 are bits 1 to 5 of its register (capaddr, 14 captures, 12 registers). The first three loads are of the table at 4 and 5, the others of the one at 6 and 7.
    let loads: Vec<u32> = a.iter().filter(|g| g[0] & 0xff == 0x4e && g.len() == 4).map(|g| (g[1] >> 11 & 31) << 1).collect();
    assert_eq!(loads, [4, 4, 4, 6, 6, 6]);
    let sum = |w: &[u32]| captured::sum(w);
    println!("EDR ours: {} words, sum {:016x}", ours.len(), sum(&ours));
    if let Ok(d) = std::env::var("EDR_OUT") { std::fs::write(format!("{d}/edr.words"), ours.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

#[test]
fn for_the_state_alone() {
    if !captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
    let state = |format, write_mask, tile_word| ColourState { format, blend: None, write_mask, tile_word };
    let targets = || vec![(0, state("BGRA8Unorm", 15, 2)), (1, state("RGBA16Float", 0, 0))];
    let p = edrfrag::select(&targets()).unwrap();
    assert_eq!((p.block.len(), p.block_reg, p.doutu_hi, p.state.issues.len()), (LENGTH, BLOCK_REG, 8, 0));
    // The registers that stay: the amount at 2, the least alpha at 3, the tables' addresses at 4 to 7, low word first.
    let address = |byte, high| BlockWord::Address { binding: TABLES, byte, len: TABLE, high };
    assert_eq!(p.block[..6], [BlockWord::HalfToF32 { binding: 5, byte: 0 }, BlockWord::Bits(0x38d1_c000), address(0, false), address(0, true), address(TABLE, false), address(TABLE, true)]);
    let refused = |change: &dyn Fn(&mut Vec<(u32, ColourState<'static>)>)| { let mut t = targets(); change(&mut t); edrfrag::select(&t).is_err() };
    assert!(refused(&|t| t[0].1.write_mask = 7) && refused(&|t| t[0].1.tile_word = 0) && refused(&|t| t[0].1.blend = Some(Blend::PREMUL_OVER)) && refused(&|t| t[1].1.write_mask = 15) && refused(&|t| { t.remove(0); }));
}
