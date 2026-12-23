//! Vertex programs made group by group (`vgen.rs`): the encoder against the groups of captured programs, and whole programs run in software against the shader's own IR.
use smelt_shaderc::interp::{run, Env};
use smelt_shaderc::ir::{BinOp, CastOp, Cmp, Func, Input, Inst, Op, Output, Scalar, Stage, Ty};
use smelt_shaderc::isel::BlockWord;
use smelt_shaderc::vertex::{air_func, Layout};
use smelt_shaderc::vgen::{apart, check, select, General, Group, Item, Kind, Rcp, Reg, BLOCK_REG};
use smelt_shaderc::{lower, passes};
use std::collections::BTreeMap;
use std::path::Path;

/// A group of a captured program, if it is one of the kinds `vgen` makes: read by the field positions of VERTEX-NOTES, not by `vgen`'s own code.
fn read(w: &[u32]) -> Option<Group> {
    let mut v = w.to_vec();
    *v.last_mut()? &= !(1 << 31);
    while v.len() < 3 { v.push([0, 0x0040_0808, 0x400][v.len()]) }
    let bit = |b: u32| v[b as usize / 32] >> (b % 32) & 1 == 1;
    let num = |l: &[u32]| l.iter().enumerate().fold(0u8, |a, (i, b)| a | (bit(*b) as u8) << i);
    let set = |l: &[u32]| l.iter().filter(|b| bit(**b)).copied().collect::<Vec<_>>();
    if !bit(0) || !bit(3) || !bit(74) || bit(47) && bit(52) || bit(76) { return None }
    let kind = match &set(&[7, 13, 17, 44, 45, 48, 49, 53, 57, 62, 75])[..] {
        [] => Kind::Fma, [7] => Kind::Mul, [13] => Kind::Add, [13, 17, 44, 53] => Kind::Min, [13, 17, 44, 48, 53] => Kind::Max, [7, 13, 62] => Kind::Sel, [17] => Kind::Half { high: bit(79) },
        [7, 17, 44, 45, 48, 49] => Kind::Less, [7, 17, 45, 48] => Kind::Equal, [7, 17, 45, 49] => Kind::Greater, _ => return None,
    };
    let slot = |bank: &[u32], v: u32, idx: &[u32]| -> Option<Option<Reg>> {
        let (t, i) = (bank[1], bank[2]);
        match &set(bank)[..] { [] => Some(Some(Reg::S(num(idx)))), [b] if *b == v => Some(Some(Reg::V(num(idx)))), [b] if *b == t => Some(Some(Reg::T(num(idx)))), l if l.contains(&t) && l.contains(&i) => Some(Some(Reg::I(num(idx)))), l if l.contains(&v) && l.contains(&t) && num(idx) == 0 => Some(None), _ => None }
    };
    let a = slot(&[11, 15, 30], 11, &[6, 12, 20, 19, 29, 28, 46])?;
    let b = slot(&[1, 43, 34], 1, &[22, 32, 38, 40, 50, 58, 71])?;
    let c = slot(&[2, 35, 36], 2, &[14, 21, 25, 27, 37, 39, 51])?;
    let reads = match kind { Kind::Fma => [true; 3], Kind::Mul => [true, true, false], Kind::Half { .. } => [false, false, true], _ => [true, false, true] };
    if [a, b, c].map(|x| x.is_some()) != reads || matches!(b, Some(Reg::S(_))) { return None }
    // Halves, absolute values and other signs are not made.
    if [55, 56, 60, 61, 77, 78, 80, 81].iter().any(|b| bit(*b)) || !bit(9) || !bit(10) || bit(26) == matches!(kind, Kind::Half { .. }) || !matches!(kind, Kind::Half { .. }) && bit(79) || kind != Kind::Add && (bit(47) || bit(52)) || kind != Kind::Max && bit(70) { return None }
    let wait = match &set(&[65, 68, 69])[..] { [] => None, [65] => Some(1), [68] => Some(2), [69] => Some(3), _ => return None };
    let (n, tests) = (num(&[4, 16, 24, 33]), matches!(kind, Kind::Less | Kind::Equal | Kind::Greater));
    let d = match &set(&[5, 8, 18])[..] { [5] if !tests => Reg::V(n), [5, 8] if tests && n == 0 => Reg::V(0), [5, 8, 18] if !tests => Reg::I(n), [] if !tests => Reg::T(n), _ => return None };
    let hand_b = match (bit(54), bit(73), bit(67)) { (true, false, false) => false, (false, true, false) => true, _ => return None };
    if tests && bit(23) { return None }
    Some(Group { kind, a, b, c, neg_a: bit(47), neg_c: bit(52), abs_c: bit(70), d, mark: bit(23).then(|| bit(41) as u8), wait, hand_b })
}

/// The start's high word of a dump's vertex program.
fn start_high(p: &Path) -> Option<u32> {
    dump(p).map(|d| d.1)
}
fn captured(p: &Path) -> Option<Vec<Vec<u32>>> {
    dump(p).map(|d| d.0)
}
/// The groups of the vertex program a dump starts, found by its vertex PDS data, and the start's high word.
fn dump(p: &Path) -> Option<(Vec<Vec<u32>>, u32)> {
    let d = std::fs::read(p).ok()?;
    let (mut o, mut b) = (0, vec![]);
    while o + 24 <= d.len() {
        let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
        let (va, n) = (q(0), q(8) as usize);
        b.push((va, o + 24, n));
        o += 24 + n;
    }
    let rd = |a: u64| b.iter().find(|x| x.0 <= a && a + 4 <= x.0 + x.2 as u64).map(|x| { let i = x.1 + (a - x.0) as usize; u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) });
    let stream: Vec<u32> = (0..64).map_while(|i| rd(0xeb_0000_2000 + 4 * i)).collect();
    let i = stream.windows(2).position(|w| w[0] >> 24 == 8 && w[0] & 0xff_0000 != 0 && w[1] & 0xffff_00ff == 0x0402_0000)?;
    let code: Vec<u32> = (0..8).map_while(|k| rd(0xda_0000_0000 + ((stream[i + 2] as u64 & 0xff_ffff) << 4) + 4 * k)).collect();
    let end = code.iter().find(|w| *w >> 28 == 0xf && *w >> 26 & 1 == 1)?;
    let at = 0xda_0000_0000 + stream[i + 4] as u64 + 4 * (2 * (*end as u64 >> 3 & 0x7f) - 4);
    let (mut a, high) = (0xe0_0000_0000 + ((rd(at)? as u64) << 2), rd(at + 4)?);
    let (mut g, mut cur) = (vec![], vec![]);
    loop {
        let w = rd(a)?;
        a += 4;
        if w == 0x8000_031c { return Some((g, high)) }
        cur.push(w);
        if w >> 31 == 1 { g.push(std::mem::take(&mut cur)) }
    }
}

