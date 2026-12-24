//! iOS's colour matrix programs from the recorded library. Library and live programs stay on this Mac; without them these tests say SKIP.
use smelt_shaderc::ir::{Func, Op};
use smelt_shaderc::isel::{Blend, BlockWord, ColourState};
use smelt_shaderc::{lower, matrixfrag, passes};

fn local(p: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("idroid-build/pvr-scratchpad-2026-12-17").join(p)
}

/// The function of a pipeline (`matrix.tsv`: id, function, constants, live words) and its live words.
fn entry(id: &str) -> Option<(metal2vulkan_air::Entry, Vec<u32>)> {
    let t = std::fs::read_to_string(local("hybrid/vert/livefrag/matrix.tsv")).ok()?;
    let b = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")).ok()?;
    let l: Vec<&str> = t.lines().find(|l| l.starts_with(id)).unwrap_or_else(|| panic!("{id} is not in the list")).split('\t').collect();
    let consts: Vec<(u32, u32, Vec<u8>)> = l[2].split(',').filter(|x| !x.is_empty()).map(|x| {
        let p: Vec<&str> = x.split(':').collect();
        (p[0].parse().unwrap(), p[1].parse().unwrap(), (0..p[2].len() / 2).map(|i| u8::from_str_radix(&p[2][2 * i..2 * i + 2], 16).unwrap()).collect())
    }).collect();
    Some((lower::specialize_with(&b, l[1], &consts).unwrap(), l[3].split(' ').map(|w| u32::from_str_radix(w, 16).unwrap()).collect()))
}

fn pipeline(id: &str) -> Option<(Func, Vec<u32>)> {
    entry(id).map(|(e, w)| (lower::lower(&e).and_then(|f| passes::optimise(&f)).unwrap(), w))
}

#[test]
fn list() {
    let Ok(ids) = std::env::var("MATRIXFRAG_LIST") else { return };
    for id in ids.split(',') {
        let Some((f, w)) = pipeline(id) else { return println!("SKIP: no library") };
        println!("== {id}, {} live words", w.len());
        for (i, x) in f.insts.iter().enumerate() { println!("  {i}: {:?} {:?}", x.ty.s, x.op) }
    }
}

/// iOS's module of a pipeline of the list, with its constants applied: `MATRIXFRAG_AIR=ids`, `MATRIXFRAG_AIR_OUT=folder` (never git).
#[test]
fn module() {
    let (Ok(ids), Ok(out)) = (std::env::var("MATRIXFRAG_AIR"), std::env::var("MATRIXFRAG_AIR_OUT")) else { return };
    for id in ids.split(',') {
        let e = entry(id).unwrap().0;
        std::fs::write(format!("{out}/{id}.air.txt"), metal2vulkan_air::ir::print::print(&e.module)).unwrap();
        for p in &e.ep.params { println!("{id}: %a{}: {:?}", p.param, p.role) }
        println!("{id}: outputs {:?}", e.ep.outputs.iter().map(|o| (o.field, &o.role)).collect::<Vec<_>>());
    }
}

/// What the vendor made of our own shader (`programs.tsv`, from capmat's `all`).
fn captured() -> Option<Vec<u32>> {
    let t = std::fs::read_to_string(local("hybrid/vert/livefrag/programs.tsv")).ok()?;
    Some(t.lines().find_map(|l| l.strip_prefix("matrix_all\t")).expect("capmat's program is not in the list").split(' ').map(|w| u32::from_str_radix(w, 16).unwrap()).collect())
}

fn groups(w: &[u32]) -> Vec<&[u32]> {
    w.split_inclusive(|x| x >> 31 == 1).collect()
}

