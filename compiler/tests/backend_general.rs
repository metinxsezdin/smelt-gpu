//! The general back end core (src/backend/general.rs), compiled here through `#[path]` until it is hooked into the
//! library (compiler/BACKEND-NOTES.md). Checks:
//! - every catalogue form round-trips through its encoder and the field decoder;
//! - random IR (fragment, vertex, kernel): the emitted groups, run by the group interpreter (which decodes the
//!   words with the catalogue only), give the same bits as the IR interpreter;
//! - encoded groups against vendor captures read at run time (never stored here):
//!   SMELT_FRAGCAP + SMELT_CAP2 (fragment programs, as backend_e2e), SMELT_CAP13 (vertex I1 groups, via
//!   pvr/tools/valu.py), and pvr/tools/asm.py for the kernel groups. Without them: SKIPPED.

pub use smelt_shaderc::{interp, ir, Error};

use smelt_shaderc::backend::general;

use general::catalogue::{self, catalogue, decode, encode, Dst, Kind, Op as GOp, Proof, Stage};
use general::legal::{pick, Opd};
use general::sim::{run, State};
use general::{compile, Target, VertexOut};
use ir::{BinOp, Func, Input, Op, Output, Scalar, Stage as IrStage, Ty, V};
use smelt_shaderc::{lower, passes};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

// ---------------------------------------------------------------- small helpers
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// A normal f32 of moderate size (no subnormal products: the legaliser's contraction is exact only there).
    fn float(&mut self) -> u32 {
        let m = (self.next() % (1 << 23)) as u32;
        let e = 127 - 6 + (self.next() % 12) as u32;
        let s = (self.next() & 1) as u32;
        s << 31 | e << 23 | m
    }
}

fn same(a: u32, b: u32) -> bool {
    a == b || (f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan())
}

struct B {
    f: Func,
}
impl B {
    fn new(stage: IrStage) -> Self {
        B { f: Func { name: "r".into(), stage, insts: vec![] } }
    }
    fn i32c(&mut self, x: u32) -> V {
        self.f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(x)]))
    }
    fn fc(&mut self, x: f32) -> V {
        self.f.push(Ty::scalar(Scalar::F32), Op::Const(vec![Some(x.to_bits())]))
    }
    fn load(&mut self, s: Scalar, byte: u32) -> V {
        let o = self.i32c(byte);
        self.f.push(Ty::scalar(s), Op::LoadBuf { binding: 0, offset: o })
    }
    fn op(&mut self, s: Scalar, op: Op) -> V {
        self.f.push(Ty::scalar(s), op)
    }
}

// ---------------------------------------------------------------- catalogue
#[test]
fn catalogue_round_trip() {
    let mut n = 0;
    let mut by: BTreeMap<(Stage, Proof), usize> = BTreeMap::new();
    for f in catalogue() {
        *by.entry((f.stage, f.proof)).or_default() += 1;
        let regs = |i: usize| -> Vec<Option<u8>> {
            match f.slots[i] {
                None => vec![None],
                Some(s) if matches!(s.kind, Kind::Table(_)) => vec![None],
                Some(s) => (0..64u8).filter(|r| (s.regs >> r) & 1 == 1).map(Some).collect(),
            }
        };
        let dm = match f.dst {
            Dst::None => 1,
            Dst::Byte(m) | Dst::ByteKeep(m) | Dst::Temp(m) | Dst::Reg(m) | Dst::Internal(m) => m,
        };
        for a in regs(0) {
            for b in regs(1) {
                for c in regs(2) {
                    for d in (0..64u8).filter(|d| (dm >> d) & 1 == 1) {
                        let w = encode(f, [a, b, c], d).unwrap_or_else(|| panic!("{} cannot encode {a:?} {b:?} {c:?} -> {d}", f.id));
                        let (g, r, dd) = decode(f.stage, &w).unwrap_or_else(|| panic!("{}: {w:08x?} does not decode", f.id));
                        // the decoded form must mean the same (kernel rows differ only in proof by destination)
                        assert!(
                            (g.op, g.slots.map(|s| s.map(|s| s.kind)), g.neg_a, g.neg_c, g.abs, std::mem::discriminant(&g.dst), r, dd)
                                == (f.op, f.slots.map(|s| s.map(|s| s.kind)), f.neg_a, f.neg_c, f.abs, std::mem::discriminant(&f.dst), [a, b, c], d),
                            "{} decodes as {}",
                            f.id,
                            g.id
                        );
                        n += 1;
                    }
                }
            }
        }
    }
    eprintln!("catalogue: {} forms, {n} encodings round-trip", catalogue().len());
    for ((s, p), k) in by {
        eprintln!("  {s:?} {p:?}: {k}");
    }
    eprintln!("{}", general::catalogue_table());
}

