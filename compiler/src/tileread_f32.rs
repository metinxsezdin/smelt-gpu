//! In-place read of an R32F colour 2, for exactly one iOS shader shape: `path_blit_frag_lph` (6,202 binds).
//!
//! Attachments c0 BGRA8, c1 RGBA16F, c2 R32F (tile layout c0 0, c2 1, c1 2-3: ATTACH-NOTES 8). The shader reads c2
//! `.x`, makes `s = saturate(abs(x))`, multiplies a half4 colour by `s` (`col`), and writes c0 = (col.rgb * uniform,
//! col.a), c1 = col, c2 = 0.0. Everything else is refused by name.
//!
//! Evidence: caprf rf1-rf4 (vendor programs, 4/4 passed on the phone; INTR-NOTES 12). Words come from decoded field
//! rules (the read word, isel::tile_read_word) or from single-group templates seen unchanged in the captures. The
//! ALU groups between the read and the writes are NOT decoded for this shape (the captures compute `1 - s` from a push
//! constant; the iOS shader multiplies a varying by `s` and by a buffer uniform), so `encode` refuses with the group
//! named instead of emitting it.

use crate::ir::{BinOp, Func, Input, Op, Output, V};
use crate::isel::tile_read_word;
use crate::varying::{put, A_BITS};
use crate::Error;

const C_BITS: [usize; 3] = [14, 21, 25];
const D_BITS: [usize; 3] = [4, 16, 24];

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

/// The one accepted format set, colour 0..2.
pub const FORMATS: [&str; 3] = ["BGRA8Unorm", "RGBA16Float", "R32Float"];
/// Tile word offset of the R32F colour 2 in that layout (ATTACH-NOTES 8: c0 0, c2 1, c1 2-3) [rule, measured].
pub const C2_OFFSET: u32 = 1;

/// Single-group templates, each seen unchanged in the caprf captures. Status per word:
/// - `84038e0f` [template, rf2/rf4 first group, not decoded];
/// - `800101dc` [template, every caprf program and FLOW-NOTES; not decoded];
/// - `80124c6a` c0 write, form `8002006a` (WRITE_WORDS) with open bit 11 clear [template, rf1/rf2/rf4];
/// - `8008c22a 805762ea` c1/c2 writes [template, rf1/rf2/rf4, same three outputs];
/// - `8000031c` end [const, ATTACH-NOTES 1].
pub const PRE0: u32 = 0x8403_8e0f;
pub const PRE1: u32 = 0x8001_01dc;
pub const C0_WRITE: u32 = 0x8012_4c6a;
pub const C12_WRITE: [u32; 2] = [0x8008_c22a, 0x8057_62ea];
pub const END: u32 = 0x8000_031c;

/// What the matched shader uses: the colour (four varying-like inputs) and the uniform scale.
#[derive(Clone, Debug, PartialEq)]
pub struct PathBlit {
    pub color: [V; 4],
    pub uniform: V,
}

fn op(f: &Func, v: V) -> &Op {
    &f.insts[v as usize].op
}

fn is_const(f: &Func, v: V, bits: u32) -> bool {
    matches!(op(f, v), Op::Const(c) if c.len() == 1 && c[0] == Some(bits))
}

/// `a * b` in either operand order, `pred(a)` holding on one side: the other side.
fn fmul_with(f: &Func, v: V, pred: impl Fn(V) -> bool) -> Option<V> {
    match op(f, v) {
        Op::Bin(BinOp::FMul, a, b) if pred(*a) => Some(*b),
        Op::Bin(BinOp::FMul, a, b) if pred(*b) => Some(*a),
        _ => None,
    }
}

/// `v` = saturate(abs(c2.x)): FMin(FMax(FAbs(x), 0), 1), x = ColorIn{2} comp 0.
fn is_sat_abs_c2x(f: &Func, v: V) -> bool {
    let Op::Bin(BinOp::FMin, m, hi) = op(f, v) else { return false };
    let Op::Bin(BinOp::FMax, a, lo) = op(f, *m) else { return false };
    let Op::FAbs(x) = op(f, *a) else { return false };
    is_const(f, *hi, 1f32.to_bits())
        && is_const(f, *lo, 0)
        && matches!(op(f, *x), Op::Input { input: Input::ColorIn { target: 2 }, comp: 0 })
}