/// With the constants where the vendor put them the program is the captured one, every bit. With them where our draws put them each group differs in the numbers of those registers alone.
#[test]
fn moved_and_nothing_else() {
    let Some(want) = captured() else { return println!("SKIP: capmat's program is not here") };
    let same = matrixfrag::program(&matrixfrag::CAPTURED).unwrap();
    assert_eq!(same.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>(), want.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>());
    let ours = matrixfrag::program(&matrixfrag::DRAW).unwrap();
    let (a, b) = (groups(&want), groups(&ours));
    assert_eq!(a.len(), b.len(), "other groups");
    // An operand's register bits, and the two bits that say shared register when both are clear.
    let slots: [([u32; 7], [u32; 2]); 3] = [([6, 12, 20, 19, 29, 28, 46], [11, 15]), ([22, 32, 38, 40, 50, 58, 71], [1, 43]), ([14, 21, 25, 27, 37, 39, 51], [2, 35])];
    let (mut moved, mut texel) = (0, 0);
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x.len(), y.len(), "group {i} has another length: the jumps would miss");
        let wide = |g: &[u32]| (0..3).fold(0u128, |a, k| a | (g.get(k).copied().unwrap_or([0, 0x40_0808, 0x400][k]) as u128 & if k + 1 == g.len() { 0x7fff_ffff } else { 0xffff_ffff }) << (32 * k));
        let (p, q) = (wide(x), wide(y));
        if p == q { continue }
        let on = |w: u128, b: u32| w >> b & 1 == 1;
        let allowed: u128 = if x[0] & 0x3f == 0x3e {
            texel += 1;
            [7, 8, 9, 10, 11, 14, 19, 20, 27, 30, 38, 40, 42, 43, 44, 45].iter().fold(0, |a, b| a | 1 << b)
        } else {
            assert_eq!(x[0] & 1, 1, "group {i} is no float group and differs");
            moved += 1;
            slots.iter().filter(|(_, s)| s.iter().all(|b| !on(p, *b) && !on(q, *b))).flat_map(|(r, _)| r).fold(0, |a, b| a | 1 << b)
        };
        assert_eq!((p ^ q) & !allowed, 0, "group {i}: {x:08x?} and {y:08x?} differ in more than a constant's register");
    }
    println!("{} groups, {moved} with a constant in another register, {texel} texel; nothing else differs", a.len());
    assert_eq!(texel, 1);
    if let Ok(o) = std::env::var("MATRIXFRAG_OUT") { std::fs::write(o, ours.iter().map(|w| format!("{w:08x}")).collect::<Vec<_>>().join(" ")).unwrap() }
}

fn state(tile_word: u8) -> Vec<(u32, ColourState<'static>)> {
    ["BGRA8Unorm", "RGBA16Float", "R32Float"].iter().zip(0..).map(|(f, i)| (i, ColourState { format: f, blend: None, write_mask: if i == 0 { 15 } else { 0 }, tile_word })).collect()
}

/// iOS's function of 89802d has it, its two relatives and another function have not; nor has it in another state.
#[test]
fn for_89802d_alone() {
    let Some((f, _)) = pipeline("89802d") else { return println!("SKIP: no library") };
    let p = matrixfrag::select(&f, &state(2)).unwrap_or_else(|e| panic!("{e}; its mark is {:016x}", matrixfrag::mark(&f)));
    assert_eq!((p.words.len(), p.doutu_hi, p.block.len(), p.block_reg), (182, 12, 25, 2));
    for id in ["2a7a41", "ab60de", "8b2161"] {
        let e = matrixfrag::select(&pipeline(id).unwrap().0, &state(2)).unwrap_err().to_string();
        assert!(e.contains("matrix-fragment: "), "{id}: {e}");
    }
    assert!(matrixfrag::select(&f, &state(0)).is_err());
    let mut s = state(2);
    s[0].1.blend = Some(Blend::PREMUL_OVER);
    assert!(matrixfrag::select(&f, &s).is_err());
    // The constants are the function's own: every place it reads, and no other.
    let at = |v: u32| match &f.insts[v as usize].op { Op::Const(c) => c[0].unwrap(), o => panic!("{o:?}") };
    let mut reads: Vec<(u32, u32, bool)> = f.insts.iter().filter_map(|i| match i.op { Op::LoadHalf { binding, offset } => Some((binding, at(offset), true)), Op::LoadBuf { binding, offset } => Some((binding, at(offset), false)), _ => None }).collect();
    let mut block: Vec<(u32, u32, bool)> = p.block.iter().flat_map(|w| match *w {
        BlockWord::HalfToF32 { binding, byte } => vec![(binding, byte, true)],
        // Words as they are hold two halves; the bias is one float.
        BlockWord::F32 { binding: 1, byte } => vec![(1, byte, true), (1, byte + 2, true)],
        BlockWord::F32 { binding, byte } => vec![(binding, byte, false)],
        _ => vec![],
    }).collect();
    for l in [&mut reads, &mut block] { l.sort(); l.dedup() }
    assert_eq!(reads, block);
    println!("89802d: {} words, {} constants from {} places, as the function reads them", p.words.len(), p.block.len(), reads.len());
}