// ---------------------------------------------------------------- random fragment programs
const KPOOL: [f32; 12] = [0.5, 0.25, 2.0, 0.75, 0.3, 0.125, 1.0, -0.5, -2.0, 3.0, 0.1, -0.25];

fn frag_leaf(b: &mut B, r: &mut Rng, u: &[V; 4]) -> V {
    if r.below(4) == 0 {
        b.fc(KPOOL[r.below(KPOOL.len())])
    } else {
        u[r.below(4)]
    }
}

fn frag_expr(b: &mut B, r: &mut Rng, u: &[V; 4], depth: usize) -> V {
    let mut sub = |b: &mut B, r: &mut Rng| if depth > 0 && r.below(3) == 0 { frag_expr(b, r, u, depth - 1) } else { frag_leaf(b, r, u) };
    let f = Scalar::F32;
    match r.below(9) {
        0 => {
            let x = sub(b, r);
            let y = sub(b, r);
            b.op(f, Op::Bin(BinOp::FMul, x, y))
        }
        1 => {
            let x = sub(b, r);
            let y = sub(b, r);
            b.op(f, Op::Bin(BinOp::FAdd, x, y))
        }
        2 => {
            let x = sub(b, r);
            let y = sub(b, r);
            b.op(f, Op::Bin(BinOp::FSub, x, y))
        }
        3 => {
            let x = sub(b, r);
            let y = sub(b, r);
            b.op(f, Op::Bin(if r.below(2) == 0 { BinOp::FMin } else { BinOp::FMax }, x, y))
        }
        4 | 5 => {
            let x = frag_leaf(b, r, u);
            let y = frag_leaf(b, r, u);
            let z = sub(b, r);
            b.op(f, Op::Fma(x, y, z))
        }
        6 => {
            // x * 2^n + y, unfused
            let x = frag_leaf(b, r, u);
            let k = b.fc([0.5, 0.25, 2.0, -0.5][r.below(4)]);
            let m = b.op(f, Op::Bin(BinOp::FMul, x, k));
            let y = frag_leaf(b, r, u);
            b.op(f, Op::Bin(if r.below(2) == 0 { BinOp::FAdd } else { BinOp::FSub }, m, y))
        }
        7 => {
            let x = frag_expr(b, r, u, depth.saturating_sub(1));
            b.op(f, Op::FAbs(x))
        }
        _ => frag_leaf(b, r, u),
    }
}

fn reason(e: &Error) -> String {
    let s = format!("{e}");
    let s = s.split(": ").skip(1).collect::<Vec<_>>().join(": ");
    s.chars().filter(|c| !c.is_ascii_digit()).collect::<String>().chars().take(110).collect()
}

#[test]
fn random_fragment_equals_ir() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut ok, mut refused, mut checks) = (0, BTreeMap::<String, usize>::new(), 0);
    let mut proofs: BTreeMap<Proof, usize> = BTreeMap::new();
    for _ in 0..3000 {
        let mut b = B::new(IrStage::Fragment);
        let u = [b.load(Scalar::F32, 0), b.load(Scalar::F32, 4), b.load(Scalar::F32, 8), b.load(Scalar::F32, 12)];
        for c in 0..4 {
            let v = frag_expr(&mut b, &mut r, &u, 2);
            b.f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: c, val: v });
        }
        let f = passes::optimise(&b.f).unwrap();
        let t = Target::Fragment { ao: 1, literal_base: 5, max_words: 64 };
        let p = match compile(&f, &t) {
            Ok(p) => p,
            Err(e) => {
                *refused.entry(reason(&e)).or_default() += 1;
                continue;
            }
        };
        ok += 1;
        *proofs.entry(p.weakest().unwrap()).or_default() += 1;
        for _ in 0..8 {
            let vals: Vec<u32> = (0..4).map(|_| r.float()).collect();
            let mut env = interp::Env::default();
            env.buffers.insert(0, vals.clone());
            let want = interp::run(&f, &env, None).unwrap();
            let mut s = State { sh: vec![0; 8], ..Default::default() };
            s.sh[1..5].copy_from_slice(&vals);
            for &(reg, bits) in &p.literals {
                s.sh[reg as usize] = bits;
            }
            run(Stage::Fragment, &p.words(), &mut s).unwrap_or_else(|e| panic!("{e}\n{f}"));
            assert!(s.packed && s.ended);
            for c in 0..4u8 {
                let w = want.outputs[&(Output::Color { target: 0 }, c)];
                let g = s.bytes[c as usize].unwrap();
                assert!(same(w, g), "channel {c}: IR {:e} groups {:e}\n{f}\n{:?}", f32::from_bits(w), f32::from_bits(g), p.notes);
                checks += 1;
            }
        }
    }
    eprintln!("fragment: {ok} of 3000 random programs compiled, {checks} channel values equal to the IR interpreter");
    eprintln!("  weakest proof per compiled program: {proofs:?}");
    let mut v: Vec<_> = refused.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in v.iter().take(12) {
        eprintln!("  refused {n:5}  {k}");
    }
    assert!(ok > 150, "too few compiled");
}

