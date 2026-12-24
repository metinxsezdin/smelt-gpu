//! iOS's path fragment functions from the recorded library. The library stays on this Mac; without it these tests say SKIP.
use smelt_shaderc::isel::{Blend, BlockWord, ColourState};
use smelt_shaderc::pathfrag::{self, PathProgram, Shape, SUM};
use smelt_shaderc::{ir::Func, lower, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("idroid-build/pvr-scratchpad-2026-12-17").join(p)
}

fn function(name: &str) -> Option<Result<Func, String>> {
    let b = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")).ok()?;
    Some(lower::specialize_with(&b, name, &[]).and_then(|e| passes::optimise(&lower::lower(&e)?)).map_err(|e| e.to_string()))
}

#[test]
fn list() {
    if std::env::var("PATHFRAG_LIST").is_err() { return }
    for n in ["path_clear_frag_lph", "attachment_clear_frag_lph", "path_rect_frag_lph", "path_cubic_frag_lph", "path_blit_frag_lph"] {
        match function(n) {
            None => println!("SKIP {n}"),
            Some(Err(e)) => println!("{n}: {e}"),
            Some(Ok(f)) => { println!("{n}"); for (i, x) in f.insts.iter().enumerate() { println!("  {i}: {:?} {:?}", x.ty.s, x.op) } }
        }
    }
}

/// The function in iOS's pipeline: colour `at` with this mask and blending alone is written.
fn made(name: &str, at: usize, mask: u8, sum: bool, word: u8) -> Option<Result<PathProgram, String>> {
    let f = function(name)?.unwrap();
    let mut t = ["BGRA8Unorm", "RGBA16Float", "R32Float"].map(|format| ColourState { format, blend: None, write_mask: 0, tile_word: word });
    (t[at].write_mask, t[at].blend) = (mask, sum.then_some(SUM));
    let t: Vec<_> = (0..).zip(t).collect();
    Some(pathfrag::select(&f, &t).map_err(|e| e.to_string()))
}

/// The vendor's live programs (`programs.tsv`: name, words), read from uicache2 and equal to those in set2's and set4's dumps.
fn live(name: &str) -> Option<Vec<u32>> {
    let t = std::fs::read_to_string(local("hybrid/vert/livefrag/programs.tsv")).ok()?;
    let l = t.lines().find(|l| l.split('\t').next() == Some(name)).unwrap_or_else(|| panic!("{name} is not among the live programs"));
    Some(l.split('\t').nth(1).unwrap().split(' ').map(|w| u32::from_str_radix(w, 16).unwrap()).collect())
}

/// path_blit in iOS's two states: over colour 0 or 1, colour 2 written.
fn blit(over: usize) -> Option<Result<PathProgram, String>> {
    let f = function("path_blit_frag_lph")?.unwrap();
    let mut t = ["BGRA8Unorm", "RGBA16Float", "R32Float"].map(|format| ColourState { format, blend: None, write_mask: 0, tile_word: 3 });
    (t[over].write_mask, t[over].blend, t[2].write_mask) = (15, Some(Blend::PREMUL_OVER), 8);
    let t: Vec<_> = (0..).zip(t).collect();
    Some(pathfrag::select(&f, &t).map_err(|e| e.to_string()))
}

/// path_blit is, word for word, what the vendor makes of our own shader of it (`cappath`: b0_ios, b1_ios), with the captured number of temporaries, iterators and place of the constant.
#[test]
fn blit_is_the_vendors_for_our_shader() {
    for (over, n, len) in [(0, "b0_ios", 39), (1, "b1_ios", 31)] {
        let (Some(p), Some(want)) = (blit(over), live(n)) else { println!("SKIP {n}: iOS's library or the captures are not here"); continue };
        let p = p.unwrap();
        assert_eq!(p.pixel.words.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(), want.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(), "{n}");
        assert_eq!((p.shape, p.pixel.doutu_hi, p.unrounded, want.len()), (Shape::Blit, 6, true, len), "{n}");
        assert_eq!(iterators(&p), [[0x000c_0000, 0x8000_0000]], "{n}");
        assert_eq!(p.pixel.block, if over == 0 { vec![BlockWord::Bits(0), BlockWord::Bits(0), BlockWord::Bits(0), BlockWord::F32 { binding: 1, byte: 0 }] } else { vec![] }, "{n}");
        println!("path_blit over colour {over}: {len} words, the vendor's for our shader");
    }
}