/// Match the exact path_blit shape on scalar IR, or refuse by name.
pub fn match_path_blit(f: &Func, formats: &[&str]) -> Result<PathBlit, Error> {
    if formats != FORMATS {
        return Err(unsup(format!(
            "R32F c2 in-place read: format set {formats:?} is not the captured BGRA8 + RGBA16F + R32F"
        )));
    }
    if !f.is_scalar() {
        return Err(unsup("R32F c2 in-place read: IR not scalarised"));
    }
    let mut outs: [[Option<V>; 4]; 3] = Default::default();
    for i in &f.insts {
        match &i.op {
            Op::Input { input: Input::ColorIn { target }, comp } if (*target, *comp) != (2, 0) => {
                return Err(unsup(format!(
                    "R32F c2 in-place read: reads colour {target} component {comp}; only c2 .x is captured"
                )));
            }
            Op::Output { output: Output::Color { target }, comp, val } if *target < 3 && *comp < 4 => {
                outs[*target as usize][*comp as usize] = Some(*val);
            }
            Op::Output { output, comp, .. } => {
                return Err(unsup(format!("R32F c2 in-place read: output {output:?}.{comp} not in the shape")));
            }
            Op::StoreBuf { .. } | Op::Sample { .. } => {
                return Err(unsup("R32F c2 in-place read: buffer store or sample not in the shape"));
            }
            _ => {}
        }
    }
    let need = |t: usize, c: usize| {
        outs[t][c].ok_or_else(|| unsup(format!("R32F c2 in-place read: c{t}.{c} not written")))
    };
    // c2 = 0.0
    if !is_const(f, need(2, 0)?, 0) || outs[2][1..].iter().any(Option::is_some) {
        return Err(unsup("R32F c2 in-place read: c2 write is not the single constant 0.0"));
    }
    // c1 = s * colour
    let mut color = [0; 4];
    for c in 0..4 {
        let v = need(1, c)?;
        let col = fmul_with(f, v, |x| is_sat_abs_c2x(f, x)).ok_or_else(|| {
            unsup(format!("R32F c2 in-place read: c1.{c} is not saturate(abs(c2.x)) * colour"))
        })?;
        if !matches!(op(f, col), Op::Input { input: Input::Varying { .. }, .. }) {
            return Err(unsup(format!("R32F c2 in-place read: c1.{c} colour is not an interpolated input")));
        }
        color[c] = col;
    }
    // c0 = (c1.rgb * u, c1.a)
    if need(0, 3)? != need(1, 3)? {
        return Err(unsup("R32F c2 in-place read: c0.a is not c1.a"));
    }
    let mut uniform = None;
    for c in 0..3 {
        let c1 = need(1, c)?;
        let u = fmul_with(f, need(0, c)?, |x| x == c1)
            .ok_or_else(|| unsup(format!("R32F c2 in-place read: c0.{c} is not c1.{c} * uniform")))?;
        if !matches!(op(f, u), Op::LoadBuf { .. }) || uniform.is_some_and(|w| w != u) {
            return Err(unsup(format!("R32F c2 in-place read: c0.{c} scale is not the one uniform load")));
        }
        uniform = Some(u);
    }
    Ok(PathBlit { color, uniform: uniform.unwrap() })
}

/// The read word of c2 (rule: isel::tile_read_word, offset 1, one word, destination 0) -> `802088ac`.
pub fn read_word() -> Result<u32, Error> {
    tile_read_word(C2_OFFSET, 1, 0)
}

/// One-word zero clear move (`84028e0f` with D at bits 4,16,24): dst=2 (`84038e0f`, caprf) or dst=4 (`85028e0f`, capios pb1/pb2).
pub fn zero_move_word(dst: u32) -> Result<u32, Error> {
    if dst > 7 {
        return Err(unsup(format!("zero_move_word dst {dst} out of range")));
    }
    let mut g = [0x8402_8e0f];
    put(&mut g, &D_BITS, dst, "dst")?;
    Ok(g[0])
}