/// Every group of the captures that is of a kind we make comes out of the encoder again, bit for bit.
#[test]
fn captured_groups_come_out_again() {
    let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
    let (mut n, mut other, mut far, mut kinds) = (0, 0, 0, BTreeMap::<String, usize>::new());
    let mut inverses = 0;
    for d in ["learn3/out", "learn4/out", "learn9/out", "capvin/out", "c23vs/out", "cap13/out", "cap15/out", "cap18/out", "valu4/out"] {
        let mut l: Vec<_> = std::fs::read_dir(Path::new(&sp).join(d)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(".va.ta3d")).collect();
        l.sort();
        for p in l {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if d.starts_with("learn") && !(name.starts_with("w") || name.starts_with("v9_")) { continue }
            for w in captured(&p).unwrap_or_default() {
                // Reciprocals of one word from bank V to bank V (bits 27, 23), no square root (17, 18): read by the bits VERTEX-NOTES lists.
                if let [x] = w[..] {
                    let bit = |b: u32| x >> b & 1;
                    if x & 0x3f == 0x1a && bit(27) == 1 && bit(23) == 1 && [6, 11, 17, 18, 21, 24, 25, 26, 28, 29, 30].iter().all(|b| bit(*b) == 0) {
                        let num = |l: [u32; 4]| l.iter().enumerate().fold(0, |a, (i, b)| a | (bit(*b) as u8) << i);
                        let r = Rcp { a: num([9, 13, 19, 22]), d: num([7, 8, 16, 20]), slot: (bit(14) + 2 * bit(12)) as u8, mark: match (bit(10), bit(15)) { (0, 0) => None, (1, 0) => Some(0), (0, 1) => Some(1), _ => panic!("{name}: {x:08x}") } };
                        assert_eq!(r.word().unwrap(), x, "{name}: {r:?}");
                        inverses += 1;
                        continue;
                    }
                }
                match read(&w) {
                    None => other += 1,
                    Some(g) => match g.words() {
                        Ok(x) => { assert_eq!(x, w, "{name}: {g:?}"); n += 1; *kinds.entry(format!("{:?}", g.kind)).or_default() += 1 }
                        Err(_) => far += 1,
                    },
                }
            }
        }
    }
    println!("VGEN {inverses} captured reciprocals equal");
    println!("VGEN {n} captured groups equal, {far} with registers we do not use, {other} of other kinds; {kinds:?}");
    assert!(n == 0 || n > 500 && inverses > 30);
}

/// `at` a reciprocal's bits are 1 / x rounded once; the GPU's are its own.
fn simulate(p: &General, attrs: &BTreeMap<(u32, u8), u32>, half: &dyn Fn(u32) -> bool, bufs: &BTreeMap<u32, Vec<u32>>) -> Vec<u32> {
    let mut v = [0x7fc0_dead_u32; 32];
    let mut t = [0x7fc0_dead_u32; 32];
    for a in &p.fetch {
        for w in 0..a.words {
            v[a.ao as usize + w as usize] = if half(a.location) {
                let h = |c: u8| attrs.get(&(a.location, c)).map_or(0, |x| to_half(f32::from_bits(*x)));
                h(2 * w) | h(2 * w + 1) << 16
            } else { attrs.get(&(a.location, w)).copied().unwrap_or(0) };
        }
    }
    let s = |i: u8| match p.block[(i - BLOCK_REG) as usize] { BlockWord::F32 { binding, byte } => bufs[&binding][byte as usize / 4], BlockWord::Bits(x) => x, w => panic!("{w:?}") };
    let (mut out, mut held) = (vec![0; p.outputs as usize], None);
    for i in &p.items {
        match i {
            Item::Move(m) => out[m.d as usize] = match m.from { Reg::V(r) => v[r as usize], Reg::S(r) => s(r), Reg::T(r) => t[r as usize], r => panic!("{r:?}") },
            Item::Rcp(r) => v[r.d as usize] = (1.0 / f32::from_bits(v[r.a as usize])).to_bits(),
            Item::Group(g) => {
                let f = |r: Option<Reg>| f32::from_bits(match r { Some(Reg::V(r)) => v[r as usize], Some(Reg::S(r)) => s(r), Some(Reg::T(r)) => t[r as usize], None => 0, r => panic!("{r:?}") });
                let (mut a, b, mut c) = (f(g.a), f(g.b), f(g.c));
                if let Kind::Half { high } = g.kind { let Some(Reg::V(r)) = g.c else { panic!() }; c = from_half(v[r as usize] >> (16 * high as u32) & 0xffff) }
                if g.neg_a { a = -a }
                if g.abs_c { c = c.abs() }
                if g.neg_c { c = -c }
                let x = match g.kind {
                    Kind::Fma => a.mul_add(b, c), Kind::Mul => a * b, Kind::Add => a + c, Kind::Min => a.min(c), Kind::Max => a.max(c), Kind::Half { .. } => c,
                    Kind::Sel => if held.expect("a compare") { c } else { a },
                    Kind::Less => { held = Some(a < c); continue }
                    Kind::Equal => { held = Some(a == c); continue }
                    Kind::Greater => { held = Some(a > c); continue }
                    Kind::Rcp => panic!("{g:?}"),
                };
                match g.d { Reg::V(d) => v[d as usize] = x.to_bits(), Reg::T(d) => t[d as usize] = x.to_bits(), _ => panic!("{g:?}") }
            }
        }
    }
    out
}
fn from_half(h: u32) -> f32 {
    let (s, e, m) = (h >> 15, h >> 10 & 31, h & 0x3ff);
    let x = if e == 0 { m as f32 * 2f32.powi(-24) } else { (1.0 + m as f32 / 1024.0) * 2f32.powi(e as i32 - 15) };
    if s == 1 { -x } else { x }
}
/// Of a value that is a half exactly.
fn to_half(x: f32) -> u32 {
    (0..0x7c00u32).chain(0x8000..0xfc00).find(|&h| from_half(h).to_bits() == x.to_bits()).expect("a half")
}