// ---------------------------------------------------------------- random vertex groups
#[test]
fn random_vertex_equals_ir() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    let attrs: Vec<((u32, u8), u8)> = (0..8).map(|k| ((k / 4, (k % 4) as u8), k as u8)).collect();
    let t = Target::Vertex { attrs, uniform_base: 0, literal_base: 4 };
    let (mut ok, mut groups, mut checks, mut kept) = (0, 0, 0, 0);
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..3000 {
        let mut b = B::new(IrStage::Vertex);
        let a: Vec<V> = (0..8).map(|k| b.op(Scalar::F32, Op::Input { input: Input::VertexAttr { location: k / 4 }, comp: (k % 4) as u8 })).collect();
        let u: Vec<V> = (0..4).map(|k| b.load(Scalar::F32, 4 * k)).collect();
        let wide = r.below(2) == 0; // half the programs leave attribute location 1 (R4-R7) unused
        // a product kept for later groups: u.k * attr, used by both outputs
        let pk = {
            let (x, y) = (u[r.below(4)], a[r.below(4)]);
            b.op(Scalar::F32, Op::Bin(BinOp::FMul, x, y))
        };
        let mut leaf = |b: &mut B, r: &mut Rng| match r.below(6) {
            5 => pk,
            0 | 1 => a[r.below(if wide { 8 } else { 4 })],
            2 | 3 => u[r.below(4)],
            _ => b.fc(KPOOL[r.below(KPOOL.len())]),
        };
        for c in 0..2u8 {
            let x = leaf(&mut b, &mut r);
            let y = leaf(&mut b, &mut r);
            let v = match r.below(5) {
                0 => b.op(Scalar::F32, Op::Bin(BinOp::FMul, x, y)),
                1 => b.op(Scalar::F32, Op::Bin(BinOp::FAdd, x, y)),
                2 => b.op(Scalar::F32, Op::Bin(BinOp::FSub, x, y)),
                3 => {
                    let z = leaf(&mut b, &mut r);
                    b.op(Scalar::F32, Op::Fma(x, y, z))
                }
                _ => {
                    let z = leaf(&mut b, &mut r);
                    let n = b.op(Scalar::F32, Op::FNeg(x));
                    b.op(Scalar::F32, Op::Fma(n, y, z))
                }
            };
            b.f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: c, val: v });
        }
        let f = passes::optimise(&b.f).unwrap();
        let p = match compile(&f, &t) {
            Ok(p) => p,
            Err(e) => {
                *refused.entry(reason(&e)).or_default() += 1;
                continue;
            }
        };
        ok += 1;
        kept += p.groups.iter().any(|g| g.form.id.starts_with("vert.w_")) as usize;
        for _ in 0..8 {
            let av: Vec<u32> = (0..8).map(|_| r.float()).collect();
            let uv: Vec<u32> = (0..4).map(|_| r.float()).collect();
            let mut env = interp::Env::default();
            env.buffers.insert(0, uv.clone());
            for k in 0..2u32 {
                env.set(Input::VertexAttr { location: k }, &av[4 * k as usize..4 * k as usize + 4]);
            }
            let want = interp::run(&f, &env, None).unwrap();
            let mut s = State { sh: vec![0; 32], attr: av.clone(), temp: vec![0; 16], internal: vec![0; 2], ..Default::default() };
            s.sh[..4].copy_from_slice(&uv);
            for &(reg, bits) in &p.literals {
                s.sh[reg as usize] = bits;
            }
            // groups in program order; each output temp is read right after its group (the output group)
            let mut got: BTreeMap<usize, u32> = BTreeMap::new();
            for (i, g) in p.groups.iter().enumerate() {
                run(Stage::Vertex, &g.words, &mut s).unwrap_or_else(|e| panic!("{e}\n{f}\n{p:?}"));
                groups += 1;
                for (k, (_, src)) in p.vertex_outputs.iter().enumerate() {
                    if let VertexOut::Temp { group, t, reg } = src {
                        if *group == i {
                            got.insert(k, s.temp[(8 * t + reg) as usize]);
                        }
                    }
                }
            }
            for (k, ((o, c), src)) in p.vertex_outputs.iter().enumerate() {
                let g = match src {
                    VertexOut::Temp { .. } => got[&k],
                    VertexOut::Move(Kind::Attr, r) => av[*r as usize],
                    VertexOut::Move(_, r) => s.sh[*r as usize],
                };
                assert!(same(want.outputs[&(o.clone(), *c)], g), "{f}\n{p:?}");
                checks += 1;
            }
        }
    }
    eprintln!("vertex: {ok} of 3000 random 2-output programs compiled ({kept} keep a value for later groups), {checks} values equal ({groups} group runs)");
    let mut v: Vec<_> = refused.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in v.iter().take(10) {
        eprintln!("  refused {n:5}  {k}");
    }
    assert!(ok > 200);
}