/// path_blit with one operation or input changed is refused.
#[test]
fn another_blit_is_refused() {
    use smelt_shaderc::ir::{BinOp, Input, Op};
    let Some(f) = function("path_blit_frag_lph") else { return println!("SKIP: iOS's library is not here") };
    let f = f.unwrap();
    for over in [0, 1] {
        let mut t = ["BGRA8Unorm", "RGBA16Float", "R32Float"].map(|format| ColourState { format, blend: None, write_mask: 0, tile_word: 3 });
        (t[over].write_mask, t[over].blend, t[2].write_mask) = (15, Some(Blend::PREMUL_OVER), 8);
        let t: Vec<_> = (0..).zip(t).collect();
        // What only the other colour uses may change: count both.
        let (mut refused, mut same) = (0, 0);
        for i in 0..f.insts.len() {
            let mut g = f.clone();
            match &mut g.insts[i].op {
                Op::Bin(o @ BinOp::FMul, ..) => *o = BinOp::FAdd,
                Op::Bin(o @ BinOp::FMin, ..) => *o = BinOp::FMax,
                Op::Input { input: Input::Varying { .. }, comp } => *comp = (*comp + 1) % 4,
                Op::Input { input: Input::ColorIn { target }, .. } => *target = 1,
                Op::LoadBuf { binding, .. } => *binding += 0x100,
                Op::Const(c) if c[0] == Some(1f32.to_bits()) => c[0] = Some(2f32.to_bits()),
                _ => continue,
            }
            match pathfrag::select(&g, &t) {
                Err(e) => { assert!(e.to_string().contains("path-fragment: "), "{e}"); refused += 1 }
                Ok(p) => { assert!(p.pixel.block != blit(over).unwrap().unwrap().pixel.block || over == 1, "inst {i} changed and nothing else did"); same += 1 }
            }
        }
        println!("over colour {over}: {refused} changes refused, {same} that this colour does not use or that go into its block");
        assert!(refused >= 10);
    }
}

/// Iterator words without the offsets, which the pass's vertex layout gives.
fn iterators(p: &PathProgram) -> Vec<[u32; 2]> {
    p.pixel.state.issues.iter().map(|i| i.words().unwrap()).collect()
}

/// Both clears and path_rect: the live words, the live number of temporaries, the live iterators.
#[test]
fn the_vendors_words() {
    let all = [("path_clear", 2, 8, false, 3, Shape::Clear, 2), ("attachment_clear", 1, 15, false, 0, Shape::Clear, 2), ("path_rect", 2, 8, true, 3, Shape::Rect, 4)];
    for (n, at, mask, sum, word, shape, temps) in all {
        let (Some(p), Some(want)) = (made(&format!("{n}_frag_lph"), at, mask, sum, word), live(n)) else { println!("SKIP {n}: iOS's library or the live programs are not here"); continue };
        let p = p.unwrap();
        assert_eq!(p.pixel.words.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(), want.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(), "{n}");
        assert_eq!((p.shape, p.pixel.doutu_hi, p.unrounded), (shape, temps, n == "path_rect"), "{n}");
        assert_eq!(iterators(&p), if n == "path_rect" { vec![[0x0300_0000, 0], [0x0309_0000, 0x8040_0000]] } else { vec![] }, "{n}");
        println!("{n}: {} words, the vendor's", want.len());
    }
}