/// The program's outputs and the IR's, on `n` inputs: the same bits (the shader's operations are each one group, so the roundings are the same).
fn same(name: &str, f: &Func, l: &Layout, n: u32) -> General {
    let divides = f.insts.iter().any(|i| matches!(i.op, Op::Bin(BinOp::FDiv, ..)));
    let p = select(f, l).unwrap_or_else(|e| panic!("{name}: {e}"));
    p.check().unwrap_or_else(|e| panic!("{name}: {e}\n{:#?}", p.items));
    let half = |loc: u32| l.half_attrs.contains(&loc) || passes::instance_attr(loc).is_some_and(|a| a.half);
    let mut r = 12345u32;
    let mut next = || { r = r.wrapping_mul(1103515245).wrapping_add(12345); (r >> 16) as f32 / 65536.0 * 3.0 - 1.5 };
    let nice = [0.0f32, 1.0, -1.0, 0.5, 2.0, -0.25];
    for k in 0..n {
        let mut env = Env::default();
        let mut attrs = BTreeMap::new();
        for a in &p.fetch {
            for c in 0..if half(a.location) { 2 * a.words } else { a.words } {
                let x = if a.location == lower::MASK_LOCATION { lower::vertex_mask(k % 6)[c as usize] } else if a.location == passes::PARAM_LOCATION { passes::path_params(k)[c as usize] } else if half(a.location) { nice[(next().abs() * 3.9) as usize % 6] } else if k % 3 == 0 { nice[(next().abs() * 3.9) as usize % 6] } else { next() };
                attrs.insert((a.location, c), x.to_bits());
                env.inputs.insert((Input::VertexAttr { location: a.location }, c), x.to_bits());
            }
        }
        let bufs: BTreeMap<u32, Vec<u32>> = (0..8).map(|b| (b, (0..32).map(|_| next().to_bits()).collect())).collect();
        env.buffers = bufs.clone();
        let want = run(f, &env, None).unwrap_or_else(|e| panic!("{name}: {e}"));
        let got = simulate(&p, &attrs, &half, &bufs);
        for ((o, c), x) in &want.outputs {
            let d = match o { Output::Position => *c, Output::Varying { key } => p.varyings.iter().find(|v| v.key == *key).unwrap().first_slot + c, o => panic!("{o:?}") };
            // A division is two roundings here, one in the interpreter.
            let near = divides && ((got[d as usize] as i64) - (*x as i64)).abs() <= 2;
            assert!(got[d as usize] == *x || f32::from_bits(got[d as usize]) == f32::from_bits(*x) || near, "{name}: input {k}, output {d}: {} against {}", f32::from_bits(got[d as usize]), f32::from_bits(*x));
        }
    }
    p
}

/// iOS's path blit and path rect, from the recorded library.
#[test]
fn path_shapes_from_the_library() {
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    for name in ["path_blit_vert_lph", "path_rect_vert_lph"] {
        let (f, l) = air_func(&blob, name, &[], &[], None).unwrap();
        let p = same(name, &f, &l, 200);
        println!("VGEN {name}: {} words, {} groups and outputs, {} registers, start {}, {} constants, {} outputs; fetch {:?}", p.words.len(), p.items.len(), p.registers, p.doutu_hi, p.block.len(), p.outputs,
            p.fetch.iter().map(|a| (passes::instance_attr(a.location).map(|i| (i.binding, i.stride, i.offset, i.half)), a.ao, a.words)).collect::<Vec<_>>());
    }
    let (f, l) = air_func(&blob, "path_cubic_vert_1_lph", &[], &[], None).unwrap();
    assert!(select(&f, &l).unwrap_err().to_string().contains("instance_id"));
    let (g, least) = passes::path_steps(&f);
    let p = same("path_cubic_vert_1_lph", &g, &l, 400);
    println!("VGEN path_cubic_vert_1_lph: {} words, {} items, {} registers, start {}, {} constants, {} outputs; at least 1: {least:?}; fetch {:?}", p.words.len(), p.items.len(), p.registers, p.doutu_hi, p.block.len(), p.outputs,
        p.fetch.iter().map(|a| (passes::step_attr(a.location).map(|i| (i.binding, i.stride, i.offset)), a.ao, a.words)).collect::<Vec<_>>());
    // The rewritten function is the function: on instances of many records, with the instance number itself.
    let mut r = 99u32;
    let mut next = || { r = r.wrapping_mul(1103515245).wrapping_add(12345); (r >> 16) as f32 / 65536.0 * 3.0 - 1.5 };
    for k in 0..4000u32 {
        let id = k * 37 % 1000;
        let mut bufs: BTreeMap<u32, Vec<u32>> = (0..8).map(|b| (b, (0..32).map(|_| next().to_bits()).collect())).collect();
        // Now and then points that coincide or lie on one line, where differences are 0.
        let mut records: Vec<u32> = (0..10 * 125).map(|_| next().to_bits()).collect();
        if k % 5 == 0 { for q in records.chunks_mut(10) { for c in 4..10 { q[c] = if c % 2 == 0 || k % 10 == 0 { 0 } else { q[c] } } } }
        bufs.insert(1, records.clone());
        bufs.get_mut(&5).unwrap()[0] = 780f32.to_bits();
        bufs.get_mut(&5).unwrap()[1] = 1740f32.to_bits();
        let (mut a, mut b) = (Env { buffers: bufs.clone(), ..Default::default() }, Env { buffers: bufs, ..Default::default() });
        a.set(Input::Builtin("instance_id".into()), &[id]);
        for e in [&mut a, &mut b] { e.set(Input::VertexAttr { location: lower::MASK_LOCATION }, &lower::vertex_mask(k % 4).map(f32::to_bits)); }
        for t in &p.fetch {
            for c in 0..t.words {
                let x = match passes::step_attr(t.location) { Some(s) => records[(id / 8 * 10 + s.offset / 4) as usize + c as usize], None if t.location == passes::PARAM_LOCATION => passes::path_params(id)[c as usize].to_bits(), None => continue };
                b.inputs.insert((Input::VertexAttr { location: t.location }, c), x);
            }
        }
        assert_eq!(run(&f, &a, None).unwrap().outputs, run(&g, &b, None).unwrap().outputs, "instance {id}, input {k}");
    }
}

