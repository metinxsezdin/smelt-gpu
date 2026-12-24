//! iOS's dither (`fixed_frag_lph_cph` with a noise texture): 8 % of its fragment binds. The program is the vendor's for a shader of ours that says the same
//! (`pvr/tools/learn/gen10f.py --twins4`, step `xr`), whole: in four pictures 0 of 4,096 pixels off the live programs' arithmetic, and its tail is the live one's as a graph of values
//! (`sums.py`). It is given for one function alone: iOS's, node by node ([`template`]); anything else is None.
//!
//! c = texel, z = half(noise at pixel / 32 - 0.5), a = sat(c.a + (0 < c.a < 1 ? z.a q : 0)), limit = (a colour of c lies above c.a ? infinity : a) y, out = (min(z q c.a + c, limit) h, a).
//! The live programs round less than the function says, and so does this one: `uiown` takes it only where the vendor's program was read and rounds the same.

use crate::ir::{BinOp, CastOp, Cmp, Func, Input, Op, Output, Scalar, Soft, Stage, Ty, V};
use crate::isel::{BlockWord, ColourState};
use crate::varying::{packed_issues, PixelProgram, Shade, State};
use crate::Error;

/// The first register of the block: the clamp's limits if there are any, then q, y and h.
pub const BLOCK_REG: u32 = 11;
/// Words of the block without and with a clamp.
pub const BLOCK_LEN: [usize; 2] = [17, 21];

/// The program, and what it samples as (texture, sampler) entry parameters: the texel's pair in registers 0 and 1, the noise's in 2 and 3.
#[derive(Clone, Debug, PartialEq)]
pub struct Dither {
    pub pixel: PixelProgram,
    pub pairs: [(u32, u32); 2],
}

/// What the template leaves open.
#[derive(Clone, Default)]
struct Found {
    key: Option<String>,
    pairs: [Option<(u32, u32)>; 2],
    /// Bias, q, y, h, then the clamp's limits.
    data: [Option<BlockWord>; 8],
}

const BIAS: u32 = 0;
const Q: u32 = 1;
const Y: u32 = 2;
const STRENGTH: u32 = 3;
const LIMITS: u32 = 4;