/// path_cubic: a program of its own. What it computes is held against the live one by `run.py` on this Mac; here its state, and that it is no copy.
#[test]
fn cubic_is_ours() {
    let (Some(p), Some(theirs)) = (made("path_cubic_frag_lph", 2, 8, true, 3), live("path_cubic")) else { return println!("SKIP: iOS's library or the live programs are not here") };
    let p = p.unwrap();
    assert_eq!((p.shape, p.unrounded), (Shape::Cubic, false));
    assert_ne!(p.pixel.words, theirs);
    // As many groups; the same start, position, tile and write words.
    let groups = |w: &[u32]| w.iter().filter(|x| **x >> 31 == 1).count();
    assert_eq!(groups(&p.pixel.words), groups(&theirs));
    assert_eq!(p.pixel.words[..3], theirs[..3]);
    assert!(p.pixel.doutu_hi <= 10, "{} temporaries, the vendor's 10", p.pixel.doutu_hi);
    let w = iterators(&p);
    assert_eq!(w[..4], [[0x0300_0000, 0], [0x0305_0000, 0x0040_0000], [0x0301_0000, 0x00c0_0000], [0x0301_0000, 0x0100_0000]]);
    println!("path_cubic: {} words, the vendor's {}; {} temporaries", p.pixel.words.len(), theirs.len(), p.pixel.doutu_hi);
    if let Ok(o) = std::env::var("PATHFRAG_OUT") { std::fs::write(o, p.pixel.words.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

/// The same shape with one operation changed is another program, and refused: a minimum turned into a maximum, a constant, the sign of the compare's operands.
#[test]
fn another_cubic_is_refused() {
    use smelt_shaderc::ir::{BinOp, Op};
    let Some(f) = function("path_cubic_frag_lph") else { return println!("SKIP: iOS's library is not here") };
    let f = f.unwrap();
    let mut t = ["BGRA8Unorm", "RGBA16Float", "R32Float"].map(|format| ColourState { format, blend: None, write_mask: 0, tile_word: 3 });
    (t[2].write_mask, t[2].blend) = (8, Some(SUM));
    let t: Vec<_> = (0..).zip(t).collect();
    assert!(pathfrag::select(&f, &t).is_ok());
    let mut n = 0;
    for i in 0..f.insts.len() {
        let mut g = f.clone();
        match &mut g.insts[i].op {
            Op::Bin(o @ BinOp::FMin, ..) => *o = BinOp::FMax,
            Op::Bin(o @ BinOp::FAdd, ..) => *o = BinOp::FSub,
            Op::Cmp(_, a, b) => std::mem::swap(a, b),
            Op::Const(c) if c[0] == Some(2f32.to_bits()) => c[0] = Some(0.5f32.to_bits()),
            _ => continue,
        }
        let e = pathfrag::select(&g, &t).expect_err("a changed function").to_string();
        assert!(e.contains("path-fragment: "), "{e}");
        n += 1;
    }
    println!("{n} changed functions, all refused");
    assert!(n > 10);
}

/// What is not one of these is refused, by name.
#[test]
fn refusals() {
    let Some(b) = made("path_blit_frag_lph", 0, 15, true, 0) else { return println!("SKIP: iOS's library is not here") };
    for (what, r) in [
        ("path_blit", b),
        ("path_rect without the sum", made("path_rect_frag_lph", 2, 8, false, 3).unwrap()),
        ("path_rect into another colour", made("path_rect_frag_lph", 1, 15, true, 0).unwrap()),
        ("path_rect at another tile word", made("path_rect_frag_lph", 2, 8, true, 2).unwrap()),
        ("path_clear into nothing", made("path_clear_frag_lph", 2, 0, false, 3).unwrap()),
        ("path_clear at another tile word", made("path_clear_frag_lph", 2, 8, false, 1).unwrap()),
    ] {
        let e = r.expect_err(what);
        assert!(e.contains("path-fragment: "), "{what}: {e}");
        println!("{what}: {e}");
    }
}