/// Divisions in random programs: what is accepted keeps the rules, with up to two reciprocals under way at once and results between them.
#[test]
fn random_divisions() {
    let mut r = 21u32;
    let mut next = |n: u32| { r = r.wrapping_mul(1664525).wrapping_add(1013904223); (r >> 8) % n };
    let (mut ok, mut why) = (0, BTreeMap::<String, usize>::new());
    let ft = Ty::scalar(Scalar::F32);
    for t in 0..3000 {
        let mut f = Func { name: "d".into(), stage: Stage::Vertex, insts: vec![] };
        let mut vals: Vec<u32> = (0..8).map(|c| f.push(ft, Op::Input { input: Input::VertexAttr { location: c / 4 }, comp: (c % 4) as u8 })).collect();
        let floor = f.push(ft, Op::Const(vec![Some(0.25f32.to_bits())]));
        for k in 0..3 + next(9) {
            let n = vals.len() as u32;
            let mut pick = || vals[next(n).max(next(n)) as usize];
            let (a, b, c) = (pick(), pick(), pick());
            let v = match if k < 2 { 2 } else { next(5) } {
                0 => f.push(ft, Op::Bin(BinOp::FAdd, a, b)),
                1 => f.push(ft, Op::Bin(BinOp::FMul, a, b)),
                // As path cubic divides: never by less than a floor.
                2 | 3 => {
                    let x = if next(2) == 0 { f.push(ft, Op::FAbs(b)) } else { b };
                    let m = f.push(ft, Op::Bin(BinOp::FMax, floor, x));
                    f.push(ft, Op::Bin(BinOp::FDiv, a, m))
                }
                _ => f.push(ft, Op::Fma(a, b, c)),
            };
            vals.push(v);
        }
        let n = 1 + next(4);
        for c in 0..4 + n {
            let val = vals[vals.len() - 1 - next(vals.len().min(7) as u32) as usize];
            let (output, comp) = if c < 4 { (Output::Position, c) } else { (Output::Varying { key: "v".into() }, c - 4) };
            f.insts.push(Inst { ty: Ty::NONE, op: Op::Output { output, comp: comp as u8, val } });
        }
        let Ok(g) = passes::optimise(&f) else { continue };
        let l = Layout { attr_words: vec![(0, 4), (1, 4)], ..Default::default() };
        match select(&g, &l) {
            Ok(p) => {
                p.check().unwrap_or_else(|e| panic!("random {t}: {e}\n{:#?}", p.items));
                ok += 1;
                // The values, but for what two roundings instead of one do to them.
                let mut env = Env::default();
                let mut attrs = BTreeMap::new();
                for c in 0..8u32 { let x = (next(1000) as f32 / 250.0 - 2.0).to_bits(); attrs.insert((c / 4, (c % 4) as u8), x); env.inputs.insert((Input::VertexAttr { location: c / 4 }, (c % 4) as u8), x); }
                let want = run(&g, &env, None).unwrap();
                let got = simulate(&p, &attrs, &|_| false, &BTreeMap::new());
                for ((o, c), x) in &want.outputs {
                    let d = if *o == Output::Position { *c } else { 4 + c };
                    let (x, y) = (f32::from_bits(*x), f32::from_bits(got[d as usize]));
                    assert!((x - y).abs() <= 1e-3 * (1.0 + x.abs().max(y.abs())) || x.abs() > 1e6, "random {t}: output {d}: {y} against {x}");
                }
            }
            Err(e) => *why.entry(e.to_string()).or_default() += 1,
        }
    }
    println!("VGEN {ok} random programs with divisions right; refused {why:?}");
    assert!(ok > 300);
}

/// Random programs: each that is accepted computes what its IR does and keeps the rules of `check`.
#[test]
fn random_programs() {
    let mut r = 7u32;
    let mut next = |n: u32| { r = r.wrapping_mul(1664525).wrapping_add(1013904223); (r >> 8) % n };
    let (mut ok, mut why) = (0, BTreeMap::<String, usize>::new());
    for t in 0..4000 {
        let mut f = Func { name: "r".into(), stage: Stage::Vertex, insts: vec![] };
        let ft = Ty::scalar(Scalar::F32);
        let mut vals: Vec<u32> = (0..8).map(|c| f.push(ft, Op::Input { input: Input::VertexAttr { location: c / 4 }, comp: (c % 4) as u8 })).collect();
        for b in 0..3 {
            let o = f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(4 * b)]));
            vals.push(f.push(ft, Op::LoadBuf { binding: 2, offset: o }));
        }
        vals.push(f.push(ft, Op::Const(vec![Some(0.5f32.to_bits())])));
        for _ in 0..2 + next(14) {
            let (n, m) = (vals.len() as u32, vals.len() as u32);
            // Later values more often, so that chains grow.
            let mut pick = |_: u32| { let x = next(n).max(next(n)); vals[x as usize % m as usize] };
            let (a, b, c, d) = (pick(0), pick(1), pick(2), pick(3));
            let v = match next(9) {
                0 => f.push(ft, Op::Fma(a, b, c)),
                1 | 2 => f.push(ft, Op::Bin(BinOp::FMul, a, b)),
                3 => f.push(ft, Op::Bin(BinOp::FAdd, a, b)),
                4 => f.push(ft, Op::Bin(BinOp::FSub, a, b)),
                5 => f.push(ft, Op::Bin(BinOp::FMin, a, b)),
                6 => f.push(ft, Op::Bin(BinOp::FMax, a, b)),
                _ => {
                    let k = [(true, false, false), (false, true, false), (false, false, true)][next(3) as usize];
                    let p = f.push(Ty::scalar(Scalar::Bool), Op::Cmp(Cmp::F { lt: k.0, eq: k.1, gt: k.2, unordered: false }, a, b));
                    let x = f.push(ft, Op::Select(p, c, d));
                    if next(2) == 0 { vals.push(x); f.push(ft, Op::Select(p, d, c)) } else { x }
                }
            };
            vals.push(v);
        }
        let n = 1 + next(6);
        for c in 0..4 + n {
            let val = vals[vals.len() - 1 - next(vals.len().min(9) as u32) as usize];
            let (output, comp) = if c < 4 { (Output::Position, c) } else { (Output::Varying { key: format!("v{}", (c - 4) / 4) }, (c - 4) % 4) };
            f.insts.push(Inst { ty: Ty::NONE, op: Op::Output { output, comp: comp as u8, val } });
        }
        let Ok(g) = passes::optimise(&f) else { continue };
        let l = Layout { attr_words: vec![(0, 4), (1, 4)], ..Default::default() };
        match select(&g, &l) {
            Ok(_) => { same(&format!("random {t}"), &g, &l, 12); ok += 1 }
            Err(e) => *why.entry(e.to_string()).or_default() += 1,
        }
    }
    println!("VGEN {ok} random programs right; refused {why:?}");
    assert!(ok > 1000);
}