/// Abs+saturate group of `c2.x`: `sat=1` (bit 75) + source C at bits 14,21,25; bit 1 of word 2 is observed set at `c_reg = 5`
/// (`capios`/`capmix` pb1 `g04`), so unmeasured `c_reg >= 4 && c_reg != 5` is refused.
pub fn sat_abs_group(c_reg: u32) -> Result<[u32; 3], Error> {
    if c_reg > 5 || c_reg == 4 {
        return Err(unsup(format!("sat_abs_group c_reg {c_reg}: word-2 bit 1 is not measured above 3 except at 5")));
    }
    let mut g = [0x0406_8f2b, 0x0040_0808, 0x8000_0c40 | if c_reg == 5 { 2 } else { 0 }];
    put(&mut g, &C_BITS, c_reg, "C")?;
    Ok(g)
}

/// Multiply-by-`s` group for one component (`col[a_reg] * s` into `dst` lo/hi half). Varying inputs (`from_varying=true`,
/// `a_reg <= 3`, `dst <= 1`) use bit 15 (`0x8000`); push-bank inputs (`from_varying=false`) omit bit 15 and are accepted
/// for `a_reg` in `2..=4` (refusing `a_reg == 5` because word 0 bit 23 on rf3/rf4 channel 3 is unseparated).
pub fn mul_s_group(a_reg: u32, dst: u32, hi_half: bool, from_varying: bool) -> Result<Vec<u32>, Error> {
    if from_varying {
        if a_reg > 3 || dst > 1 {
            return Err(unsup(format!("mul_s_group varying a={a_reg} dst={dst}: out of 0..=3 / 0..=1 range")));
        }
    } else if !(2..=4).contains(&a_reg) || dst > 1 {
        return Err(unsup(format!("mul_s_group push a={a_reg} dst={dst}: only A in 2..=4 and dst in 0..=1 are proven")));
    }
    let w0 = if from_varying { 0x0400_8685 } else { 0x0400_0685 };
    let mut g = if hi_half {
        vec![w0, 0x0040_080c, 0x8000_0500]
    } else {
        vec![w0, 0x8040_080c]
    };
    put(&mut g, &A_BITS, a_reg, "A")?;
    put(&mut g, &D_BITS, dst, "dst")?;
    Ok(g)
}

/// All four `varying * s` multiply groups (`capios`/`capmix` pb1/pb2 `g05..g08`).
pub fn mul_varying_s_groups() -> Result<Vec<Vec<u32>>, Error> {
    (0..4u32).map(|ch| mul_s_group(ch, ch / 2, ch % 2 == 1, true)).collect()
}

/// The groups this module can generate, in program order, with the ALU section left out (marked by its position):
/// prologue, read, then the writes and end. Used by `encode` and the tests.
pub fn known_groups() -> Result<(Vec<Vec<u32>>, Vec<Vec<u32>>), Error> {
    Ok((
        vec![vec![PRE0], vec![PRE1], vec![read_word()?]],
        vec![vec![C0_WRITE], vec![C12_WRITE[0]], vec![C12_WRITE[1]], vec![END]],
    ))
}

/// The per-pixel program for the path_blit shape, or the named refusal. Decodes 7 of 16 `capios` pb1 groups from
/// named fields (`zero_move_word(4)`, `PRE1`, `sat_abs_group(5)`, `mul_varying_s_groups()`, `END`); refuses at the 4
/// unseparated pieces (`g00` varying start, `g03` `dest=5` tile read, `g09..g11` `rgb * uniform`, `g12..g14` 3-target writes).
pub fn encode(f: &Func, formats: &[&str]) -> Result<Vec<Vec<u32>>, Error> {
    match_path_blit(f, formats)?;
    known_groups()?;
    let _ = zero_move_word(4)?;
    let _ = sat_abs_group(5)?;
    let _ = mul_varying_s_groups()?;
    Err(Error::Encode(
        "R32F c2 path_blit: decoded zero_move/sat_abs/varying*s ALU groups; unseparated groups remain \
         (g00 varying start, g03 dest=5 tile read, g09..g11 rgb*uniform + half pack, g12..g14 3-target writes)"
            .into(),
    ))
}