/// iOS's function as our lowering gives it. A sample's texture is 0 for the texel and 1 for the noise, a load's binding its place in [`Found::data`]; `clamped` has the coordinate held to four limits.
fn template(clamped: bool) -> Func {
    let (f, i, b) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32), Ty::scalar(Scalar::Bool));
    let mut t = Func { name: "dither".into(), stage: Stage::Fragment, insts: vec![] };
    let zero_at = t.push(i, Op::Const(vec![Some(0)]));
    let k = |t: &mut Func, x: f32| t.push(f, Op::Const(vec![Some(x.to_bits())]));
    let half = |t: &mut Func, v: V| t.push(f, Op::Soft(Soft::RoundHalf, vec![v]));
    let bin = |t: &mut Func, o: BinOp, x: V, y: V| t.push(f, Op::Bin(o, x, y));
    let load = |t: &mut Func, n: u32| t.push(f, if n == BIAS || n >= LIMITS { Op::LoadBuf { binding: n, offset: zero_at } } else { Op::LoadHalf { binding: n, offset: zero_at } });
    let mut uv = [0, 1].map(|c| t.push(f, Op::Input { input: Input::Varying { key: String::new(), flat: false, persp: false }, comp: c }));
    if clamped {
        let l = [0, 1, 2, 3].map(|n| load(&mut t, LIMITS + n));
        for c in 0..2 {
            let low = bin(&mut t, BinOp::FMax, uv[c], l[c]);
            uv[c] = bin(&mut t, BinOp::FMin, low, l[c + 2]);
        }
    }
    let bias = load(&mut t, BIAS);
    let s = [0, 1, 2, 3].map(|c| {
        let x = t.push(f, Op::Sample { texture: 0, sampler: 0, coord: uv, lod: None, bias: Some(bias), offset: None, comp: c });
        half(&mut t, x)
    });
    let at = [0, 1].map(|c| {
        let p = t.push(f, Op::Input { input: Input::Builtin("position".into()), comp: c });
        let n = t.push(i, Op::Cast(CastOp::FToUI, p));
        let x = t.push(f, Op::Cast(CastOp::UIToF, n));
        let size = k(&mut t, 32.0);
        bin(&mut t, BinOp::FDiv, x, size)
    });
    let (zero, one, inf) = (k(&mut t, 0.0), k(&mut t, 1.0), k(&mut t, f32::INFINITY));
    let (q, y, h) = (load(&mut t, Q), load(&mut t, Y), load(&mut t, STRENGTH));
    // half(half(half(noise) - 0.5) q)
    let zq = [0, 1, 2, 3].map(|c| {
        let x = t.push(f, Op::Sample { texture: 1, sampler: 1, coord: at, lod: None, bias: Some(zero), offset: None, comp: c });
        let x = half(&mut t, x);
        let m = k(&mut t, -0.5);
        let z = bin(&mut t, BinOp::FAdd, x, m);
        let z = half(&mut t, z);
        let z = bin(&mut t, BinOp::FMul, z, q);
        half(&mut t, z)
    });
    let c = [0, 1, 2].map(|n| {
        let x = bin(&mut t, BinOp::FMul, zq[n], s[3]);
        let x = half(&mut t, x);
        let x = bin(&mut t, BinOp::FAdd, x, s[n]);
        half(&mut t, x)
    });
    let is = |lt: bool, gt: bool| Cmp::F { lt, eq: false, gt, unordered: false };
    let above = t.push(b, Op::Cmp(is(false, true), s[3], zero));
    let below = t.push(b, Op::Cmp(is(true, false), s[3], one));
    let no = t.push(b, Op::Const(vec![Some(0)]));
    let inside = t.push(b, Op::Select(above, below, no));
    let more = t.push(f, Op::Select(inside, zq[3], zero));
    let a = bin(&mut t, BinOp::FAdd, more, s[3]);
    let held = |t: &mut Func, v: V| {
        let x = bin(t, BinOp::FMax, v, zero);
        bin(t, BinOp::FMin, x, one)
    };
    let rounded = half(&mut t, a);
    let limit = held(&mut t, rounded);
    let over = [0, 1, 2].map(|n| {
        let x = t.push(f, Op::FAbs(s[n]));
        t.push(b, Op::Cmp(is(false, true), x, s[3]))
    });
    let any = t.push(b, Op::Bin(BinOp::Or, over[0], over[1]));
    let any = t.push(b, Op::Bin(BinOp::Or, any, over[2]));
    let limit = t.push(f, Op::Select(any, inf, limit));
    let limit = bin(&mut t, BinOp::FMul, limit, y);
    let limit = half(&mut t, limit);
    for n in 0..3 {
        let x = bin(&mut t, BinOp::FMin, c[n], limit);
        let val = bin(&mut t, BinOp::FMul, h, x);
        t.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: n as u8, val });
    }
    let val = held(&mut t, a);
    t.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: 3, val });
    t
}

/// Whether value `v` of `f` is value `w` of the template, everything it reads included. Nothing commutes: our lowering gives iOS's function in one order.
fn is(f: &Func, v: V, t: &Func, w: V, found: &mut Found, done: &mut std::collections::BTreeSet<(V, V)>) -> bool {
    if done.contains(&(v, w)) {
        return true;
    }
    let (Some(x), Some(y)) = (f.insts.get(v as usize), t.insts.get(w as usize)) else { return false };
    if x.ty != y.ty {
        return false;
    }
    fn put<T: PartialEq + Clone>(at: &mut Option<T>, x: T) -> bool {
        *at.get_or_insert(x.clone()) == x
    }
    let at = |v: V| match &f.insts[v as usize].op {
        Op::Const(c) if c.len() == 1 => c[0],
        _ => None,
    };
    let same = match (&x.op, &y.op) {
        (Op::Input { input: Input::Varying { key, flat, persp }, comp }, Op::Input { input: Input::Varying { flat: g, persp: q, .. }, comp: d }) => {
            (flat, persp, comp) == (g, q, d) && put(&mut found.key, key.clone())
        }
        (Op::LoadBuf { binding, offset }, Op::LoadBuf { binding: n, .. }) => at(*offset).is_some_and(|byte| put(&mut found.data[*n as usize], BlockWord::F32 { binding: *binding, byte })),
        (Op::LoadHalf { binding, offset }, Op::LoadHalf { binding: n, .. }) => at(*offset).is_some_and(|byte| put(&mut found.data[*n as usize], BlockWord::HalfToF32 { binding: *binding, byte })),
        (Op::Sample { texture, sampler, coord, lod: None, bias: Some(b), offset: None, comp }, Op::Sample { texture: n, coord: c, bias: Some(d), comp: e, .. }) => {
            comp == e && put(&mut found.pairs[*n as usize], (*texture, *sampler)) && [(coord[0], c[0]), (coord[1], c[1]), (*b, *d)].iter().all(|&(v, w)| is(f, v, t, w, found, done))
        }
        (p, q) => {
            // The same operation, its operands apart, on the same values.
            let (mut p0, mut q0) = (p.clone(), q.clone());
            p0.map_operands(|_| 0);
            q0.map_operands(|_| 0);
            let (a, b) = (p.operands(), q.operands());
            p0 == q0 && a.len() == b.len() && a.iter().zip(&b).all(|(&v, &w)| is(f, v, t, w, found, done))
        }
    };
    if same {
        done.insert((v, w));
    }
    same
}