/// The matrix forms with multiply and add apart are the vendor's own programs for shaders that forbid fusing them: every word, and the start's count of temporaries.
#[test]
fn kept_apart_is_the_vendors() {
    let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
    let mut n = 0;
    for (name, u, c) in [("p", 0, false), ("p_c", 0, true), ("p_a", 1, false), ("p_a_c", 1, true), ("p_a_b", 2, false), ("p_a_b_c", 2, true)] {
        // The vendor's places: 4 words of record for each buffer but the last word, then the matrix, then the coordinates' factors.
        let matrix = if u == 0 { 3 } else { 7 };
        let (words, items, high) = apart(u, c, matrix, matrix + 16).unwrap();
        check(&items, 4 + 2 * u + 4 * c as u8, 4 + 2 * u + 2 * c as u8, matrix..matrix + 16 + 4 * u).unwrap();
        let p = Path::new(&sp).join(format!("learn9/out/v9_pp_{name}.va.ta3d"));
        let Some(g) = captured(&p) else { println!("SKIP {name}"); continue };
        let mut want: Vec<u32> = g.concat();
        want.push(0x8000_031c);
        let same = want.iter().zip(&words).filter(|(a, b)| a == b).count();
        println!("VGEN apart {name}: {same} of {} words, {} of ours, start {high}", want.len(), words.len());
        assert_eq!(words, want, "{name}");
        assert_eq!(start_high(&p), Some(high), "{name}");
        n += 1;
    }
    println!("VGEN {n} of 6 captures");
}

/// iOS's own function takes that form for each set of varyings; one that states a fused multiply-add, or sums in another order, does not.
#[test]
fn ios_functions_are_kept_apart() {
    use smelt_shaderc::vertex::{drop_dead_varyings, select_vertex};
    use smelt_shaderc::vgen::apart_of;
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let on = |a: u8, b: u8| vec![(0, 53, vec![0]), (3, 49, vec![0]), (46, 53, vec![0]), (53, 49, vec![a]), (54, 49, vec![b])];
    for (name, consts) in [("fixed_vert_lph_spc", on(1, 1)), ("fixed_vert_lph_spc", on(0, 0)), ("downsample_blur_vert_lph", vec![]), ("variable_blur_vert_lph", vec![]), ("std_vert1_lph", vec![])] {
        let (all, l) = air_func(&blob, name, &consts, &[(0, 31), (1, 29), (2, 29), (3, 27)], None).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut keys: Vec<String> = vec![];
        for i in &all.insts { if let Op::Output { output: Output::Varying { key }, .. } = &i.op { if !keys.contains(key) { keys.push(key.clone()) } } }
        for set in 0..1u32 << keys.len() {
            let live: Vec<String> = keys.iter().enumerate().filter(|(i, _)| set >> i & 1 == 1).map(|(_, k)| k.clone()).collect();
            let f = drop_dead_varyings(&all, &live);
            let used: Vec<u32> = f.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
            let mut m = l.clone();
            m.attr_words.retain(|a| used.contains(&a.0));
            let Ok(p) = select_vertex(&f, &m) else { continue };
            if p.doutu_hi.is_none() { continue }
            let (words, hi, first, block) = apart_of(&f, &p).unwrap().unwrap_or_else(|| panic!("{name} {live:?}: not kept apart"));
            println!("VGEN {name} {} varyings: {} words, start {hi}, {} constants from S{first}", live.len(), words.len(), block.len());
        }
    }
    // An own shader that says fma, and is refused this form.
    let vs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vert/vs_mt.ll");
    let bc = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vgen_vs_mt.bc");
    if std::process::Command::new("clang").args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"]).arg(&vs).arg("-o").arg(&bc).status().is_ok_and(|s| s.success()) {
        let f = passes::optimise(&lower::lower_bytes(&std::fs::read(&bc).unwrap(), "vs_mt").unwrap()).unwrap();
        let p = select_vertex(&f, &Layout { attr_words: vec![(0, 4), (1, 2)], ubo: true, ..Default::default() }).unwrap();
        assert!(p.doutu_hi.is_some() && apart_of(&f, &p).unwrap().is_none());
    }
}

/// Arithmetic rounded to half in a vertex function is refused by name; halves that are only moved are not.
#[test]
fn half_arithmetic_is_refused() {
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let (mut with, mut without, mut other) = (vec![], 0, 0);
    let names: std::collections::BTreeSet<String> = String::from_utf8_lossy(&blob).split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|n| n.len() < 64 && n.contains("_vert") && n.ends_with("_lph")).map(String::from).collect();
    for n in names {
        match air_func(&blob, &n, &[], &[(0, 31), (1, 29), (2, 29), (3, 27)], None) {
            Ok((f, _)) => if passes::soft(&f).is_err_and(|e| e.to_string().contains("half-rounding")) { with.push(n) } else { without += 1 },
            Err(_) => other += 1,
        }
    }
    println!("VGEN {} vertex functions compute in half: {with:?}; {without} do not; {other} are refused before", with.len());
}