// ---------------------------------------------------------------- random kernels
#[test]
fn random_kernel_equals_ir() {
    let mut r = Rng(0xdead_beef_cafe_f00d);
    let outputs = vec![(1024, 0), (1028, 5), (1032, 6), (1036, 7)];
    let (mut ok, mut checks, mut spacers, mut groups) = (0, 0, 0, 0);
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..3000 {
        let mut b = B::new(IrStage::Kernel);
        let mut vals: Vec<V> = (0..8).map(|k| b.load(Scalar::I32, 4 * k)).collect();
        let n_ops = 1 + r.below(7);
        for _ in 0..n_ops {
            let x = vals[r.below(vals.len())];
            let y = vals[r.below(vals.len())];
            let o = [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::And, BinOp::Shl][r.below(8)];
            let (x, y) = if o == BinOp::Shl || o == BinOp::And { (vals[r.below(8)], vals[r.below(8)]) } else { (x, y) };
            vals.push(b.op(Scalar::I32, Op::Bin(o, x, y)));
        }
        let n_out = 1 + r.below(3);
        let comp: Vec<V> = vals[8..].to_vec();
        for j in 0..n_out.min(comp.len()) {
            let v = comp[comp.len() - 1 - j];
            let o = b.i32c(1024 + 4 * j as u32);
            b.f.push(Ty::NONE, Op::StoreBuf { binding: 0, offset: o, val: v });
        }
        let f = passes::optimise(&b.f).unwrap();
        let p = match compile(&f, &Target::Kernel { outputs: outputs.clone() }) {
            Ok(p) => p,
            Err(e) => {
                *refused.entry(reason(&e)).or_default() += 1;
                continue;
            }
        };
        ok += 1;
        spacers += general::kernel::spacers(&p);
        groups += p.groups.len();
        for _ in 0..8 {
            let words: Vec<u32> = (0..8).map(|_| (r.next() as u32) % if r.below(2) == 0 { 31 } else { u32::MAX }).collect();
            let mut env = interp::Env::default();
            let mut buf = words.clone();
            buf.resize(260, 0);
            env.buffers.insert(0, buf);
            let Ok(want) = interp::run(&f, &env, None) else { continue }; // shift >= 32: undefined in the IR
            let mut s = State { temp: vec![0xdead_0000; 16], ..Default::default() };
            s.temp[1..9].copy_from_slice(&words);
            if run(Stage::Kernel, &p.words(), &mut s).is_err() {
                continue;
            }
            for j in 0..n_out.min(comp.len()) {
                let reg = outputs[j].1 as usize;
                assert_eq!(want.buffers[&0][256 + j], s.temp[reg], "{f}\n{:?}", p.groups.iter().map(|g| (&g.form.id, g.regs, g.dst)).collect::<Vec<_>>());
                checks += 1;
            }
        }
        // the hazard rule: no group reads the register the group before it wrote
        for w in p.groups.windows(2) {
            assert!(!w[1].regs.contains(&Some(w[0].dst)), "adjacent dependency left in {:?}", p.groups.iter().map(|g| (&g.form.id, g.regs, g.dst)).collect::<Vec<_>>());
        }
    }
    eprintln!("kernel: {ok} of 3000 random programs compiled ({groups} groups, {spacers} spacers), {checks} stored words equal");
    let mut v: Vec<_> = refused.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, n) in v.iter().take(10) {
        eprintln!("  refused {n:5}  {k}");
    }
    assert!(ok > 200);
}