/// The program of iOS's dither, if `f`, an optimised scalar fragment function, is that; None: another function.
pub fn select(f: &Func, c: &ColourState) -> Option<Result<Dither, Error>> {
    let outs = |f: &Func| {
        let mut o = [None; 4];
        for i in &f.insts {
            match &i.op {
                Op::Output { output: Output::Color { target: 0 }, comp, val } => *o.get_mut(*comp as usize)? = Some(*val),
                op if op.has_effect() => return None,
                _ => {}
            }
        }
        Some([o[0]?, o[1]?, o[2]?, o[3]?])
    };
    let mine = outs(f)?;
    let (clamped, found) = [false, true].into_iter().find_map(|clamped| {
        let (t, mut found) = (template(clamped), Found::default());
        let (theirs, mut done) = (outs(&t)?, Default::default());
        mine.iter().zip(&theirs).all(|(&v, &w)| is(f, v, &t, w, &mut found, &mut done)).then_some((clamped, found))
    })?;
    let unsup = |s: &str| Some(Err(Error::Unsupported(format!("half-rounding: the dither {s}"))));
    let blend = match c.check() {
        Ok(b) => b,
        Err(e) => return Some(Err(e)),
    };
    if c.format != "BGRA8Unorm" || c.tile_word != 2 {
        return unsup("was captured on BGRA8 at tile word 2 only");
    }
    let get = crate::captured::get;
    let words = match (clamped, blend) {
        (false, true) => get("dither-blended"),
        (false, false) => get("dither"),
        (true, true) => get("dither-clamped-blended"),
        (true, false) => return unsup("with a clamp was captured with blending only"),
    };
    let words = match words {
        Ok(w) => w,
        Err(e) => return Some(Err(e)),
    };
    let pairs = [found.pairs[0]?, found.pairs[1]?];
    if pairs[0].0 == pairs[1].0 {
        return unsup("samples its noise from the picture's texture");
    }
    let d = found.data;
    let bits = |x: f32| BlockWord::Bits(x.to_bits());
    let mut block = vec![];
    if clamped {
        block.extend([d[4]?, d[5]?, d[6]?, d[7]?]);
    }
    // The word before the bias is the flag of the XR formats' decoding: 0, no texture of ours has one. Then the literals: the decoding's and the infinite limit.
    block.extend([d[Q as usize]?, d[Y as usize]?, d[STRENGTH as usize]?, bits(0.0), bits(1.0), bits(0.0), bits(0.0), d[BIAS as usize]?, bits(0.0), bits(0.0), bits(0.0)]);
    block.extend(LITERALS.map(BlockWord::Bits));
    let mut issues = packed_issues(&[(2, false)], Shade::Gouraud, 0);
    issues.last_mut()?.last = true;
    let pixel = PixelProgram { words, doutu_hi: 8, state: State { issues, st14_bit31: true }, uniform: None, block, block_reg: BLOCK_REG };
    Some(Ok(Dither { pixel, pairs }))
}

const LITERALS: [u32; 6] = [0x447f_c000, 0xc3c0_0000, 0, 0x7f80_0000, 0x441f_c000, 0x3b00_807f];
#[cfg(test)]
mod tests {
    use super::*;
    use crate::isel::Blend;