/// The sign by bits becomes a compare only where the value cannot be -0; elsewhere the function stays as it is and is refused.
#[test]
fn a_sign_needs_its_proof() {
    let ft = Ty::scalar(Scalar::F32);
    let build = |proved: bool| {
        let mut f = Func { name: "s".into(), stage: Stage::Vertex, insts: vec![] };
        let i = |f: &mut Func, x: u32| f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(x)]));
        let a: Vec<u32> = (0..2).map(|c| f.push(ft, Op::Input { input: Input::VertexAttr { location: 0 }, comp: c })).collect();
        let o = i(&mut f, 8);
        let u = f.push(ft, Op::LoadBuf { binding: 5, offset: o });
        let half = f.push(ft, Op::Const(vec![Some(0.5f32.to_bits())]));
        let x: Vec<u32> = a.iter().map(|&a| { let s = if proved { f.push(ft, Op::Bin(BinOp::FAdd, a, half)) } else { a }; f.push(ft, Op::Bin(BinOp::FMul, s, u)) }).collect();
        let d = f.push(ft, Op::Bin(BinOp::FSub, x[0], x[1]));
        let b = f.push(Ty::scalar(Scalar::I32), Op::Cast(CastOp::Bitcast, d));
        let m = i(&mut f, 1 << 31);
        let b = f.push(Ty::scalar(Scalar::I32), Op::Bin(BinOp::And, b, m));
        let one = i(&mut f, 1f32.to_bits());
        let b = f.push(Ty::scalar(Scalar::I32), Op::Bin(BinOp::Or, b, one));
        let s = f.push(ft, Op::Cast(CastOp::Bitcast, b));
        for c in 0..4 { f.insts.push(Inst { ty: Ty::NONE, op: Op::Output { output: Output::Position, comp: c, val: s } }); }
        f
    };
    let (g, least) = passes::path_steps(&build(true));
    assert_eq!(least, [(5, 8)]);
    assert!(g.insts.iter().any(|i| matches!(i.op, Op::Select(..))) && !g.insts.iter().any(|i| matches!(i.op, Op::Cast(..))));
    for (a, b) in [(0.0f32, 0.0f32), (-0.0, 0.0), (-0.5, -0.5), (-0.5, 0.25), (0.25, -0.5), (1.0, 1.0), (-3.0, 2.0)] {
        let mut e = Env::default();
        e.set(Input::VertexAttr { location: 0 }, &[a.to_bits(), b.to_bits()]);
        e.buffers.insert(5, vec![0, 0, 780f32.to_bits()]);
        assert_eq!(run(&build(true), &e, None).unwrap().outputs, run(&g, &e, None).unwrap().outputs, "{a} {b}");
    }
    let f = build(false);
    let (g, least) = passes::path_steps(&f);
    assert!(least.is_empty() && !g.insts.iter().any(|i| matches!(i.op, Op::Select(..))));
    assert!(select(&g, &Layout { attr_words: vec![(0, 4)], ..Default::default() }).is_err());
}

/// The refusal itself, on an own shader: vp_hm with its colour doubled in half, and as it is.
#[test]
fn a_half_product_is_refused() {
    let ll = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vert/vp_hm.ll")).unwrap();
    let last = "<4 x half> %c, 2\n";
    assert_eq!(ll.matches(last).count(), 1);
    let at = ll.rfind("  %o2 = insertvalue").unwrap();
    let doubled = format!("{}  %cc = fadd <4 x half> %c, %c\n{}", &ll[..at], ll[at..].replace(last, "<4 x half> %cc, 2\n"));
    for (name, text, refused) in [("as", &ll, false), ("doubled", &doubled, true)] {
        let (i, o) = (Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("half_{name}.ll")), Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("half_{name}.bc")));
        std::fs::write(&i, text).unwrap();
        assert!(std::process::Command::new("clang").args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"]).arg(&i).arg("-o").arg(&o).status().unwrap().success());
        let f = passes::optimise(&lower::lower_bytes(&std::fs::read(&o).unwrap(), "vp_hm").unwrap()).unwrap();
        let l = Layout { attr_words: vec![(0, 4), (1, 2), (2, 2)], half_attrs: vec![2], ubo: true, ..Default::default() };
        let e = smelt_shaderc::vertex::select_vertex(&f, &l).err().map(|e| e.to_string());
        println!("VGEN {name}: {e:?}");
        assert_eq!(e.is_some_and(|e| e.contains("half-rounding")), refused);
    }
}

/// iOS's colour attribute is a half in the shader and in the vertex format; with a format of floats the function is refused.
#[test]
fn a_float_format_for_a_half_is_refused() {
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let consts = [(0, 53, vec![0]), (3, 49, vec![0]), (46, 53, vec![0]), (53, 49, vec![0]), (54, 49, vec![0])];
    let of = |colour: u32| air_func(&blob, "fixed_vert_lph_spc", &consts, &[(0, 31), (1, 29), (2, 29), (3, colour)], None);
    assert!(of(27).is_ok() && of(31).unwrap_err().to_string().contains("attribute 3 is a half"));
}

/// iOS's `displayPresentVertex`: its two loads by the vertex number are attributes of two buffers, and what is left only moves them; the same outputs as the function itself.
#[test]
fn display_present_is_two_fetches() {
    let Some(blob) = std::env::var_os("PVRSP").and_then(|p| std::fs::read(Path::new(&p).join("hybrid/own/air/6bb937f75cc1d8e9113080f5bb25d981e638465936201bc1891695c103698027")).ok()) else { return println!("SKIP: no library") };
    let (f, l) = air_func(&blob, "displayPresentVertex", &[], &[], None).unwrap();
    assert!(select(&f, &l).unwrap_err().to_string().contains("vertex_id"));
    let (g, least) = passes::path_steps(&f);
    assert!(least.is_empty());
    let p = same("displayPresentVertex", &g, &l, 50);
    let fetch: Vec<_> = p.fetch.iter().map(|a| (passes::vertex_attr(a.location).map(|i| (i.binding, i.stride, i.offset)), a.ao, a.words)).collect();
    println!("VGEN displayPresentVertex: {} words, {} outputs, {} constants, fetch {fetch:?}", p.words.len(), p.outputs, p.block.len());
    assert_eq!(fetch, [(Some((0, 16, 0)), 0, 4), (Some((1, 8, 0)), 4, 2)]);
    for vertex in 0..8u32 {
        let words = |b: u32, i: u32| (100.0 * b as f32 + i as f32 / 3.0).to_bits();
        let (mut a, mut b) = (Env::default(), Env::default());
        a.set(Input::Builtin("vertex_id".into()), &[vertex]);
        for k in 0..2 { a.buffers.insert(k, (0..64).map(|i| words(k, i)).collect()); }
        for t in &p.fetch { let r = passes::vertex_attr(t.location).unwrap(); for c in 0..t.words { b.inputs.insert((Input::VertexAttr { location: t.location }, c), words(r.binding, vertex * r.stride / 4 + r.offset / 4 + c as u32)); } }
        assert_eq!(run(&f, &a, None).unwrap().outputs, run(&g, &b, None).unwrap().outputs, "vertex {vertex}");
    }
}