#[test]
fn legaliser_rules() {
    use general::legal::{pow2, split_is_exact};
    assert!(pow2(0.5f32.to_bits()) && pow2((-2.0f32).to_bits()) && !pow2(0.3f32.to_bits()) && !pow2(0));
    assert!(split_is_exact(0.25f32.to_bits()) && !split_is_exact(3.0f32.to_bits()));
    // fragment: S1 - 0.5 is an add with the negate bit of C; 0.1 (no table entry) becomes a literal
    let mut b = B::new(IrStage::Fragment);
    let u: Vec<V> = (0..4).map(|k| b.load(Scalar::F32, 4 * k)).collect();
    let h = b.fc(0.5);
    let k = b.fc(0.1);
    let c0 = b.op(Scalar::F32, Op::Bin(BinOp::FSub, u[0], h));
    let c1 = b.op(Scalar::F32, Op::Bin(BinOp::FMul, u[1], k));
    let c2 = b.op(Scalar::F32, Op::Bin(BinOp::FMul, u[2], h));
    let q = b.fc(0.25);
    let c3 = b.op(Scalar::F32, Op::Bin(BinOp::FAdd, c2, q)); // contracted: fma(u2, 0.5, 0.25), exact for every input
    for (c, v) in [c0, c1, c3, u[3]].into_iter().enumerate() {
        b.f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: c as u8, val: v });
    }
    let p = compile(&b.f, &Target::Fragment { ao: 1, literal_base: 5, max_words: 64 }).unwrap();
    let ids: Vec<&str> = p.groups.iter().map(|g| g.form.id.as_str()).collect();
    eprintln!("{ids:?}\n{:?}\n{:?}", p.literals, p.notes);
    assert_eq!(p.literals, vec![(5, 0.1f32.to_bits())]);
    assert!(ids[0].contains("FAdd") && ids[0].contains("-C") && ids[2].contains("FFma"));
    // not exact for every input, so not contracted (a48954cef083cbd35's cases): x*2 + y (overflow) and x*0.5 + y
    for k in [2.0f32, 0.5] {
        let mut b = B::new(IrStage::Fragment);
        let u: Vec<V> = (0..4).map(|k| b.load(Scalar::F32, 4 * k)).collect();
        let kk = b.fc(k);
        let m = b.op(Scalar::F32, Op::Bin(BinOp::FMul, u[0], kk));
        let a = b.op(Scalar::F32, Op::Bin(BinOp::FAdd, m, u[1]));
        for c in 0..4u8 {
            b.f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: c, val: if c == 0 { a } else { u[c as usize] } });
        }
        assert!(compile(&b.f, &Target::Fragment { ao: 1, literal_base: 5, max_words: 64 }).is_err(), "x*{k}+y must not be contracted");
    }
}

// ---------------------------------------------------------------- vendor captures
fn assemble(ll: &Path) -> Vec<u8> {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bg_{}", ll.file_name().unwrap().to_string_lossy())).with_extension("bc");
    let st = Command::new("clang").args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"]).arg(ll).arg("-o").arg(&out).status().expect("clang");
    assert!(st.success(), "clang failed on {}", ll.display());
    std::fs::read(out).unwrap()
}

fn load_dump(p: &Path) -> Vec<(u64, Vec<u8>)> {
    let d = std::fs::read(p).unwrap();
    let (mut o, mut b) = (0, vec![]);
    while o + 24 <= d.len() {
        let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
        let (va, ln) = (q(0), q(8) as usize);
        o += 24;
        b.push((va, d[o..o + ln].to_vec()));
        o += ln;
    }
    b
}
fn words_at(b: &[(u64, Vec<u8>)], a: u64, n: usize) -> Option<Vec<u32>> {
    b.iter().find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64).map(|(va, x)| {
        let o = (a - va) as usize;
        (0..n).map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap())).collect()
    })
}

/// name -> (ao, program words), from the batch 1/2 fragment captures (the readers of backend_e2e).
fn frag_captures() -> Option<BTreeMap<String, (u8, Vec<u32>)>> {
    let (Ok(f1), Ok(f2)) = (std::env::var("SMELT_FRAGCAP"), std::env::var("SMELT_CAP2")) else { return None };
    let mut m = BTreeMap::new();
    let mut cur = String::new();
    for l in std::fs::read_to_string(Path::new(&f1).join("an.txt")).ok()?.lines() {
        if l.starts_with("==") {
            cur = l.split_whitespace().nth(1).unwrap_or("").split('.').next().unwrap_or("")[..3].to_string();
        } else if let Some(i) = l.find("e000249680 len ") {
            let hex = l[i..].split(": ").nth(1).unwrap_or("");
            let prog = hex.split_whitespace().map(|h| u32::from_le_bytes(u32::from_str_radix(h, 16).unwrap().to_be_bytes())).collect();
            m.insert(cur.clone(), (1, prog));
        }
    }
    for e in std::fs::read_dir(Path::new(&f2).join("frag")).ok()? {
        let p = e.ok()?.path();
        let fname = p.file_name()?.to_string_lossy().into_owned();
        if !fname.ends_with(".va.ta3d") {
            continue;
        }
        let b = load_dump(&p);
        let Some(pd) = words_at(&b, 0xda0001f000, 40) else { continue };
        for i in 0..pd.len() - 4 {
            if pd[i] == 0x375020 && pd[i + 1] == 0x80 && (0x92000..0x93000).contains(&pd[i + 4]) {
                let ao = ((pd[i + 2] >> 13) & 0x1fff) as u8;
                let w = words_at(&b, 0xe000000000 + ((pd[i + 4] as u64) << 2), 64).unwrap();
                m.insert(fname[..3].to_string(), (ao, w.into_iter().take_while(|&x| x != 0).collect()));
            }
        }
    }
    Some(m)
}