    /// The template with names of its own for what it leaves open, as a function of iOS's is.
    fn named(clamped: bool) -> Func {
        let mut f = template(clamped);
        for n in 0..f.insts.len() {
            let mut at = None;
            match &mut f.insts[n].op {
                Op::Input { input: Input::Varying { key, .. }, .. } => *key = "uv".into(),
                Op::Sample { texture, sampler, .. } => (*texture, *sampler) = if *texture == 0 { (23, 39) } else { (29, u32::MAX) },
                Op::LoadBuf { binding, .. } => (*binding, at) = if *binding == BIAS { (2, Some(0)) } else { (1, Some(192 + 4 * (*binding - LIMITS))) },
                Op::LoadHalf { binding, .. } => (*binding, at) = match *binding { Q => (5, Some(0)), Y => (1, Some(150)), _ => (1, Some(148)) },
                _ => {}
            }
            // Its offset: a constant of its own.
            if let Some(byte) = at {
                f.insts.push(crate::ir::Inst { ty: Ty::scalar(Scalar::I32), op: Op::Const(vec![Some(byte)]) });
                let c = (f.insts.len() - 1) as V;
                f.insts[n].op.map_operands(|_| c);
            }
        }
        f
    }

    fn state(blend: bool) -> ColourState<'static> {
        let over = Blend { src_rgb: 1, dst_rgb: 5, op_rgb: 0, src_a: 1, dst_a: 5, op_a: 0 };
        ColourState { format: "BGRA8Unorm", blend: blend.then_some(over), write_mask: 0xf, tile_word: 2 }
    }

    #[test]
    fn the_dither_alone_and_its_data() {
        if !crate::captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
        for clamped in [false, true] {
            let d = select(&named(clamped), &state(true)).unwrap().unwrap();
            assert_eq!(d.pairs, [(23, 39), (29, u32::MAX)]);
            let (b, from) = (&d.pixel.block, 4 * clamped as usize);
            assert_eq!((b.len(), d.pixel.block_reg), (BLOCK_LEN[clamped as usize], 11));
            let half = |binding, byte| BlockWord::HalfToF32 { binding, byte };
            assert_eq!(b[from..from + 3], [half(5, 0), half(1, 150), half(1, 148)]);
            assert_eq!((b[from + 6], b[from + 7]), (BlockWord::Bits(0), BlockWord::F32 { binding: 2, byte: 0 }));
            if clamped { assert_eq!(b[..4], [192, 196, 200, 204].map(|byte| BlockWord::F32 { binding: 1, byte })) }
        }
        assert!(select(&named(true), &state(false)).unwrap().is_err(), "not captured");
        assert!(select(&named(false), &ColourState { tile_word: 0, ..state(true) }).unwrap().is_err());
        assert!(select(&named(false), &ColourState { format: "RGBA8Unorm", ..state(true) }).unwrap().is_err());
        assert!(select(&named(false), &ColourState { write_mask: 7, ..state(true) }).unwrap().is_err());
    }

    /// Every value that is computed otherwise makes it another function.
    #[test]
    fn nothing_else_is_the_dither() {
        if !crate::captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
        let mut tried = 0;
        for clamped in [false, true] {
            let f = named(clamped);
            // What the outputs read.
            let mut live = vec![false; f.insts.len()];
            for (n, i) in f.insts.iter().enumerate() { live[n] = i.op.has_effect() }
            for _ in 0..f.insts.len() { for n in 0..f.insts.len() { if live[n] { for v in f.insts[n].op.operands() { live[v as usize] = true } } } }
            for n in (0..f.insts.len()).filter(|&n| live[n]) {
                let mut others = vec![];
                match &f.insts[n].op {
                    Op::Bin(o, a, b) => {
                        for p in [BinOp::FAdd, BinOp::FMul, BinOp::FMin, BinOp::FMax, BinOp::FSub, BinOp::And] { if p != *o { others.push(Op::Bin(p, *a, *b)) } }
                        others.extend([Op::Bin(*o, *a, *a), Op::Bin(*o, *b, *b)]);
                    }
                    Op::Soft(Soft::RoundHalf, a) => others.push(Op::Bin(BinOp::FMul, a[0], a[0])),
                    Op::Const(c) => others.push(Op::Const(vec![Some(c[0].unwrap() ^ 0x0040_0000)])),
                    Op::Select(c, a, b) => others.push(Op::Select(*c, *b, *a)),
                    Op::Cmp(_, a, b) => others.extend([Op::Cmp(Cmp::F { lt: true, eq: true, gt: false, unordered: false }, *a, *b), Op::Cmp(Cmp::F { lt: false, eq: false, gt: true, unordered: true }, *a, *b)]),
                    Op::FAbs(a) => others.push(Op::FNeg(*a)),
                    Op::Sample { texture, sampler, coord, bias, comp, .. } => {
                        let s = |texture, coord, lod, bias, offset, comp| Op::Sample { texture, sampler: *sampler, coord, lod, bias, offset, comp };
                        others.extend([s(*texture, *coord, None, *bias, None, (comp + 1) % 4), s(*texture, [coord[1], coord[0]], None, *bias, None, *comp), s(*texture, *coord, None, *bias, Some([1, 0]), *comp),
                            s(*texture, *coord, *bias, None, None, *comp), s(52 - *texture, *coord, None, *bias, None, *comp)]);
                    }
                    Op::LoadHalf { binding, offset } => others.push(Op::LoadBuf { binding: *binding, offset: *offset }),
                    Op::LoadBuf { binding, offset } => others.push(Op::LoadHalf { binding: *binding, offset: *offset }),
                    Op::Input { input, comp } => {
                        others.push(Op::Input { input: input.clone(), comp: 1 - comp });
                        if let Input::Varying { key, flat, persp } = input { others.push(Op::Input { input: Input::Varying { key: key.clone(), flat: *flat, persp: !persp }, comp: *comp }) }
                    }
                    Op::Cast(..) | Op::Output { .. } => {}
                    x => panic!("{x:?}"),
                }
                // A constant that is a load's place may be any: there it is data.
                let place = f.insts.iter().any(|i| matches!(&i.op, Op::LoadBuf { offset, .. } | Op::LoadHalf { offset, .. } if *offset as usize == n));
                for op in others {
                    if place && matches!(op, Op::Const(_)) { continue }
                    let mut g = f.clone();
                    g.insts[n].op = op;
                    assert_eq!(select(&g, &state(true)), None, "{n}: {:?} for {:?}", g.insts[n].op, f.insts[n].op);
                    tried += 1;
                }
            }
        }
        assert!(tried > 200, "{tried}");
        println!("{tried} other functions, none the dither");
    }

    /// The vendor's programs for our own shaders, whole, with their start and iterators (local only).
    #[test]
    fn the_words_are_the_captured_ones() {
        if !crate::captured::for_tests() { return println!("SKIP: no $PVRSP/captured") }
        let Ok(dir) = std::env::var("PVRSP") else { return };
        for (clamped, blend, name) in [(false, true, "xr_f_bl"), (false, false, "xr_f"), (true, true, "cl_xr_f_bl")] {
            let Ok(d) = std::fs::read(format!("{dir}/twins4/out/plain_dither_{name}_h0921_q1.va.ta3d")) else { println!("SKIP: no capture {name}"); continue };
            let words = |a: u64, n: usize| -> Vec<u32> {
                let (mut o, mut found) = (0, None);
                while o + 24 <= d.len() {
                    let q = |i: usize| u64::from_le_bytes(d[i..i + 8].try_into().unwrap());
                    let (va, len) = (q(o), q(o + 8));
                    if va <= a && a + 4 * n as u64 <= va + len { found = Some(o + 24 + (a - va) as usize) }
                    o += 24 + len as usize;
                }
                let at = found.unwrap_or_else(|| panic!("{a:#x} is not in {name}"));
                (0..n).map(|i| u32::from_le_bytes(d[at + 4 * i..][..4].try_into().unwrap())).collect()
            };
            let p = select(&named(clamped), &state(blend)).unwrap().unwrap().pixel;
            let e = words(0xed_0000_0d10, 4);
            let start = words(0xda_0000_0000 + ((e[0] as u64 & 0x7fff_ffff) << 4), 2);
            assert_eq!(words(0xe0_0000_0000 + ((start[0] as u64) << 2), p.words.len()), p.words, "{name}");
            let it = crate::varying::douti_block(&p.state.issues).unwrap();
            assert_eq!((start[1], words(0xda_0000_0000 + e[3] as u64, it.len())), (p.doutu_hi, it), "{name}");
            assert_eq!(words(0x80_0040_3000, 6), LITERALS, "{name}");
            println!("{name}: the captured program, {} words", p.words.len());
        }
    }
}