/// `std_vert0_lph` leaves a varying undefined: with it the function is refused, without it, as its only fragment function has it, it is a captured program.
#[test]
fn an_undefined_varying_is_refused_unless_it_is_dropped() {
    use smelt_shaderc::vertex::{drop_dead_varyings, select_vertex};
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let (f, l) = air_func(&blob, "std_vert0_lph", &[], &[(0, 31), (1, 29), (2, 29), (3, 27)], None).unwrap();
    let whole = (select_vertex(&f, &l).err().map(|e| e.to_string()), select(&f, &l).err().map(|e| e.to_string()));
    assert!(whole.0.is_some() && whole.1.is_some(), "{whole:?}");
    let g = drop_dead_varyings(&f, &[]);
    let used: Vec<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
    let mut m = l.clone();
    m.attr_words.retain(|a| used.contains(&a.0));
    let p = select_vertex(&g, &m).unwrap();
    println!("VGEN std_vert0_lph: whole refused ({}), position alone {} words, start {:?}", whole.1.unwrap(), p.words.len(), p.doutu_hi);
    assert!(p.doutu_hi.is_some());
}

/// A colour's alpha alone: iOS's function with a coordinate, as the driver has it where the fragments read no more of the colour. The vendor's twin (learn9 `v9_mv_p_uv_w`) moves the same half.
#[test]
fn a_colours_alpha_alone() {
    use smelt_shaderc::vertex::{alpha_alone, drop_dead_varyings};
    use smelt_shaderc::vgen::moves_high_half;
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let consts = [(0, 53, vec![0]), (3, 49, vec![0]), (46, 53, vec![0]), (53, 49, vec![1]), (54, 49, vec![0])];
    let (f, l) = air_func(&blob, "fixed_vert_lph_spc", &consts, &[(0, 31), (1, 29), (2, 29), (3, 27)], None).unwrap();
    let mut keys: Vec<String> = vec![];
    for i in &f.insts { if let Op::Output { output: Output::Varying { key }, .. } = &i.op { if !keys.contains(key) { keys.push(key.clone()) } } }
    let live: Vec<String> = keys.iter().filter(|k| k.contains("texcoord0A") || k.contains("color")).cloned().collect();
    let g = drop_dead_varyings(&f, &live);
    let used: Vec<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
    let mut m = l.clone();
    m.attr_words.retain(|a| used.contains(&a.0));
    let (h, n, colour) = alpha_alone(&g, &m).unwrap();
    let p = same("alpha alone", &h, &n, 60);
    println!("VGEN alpha alone: {} words, {} outputs, varyings {:?}, fetch {:?}", p.words.len(), p.outputs, p.varyings.iter().map(|v| v.comps).collect::<Vec<_>>(), p.fetch);
    assert_eq!((colour, p.outputs, p.varyings.iter().map(|v| v.comps).sum::<u8>()), (3, 7, 3));
    let reg = p.fetch.iter().find(|a| a.location == 3).unwrap().ao as u8;
    let slot = p.varyings.iter().find(|v| v.comps == 1).unwrap().first_slot;
    assert!(moves_high_half(&p.words, reg, slot));
    // Another register, another output, the low half, another word between, a program that moves something else: no.
    assert!(!moves_high_half(&p.words, reg ^ 1, slot) && !moves_high_half(&p.words, reg, slot ^ 1) && !moves_high_half(&[], reg, slot));
    let Ok(sp) = std::env::var("PVRSP") else { return };
    let words = |n: &str| captured(&Path::new(&sp).join(format!("learn9/out/{n}.va.ta3d"))).map(|g| g.concat());
    if let Some(w) = words("v9_mv_p_uv_w") { assert!(moves_high_half(&w, 6, 6), "the vendor's twin"); }
    // Without a coordinate the vendor leaves a register out: the word is in V5, not in V4.
    if let Some(w) = words("v9_mv_p_w") { assert!(moves_high_half(&w, 5, 4) && !moves_high_half(&w, 4, 4)); }
    if let Some(w) = words("v9_bl_f") { assert!(!moves_high_half(&w, 8, 4), "its red is the low half"); }
    if let Some(w) = words("v9_pp_p_a") { assert!((0..8).all(|s| (0..16).all(|r| !moves_high_half(&w, r, s)))); }
}

/// iOS's function with constant 3 also states a point size: refused with it, a captured program without it where the position has four words. iOS's own pipelines of it hand in two words, and
/// that is refused as well: the other two would be constants, and a matrix column times a constant is no group we have.
#[test]
fn a_point_size_is_dropped_by_name_alone() {
    use smelt_shaderc::vertex::{drop_dead_varyings, select_vertex, without_point_size};
    const BLOB: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
    let Some(blob) = std::env::var_os("HOME").and_then(|h| std::fs::read(Path::new(&h).join("idroid-m0/run1/blobs").join(BLOB)).ok()) else { return println!("SKIP: no recording") };
    let consts = [(0, 53, vec![0]), (3, 49, vec![1]), (46, 53, vec![0]), (53, 49, vec![0]), (54, 49, vec![0])];
    let (f, l) = air_func(&blob, "fixed_vert_lph_spc", &consts, &[(0, 31), (1, 29), (2, 29), (3, 27)], None).unwrap();
    assert!(f.insts.iter().any(|i| matches!(i.op, Op::Output { output: Output::PointSize, .. })));
    let (two, m) = air_func(&blob, "fixed_vert_lph_spc", &consts, &[(0, 29), (3, 27)], None).unwrap();
    let two = without_point_size(&drop_dead_varyings(&two, &[]));
    assert!(select(&two, &m).unwrap_err().to_string().contains("attribute 0 of 2 words"));
    let trim = |g: &Func| { let used: Vec<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect(); let mut m = l.clone(); m.attr_words.retain(|a| used.contains(&a.0)); m };
    // Dropping varyings leaves it in place.
    let g = drop_dead_varyings(&f, &[]);
    assert!(select_vertex(&g, &trim(&g)).is_err() && select(&g, &trim(&g)).unwrap_err().to_string().contains("PointSize"));
    let mut keys: Vec<String> = vec![];
    for i in &f.insts { if let Op::Output { output: Output::Varying { key }, .. } = &i.op { if !keys.contains(key) { keys.push(key.clone()) } } }
    for live in [vec![], keys.clone()] {
        let g = without_point_size(&drop_dead_varyings(&f, &live));
        let p = select_vertex(&g, &trim(&g));
        println!("VGEN constant 3, {} varyings of {keys:?}: {:?}", live.len(), p.as_ref().map(|p| (p.words.len(), p.doutu_hi)).map_err(|e| e.to_string()));
        if live.is_empty() { assert!(p.unwrap().doutu_hi.is_some()); }
    }
}