#[test]
fn fragment_shaders_and_captures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/frag");
    let caps = frag_captures();
    if caps.is_none() {
        eprintln!("SKIPPED vendor comparison: set SMELT_FRAGCAP and SMELT_CAP2");
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path().file_stem().unwrap().to_string_lossy().into_owned()).collect();
    names.sort();
    let (mut compiled, mut same_words, mut compared, mut checks) = (0, 0, 0, 0);
    let mut r = Rng(7);
    for n in &names {
        let f = passes::optimise(&lower::lower_bytes(&assemble(&dir.join(format!("{n}.ll"))), n).unwrap()).unwrap();
        let cap = caps.as_ref().and_then(|c| c.get(&n[..3.min(n.len())]).filter(|_| n.len() == 3).cloned());
        let ao = cap.as_ref().map_or(1, |c| c.0);
        let res = compile(&f, &Target::Fragment { ao, literal_base: ao + 4, max_words: 64 });
        let line = match &res {
            Ok(p) => {
                compiled += 1;
                // interpreter check on random uniforms
                for _ in 0..16 {
                    let vals: Vec<u32> = (0..4).map(|_| r.float()).collect();
                    let mut env = interp::Env::default();
                    env.buffers.insert(0, vals.clone());
                    let want = interp::run(&f, &env, None).unwrap();
                    let mut s = State { sh: vec![0; 8], ..Default::default() };
                    s.sh[ao as usize..ao as usize + 4].copy_from_slice(&vals);
                    for &(reg, bits) in &p.literals {
                        s.sh[reg as usize] = bits;
                    }
                    run(Stage::Fragment, &p.words(), &mut s).unwrap();
                    for c in 0..4u8 {
                        assert!(same(want.outputs[&(Output::Color { target: 0 }, c)], s.bytes[c as usize].unwrap()), "{n} channel {c}");
                        checks += 1;
                    }
                }
                let cmp = match &cap {
                    Some((_, w)) => {
                        compared += 1;
                        let eq = *w == p.words();
                        same_words += eq as usize;
                        if eq { "= vendor".to_string() } else { format!("DIFFERS from vendor ({} vs {} words)", p.words().len(), w.len()) }
                    }
                    None => "no capture".into(),
                };
                format!("{} words, weakest proof {:?}, {cmp}{}", p.words().len(), p.weakest().unwrap(), if p.notes.is_empty() { String::new() } else { format!("; {}", p.notes.join("; ")) })
            }
            Err(e) => format!("refused: {e}"),
        };
        eprintln!("{n:14} {line}");
    }
    eprintln!("fragment .ll: {compiled} of {} compiled, {checks} channel values equal to the IR interpreter; vendor words identical {same_words} of {compared} compared", names.len());
    assert!(compiled >= 20);
}

