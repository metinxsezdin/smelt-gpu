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
use crate::Error;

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

/// The groups this module can generate, in program order, with the ALU section left out (marked by its position):
/// prologue, read, then the writes and end. Used by `encode` and the tests.
pub fn known_groups() -> Result<(Vec<Vec<u32>>, Vec<Vec<u32>>), Error> {
    Ok((
        vec![vec![PRE0], vec![PRE1], vec![read_word()?]],
        vec![vec![C0_WRITE], vec![C12_WRITE[0]], vec![C12_WRITE[1]], vec![END]],
    ))
}

/// The per-pixel program for the path_blit shape, or the named refusal. Today this always refuses at the ALU
/// section: the abs/saturate group, the colour*s multiply on an iterated half4, the rgb*uniform multiply and the
/// half packing groups before the writes (caprf groups 4-9 and `04028e0b`/`0482ce1b`) are not decoded, and no capture
/// has this exact arithmetic.
pub fn encode(f: &Func, formats: &[&str]) -> Result<Vec<Vec<u32>>, Error> {
    match_path_blit(f, formats)?;
    known_groups()?;
    Err(Error::Encode(
        "R32F c2 path_blit: ALU groups after the read (abs/saturate of c2.x, varying colour * s, rgb * uniform, \
         half packing before 80124c6a) not decoded; only the prologue, read word 802088ac, the writes and the end are"
            .into(),
    ))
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

    /// caprf per-pixel programs (intr.load perpixel), compared group by group where this module generates.
    const RF2: [&[u32]; 15] = [
        &[0x84038e0f], &[0x800101dc], &[0x802088ac], &[0x04068f2b, 0x00400808, 0x80000c40],
        &[0x0404af6b, 0x80500818], &[0x04001685, 0x8040080c], &[0x040016c5, 0x0040080c, 0x80000500],
        &[0x04100695, 0x8040080c], &[0x0682ce13, 0x00400800, 0x80000500], &[0x80124c6a],
        &[0x04028e0b, 0x80400800], &[0x0482ce1b, 0x80400a00], &[0x8008c22a], &[0x805762ea], &[0x8000031c],
    ];
    const RF1_READ: u32 = 0x802099ac;

    #[test]
    fn read_word_rule() {
        assert_eq!(read_word().unwrap(), 0x802088ac);
        // rf1: the same read, destination bits 12 and 8 both set (register 3): only bit 12/8 alone are decoded
        assert_eq!(RF1_READ & !0x1100, 0x802088ac);
        assert_eq!(tile_read_word(C2_OFFSET, 1, 1).unwrap(), 0x802098ac);
    }

    #[test]
    fn known_groups_match_capture() {
        let (head, tail) = known_groups().unwrap();
        for (i, g) in head.iter().enumerate() {
            assert_eq!(&g[..], RF2[i], "group {i}");
        }
        // c0 write: one group before the two packing groups, then c1/c2 writes and the end
        assert_eq!(&tail[0][..], RF2[9]);
        for (j, g) in tail[1..].iter().enumerate() {
            assert_eq!(&g[..], RF2[12 + j], "tail group {j}");
        }
        // the c0 write's form is in the write-word table; the word differs only in open bits
        assert_eq!(C0_WRITE & !crate::isel::WRITE_OPEN_BITS, 0x8002006a);
    }

    #[test]
    fn matches_path_blit_then_refuses_alu() {
        let f = path_blit();
        assert!(match_path_blit(&f, &FORMATS).is_ok());
        match encode(&f, &FORMATS) {
            Err(Error::Encode(s)) => assert!(s.contains("ALU groups")),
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