/// The words of a captured program from `va` to its end group, out of `$PVRSP/{name}.va.ta3d`. None: that capture is not on this machine.
#[cfg(test)]
pub(crate) fn captured(name: &str, va: u64) -> Option<Vec<u32>> {
    let b = std::fs::read(std::path::Path::new(&std::env::var("PVRSP").ok()?).join(format!("{name}.va.ta3d"))).ok()?;
    let n = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    let mut i = 0;
    while i + 24 <= b.len() {
        let (at, len) = (n(i), n(i + 8) as usize);
        if (at..at + len as u64).contains(&va) {
            let w = b[i + 24 + (va - at) as usize..i + 24 + len].chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
            let mut out = vec![];
            for x in w {
                out.push(x);
                if x == 0x8000_031c { return Some(out) }
            }
        }
        i += 24 + len;
    }
    panic!("{name}: no program at {va:#x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Scalar, Stage, Ty};

    const F: Ty = Ty { s: Scalar::F32, lanes: 1 };

    /// Scalar IR of path_blit_frag_lph as in rtin_use/ir/f006.ll (half lowered to f32).
    fn path_blit() -> Func {
        let mut f = Func { name: "path_blit_frag_lph".into(), stage: Stage::Fragment, insts: vec![] };
        let x = f.push(F, Op::Input { input: Input::ColorIn { target: 2 }, comp: 0 });
        let a = f.push(F, Op::FAbs(x));
        let z = f.push(F, Op::Const(vec![Some(0)]));
        let o = f.push(F, Op::Const(vec![Some(1f32.to_bits())]));
        let m = f.push(F, Op::Bin(BinOp::FMax, a, z));
        let s = f.push(F, Op::Bin(BinOp::FMin, m, o));
        let off = f.push(Ty::scalar(Scalar::I32), Op::Const(vec![Some(0)]));
        let u = f.push(F, Op::LoadBuf { binding: 2, offset: off });
        let mut c1 = vec![];
        for c in 0..4 {
            let v = f.push(F, Op::Input { input: Input::Varying { key: "a1".into(), flat: false, persp: true }, comp: c });
            c1.push(f.push(F, Op::Bin(BinOp::FMul, s, v)));
        }
        for c in 0..3 {
            let w = f.push(F, Op::Bin(BinOp::FMul, c1[c], u));
            f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: c as u8, val: w });
        }
        f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp: 3, val: c1[3] });
        for c in 0..4 {
            f.push(Ty::NONE, Op::Output { output: Output::Color { target: 1 }, comp: c as u8, val: c1[c] });
        }
        f.push(Ty::NONE, Op::Output { output: Output::Color { target: 2 }, comp: 0, val: z });
        f
    }

    /// caprf's per-pixel program `rf2_rgb`, group by group, compared where this module generates. None: the capture is not on this machine (it is never in git).
    fn rf2() -> Option<Vec<Vec<u32>>> {
        let w = super::captured("caprf/out/rf2_rgb", 0xe0_0024_9680)?;
        let g: Vec<Vec<u32>> = w.split_inclusive(|x| x >> 31 == 1).map(<[u32]>::to_vec).collect();
        assert_eq!((g.len(), w.len()), (15, 26));
        Some(g)
    }
    const RF1_READ: u32 = 0x802099ac;

    #[test]
    fn read_word_rule() {
        assert_eq!(read_word().unwrap(), 0x802088ac);
        assert_eq!(tile_read_word(C2_OFFSET, 1, 3).unwrap(), RF1_READ);
        assert_eq!(tile_read_word(C2_OFFSET, 1, 1).unwrap(), 0x802098ac);
        assert!(tile_read_word(C2_OFFSET, 1, 5).is_err());
    }

    #[test]
    fn field_encoded_path_blit_groups() {
        let Some(rf2) = rf2() else { return println!("SKIP: no caprf") };
        assert_eq!(zero_move_word(2).unwrap(), PRE0);
        assert_eq!(zero_move_word(4).unwrap(), 0x8502_8e0f);
        assert_eq!(&sat_abs_group(0).unwrap()[..], rf2[3]);
        assert_eq!(sat_abs_group(3).unwrap(), [0x0426_cf2b, 0x0040_0808, 0x8000_0c40]);
        assert_eq!(sat_abs_group(5).unwrap(), [0x0606_cf2b, 0x0040_0808, 0x8000_0c42]);
        assert!(sat_abs_group(4).is_err());
        assert!(sat_abs_group(6).is_err());
        assert_eq!(mul_s_group(2, 0, false, false).unwrap(), rf2[5]);
        assert_eq!(mul_s_group(3, 0, true, false).unwrap(), rf2[6]);
        assert_eq!(mul_s_group(4, 1, false, false).unwrap(), rf2[7]);
        assert!(mul_s_group(5, 1, true, false).is_err());
        let vs = mul_varying_s_groups().unwrap();
        assert_eq!(
            vs,
            vec![
                vec![0x0400_8685, 0x8040_080c],
                vec![0x0400_86c5, 0x0040_080c, 0x8000_0500],
                vec![0x0400_9695, 0x8040_080c],
                vec![0x0400_96d5, 0x0040_080c, 0x8000_0500],
            ]
        );
    }

    #[test]
    fn known_groups_match_capture() {
        let Some(rf2) = rf2() else { return println!("SKIP: no caprf") };
        let (head, tail) = known_groups().unwrap();
        for (i, g) in head.iter().enumerate() {
            assert_eq!(&g[..], rf2[i], "group {i}");
        }
        // c0 write: one group before the two packing groups, then c1/c2 writes and the end
        assert_eq!(&tail[0][..], rf2[9]);
        for (j, g) in tail[1..].iter().enumerate() {
            assert_eq!(&g[..], rf2[12 + j], "tail group {j}");
        }
        // the c0 write's form is in the write-word table; the word differs only in open bits
        assert_eq!(C0_WRITE & !crate::isel::WRITE_OPEN_BITS, 0x8002006a);
    }

    #[test]
    fn matches_path_blit_then_refuses_alu() {
        let f = path_blit();
        assert!(match_path_blit(&f, &FORMATS).is_ok());
        match encode(&f, &FORMATS) {
            Err(Error::Encode(s)) => assert!(s.contains("unseparated groups")),
            r => panic!("{r:?}"),
        }
    }

    fn refused(f: &Func, formats: &[&str], needle: &str) {
        match match_path_blit(f, formats) {
            Err(Error::Unsupported(s)) => assert!(s.contains(needle), "{s}"),
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn refusals() {
        let f = path_blit();
        refused(&f, &["BGRA8Unorm", "RGBA16Float", "RGBA8Unorm"], "format set");
        // c2 = s instead of 0
        let mut g = f.clone();
        let n = g.insts.len() - 1;
        g.insts[n].op = Op::Output { output: Output::Color { target: 2 }, comp: 0, val: 5 };
        refused(&g, &FORMATS, "c2 write");
        // read .y
        let mut g = f.clone();
        g.insts[0].op = Op::Input { input: Input::ColorIn { target: 2 }, comp: 1 };
        refused(&g, &FORMATS, "component 1");
        // no abs (1 - s style shapes differ too)
        let mut g = f.clone();
        g.insts[1].op = Op::FNeg(0);
        refused(&g, &FORMATS, "saturate(abs");
        // c0.a written from c0.r
        let mut g = f.clone();
        let i = g.insts.iter().position(|x| matches!(x.op, Op::Output { output: Output::Color { target: 0 }, comp: 3, .. })).unwrap();
        g.insts[i].op = Op::Output { output: Output::Color { target: 0 }, comp: 3, val: 2 };
        refused(&g, &FORMATS, "c0.a");
    }
}