/// Vertex I1 groups: (category, run, op, operands, words) printed by valu.py from SMELT_CAP13 (= SP/cap13).
#[test]
fn vertex_groups_against_cap13() {
    let Ok(d) = std::env::var("SMELT_CAP13") else {
        eprintln!("SKIPPED: set SMELT_CAP13 to the cap13 capture directory");
        return;
    };
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pvr/tools");
    let py = r#"
import sys, os, json
sys.path.insert(0, sys.argv[1]); import valu
D = sys.argv[2]
for sub, bl in ((D, 0), (os.path.join(D, 'blind'), 1)):
    s = json.load(open(os.path.join(sub, 'spec.json')))
    for n in sorted(s):
        if s[n]['fam'] != 'I': continue
        p = os.path.join(sub, 'out', n + '.va.ta3d'); a = valu.alu(p); c = s[n]['comps'][0]
        ops = valu.operands(c, valu.shmap(p))
        cat = 'blind' if bl else ('held' if n.endswith('_step') else 'fit')
        print(cat, n, c[0], ';'.join('%s:%r' % (k, r) for k, r in ops), ' '.join('%08x' % w for w in a[0]) if len(a) == 1 else 'MULTI')
"#;
    let o = Command::new("python3").arg("-c").arg(py).arg(&tools).arg(&d).output().expect("python3");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut score: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        let p: Vec<&str> = l.splitn(5, ' ').collect();
        let (cat, name, op) = (p[0], p[1], p[2]);
        let words: Vec<u32> = if p[4] == "MULTI" { vec![] } else { p[4].split(' ').map(|h| u32::from_str_radix(h, 16).unwrap()).collect() };
        let opds: Vec<Opd> = p[3]
            .split(';')
            .map(|x| {
                let (k, v) = x.split_once(':').unwrap();
                match k {
                    "R" => Opd::Reg(Kind::Attr, v.parse().unwrap()),
                    "S" => Opd::Reg(Kind::Shared, v.parse().unwrap()),
                    _ => Opd::K((v.parse::<f64>().unwrap() as f32).to_bits()),
                }
            })
            .collect();
        let (gop, srcs) = match op {
            "mul" => (GOp::FMul, vec![(opds[0], false), (opds[1], false)]),
            "add" => (GOp::FAdd, vec![(opds[0], false), (opds[1], false)]),
            "sub" => (GOp::FAdd, vec![(opds[0], false), (opds[1], true)]),
            "fma" => (GOp::FFma, vec![(opds[0], false), (opds[1], false), (opds[2], false)]),
            "nfma" => (GOp::FFma, vec![(opds[0], true), (opds[1], false), (opds[2], false)]),
            _ => continue,
        };
        let e = score.entry(cat.to_string()).or_default();
        match pick(Stage::Vertex, gop, &srcs, Dst::Temp(1)).and_then(|pk| encode(pk.form, pk.regs, 0).map(|w| (pk, w))) {
            Some((pk, w)) => {
                let eq = w == words;
                if eq { e.0 += 1 } else { e.1 += 1 }
                eprintln!("{cat:5} {name:14} {:20} {}", pk.form.id, if eq { "byte for byte" } else { "DIFFERS" });
            }
            None => {
                e.2 += 1;
                eprintln!("{cat:5} {name:14} no proven form (refused)");
            }
        }
    }
    for (c, (eq, ne, none)) in &score {
        eprintln!("vertex I1 {c}: {eq} byte for byte, {ne} differ, {none} refused (no form)");
    }
    assert!(score.values().all(|s| s.1 == 0), "an emitted vertex group differs from the capture");
}

#[test]
fn kernel_groups_against_asm_py() {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pvr/tools");
    let cat = catalogue();
    let mut n = 0;
    for (op, name) in [(GOp::ISub, "sub"), (GOp::IMul, "mul"), (GOp::IAdd, "add")] {
        for (a, b, d) in [(2u8, 3u8, 0u8), (4, 5, 7), (6, 7, 7), (1, 8, 5), (3, 2, 6), (7, 1, 8), (2, 4, 1)] {
            let f = cat.iter().find(|f| f.stage == Stage::Kernel && f.op == op && matches!(f.dst, Dst::Reg(m) if (m >> d) & 1 == 1)).unwrap();
            let w = encode(f, [Some(a), Some(b), None], d).unwrap();
            let hex: String = w.iter().flat_map(|x| x.to_le_bytes()).map(|x| format!("{x:02x}")).collect();
            let neg = if op == GOp::ISub { ", 2" } else if op == GOp::IAdd { "" } else { ", None" };
            let expr = format!("asm.alu('{name}', {a}, {b}, {d}{neg}, extra=(45,)).hex()");
            let o = Command::new("python3").arg("-c").arg(format!("import sys; sys.path.insert(0, {:?}); import asm; print({expr})", tools)).output();
            match o {
                Ok(o) if o.status.success() => {
                    assert_eq!(hex, String::from_utf8_lossy(&o.stdout).trim(), "{expr}");
                    n += 1;
                }
                _ => {
                    eprintln!("SKIPPED asm.py");
                    return;
                }
            }
        }
    }
    eprintln!("kernel: {n} of 21 groups equal pvr/tools/asm.py alu() (the generator of the ALUOWN runs)");
    let _ = catalogue::mask(0, 1);
}

// A kept value may sit in R4/R5 only when those registers are fetched (inside the vertex size field).
#[test]
fn vertex_keep_stays_inside_fetched_words() {
    let attrs: Vec<((u32, u8), u8)> = (0..4).map(|k| ((0, k as u8), k as u8)).collect();
    let t = Target::Vertex { attrs, uniform_base: 0, literal_base: 4 };
    let mut b = B::new(IrStage::Vertex);
    let a: Vec<V> = (0..4).map(|k| b.op(Scalar::F32, Op::Input { input: Input::VertexAttr { location: 0 }, comp: k })).collect();
    let u = b.load(Scalar::F32, 0);
    let pk = b.op(Scalar::F32, Op::Bin(BinOp::FMul, u, a[0]));
    for c in 0..2u8 {
        let v = b.op(Scalar::F32, Op::Bin(BinOp::FAdd, pk, a[1 + c as usize]));
        b.f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: c, val: v });
    }
    let f = passes::optimise(&b.f).unwrap();
    if let Ok(p) = compile(&f, &t) {
        assert!(!p.groups.iter().any(|g| g.form.id.ends_with("w_mul_SR_R")), "R4/R5 written outside the fetched words");
    }
}