/// The samplers iOS's functions make themselves: `SAMPLERS=name,name`.
#[test]
fn own_samplers() {
    let Ok(names) = std::env::var("SAMPLERS") else { return };
    let Ok(b) = std::fs::read(local("hybrid/own/air/255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad")) else { return println!("SKIP: no library") };
    for n in names.split(',') {
        match lower::specialize_with(&b, n, &[]) {
            Ok(e) => println!("== {n}: {:?}", e.static_samplers.iter().map(|s| s.1).collect::<Vec<_>>()),
            Err(e) => println!("== {n}: {e}"),
        }
    }
}

/// 4d2ac5 and 3f294e: without conditions refused, with them free of the gamma tables, for byte 153 of buffer 1 clear.
#[test]
fn the_tables_are_left_out_under_a_condition() {
    for (id, masks) in [("4d2ac5", vec![1]), ("3f294e", vec![1, 2])] {
        let Some((e, _)) = entry(id) else { return println!("SKIP: no library") };
        let refused = lower::lower(&e).unwrap_err().to_string();
        assert!(refused.contains("a branch on a computed condition"), "{id}: {refused}");
        let w = lower::lower_when(&e).and_then(|w| w.and_then(|f| passes::optimise(&f))).unwrap();
        let want: Vec<_> = masks.iter().map(|&mask| lower::Condition { binding: 1, byte: 153, bits: 8, mask, value: 0 }).collect();
        assert_eq!(w.conditions(), want, "{id}");
        let (c, f) = w.parts();
        // Nothing of the tables' buffer is left, nor of the byte itself.
        assert!(f.insts.iter().all(|i| !matches!(i.op, Op::LoadBuf { binding: 7, .. } | Op::LoadHalf { binding: 7, .. } | Op::Soft(smelt_shaderc::ir::Soft::LoadInt { .. }, _))), "{id}");
        let mut b = vec![0u8; 272];
        for (byte, bits, holds) in [(153, 0u8, true), (153, 1, false), (153, 252, true), (152, 255, true), (154, 255, true)] {
            b[byte] = bits;
            assert_eq!(c[0].holds(&b), Some(holds), "{id}: byte {byte} is {bits}");
            b[byte] = 0;
        }
        b[153] = 2;
        assert_eq!(c.iter().all(|c| c.holds(&b) == Some(true)), id == "4d2ac5", "{id}: the second bit");
        assert_eq!(c[0].holds(&b[..153]), None);
        println!("{id}: {} operations for {c:?}, mark {:016x}", f.insts.len(), matrixfrag::mark(&f));
        if std::env::var("MATRIXFRAG_WHEN").is_ok() { for (i, x) in f.insts.iter().enumerate() { println!("  {i}: {:?} {:?}", x.ty.s, x.op) } }
    }
    // A function without such a branch is lowered as before, without a condition.
    let (e, _) = entry("89802d").unwrap();
    let w = lower::lower_when(&e).unwrap();
    assert!(w.conditions().is_empty());
    assert_eq!(w.parts().1, lower::lower(&e).unwrap());
}