/// iOS's `plane__vertex`, its two relatives and `mask__vertex` without the vertex and instance numbers: the table and the record give the same outputs as the functions themselves, bit for bit.
#[test]
fn tables_and_records() {
    const BLOB: &str = "88b0364afbfa";
    let Some(dir) = std::env::var_os("HOME").map(|h| Path::new(&h).join("idroid-m0/run1/blobs")) else { return };
    let Some(blob) = std::fs::read_dir(&dir).into_iter().flatten().flatten().find(|e| e.file_name().to_string_lossy().starts_with(BLOB)).and_then(|e| std::fs::read(e.path()).ok()) else { return println!("SKIP: no recording") };
    let mut r = 5u32;
    let mut next = || { r = r.wrapping_mul(1664525).wrapping_add(1013904223); r >> 8 };
    for (name, fields) in [("plane__vertex", 0), ("accumulator_gradient_vertex", 0), ("plane_image_stretch_vertex", 0), ("mask__vertex", 6)] {
        let (f, l) = air_func(&blob, name, &[], &[], None).unwrap();
        let a = passes::attributes(&f).unwrap();
        let p = same(name, &a.f, &l, 60);
        let table = a.table.as_ref().unwrap();
        println!("VGEN {name}: {} words, {} outputs, start {}, {} constants, table of {:?}.., record {:?}", p.words.len(), p.outputs, p.doutu_hi, p.block.len(), &table[..4], a.record);
        assert_eq!((table.len(), a.record.len(), a.least.len()), (256, fields, 0));
        for k in 0..600u32 {
            let (vertex, instance) = (k % 5, k / 7 % 20);
            let (mut x, mut y) = (Env::default(), Env::default());
            x.set(Input::Builtin("vertex_id".into()), &[vertex]);
            x.set(Input::Builtin("instance_id".into()), &[instance]);
            let mut bufs: BTreeMap<u32, Vec<u32>> = (0..4).map(|b| (b, (0..96).map(|_| ((next() % 4000) as f32 / 1000.0 - 2.0).to_bits()).collect())).collect();
            // Whole numbers of both signs, in halves and in words, to the 24 bits a float holds.
            if fields > 0 { bufs.insert(a.record[0].binding, (0..96).map(|i| if i % 4 < 2 { next() ^ next() << 9 } else { (next() as i32 % (1 << 24) - (1 << 23)) as u32 }).collect()); }
            (x.buffers, y.buffers) = (bufs.clone(), bufs.clone());
            y.set(Input::VertexAttr { location: passes::TABLE_LOCATION }, &table[vertex as usize].map(f32::to_bits));
            for (i, t) in a.record.iter().enumerate() {
                let at = (instance * t.stride + t.offset) as usize;
                let w = bufs[&t.binding][at / 4];
                let v = if t.short { (w >> (8 * (at % 4))) as u16 as i16 as f32 } else { w as i32 as f32 };
                y.inputs.insert((Input::VertexAttr { location: passes::RECORD_LOCATION + i as u32 / 4 }, (i % 4) as u8), v.to_bits());
            }
            // The interpreter knows no loads of small integers: the function with its record alone replaced stands for it there.
            let left = if fields > 0 { mask_by_hand(&bufs, vertex, instance, a.record[0].binding) } else { run(&f, &x, None).unwrap().outputs };
            let right = run(&a.f, &y, None).unwrap().outputs;
            for (o, v) in &right { assert!(left[o] == *v || f32::from_bits(left[o]) == f32::from_bits(*v), "{name}: vertex {vertex}, instance {instance}, {o:?}: {} against {}", f32::from_bits(left[o]), f32::from_bits(*v)); }
            assert_eq!(left.len(), right.len());
        }
    }
}

/// `mask__vertex` written out from its operations, for the interpreter has no 16-bit loads.
fn mask_by_hand(b: &BTreeMap<u32, Vec<u32>>, vertex: u32, instance: u32, record: u32) -> BTreeMap<(Output, u8), u32> {
    let u: Vec<f32> = b[&0][..7].iter().map(|x| f32::from_bits(*x)).collect();
    let w = &b[&record][4 * instance as usize..];
    let s = |i: usize| (w[i / 2] >> (16 * (i % 2))) as u16 as i16 as f32;
    let (x0, y0, dx, dy, offset, size) = (s(0), s(1), s(2), s(3), w[2] as i32 as f32, w[3] as i32 as f32);
    let (px, py) = (if vertex == 0 || vertex == 3 { 0.0f32 } else { 1.0 }, if vertex > 1 { 1.0f32 } else { 0.0 });
    let position = (py * dy + -0.5) * dx + px * dx;
    let (x, y) = (px * dx + x0, py * dy + y0);
    let mut o = BTreeMap::new();
    let mut put = |k: Output, c: u8, v: f32| { o.insert((k, c), v.to_bits()); };
    put(Output::Position, 0, x.mul_add(u[0], y.mul_add(u[2], u[4])));
    put(Output::Position, 1, x.mul_add(u[1], y.mul_add(u[3], u[5])));
    put(Output::Position, 2, u[6] * f32::from_bits(796917760));
    put(Output::Position, 3, 1.0);
    let v = |n: &str| Output::Varying { key: format!("generated({n}f)") };
    put(v("11mask_offset"), 0, offset);
    put(v("9mask_size"), 0, size);
    put(v("13mask_position"), 0, position);
    o
}