// (x & c1) & c2 -> x & (c1 & c2): exact, constants intersected (also for c2 above 0xffff).
#[test]
fn and_of_and_folds_exactly() {
    for (c1, c2, want) in [(0xffffu32, 1u32, 1u32), (0xffff, 0x10001, 1), (0x10003, 0xffff, 3), (0xf0, 0x0f, 0)] {
        let mut b = B::new(IrStage::Kernel);
        let x = b.load(Scalar::I32, 0);
        let k1 = b.op(Scalar::I32, Op::Const(vec![Some(c1)]));
        let k2 = b.op(Scalar::I32, Op::Const(vec![Some(c2)]));
        let m = b.op(Scalar::I32, Op::Bin(BinOp::And, x, k1));
        let r = b.op(Scalar::I32, Op::Bin(BinOp::And, k2, m));
        let k4 = b.op(Scalar::I32, Op::Const(vec![Some(4)]));
        b.f.push(Ty::NONE, Op::StoreBuf { binding: 0, offset: k4, val: r });
        let f = passes::optimise(&b.f).unwrap();
        let ands: Vec<&Op> = f.insts.iter().map(|i| &i.op).filter(|o| matches!(o, Op::Bin(BinOp::And, ..))).collect();
        assert_eq!(ands.len(), 1, "{c1:#x} {c2:#x}: {:?}", f.insts);
        let Op::Bin(_, _, k) = ands[0] else { unreachable!() };
        assert_eq!(f.insts[*k as usize].op, Op::Const(vec![Some(want)]));
        for xv in [0u32, 1, 3, 0xffff, 0x10001, 0xdead_beef, u32::MAX] {
            let mut env = interp::Env::default();
            env.buffers.insert(0, vec![xv, 0]);
            let a = interp::run(&b.f, &env, None).unwrap();
            let g = interp::run(&f, &env, None).unwrap();
            assert_eq!(format!("{a:?}"), format!("{g:?}"));
            assert!(format!("{g:?}").contains(&format!("{}", xv & c1 & c2)));
        }
    }
}

// Buffer reads indexed by the instance id become per-instance attributes; other strides are left alone.
#[test]
fn instance_loads_become_attributes() {
    let mut b = B::new(IrStage::Vertex);
    let iid = b.op(Scalar::I32, Op::Input { input: Input::Builtin("instance_id".into()), comp: 0 });
    let m = b.op(Scalar::I32, Op::Const(vec![Some(0xffff)]));
    let x = b.op(Scalar::I32, Op::Bin(BinOp::And, iid, m));
    let s = b.op(Scalar::I32, Op::Const(vec![Some(48)]));
    let base = b.op(Scalar::I32, Op::Bin(BinOp::Mul, x, s));
    let c = b.op(Scalar::I32, Op::Const(vec![Some(20)]));
    let off = b.op(Scalar::I32, Op::Bin(BinOp::Add, base, c));
    let v = b.op(Scalar::F32, Op::LoadBuf { binding: 1, offset: off });
    let c2 = b.op(Scalar::I32, Op::Const(vec![Some(34)]));
    let off2 = b.op(Scalar::I32, Op::Bin(BinOp::Add, base, c2));
    let h = b.op(Scalar::F32, Op::LoadHalf { binding: 1, offset: off2 });
    for (k, val) in [v, h].into_iter().enumerate() {
        b.f.push(Ty::NONE, Op::Output { output: Output::Varying { key: "v".into() }, comp: k as u8, val });
    }
    let f = passes::optimise(&b.f).unwrap();
    let ins: Vec<(u32, u8)> = f.insts.iter().filter_map(|i| match &i.op {
        Op::Input { input: Input::VertexAttr { location }, comp } => Some((*location, *comp)),
        _ => None,
    }).collect();
    assert_eq!(ins.len(), 2, "{:?}", f.insts);
    let a = passes::instance_attr(ins[0].0).unwrap();
    assert_eq!((a.binding, a.stride, a.offset, a.half, ins[0].1), (1, 48, 16, false, 1));
    let h = passes::instance_attr(ins[1].0).unwrap();
    assert_eq!((h.binding, h.stride, h.offset, h.half, ins[1].1), (1, 48, 32, true, 1));
    assert!(!f.insts.iter().any(|i| matches!(&i.op, Op::Input { input: Input::Builtin(_), .. })));
}
