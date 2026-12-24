//! Per-pixel varying programs (varying::select_pixel) and their PDS state against vendor captures read at run time:
//!   SMELT_CAP2     batch 2 (frag/bNN_*.va.ta3d): b24, b26, b27, and the refused b25, b28, b29
//!   SMELT_VERTCAP  the scratchpad; batch cap7 is read from $SMELT_VERTCAP/cap7/out (k14-k31)
//! Without them the comparisons print SKIPPED and pass. Nothing vendor-made is stored here.
//!
//! Fit = the captures the rules were read from (k20 move no_perspective, b24 move smooth, k24 multiply A = 0,
//! b27 multiply A = channel). Held out = every other capture with the same form. The cap7 rules (TARGET4-NOTES I1,
//! I2, D1) were written after cap7 had been dumped, so the cap7 held-out set is a consistency check; cap2 b26 is older.

use smelt_shaderc::ir::Func;
use smelt_shaderc::varying::{self, PixelProgram};
use smelt_shaderc::{lower, passes, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

fn compile(name: &str) -> Result<Func, Error> {
    let ll = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vary")
        .join(format!("{name}.ll"));
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pix_{name}.bc"));
    let st = Command::new("clang")
        .args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"])
        .arg(&ll)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("clang");
    assert!(st.success(), "clang failed on {}", ll.display());
    passes::optimise(&lower::lower_bytes(&std::fs::read(out).unwrap(), name)?)
}

type Dump = Vec<(u64, Vec<u8>)>;
fn load_dump(p: &Path) -> Dump {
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
fn words(b: &Dump, a: u64, n: usize) -> Vec<u32> {
    b.iter()
        .find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64)
        .map(|(va, x)| {
            let o = (a - va) as usize;
            (0..n)
                .map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap()))
                .collect()
        })
        .unwrap_or_else(|| vec![0xdead_dead; n])
}
fn hex(w: &[u32]) -> String {
    w.iter()
        .map(|x| format!("{x:08x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
fn find(dir: &Path, prefix: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.starts_with(prefix) && n.ends_with(".va.ta3d")
        })
}

const PP_DOUTU: u64 = 0xda00_01db80; // DOUTU data of the per-pixel program (frag_fields.PP_DOUTU)
const IE: u64 = 0xed00_000d10; // fragment entry of the PDS indirect-state heap (index 0xd1)
const PUSH: u32 = 0x0037_5020; // captri: the push constant block (offset 32) the uniform DMA reads, low word

/// Every word of our program and state against one capture: (what, ours, vendor).
fn compare(p: &PixelProgram, b: &Dump) -> Vec<(&'static str, Vec<u32>, Vec<u32>)> {
    let mut r = vec![];
    let du = words(b, PP_DOUTU, 2);
    r.push((
        "per-pixel program",
        p.words.clone(),
        words(b, 0xe0_0000_0000 + ((du[0] as u64) << 2), p.words.len()),
    ));
    r.push(("DOUTU temps word", vec![p.doutu_hi], vec![du[1]]));
    let (dma_code, iter) = if p.uniform.is_some() {
        (Some(0x1dc00), 0x1dc80)
    } else {
        (None, 0x1dc00)
    };
    let blk = varying::douti_block(&p.state.issues).unwrap();
    r.push((
        "DOUTI block",
        blk.clone(),
        words(b, 0xda_0000_0000 + iter, blk.len()),
    ));
    let ie = varying::indirect_entry(
        0x1db80,
        dma_code,
        if p.uniform.is_some() { 3 } else { 0 },
        Some(iter as u32),
        &p.state.issues,
    );
    r.push(("indirect entry", ie.to_vec(), words(b, IE, 4)));
    // the state block: header 00ff0d87 at st+0; st+0x10 = fragment DMA data offset (0 without), st+0x14 = 0xed index | bit 31
    let cb = words(b, 0x80_0037_5000, 0x80);
    let st = cb
        .iter()
        .position(|&w| w == 0x00ff_0d87)
        .expect("state header");
    r.push((
        "st+0x14 bit 31 | index",
        vec![(p.state.st14_bit31 as u32) << 31 | 0xd1],
        vec![cb[st + 5]],
    ));
    match p.uniform {
        Some(u) => {
            let d = cb[st + 4];
            r.push(("st+0x10 != 0", vec![1], vec![(d != 0) as u32]));
            r.push((
                "DMA code",
                vec![varying::DMA_CODE],
                words(b, 0xda_0000_0000 + 0x1dc00, 1),
            ));
            let got = words(b, 0xda_0000_0000 + d as u64, 3);
            r.push((
                "DMA data (offset from the push block, ctrl)",
                vec![u.offset, varying::dma_ctrl(u.words)],
                vec![got[0].wrapping_sub(PUSH), got[2]],
            ));
        }
        None => r.push(("st+0x10", vec![0], vec![cb[st + 4]])),
    }
    r
}

#[test]
fn pixel_programs_vs_captures() {
    let (Ok(c2), Ok(sp)) = (std::env::var("SMELT_CAP2"), std::env::var("SMELT_VERTCAP")) else {
        eprintln!("SKIPPED: set SMELT_CAP2 and SMELT_VERTCAP");
        return;
    };
    let c2 = Path::new(&c2).join("frag");
    let c7 = Path::new(&sp).join("cap7/out");
    // (shader, capture, fit)
    let cases: &[(&str, &str, bool)] = &[
        ("p_mov_np", "k20_", true),
        ("v24", "b24", true),
        ("p_mul_np_x", "k24_", true),
        ("p_mul_sm_v", "b27", true),
        ("p_mov_np", "k16_", false),
        ("p_mov_np", "k17_", false),
        ("p_mov_np", "k22_", false),
        ("v24", "k14_", false),
        ("v24", "k15_", false),
        ("v24", "k18_", false),
        ("v24", "k21_", false),
        ("v26", "b26", false),
        ("p_mul_sm_x", "k26_", false),
        ("p_mul_np_y", "k27_", false),
    ];
    let (mut n, mut ok) = ([0u32; 2], [0u32; 2]);
    let (mut wn, mut wok) = ([0u32; 2], [0u32; 2]);
    let mut progs_ok = [0u32; 2];
    let mut progs = [0u32; 2];
    for &(src, cap, fit) in cases {
        let k = (!fit) as usize;
        let dir = if cap.starts_with('b') { &c2 } else { &c7 };
        let Some(path) = find(dir, cap) else {
            eprintln!("{cap}: capture missing in {}", dir.display());
            n[k] += 1;
            continue;
        };
        let f = compile(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        let p = varying::select_pixel(&f).unwrap_or_else(|e| panic!("{src}: {e}"));
        let b = load_dump(&path);
        let mut all = true;
        for (what, ours, got) in compare(&p, &b) {
            let same = ours == got;
            all &= same;
            n[k] += 1;
            ok[k] += same as u32;
            wn[k] += ours.len() as u32;
            wok[k] += ours.iter().zip(&got).filter(|(a, b)| a == b).count() as u32;
            if !same {
                eprintln!(
                    "  {cap} {what}: DIFFERS\n     vendor {}\n     ours   {}",
                    hex(&got),
                    hex(&ours)
                );
            }
        }
        progs[k] += 1;
        progs_ok[k] += all as u32;
        eprintln!(
            "{src} vs {cap} ({}): {}",
            if fit { "fit" } else { "held out" },
            if all { "IDENTICAL" } else { "DIFFERS" }
        );
    }
    eprintln!(
        "pixel programs + state: fit {}/{} captures ({}/{} objects, {}/{} words); held out {}/{} captures ({}/{} objects, {}/{} words)",
        progs_ok[0], progs[0], ok[0], n[0], wok[0], wn[0], progs_ok[1], progs[1], ok[1], n[1], wok[1], wn[1]
    );
    assert_eq!((progs_ok, ok), (progs, n));
}

/// The #4 look-alike with a float uniform: the shader rounds the colour to half before the product, the f32 form (= k24 word for word) does not, so it is
/// refused by name; for measuring it is there (`select_pixel_near`). The vendor compiled the mediump version to the f16 form (k25: start bit 7, two packed
/// groups, DOUTU 2), which we do not have.
#[test]
fn half_lowered_to_f32() {
    let f = compile("p_half_np").unwrap();
    assert!(varying::select_pixel(&f).unwrap_err().to_string().contains("half-rounding"));
    let h = varying::select_pixel_near(&f, &OPAQUE).unwrap();
    let g = varying::select_pixel(&compile("p_mul_np_x").unwrap()).unwrap();
    assert_eq!(h, g, "half4 * float uniform = the f32 program");
    assert_eq!(h.words[0] & 0x80, 0, "no f16 start bit");
}

#[test]
fn pixel_refusals() {
    for (src, want) in [
        ("p_mul_k", "varying times a constant"),
        ("v25", "flat varying"),
        ("v28", "2 varyings"),
    ] {
        match compile(src).and_then(|f| varying::select_pixel(&f)) {
            Err(Error::Unsupported(s)) => {
                assert!(s.contains(want), "{src}: {s}");
                eprintln!("{src}: refused: {s}");
            }
            other => panic!("{src}: expected a refusal naming `{want}`, got {other:?}"),
        }
    }
}

/// `o = (v.rgb * h, v.a)` with h a half uniform, built as IR: `sel[k]` = varying component read by channel k.
fn rgb_times_half(persp: bool, sel: [u8; 4], byte: u32) -> Func {
    use smelt_shaderc::ir::{BinOp, Input, Op, Output, Scalar, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "rgb_times_half".into(), stage: Stage::Fragment, insts: vec![] };
    let v: Vec<_> = (0..4)
        .map(|comp| f.push(f32_, Op::Input { input: Input::Varying { key: "v0".into(), flat: false, persp }, comp }))
        .collect();
    let off = f.push(i32_, Op::Const(vec![Some(byte)]));
    let h = f.push(f32_, Op::LoadHalf { binding: 1, offset: off });
    let mut out: Vec<_> = (0..3).map(|k| f.push(f32_, Op::Bin(BinOp::FMul, h, v[sel[k] as usize]))).collect();
    out.push(v[sel[3] as usize]);
    for (comp, &val) in out.iter().enumerate() {
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: comp as u8, val });
    }
    f
}

/// A half uniform and a moved channel both go through the constant block: the program is the captured `v * u` (b27) word
/// for word, the block is h, h, h, 1.0, and the block's values give the shader's result.
#[test]
fn half_uniform_and_moved_alpha_use_the_block() {
    use smelt_shaderc::isel::BlockWord;
    let p = varying::select_pixel(&rgb_times_half(true, [0, 1, 2, 3], 148)).unwrap();
    let vec4 = varying::select_pixel(&compile("p_mul_sm_v").unwrap()).unwrap();
    assert_eq!((&p.words, p.doutu_hi, &p.state), (&vec4.words, vec4.doutu_hi, &vec4.state));
    let h = BlockWord::HalfToF32 { binding: 1, byte: 148 };
    assert_eq!(p.block, [h, h, h, BlockWord::Bits(0x3f80_0000)]);
    assert_eq!((p.uniform, p.block_reg), (None, 0));
    // no_perspective (the iOS case): only the two perspective bits of the start word change (rule I1)
    let np = varying::select_pixel(&rgb_times_half(false, [0, 1, 2, 3], 148)).unwrap();
    assert_eq!(np.words[0], p.words[0] & !(1 << 16 | 1 << 20));
    assert_eq!(np.words[1..], p.words[1..]);
    // one half on every channel (p_half_u): halves multiplied, so the f32 program is not equal
    let hu = compile("p_half_u").unwrap();
    assert!(varying::select_pixel(&hu).unwrap_err().to_string().contains("half-rounding"));
    let b = varying::select_pixel_near(&hu, &OPAQUE).unwrap().block;
    assert_eq!(b, [BlockWord::HalfToF32 { binding: 0, byte: 0 }; 4]);
    // a move is exact as x * 1.0
    for x in [0f32, -0.0, 1.0, 0.1, 1.5e-39, f32::MAX, f32::INFINITY] {
        assert_eq!((x * f32::from_bits(0x3f80_0000)).to_bits(), x.to_bits());
    }
    // the captured b27 program itself
    let Ok(c2) = std::env::var("SMELT_CAP2") else {
        eprintln!("SKIPPED the capture: set SMELT_CAP2");
        return;
    };
    let dump = load_dump(&find(&Path::new(&c2).join("frag"), "b27").expect("b27"));
    let pc = words(&dump, PP_DOUTU, 1)[0];
    assert_eq!(words(&dump, 0xe0_0000_0000 + ((pc as u64) << 2), p.words.len()), p.words, "b27 per-pixel program");
}

/// The learn captures (compile only, 2026-12-22), read from the scratchpad at run time.
fn learn3(name: &str) -> Option<Dump> {
    capture(&format!("learn3/out/{name}"))
}

fn capture(name: &str) -> Option<Dump> {
    let sp = std::env::var("PVRSP").unwrap_or("/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17".into());
    let p = Path::new(&sp).join(format!("{name}.va.ta3d"));
    if !p.exists() {
        eprintln!("SKIPPED {name}: capture not here");
        return None;
    }
    Some(load_dump(&p))
}

/// Whether the capture is there; [`capture`] says so aloud where it is not.
fn cap_exists(name: &str) -> bool {
    let sp = std::env::var("PVRSP").unwrap_or("/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17".into());
    Path::new(&sp).join(format!("{name}.va.ta3d")).exists()
}

/// The per-pixel program of a dump, `n` words, and its DOUTU temps word
fn pixel_words(b: &Dump, n: usize) -> (Vec<u32>, u32) {
    let du = words(b, PP_DOUTU, 2);
    (words(b, 0xe0_0000_0000 + ((du[0] as u64) << 2), n), du[1])
}

/// colour x half with a moved alpha (the iOS shape, no perspective): the whole emitted program, its temps word and its
/// iterator block are the vendor's for `colour * vec4(half4 uniform)`, where the per-draw program widens the four halves
/// into sh0-3. This was found AFTER the run. The frozen blind test of this rule (f_p1v_k) was scored wrong: there the
/// vendor's DMA puts the four words at sh3, so A = 3..6. The second half checks that this register is the only difference.
#[test]
fn half_uniform_program_is_captured_without_perspective() {
    let p = varying::select_pixel(&rgb_times_half(false, [0, 1, 2, 3], 148)).unwrap();
    let iter = varying::douti_block(&p.state.issues).unwrap();
    for name in ["f_u_h4", "f_u_h4s"] {
        let Some(d) = learn3(name) else { return };
        assert_eq!(pixel_words(&d, p.words.len()), (p.words.clone(), p.doutu_hi), "{name}");
        assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name} iterator block");
    }
    // the missed blind tests: A = the register the DMA control word names (bits 13 and up), everything else equal
    for (name, src, step) in [("f_p1v_k", 32, 1), ("f_p1f_k", 148, 0)] {
        let Some(d) = learn3(name) else { return };
        let pds = words(&d, 0xda_0001_f000, 0x20);
        let ctl = (2..0x20).find(|&i| pds[i - 1] == 0x80 && pds[i - 2] & 0xffff == 0x1000 + src).map(|i| pds[i]).expect("the uniform's DMA");
        let base = ctl >> 13 & 0x7f;
        assert_ne!(base, 0, "{name}: our programs assume register 0");
        let (got, temps) = pixel_words(&d, p.words.len());
        assert_eq!(temps, p.doutu_hi);
        let mut w = p.words.clone();
        for (k, i) in [1usize, 2, 5, 7].into_iter().enumerate() {
            let a = base + step * k as u32;
            for (j, b) in varying::A_BITS.iter().enumerate() {
                w[i] = w[i] & !(1 << b) | (a >> j & 1) << b;
            }
        }
        assert_eq!(hex(&got), hex(&w), "{name}");
    }
}

/// `o = (s.rgb * h, s.a)` with a biased sample, as IR
fn sample_times_half(persp: bool) -> Func {
    use smelt_shaderc::ir::{BinOp, Input, Op, Output, Scalar, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "sample_times_half".into(), stage: Stage::Fragment, insts: vec![] };
    let uv: Vec<_> = (0..2)
        .map(|comp| f.push(f32_, Op::Input { input: Input::Varying { key: "uv".into(), flat: false, persp }, comp }))
        .collect();
    let o0 = f.push(i32_, Op::Const(vec![Some(0)]));
    let bias = f.push(f32_, Op::LoadBuf { binding: 2, offset: o0 });
    let s: Vec<_> = (0..4)
        .map(|comp| {
            f.push(f32_, Op::Sample { texture: 0, sampler: 0, coord: [uv[0], uv[1]], lod: None, bias: Some(bias), offset: None, comp })
        })
        .collect();
    let o1 = f.push(i32_, Op::Const(vec![Some(148)]));
    let h = f.push(f32_, Op::LoadHalf { binding: 1, offset: o1 });
    let mut out: Vec<_> = (0..3).map(|k| f.push(f32_, Op::Bin(BinOp::FMul, h, s[k]))).collect();
    out.push(s[3]);
    for (comp, &val) in out.iter().enumerate() {
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: comp as u8, val });
    }
    f
}

/// The start word and the iterator state agree: the perspective start word reads 1/W, which only the perspective
/// state iterates. Until 2026-12-22 every single-sample program had the perspective word, also for iOS's
/// no_perspective coordinates. The iterator block is learn3's.
#[test]
fn sample_program_follows_the_interpolation() {
    let sm = varying::select_pixel(&sample_times_half(true)).unwrap();
    let np = varying::select_pixel(&sample_times_half(false)).unwrap();
    assert_eq!((sm.words[0], np.words[0]), (0xa011_804c, 0xa000_804c));
    assert_eq!(sm.words[1..], np.words[1..]);
    assert_eq!((sm.state.issues.len(), np.state.issues.len()), (2, 1));
    assert!(sm.state.issues[1].perspective && !np.state.issues[0].perspective);
    let iter = varying::douti_block(&np.state.issues).unwrap();
    for name in ["f_p0raf_same", "f_p0ra_same", "f_s_nobias_id"] {
        let Some(d) = learn3(name) else { return };
        assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name}");
        assert_eq!(pixel_words(&d, 1).0[0], np.words[0], "{name}");
    }
}

const PREMUL: smelt_shaderc::isel::ColourState = smelt_shaderc::isel::ColourState {
    format: "BGRA8Unorm",
    blend: Some(smelt_shaderc::isel::Blend::PREMUL_OVER),
    write_mask: 0xf,
    tile_word: 0,
};
const OPAQUE: smelt_shaderc::isel::ColourState = smelt_shaderc::isel::ColourState { blend: None, ..PREMUL };

/// The multiply form with slot A = `a` per channel, everything else ours
fn with_a(w: &[u32], a: [u32; 4]) -> Vec<u32> {
    let mut w = w.to_vec();
    for (i, a) in [1usize, 2, 5, 7].into_iter().zip(a) {
        for (j, b) in varying::A_BITS.iter().enumerate() {
            w[i] = w[i] & !(1 << b) | (a >> j & 1) << b;
        }
    }
    w
}

/// learn4, colour x four factors: the nine unblended whole programs that were predicted before the run. Ours reads the
/// factors from sh0-3, which is the vendor's place for a half4; for a float vec4 it is sh3-6.
#[test]
fn colour_times_block_matches_learn4() {
    for (name, persp, a) in [
        ("cb_h8", false, [0, 1, 2, 3]),
        ("cb_h24", false, [0, 1, 2, 3]),
        ("cb_h40", false, [0, 1, 2, 3]),
        ("cb_hsm", true, [0, 1, 2, 3]),
        ("../../learn5/out/f_x3_cb_h24", false, [0, 1, 2, 3]),
        ("../../learn5/out/f_x8_cb_h24", false, [0, 1, 2, 3]),
        ("../../learn5/out/f_x3_cb_v64", false, [3, 4, 5, 6]),
        ("cb_v0", false, [3, 4, 5, 6]),
        ("cb_v64", false, [3, 4, 5, 6]),
        ("cb_v112", false, [3, 4, 5, 6]),
        ("cb_vsm", true, [3, 4, 5, 6]),
        ("cb_vsw", false, [6, 5, 4, 3]),
    ] {
        let p = varying::select_pixel_for(&rgb_times_half(persp, [0, 1, 2, 3], 148), &OPAQUE).unwrap();
        if a[0] == 0 {
            assert_eq!(with_a(&p.words, a), p.words);
        }
        let path = name.strip_prefix("../../").map_or(format!("learn4/out/f_{name}"), String::from);
        let Some(d) = capture(&path) else { return };
        assert_eq!(pixel_words(&d, p.words.len()), (with_a(&p.words, a), p.doutu_hi), "{name}");
        let iter = varying::douti_block(&p.state.issues).unwrap();
        assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name}");
    }
}

/// `o = texture(clamp(uv, lo, hi), bias)`, bounds at bytes 192-207 of buffer 1 (the iOS shape)
fn clamped_sample(persp: bool, swap: bool, comps: u8) -> Func {
    use smelt_shaderc::ir::{BinOp, Input, Op, Output, Scalar, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "clamped_sample".into(), stage: Stage::Fragment, insts: vec![] };
    let load = |f: &mut Func, binding: u32, byte: u32| {
        let offset = f.push(i32_, Op::Const(vec![Some(byte)]));
        f.push(f32_, Op::LoadBuf { binding, offset })
    };
    let mut coord = [0; 2];
    for k in 0..2u8 {
        let v = f.push(f32_, Op::Input { input: Input::Varying { key: "uv".into(), flat: false, persp }, comp: k });
        let (lo, hi) = (load(&mut f, 1, 192 + 4 * k as u32), load(&mut f, 1, 200 + 4 * k as u32));
        let m = f.push(f32_, Op::Bin(BinOp::FMax, v, lo));
        coord[k as usize ^ swap as usize] = f.push(f32_, Op::Bin(BinOp::FMin, m, hi));
    }
    let bias = load(&mut f, 2, 0);
    let s: Vec<_> = (0..4)
        .map(|c| f.push(f32_, Op::Sample { texture: 0, sampler: 0, coord, lod: None, bias: Some(bias), offset: None, comp: c % comps }))
        .collect();
    for (comp, &val) in s.iter().enumerate() {
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: comp as u8, val });
    }
    f
}

/// A clamped coordinate with the sample straight to the output: whole captured programs, with their registers, temps
/// word and iterator block. Other uses of the sample, other bounds and blending are refused.
#[test]
fn clamped_sample_matches_learn4() {
    use smelt_shaderc::isel::{BlockWord, CLAMP_BLOCK_REG};
    let p = varying::select_pixel_for(&clamped_sample(false, false, 4), &OPAQUE).unwrap();
    let u = |binding, byte| BlockWord::F32 { binding, byte };
    assert_eq!(p.block, [u(1, 192), u(1, 196), u(1, 200), u(1, 204), u(2, 0)]);
    assert_eq!(p.block_reg, CLAMP_BLOCK_REG);
    let sm = varying::select_pixel_for(&clamped_sample(true, false, 4), &OPAQUE).unwrap();
    assert!(varying::select_pixel(&clamped_sample(false, true, 4)).is_err(), "bounds of the other axis");
    assert!(varying::select_pixel(&clamped_sample(false, false, 2)).is_err(), "another use of the sample");
    for (name, p) in [("cl_id", &p), ("cl_16", &p), ("cl_id_sm", &sm)] {
        let Some(d) = capture(&format!("learn4/out/f_{name}")) else { return };
        assert_eq!(pixel_words(&d, p.words.len()), (p.words.clone(), p.doutu_hi), "{name}");
        let iter = varying::douti_block(&p.state.issues).unwrap();
        assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name}");
    }
}

/// One biased sample at `uv` (or uv clamped to bytes 192-207 of buffer 1); output k = sample channel outs[k] (ONE: the
/// constant 1.0), times a colour varying if `colour`, then times h in rgb if `half`
#[derive(Clone, Copy)]
struct Shape {
    outs: [u8; 4],
    half: bool,
    colour: bool,
    clamp: bool,
    persp: bool,
}
const ONE: u8 = 255;

fn shape(outs: [u8; 4], half: bool) -> Shape {
    Shape { outs, half, colour: false, clamp: false, persp: false }
}

fn sample_outputs(s: Shape, uv: &str, col: &str) -> Func {
    use smelt_shaderc::ir::{BinOp, Input, Op, Output, Scalar, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "sample_outputs".into(), stage: Stage::Fragment, insts: vec![] };
    let vary = |f: &mut Func, key: &str, comp| f.push(f32_, Op::Input { input: Input::Varying { key: key.into(), flat: false, persp: s.persp }, comp });
    let load = |f: &mut Func, binding, byte, half| {
        let offset = f.push(i32_, Op::Const(vec![Some(byte)]));
        f.push(f32_, if half { Op::LoadHalf { binding, offset } } else { Op::LoadBuf { binding, offset } })
    };
    let mut coord = [vary(&mut f, uv, 0), vary(&mut f, uv, 1)];
    if s.clamp {
        for (k, c) in coord.iter_mut().enumerate() {
            let (lo, hi) = (load(&mut f, 1, 192 + 4 * k as u32, false), load(&mut f, 1, 200 + 4 * k as u32, false));
            let m = f.push(f32_, Op::Bin(BinOp::FMax, *c, lo));
            *c = f.push(f32_, Op::Bin(BinOp::FMin, m, hi));
        }
    }
    let bias = load(&mut f, 2, 0, false);
    let h = load(&mut f, 1, 148, true);
    let mut t = std::collections::BTreeMap::new();
    for c in s.outs {
        t.entry(c).or_insert_with(|| match c {
            ONE => f.push(f32_, Op::Const(vec![Some(1f32.to_bits())])),
            _ => f.push(f32_, Op::Sample { texture: 0, sampler: 0, coord, lod: None, bias: Some(bias), offset: None, comp: c }),
        });
    }
    for (k, c) in s.outs.into_iter().enumerate() {
        let mut v = t[&c];
        if s.colour {
            let col = vary(&mut f, col, k as u8);
            v = f.push(f32_, Op::Bin(BinOp::FMul, col, v));
        }
        if s.half && k < 3 {
            v = f.push(f32_, Op::Bin(BinOp::FMul, h, v));
        }
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: k as u8, val: v });
    }
    passes::optimise(&f).unwrap()
}

/// The program with the bias and h registers of a learn capture (fin layout: 7 and 8 -> `bias` and `h`): two decoded fields
fn relayout(w: &[u32], bias: u32, h: u32) -> Vec<u32> {
    let set = |x: &mut u32, bits: &[usize], v: u32| {
        for (i, b) in bits.iter().enumerate() {
            *x = *x & !(1 << b) | (v >> i & 1) << b;
        }
    };
    let mut w = w.to_vec();
    set(&mut w[2], &[10, 8, 11, 6], bias);
    for x in &mut w[3..] {
        let a = [6, 12, 20, 19].iter().enumerate().map(|(i, b)| (*x >> b & 1) << i).sum::<u32>();
        if matches!(*x & 0x3f, 0x05 | 0x15 | 0x25) && *x & 0x80 != 0 && a == 8 {
            set(x, &[6, 12, 20, 19], h);
        }
    }
    w
}

/// Every shape that learn4 and learn5 prove, blended or not, against each capture of it: program (write word by its form),
/// temps word and iterator block. The three-target (x3), RGBA8 (x8) and perspective (xs) captures were predicted before their
/// run; for the blended ones the prediction was the captured program, not the unconfirmed saturate rule.
#[test]
fn proven_shapes_match_every_capture() {
    use smelt_shaderc::isel::WRITE_OPEN_BITS;
    let (rgb, a, id, abgr, one) = (shape([0, 1, 2, 3], true), shape([3; 4], true), shape([0, 1, 2, 3], false), shape([3, 2, 1, 0], true), shape([0, 1, 2, ONE], true));
    let (persp, clamp, colour) = (|s| Shape { persp: true, ..s }, |s| Shape { clamp: true, ..s }, |s| Shape { colour: true, ..s });
    let r = shape([0; 4], true);
    let l = Some((12, 11)); // bias, h where the learn programs have them; None: our registers are the captured ones
    let i = Some((11, 8));
    let mut exact = 0u32;
    #[rustfmt::skip]
    let cases: &[(Shape, bool, Option<(u32, u32)>, &[&str])] = &[
        (rgb, false, l, &["learn3/out/f_p0raf_same", "learn5/out/f_x3_p0raf_same"]),
        (rgb, true, l, &["learn4/out/f_bl0raf", "learn5/out/f_x3_bl0raf", "learn5/out/f_x8_bl0raf", "learn6/out/f_2_bl0raf"]),
        (a, false, l, &["learn3/out/f_p0aaf_same", "learn5/out/f_x3_p0aaf_same"]),
        (a, true, l, &["learn4/out/f_bl0aaf", "learn5/out/f_x3_bl0aaf", "learn5/out/f_x8_bl0aaf", "learn6/out/f_2_bl0aaf"]),
        (r, false, l, &["learn6/out/f_yrrf"]),
        (r, true, l, &["learn6/out/f_yrrf_bl"]),
        (persp(r), false, l, &["learn6/out/f_yrrf_sm"]),
        (persp(r), false, None, &["intrdec/captex2/x_rrr"]),
        (persp(r), true, l, &["learn6/out/f_yrrf_sm_bl"]),
        (id, false, i, &["learn3/out/f_p0ra_same", "learn5/out/f_x3_p0ra_same", "learn6/out/f_2_p0ra_same"]),
        (id, true, i, &["learn4/out/f_bl_id", "learn5/out/f_x3_bl_id", "learn5/out/f_x8_bl_id"]),
        (persp(id), true, i, &["learn5/out/f_xs_bl_id"]),
        (clamp(id), false, None, &["learn4/out/f_cl_id", "learn4/out/f_cl_16", "learn5/out/f_x3_cl_id", "learn5/out/f_x8_cl_id", "learn6/out/f_2_cl_id"]),
        (clamp(id), true, None, &["learn4/out/f_cl_id_bl", "learn5/out/f_x3_cl_id_bl"]),
        (persp(clamp(id)), true, None, &["learn5/out/f_xs_cl_id_bl"]),
        (abgr, false, l, &["learn4/out/f_sw_f", "learn5/out/f_x3_sw_f"]),
        (persp(abgr), false, l, &["learn5/out/f_xs_sw_f"]),
        (persp(abgr), false, None, &["intrdec/captex2/x_bgra"]),
        (abgr, true, l, &["learn4/out/f_sw_f_bl", "learn5/out/f_x3_sw_f_bl", "learn6/out/f_2_sw_f_bl"]),
        (one, false, l, &["learn4/out/f_a1_f", "learn5/out/f_x3_a1_f", "learn6/out/f_2_a1_f"]),
        (persp(one), false, l, &["learn5/out/f_xs_a1_f"]),
        (clamp(one), false, None, &["learn4/out/f_cl_f1", "learn5/out/f_x3_cl_f1", "learn6/out/f_2_cl_f1"]),
        (persp(clamp(one)), false, None, &["learn5/out/f_xs_cl_f1"]),
        (colour(a), false, None, &["learn4/out/f_pc_aa32", "learn4/out/f_pc_aa80", "learn5/out/f_x3_pc_aa32"]),
        (colour(a), true, None, &["learn4/out/f_pc_aa_bl", "learn5/out/f_x3_pc_aa_bl", "learn6/out/f_2_pc_aa_bl"]),
        (persp(colour(a)), false, None, &["learn4/out/f_pc_aa_sm"]),
        (colour(rgb), false, None, &["learn4/out/f_pc_ra32", "learn4/out/f_pc_ra80", "learn5/out/f_x3_pc_ra32"]),
        (colour(rgb), true, None, &["learn4/out/f_pc_ra_bl", "learn5/out/f_x3_pc_ra_bl"]),
        (persp(colour(rgb)), false, None, &["learn4/out/f_pc_ra_sm"]),
    ];
    for (s, blend, regs, names) in cases {
        // the learn programs have the coordinate first among the vertex outputs: so do these keys
        let p = varying::select_pixel_for(&sample_outputs(*s, "a_uv", "b_col"), if *blend { &PREMUL } else { &OPAQUE }).unwrap_or_else(|e| panic!("{names:?}: {e}"));
        let w = regs.map_or(p.words.clone(), |(b, h)| relayout(&p.words, b, h));
        let iter = varying::douti_block(&p.state.issues).unwrap();
        for name in *names {
            let Some(d) = capture(name) else { return };
            let (got, temps) = pixel_words(&d, w.len());
            for (k, (x, y)) in w.iter().zip(&got).enumerate() {
                // the unblended write word is the table's, the blended one is the captured word
                let open = if k == w.len() - 2 && !blend { WRITE_OPEN_BITS } else { 0 };
                assert_eq!(x & !open, y & !open, "{name} word {k}:\n{}\n{}", hex(&w), hex(&got));
            }
            assert_eq!(temps, p.doutu_hi, "{name} temps");
            assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name} iterator block");
        }
        // The same with RGBA16F (t2), and with RGBA16F and R32F (t3), behind the colour, which then lies at tile word 2 (learn7, blind).
        let at2 = smelt_shaderc::isel::ColourState { tile_word: 2, ..if *blend { PREMUL } else { OPAQUE } };
        let q = varying::select_pixel_for(&sample_outputs(*s, "a_uv", "b_col"), &at2).unwrap_or_else(|e| panic!("{names:?} at word 2: {e}"));
        let v = regs.map_or(q.words.clone(), |(b, h)| relayout(&q.words, b, h));
        assert!((q.doutu_hi, &q.state.issues, &q.block) == (p.doutu_hi, &p.state.issues, &p.block));
        for t in ["t2", "t3"] {
            for x in names.iter().filter_map(|n| n.split("/f_").nth(1)) {
                let name = format!("learn7/out/f_{t}_{x}");
                if !cap_exists(&name) { continue }
                let Some(d) = capture(&name) else { return };
                let (got, temps) = pixel_words(&d, v.len());
                let n = v.len() - 2;
                assert_eq!((&got[..n], got[n + 1], temps), (&v[..n], v[n + 1], q.doutu_hi), "{name}:\n{}\n{}", hex(&v), hex(&got));
                // every bit of the write word too
                assert_eq!(got[n], v[n], "{name} write word: captured {:08x}, ours {:08x}", got[n], v[n]);
                exact += 1;
                assert_eq!(words(&d, 0xda_0001_dc80, iter.len()), iter, "{name} iterator block");
            }
        }
    }
    println!("tile word 2: {exact} captures are our program to the last bit");
    assert!(exact == 0 || exact == 42, "{exact}");
    // colour x factors, blended: the register of the block is the only difference (sh3 there, sh0 here)
    let p = varying::select_pixel_for(&rgb_times_half(false, [0, 1, 2, 3], 148), &PREMUL).unwrap();
    for name in ["learn4/out/f_cb_vbl", "learn5/out/f_x3_cb_vbl", "learn5/out/f_x8_cb_vbl", "learn6/out/f_2_cb_vbl"] {
        let Some(d) = capture(name) else { return };
        let mut w = p.words.clone();
        for (k, i) in [1usize, 4, 7, 10].into_iter().enumerate() {
            for (j, b) in varying::A_BITS.iter().enumerate() {
                w[i] = w[i] & !(1 << b) | ((3 + k as u32) >> j & 1) << b;
            }
        }
        assert_eq!(pixel_words(&d, w.len()), (w, p.doutu_hi), "{name}");
    }
}

/// The iterator state of colour x sample in iOS's key order (coordinate first): registers as captured, offsets swapped
#[test]
fn colour_sample_iterators() {
    let s = Shape { colour: true, ..shape([3; 4], true) };
    let p = varying::select_pixel_for(&sample_outputs(s, "a_uv", "b_col"), &PREMUL).unwrap();
    let i: Vec<_> = p.state.issues.iter().map(|i| (i.dest, i.offset, i.comps, i.last)).collect();
    // u v r g, then b a: the captured block, which is what the program's registers mean
    assert_eq!(i, [(0, 2, 4, false), (4, 10, 2, true)]);
    for n in ["learn4/out/f_pc_aa80", "learn4/out/f_pc_ra80"] {
        let Some(d) = capture(n) else { break };
        let w = varying::douti_block(&p.state.issues).unwrap();
        assert_eq!(words(&d, 0xda_0001_dc80, w.len()), w, "{n}");
    }
    // the colour first in the row would put its red where the program reads u
    let r = varying::select_pixel_for(&sample_outputs(s, "b_uv", "a_col"), &PREMUL).map(|_| ()).unwrap_err().to_string();
    assert!(r.contains("before the coordinate"), "{r}");
    use smelt_shaderc::isel::BlockWord;
    let h = BlockWord::HalfToF32 { binding: 1, byte: 148 };
    assert_eq!(p.block, [h, h, h, BlockWord::Bits(0x3f80_0000), BlockWord::F32 { binding: 2, byte: 0 }]);
    assert_eq!(p.block_reg, 11);
}

/// `o = u` with u a uniform float4: a per-draw program
fn uniform_colour() -> Func {
    use smelt_shaderc::ir::{Op, Output, Scalar, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "uniform_colour".into(), stage: Stage::Fragment, insts: vec![] };
    for k in 0..4u32 {
        let offset = f.push(i32_, Op::Const(vec![Some(4 * k)]));
        let val = f.push(f32_, Op::LoadBuf { binding: 0, offset });
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: k as u8, val });
    }
    f
}

/// A program is only given out for the colour state it is proven for. The vendor's blended programs of learn4 are not the
/// ones our unblended words would make with another write word, which is what was emitted before.
#[test]
fn colour_state_decides() {
    use smelt_shaderc::isel::{Blend, ColourState};
    let mv = compile("p_mov_np").unwrap();
    let colour = rgb_times_half(false, [0, 1, 2, 3], 148);
    let sample = sample_times_half(false);
    let refusal = |f: &Func, c: &ColourState| varying::select_pixel_for(f, c).unwrap_err().to_string();
    // the one blended program: the moved varying, whole, predicted before its run
    let w = varying::select_pixel_for(&mv, &PREMUL).unwrap();
    let off = varying::select_pixel_for(&mv, &OPAQUE).unwrap();
    for (name, w) in [("learn4/out/f_bl_col", &w), ("learn5/out/f_x3_bl_col", &w), ("learn3/out/f_p1_same", &off), ("learn5/out/f_x3_p1_same", &off), ("learn6/out/f_2_bl_col", &w), ("learn6/out/f_2_p1_same", &off)] {
        let Some(d) = capture(name) else { return };
        assert_eq!(pixel_words(&d, w.words.len()), (w.words.clone(), w.doutu_hi), "{name}");
    }
    assert!(refusal(&mv, &ColourState { format: "RGBA8Unorm", ..PREMUL }).contains("RGBA8Unorm"));
    // before learn4 a computed colour got its unblended program with another write word: the vendor's is longer
    for (f, name) in [(&colour, "learn4/out/f_cb_vbl"), (&sample, "learn4/out/f_bl0raf")] {
        let off = varying::select_pixel_for(f, &OPAQUE).unwrap().words;
        let Some(d) = capture(name) else { return };
        let end = |w: &[u32]| w.iter().position(|x| *x == 0x8000_031c).unwrap();
        assert_ne!(end(&pixel_words(&d, 40).0), end(&off), "{name}");
    }
    // blended programs that only the failed saturate groups cover, or that nothing covers
    let sm = |s| Shape { persp: true, ..s };
    let (rgb, a) = (shape([0, 1, 2, 3], true), shape([3; 4], true));
    for s in [
        shape([0, 1, 2, ONE], true),
        Shape { clamp: true, ..shape([0, 1, 2, ONE], true) },
        sm(rgb),
        sm(a),
        sm(shape([3, 2, 1, 0], true)),
        Shape { colour: true, ..sm(a) },
        Shape { colour: true, ..sm(rgb) },
    ] {
        let f = sample_outputs(s, "a_uv", "b_col");
        assert!(varying::select_pixel_for(&f, &OPAQUE).is_ok(), "{:?} {} {}", s.outs, s.persp, s.colour);
        assert!(refusal(&f, &PREMUL).contains("not one of the blended programs proven"), "{:?} {} {}", s.outs, s.persp, s.colour);
    }
    assert!(refusal(&rgb_times_half(true, [0, 1, 2, 3], 148), &PREMUL).contains("not one of the blended programs proven"));
    // a clamped coordinate with another use of the sample; shapes captured on BGRA8 only
    assert!(refusal(&sample_outputs(Shape { clamp: true, ..rgb }, "a_uv", "b_col"), &OPAQUE).contains("clamped"));
    let rgba8 = ColourState { format: "RGBA8Unorm", ..OPAQUE };
    let id = shape([0, 1, 2, 3], false);
    for s in [shape([3, 2, 1, 0], true), shape([0, 1, 2, ONE], true), Shape { colour: true, ..a }] {
        assert!(refusal(&sample_outputs(s, "a_uv", "b_col"), &rgba8).contains("BGRA8 only"));
    }
    let rgba8_blended = ColourState { blend: PREMUL.blend, ..rgba8 };
    for s in [Shape { clamp: true, ..id }, sm(id)] {
        let f = sample_outputs(s, "a_uv", "b_col");
        assert!(varying::select_pixel_for(&f, &rgba8).is_ok());
        assert!(refusal(&f, &rgba8_blended).contains("BGRA8 only"));
    }
    for s in [rgb, a, shape([0, 1, 2, 3], false)] {
        assert!(varying::select_pixel_for(&sample_outputs(s, "a_uv", "b_col"), &ColourState { format: "RGBA8Unorm", ..PREMUL }).is_ok());
    }
    // the per-draw program
    use smelt_shaderc::isel::{select_fragment, select_fragment_for, FragTarget};
    let u = uniform_colour();
    let t = || FragTarget::RAWTRI_GROWN;
    assert_eq!(format!("{:?}", select_fragment_for(&u, t(), &OPAQUE).unwrap()), format!("{:?}", select_fragment(&u, t()).unwrap()));
    for c in [PREMUL, ColourState { write_mask: 7, ..OPAQUE }, ColourState { format: "RGBA16Float", ..OPAQUE }] {
        assert!(select_fragment_for(&u, t(), &c).is_err());
    }
    // the tile word: bit 18 of the one write word, for the write words learn7 has; nothing for another word, format or program
    let at = |t| ColourState { tile_word: t, ..OPAQUE };
    for f in [&mv, &colour, &sample] {
        for c in [OPAQUE, PREMUL] {
            let (p, q) = (varying::select_pixel_for(f, &c).unwrap(), varying::select_pixel_for(f, &ColourState { tile_word: 2, ..c }).unwrap());
            let differ: Vec<_> = p.words.iter().zip(&q.words).enumerate().filter(|(_, (a, b))| a != b).map(|(k, (a, b))| (p.words.len() - k, a ^ b)).collect();
            // h * sample, not blended: the captured word there is another than the one we give at word 0
            let other = p.words[p.words.len() - 2] == 0x8012_6c6a && f.insts.iter().any(|i| matches!(i.op, smelt_shaderc::ir::Op::Sample { .. }));
            assert_eq!(differ, [(2, 1 << 18 | if other { 0x8012_6c6a ^ 0x8013_686a } else { 0 })]);
            assert_eq!((p.doutu_hi, p.state, p.block), (q.doutu_hi, q.state, q.block));
        }
        for t in [1, 3, 4] {
            assert!(refusal(f, &at(t)).contains("tile word"));
        }
        assert!(refusal(f, &ColourState { format: "RGBA8Unorm", ..at(2) }).contains("RGBA8Unorm at tile word 2"));
    }
    assert!(select_fragment_for(&u, t(), &at(2)).unwrap_err().to_string().contains("per-draw program"));
    use smelt_shaderc::isel::at_tile_word;
    assert!(at_tile_word(vec![1, 0x8000_76aa, 0x8000_031c], 2).is_err() && at_tile_word(vec![1, 0x8016_686a, 0x8000_031c], 2).is_err());
    // everything else about the target
    let other = Blend { dst_rgb: 3, ..Blend::PREMUL_OVER };
    for f in [&mv, &colour, &sample] {
        assert!(refusal(f, &ColourState { blend: Some(other), ..OPAQUE }).contains("only premultiplied over"));
        assert!(refusal(f, &ColourState { write_mask: 7, ..OPAQUE }).contains("write mask"));
        assert!(refusal(f, &ColourState { write_mask: 7, ..PREMUL }).contains("write mask"));
        assert!(refusal(f, &ColourState { format: "RGBA16Float", ..OPAQUE }).contains("RGBA16Float"));
        assert_eq!(varying::select_pixel_for(f, &OPAQUE).unwrap(), varying::select_pixel(f).unwrap());
    }
}

#[test]
fn half_uniform_refusals() {
    for (f, want) in [
        (rgb_times_half(true, [0, 1, 2, 0], 148), "in another order"),
        (rgb_times_half(true, [2, 1, 0, 3], 148), "in another order"),
        (rgb_times_half(true, [0, 1, 2, 3], 147), "unaligned"),
    ] {
        match varying::select_pixel(&f) {
            Err(Error::Unsupported(s)) => assert!(s.contains(want), "{s}"),
            other => panic!("expected `{want}`, got {other:?}"),
        }
    }
}

/// SMELT_VARY_OUT=DIR: write the run list's compiled programs (vertex + per-pixel, and the state words that come from
/// the compiler) as DIR/vary.json for pvr/tools/mkvary.py. Also the cap7/cap3 reference pairs (k20, k24, k27, v22).
#[test]
fn vary_run_list_out() {
    use smelt_shaderc::vertex::{self, Layout};
    let Ok(dir) = std::env::var("SMELT_VARY_OUT") else {
        return;
    };
    let runs: &[(&str, &str, &str, u8)] = &[
        // name, vertex .ll, fragment .ll, position attribute words
        ("v1_mv_sm", "vlit", "v24", 2),
        ("v2_mv_np", "vlit", "p_mov_np", 2),
        ("v3_mul_np_x", "vlit", "p_mul_np_x", 2),
        ("v4_mv_np_grad", "vgrad", "p_mov_np", 2),
        ("v5_mul_np_grad", "vgrad", "p_mul_np_x", 2),
        ("v6_mul_np_y", "vlit", "p_mul_np_y", 2),
        ("ref_k20", "vk20", "p_mov_np", 4),
        ("ref_k24", "vk20", "p_mul_np_x", 4),
        ("ref_k27", "vk20", "p_mul_np_y", 4),
    ];
    let j = |w: &[u32]| {
        format!(
            "[{}]",
            w.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",")
        )
    };
    let mut out = vec![];
    for &(name, vs, fs, pw) in runs {
        let v = compile(vs).unwrap();
        let vp = vertex::select_vertex(
            &v,
            &Layout {
                attr_words: vec![(0, pw)],
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{vs}: {e}"));
        let p =
            varying::select_pixel(&compile(fs).unwrap()).unwrap_or_else(|e| panic!("{fs}: {e}"));
        let (dma, iter) = if p.uniform.is_some() {
            (Some(0x1dc00), 0x1dc80)
        } else {
            (None, 0x1dc00)
        };
        let ie = varying::indirect_entry(
            0x1db80,
            dma,
            if p.uniform.is_some() { 3 } else { 0 },
            Some(iter),
            &p.state.issues,
        );
        let np = p
            .state
            .issues
            .iter()
            .any(|i| i.comps == 4 && !i.perspective);
        out.push(format!(
            "\"{name}\": {{\"vs\": {}, \"literals\": {}, \"literal_dma\": {}, \"outputs\": {}, \"input_words\": {}, \"pix\": {}, \"doutu_hi\": {}, \"douti\": {}, \"douti_at\": {iter}, \"ie\": {}, \"uniform\": {}, \"persp\": {}, \"noperspective\": {np}}}",
            j(&vp.words), j(&vp.literals), vp.literal_dma.unwrap_or(0), vp.outputs, vp.input_words, j(&p.words), p.doutu_hi,
            j(&varying::douti_block(&p.state.issues).unwrap()), j(&ie),
            p.uniform.map_or("null".into(), |u| format!("[{}, {}, {}]", u.offset, u.words, varying::dma_ctrl(u.words))),
            p.state.issues.iter().any(|i| i.perspective)
        ));
    }
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        Path::new(&dir).join("vary.json"),
        format!("{{{}}}\n", out.join(",\n")),
    )
    .unwrap();
}

/// Control flow after specialisation: a constant branch, a phi and a dead block lower to the plain move (k20 words);
/// a branch on a computed value is refused by name (if-conversion not done yet).
#[test]
fn constant_branches_folded() {
    let a = varying::select_pixel(&compile("p_cfg_const").unwrap()).unwrap();
    let b = varying::select_pixel(&compile("p_mov_np").unwrap()).unwrap();
    assert_eq!(a.words, b.words);
    // a branch on a computed condition with empty arms: if-converted to one select per lane
    let d = compile("p_cfg_dyn").unwrap();
    let sel = d
        .insts
        .iter()
        .filter(|i| matches!(i.op, smelt_shaderc::ir::Op::Select(..)))
        .count();
    assert_eq!(sel, 4);
}

/// The path walk against the source semantics: the same shader with K = 0, 1, 2, 3, 7 takes five different paths
/// (switch cases and default, a nested branch, two levels of phis, phis listing values of skipped blocks). The IR
/// interpreter must give the value the .ll computes on that path, before and after the passes.
#[test]
fn path_walk_interpreted() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    for k in [0u32, 1, 2, 3, 7] {
        let name = format!("p_cfg_k{k}");
        let ll = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/vary")
            .join(format!("{name}.ll"));
        let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pix_{name}.bc"));
        assert!(Command::new("clang")
            .args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"])
            .arg(&ll)
            .arg("-o")
            .arg(&out)
            .status()
            .unwrap()
            .success());
        let f = lower::lower_bytes(&std::fs::read(out).unwrap(), &name).unwrap();
        let g = passes::optimise(&f).unwrap();
        let key = f
            .insts
            .iter()
            .find_map(|i| match &i.op {
                Op::Input {
                    input: i @ Input::Varying { .. },
                    ..
                } => Some(i.clone()),
                _ => None,
            })
            .unwrap();
        for x in [0.75f32, -2.5, 4.0, 1e-3] {
            let r = match k {
                0 => x * 2.0,
                1 => x + 1.0,
                2 => (x - 3.0) * (x - 3.0),
                _ => x * x,
            };
            let t = if k == 0 { r + 10.0 } else { r };
            let mut env = Env::default();
            env.set(key.clone(), &[x.to_bits(), 0, 0, 0]);
            let a = run(&passes::scalarise(&f).unwrap(), &env, None).unwrap();
            let b = run(&g, &env, None).unwrap();
            assert_eq!(a, b, "{name}: passes changed the result");
            let got: Vec<u32> = (0..4)
                .map(|c| b.outputs[&(Output::Color { target: 0 }, c)])
                .collect();
            assert_eq!(
                got,
                vec![t.to_bits(), t.to_bits(), r.to_bits(), x.to_bits()],
                "{name} x={x}"
            );
        }
    }
}

/// Private memory and nested aggregates lowered by forwarding: the interpreter gives the .ll's values before and
/// after the passes.
#[test]
fn locals_and_nested_aggregates() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let ll = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vary/p_local.ll");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pix_p_local.bc");
    assert!(Command::new("clang")
        .args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"])
        .arg(&ll)
        .arg("-o")
        .arg(&out)
        .status()
        .unwrap()
        .success());
    let f = lower::lower_bytes(&std::fs::read(out).unwrap(), "p_local")
        .unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let key = f
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    for v in [[0.25f32, -1.5, 3.0, 9.0], [1e-3, 2.0, -0.75, 0.0]] {
        let mut env = Env::default();
        env.set(key.clone(), &v.map(f32::to_bits));
        let a = run(&passes::scalarise(&f).unwrap(), &env, None).unwrap();
        let b = run(&g, &env, None).unwrap();
        assert_eq!(a, b);
        let got: Vec<f32> = (0..4)
            .map(|c| f32::from_bits(b.outputs[&(Output::Color { target: 0 }, c)]))
            .collect();
        assert_eq!(got, vec![v[1], v[2] + 1.0, v[0] + v[0], v[2] * 2.0]);
    }
}

/// Op::Sample through lowering, the passes and the interpreter (own shader with the blur shape of 020335d65f): the
/// weighted sum of 4 explicit-LOD samples at computed coordinates, against the same sum computed here.
#[test]
fn texture_samples_interpreted() {
    use smelt_shaderc::interp::{run, Env, Texture};
    use smelt_shaderc::ir::{Input, Op, Output};
    let f = compile("p_blur4").unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let ns = g
        .insts
        .iter()
        .filter(|i| matches!(i.op, Op::Sample { .. }))
        .count();
    assert_eq!(ns, 16, "4 samples x 4 components");
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    let tex = Texture {
        width: 4,
        height: 4,
        texels: (0..16)
            .map(|k| [k as f32 / 16.0, (k % 4) as f32, (k / 4) as f32, 1.0])
            .collect(),
    };
    let tex_param = g
        .insts
        .iter()
        .find_map(|i| match i.op {
            Op::Sample { texture, .. } => Some(texture),
            _ => None,
        })
        .unwrap();
    let (d, w) = (
        [(-1.5f32, -0.5f32), (0.5, -1.5), (1.5, 0.5), (-0.5, 1.5)],
        [0.125f32, 0.25, 0.375, 0.25],
    );
    for uv in [[0.4f32, 0.6], [0.1, 0.9]] {
        let step = [0.25f32, 0.25];
        let mut env = Env::default();
        env.set(key.clone(), &[uv[0].to_bits(), uv[1].to_bits()]);
        env.buffers
            .insert(0, [step[0], step[1], 0.0, 0.0].map(f32::to_bits).to_vec());
        env.textures.insert(tex_param, tex.clone());
        let r = run(&g, &env, None).unwrap();
        let got: Vec<f32> = (0..4)
            .map(|c| f32::from_bits(r.outputs[&(Output::Color { target: 0 }, c)]))
            .collect();
        let mut want = [0f32; 4];
        for i in 0..4 {
            let x = tex.nearest(uv[0] + d[i].0 * step[0], uv[1] + d[i].1 * step[1], [0, 0]);
            for c in 0..4 {
                want[c] += x[c] * w[i];
            }
        }
        for c in 0..4 {
            assert!(
                (got[c] - want[c]).abs() < 1e-6,
                "{uv:?} c{c}: {} vs {}",
                got[c],
                want[c]
            );
        }
    }
}

/// Intrinsics of constants folded in lowering (any of a constant i8 compare, sqrt, fwidth = 0, half fmax), checked
/// in the interpreter: the folded program equals the expected values and the unfolded (scalarised) one.
#[test]
fn intrinsics_of_constants_folded() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let f = compile("p_fold").unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    let mut env = Env::default();
    env.set(key, &[7.5f32, 0.0, 0.0, 0.0].map(f32::to_bits));
    let a = run(&passes::scalarise(&f).unwrap(), &env, None).unwrap();
    let b = run(&g, &env, None).unwrap();
    assert_eq!(a, b);
    let got: Vec<f32> = (0..4)
        .map(|c| f32::from_bits(b.outputs[&(Output::Color { target: 0 }, c)]))
        .collect();
    assert_eq!(got, vec![7.5, 1.5, 0.0, 2.0]);
}

/// 8/16-bit integers kept zero-extended in I32 with masks and sign extension: wrapping mul/add, ashr, signed
/// compare, sext, zext + i16 mul + trunc, against the same arithmetic on Rust's u8/i8/u16.
#[test]
fn narrow_integers_interpreted() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let f = compile("p_narrow").unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    for x in [0u8, 7, 20, 85, 100, 200, 255] {
        let mut env = Env::default();
        env.set(key.clone(), &[x as f32, 0.0, 0.0, 0.0].map(f32::to_bits));
        let r = run(&g, &env, None).unwrap();
        let got: Vec<f32> = (0..4)
            .map(|c| f32::from_bits(r.outputs[&(Output::Color { target: 0 }, c)]))
            .collect();
        let a = x.wrapping_mul(3).wrapping_add(200u8);
        let t = ((a as u16).wrapping_mul(300)) as u8;
        let want = [
            a as i8 as f32,
            (a as i8 >> 2) as f32,
            ((a as i8) < 0) as u8 as f32,
            t as f32,
        ];
        assert_eq!(got, want, "x = {x}");
    }
}

/// saturate / clamp as max then min (INTR-NOTES 7) and half fabs, in the interpreter, against Rust's clamp/abs.
/// NaN is not tested: the GPU's NaN behaviour for these groups is not measured.
#[test]
fn saturate_and_clamp_interpreted() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let f = compile("p_clamp").unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    // halves, so that rounding them changes nothing
    for (x, y) in [(-0.5f32, -3.0f32), (0.25, 0.0), (0.75, 1.0), (3.0, 0.1875)] {
        let mut env = Env::default();
        env.set(key.clone(), &[x, y, 0.0, 0.0].map(f32::to_bits));
        let r = run(&g, &env, None).unwrap();
        let got: Vec<f32> = (0..4)
            .map(|c| f32::from_bits(r.outputs[&(Output::Color { target: 0 }, c)]))
            .collect();
        let want = [
            x.clamp(0.0, 1.0),
            y.clamp(-0.5, 0.25),
            x.abs(),
            (x * 2.0).clamp(0.0, 1.0),
        ];
        assert_eq!(got, want, "{x} {y}");
    }
}

/// The blur / downsample shape (centre + 3 groups of 4, each times one literal) is recognised with its sum order kept;
/// selection still refuses by name until the template generator lands.
#[test]
fn sample_sum_shape_recognised() {
    use smelt_shaderc::isel::{sample_sum, Axis, SumExpr};
    let g = passes::optimise(&compile("p_sum13").unwrap()).unwrap();
    let c = sample_sum(&g).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(c.samples.len(), 13);
    assert_eq!(c.lod, Some((0, 8)), "buffer 0, LoadBuf offset 8");
    assert!(matches!(
        c.samples[0].axes[0],
        Axis::Add {
            comp: 0,
            off_first: false,
            ..
        }
    ));
    let s = |i| Box::new(SumExpr::Sample(i));
    let add = |a, b| Box::new(SumExpr::Add(a, b));
    let lit = |w: f32| Box::new(SumExpr::Lit(w.to_bits()));
    let grp = |a, b, c, d, w| Box::new(SumExpr::Mul(add(add(add(s(a), s(b)), s(c)), s(d)), lit(w)));
    let want = SumExpr::Add(
        add(
            add(
                grp(5, 2, 7, 10, 0.125),
                Box::new(SumExpr::Mul(s(6), lit(0.125))),
            ),
            grp(3, 1, 9, 11, 0.0625),
        ),
        grp(4, 0, 8, 12, 0.03125),
    );
    assert_eq!(c.expr, want);
    assert!(
        smelt_shaderc::isel::select_fragment_prog(&g, smelt_shaderc::isel::FragTarget::RAWTRI)
            .is_err()
    );
}

/// In-place read (first read, single colour 0): lowered and interpreted; the read word comes from the INTR-NOTES 7
/// fields; selection refuses by name (the unpack after the read is not decoded); other shapes refused by name.
#[test]
fn in_place_read_first_only() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Output};
    use smelt_shaderc::isel::{first_tile_read, select_fragment_prog, tile_read_word, FragTarget};
    let g = passes::optimise(&compile("p_read").unwrap_or_else(|e| panic!("{e}"))).unwrap();
    let mut env = Env::default();
    let (d, c) = ([0.2f32, 0.4, 0.6, 1.0], [1.0f32, 0.0, 0.5, 0.25]);
    for k in 0..4u8 {
        env.inputs
            .insert((Input::ColorIn { target: 0 }, k), d[k as usize].to_bits());
    }
    env.buffers.insert(0, c.map(f32::to_bits).to_vec());
    let r = run(&g, &env, None).unwrap();
    for k in 0..4u8 {
        let want = d[k as usize] * 0.5 + c[k as usize] * 0.5;
        assert_eq!(r.outputs[&(Output::Color { target: 0 }, k)], want.to_bits());
    }
    assert_eq!(first_tile_read(&g, "BGRA8Unorm").unwrap(), 0x8020_08ac);
    assert_eq!(first_tile_read(&g, "RGBA8Unorm").unwrap(), 0x8020_08ac);
    assert!(first_tile_read(&g, "RGBA16Float")
        .unwrap_err()
        .to_string()
        .contains("RGBA16Float"));
    // words from the fields, as in the notes: R32F at offset 1, RGBA16F at 2 (2 words), destinations 1-3
    assert_eq!(tile_read_word(1, 1, 0).unwrap(), 0x8020_88ac);
    assert_eq!(tile_read_word(1, 1, 1).unwrap(), 0x8020_98ac);
    assert_eq!(tile_read_word(1, 1, 2).unwrap(), 0x8020_89ac);
    assert_eq!(tile_read_word(1, 1, 3).unwrap(), 0x8020_99ac);
    assert!(tile_read_word(1, 2, 0).is_err() && tile_read_word(0, 1, 4).is_err());
    assert!((4..8).all(|off| tile_read_word(off, 1, 0).is_err()), "bit 13 is the register's");
    let e = select_fragment_prog(&g, FragTarget::RAWTRI)
        .unwrap_err()
        .to_string();
    assert!(e.contains("in-place read") && e.contains("802008ac"), "{e}");
    // colour 1, a second read, a second attachment written: refused by name
    use smelt_shaderc::ir::Op;
    let with = |f: &dyn Fn(&mut smelt_shaderc::ir::Func)| {
        let mut h = g.clone();
        f(&mut h);
        first_tile_read(&h, "BGRA8Unorm").unwrap_err().to_string()
    };
    let set = |h: &mut smelt_shaderc::ir::Func, only_first: bool, t: u32| {
        for i in h.insts.iter_mut() {
            if let Op::Input {
                input: Input::ColorIn { target },
                comp,
            } = &mut i.op
            {
                if !only_first || *comp == 0 {
                    *target = t;
                }
            }
        }
    };
    assert!(with(&|h| set(h, false, 1)).contains("colour 1"));
    assert!(with(&|h| set(h, true, 1)).contains("second in-place read"));
    assert!(with(&|h| {
        for i in h.insts.iter_mut() {
            if let Op::Output {
                output: Output::Color { target },
                comp: 3,
                ..
            } = &mut i.op
            {
                *target = 1;
            }
        }
    })
    .contains("two attachments"));
}

/// Small branches on computed conditions whose arms only compute become selects (diamond and triangle), exact.
#[test]
fn small_branches_become_selects() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::Output;
    let g = passes::optimise(&compile("p_if").unwrap_or_else(|e| panic!("{e}"))).unwrap();
    for (x, y) in [
        (0.75f32, -0.25f32),
        (0.25, 0.5),
        (0.5, -0.0),
        (f32::NAN, f32::NAN),
        (1e30, -1e-40),
    ] {
        let mut env = Env::default();
        env.buffers
            .insert(0, [x, y, 0.0, 0.0].map(f32::to_bits).to_vec());
        let r = run(&g, &env, None).unwrap();
        let wr = if x > 0.5 { x * 2.0 } else { x * 0.5 };
        let ws = if y < 0.0 { -y } else { y };
        assert_eq!(
            r.outputs[&(Output::Color { target: 0 }, 0)],
            wr.to_bits(),
            "{x}"
        );
        assert_eq!(
            r.outputs[&(Output::Color { target: 0 }, 1)],
            ws.to_bits(),
            "{y}"
        );
    }
}

/// `h * (flag ? s.rgb * s.a : s.rgb), s.a`: the captured `s.rgb * (s.a * x + y) * z, s.a` (learn4, and blind at tile word 2 in learn8) with x and y made of
/// the draw's flag. In f32, so off by at most one: the program says so of itself. Another use of the flag or of the sample is another shader.
#[test]
fn premultiply_by_a_flag() {
    use smelt_shaderc::ir::{BinOp, Cmp, Input, Op, Output, Scalar, Soft, Stage, Ty};
    use smelt_shaderc::isel::{in_f32, BlockWord, ColourState};
    let (f32_, i32_, bool_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32), Ty::scalar(Scalar::Bool));
    // `alpha`: the channel premultiplied with; `flags`: the mask of each colour channel's flag; `test`: the comparison with 0; `bias`: from a buffer
    let build = |alpha: u8, masks: [u32; 3], test: Cmp, bias: bool| {
        let mut f = Func { name: "premul".into(), stage: Stage::Fragment, insts: vec![] };
        let k = |f: &mut Func, x: u32| f.push(i32_, Op::Const(vec![Some(x)]));
        let coord = [0, 1].map(|comp| f.push(f32_, Op::Input { input: Input::Varying { key: "uv".into(), flat: false, persp: false }, comp }));
        let at = k(&mut f, 0);
        let bias = if bias { f.push(f32_, Op::LoadBuf { binding: 2, offset: at }) } else { f.push(f32_, Op::Const(vec![Some(0.5f32.to_bits())])) };
        let s: Vec<_> = (0..4).map(|comp| f.push(f32_, Op::Sample { texture: 0, sampler: 0, coord, lod: None, bias: Some(bias), offset: None, comp })).collect();
        let at = k(&mut f, 148);
        let h = f.push(f32_, Op::LoadHalf { binding: 1, offset: at });
        for c in 0..3 {
            let (at, mask, zero) = (k(&mut f, 152), k(&mut f, masks[c]), k(&mut f, 0));
            let v = f.push(i32_, Op::Soft(Soft::LoadInt { binding: 1, bits: 8 }, vec![at]));
            let v = f.push(i32_, Op::Bin(BinOp::And, v, mask));
            let on = f.push(bool_, Op::Cmp(test, v, zero));
            let m = f.push(f32_, Op::Bin(BinOp::FMul, s[c], s[alpha as usize]));
            let v = f.push(f32_, Op::Select(on, m, s[c]));
            let v = f.push(f32_, Op::Bin(BinOp::FMul, h, v));
            f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: c as u8, val: v });
        }
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: 3, val: s[3] });
        passes::optimise(&f).unwrap()
    };
    let f = build(3, [1; 3], Cmp::INe, true);
    let one = 1f32.to_bits();
    for (blend, tile_word, names) in [(false, 0, vec!["learn4/out/f_pm_mad"]), (true, 0, vec!["learn4/out/f_pm_mad_bl"]), (false, 2, vec!["learn8/out/f_t2_pm_mad", "learn8/out/f_t3_pm_mad"]), (true, 2, vec!["learn8/out/f_t2_pm_mad_bl", "learn8/out/f_t3_pm_mad_bl"])] {
        let c = ColourState { tile_word, ..if blend { PREMUL } else { OPAQUE } };
        let p = varying::select_pixel_for(&f, &c).unwrap();
        for n in names {
            let Some(d) = capture(n) else { return };
            assert_eq!(pixel_words(&d, p.words.len()), (p.words.clone(), p.doutu_hi), "{n}");
            let i = varying::douti_block(&p.state.issues).unwrap();
            assert_eq!(words(&d, 0xda_0001_dc80, i.len()), i, "{n}");
        }
        let flag = |set| BlockWord::Flag { binding: 1, byte: 152, bits: 8, mask: 1, set };
        assert_eq!((p.block_reg, &p.block[..]), (12, &[flag([one, 0]), flag([0, one]), BlockWord::HalfToF32 { binding: 1, byte: 148 }, BlockWord::F32 { binding: 2, byte: 0 }][..]));
        assert!(in_f32(&p.block));
    }
    // a bias written in the shader is a constant of the block, here and in the shapes of one sample
    assert_eq!(varying::select_pixel_for(&build(3, [1; 3], Cmp::INe, false), &OPAQUE).unwrap().block[3], BlockWord::Bits(0.5f32.to_bits()));
    let mut g = sample_outputs(shape([0, 1, 2, 3], false), "a_uv", "b_col");
    let id = varying::select_pixel_for(&g, &OPAQUE).unwrap();
    assert!(!in_f32(&id.block));
    for i in &mut g.insts {
        if matches!(i.op, Op::LoadBuf { .. }) { i.op = Op::Const(vec![Some(0)]) }
    }
    let made = varying::select_pixel_for(&g, &OPAQUE).unwrap();
    assert_eq!((made.words, made.block), (id.words, vec![BlockWord::Bits(0); 2]));
    // another shader: refused by name
    let refusal = |f: &Func, c: &ColourState| varying::select_pixel_for(f, c).map(|p| p.words).unwrap_err().to_string();
    for (what, g) in [("another channel", build(0, [1; 3], Cmp::INe, true)), ("another flag for one channel", build(3, [1, 1, 2], Cmp::INe, true)), ("the flag the other way", build(3, [1; 3], Cmp::IEq, true))] {
        assert!(refusal(&g, &OPAQUE).contains("8/16-bit"), "{what}");
    }
    assert!(refusal(&f, &ColourState { format: "RGBA8Unorm", ..OPAQUE }).contains("BGRA8 only"));
}

/// A load behind a branch runs without it only where the CPU reads it for the draw: a fragment function, a constant offset. A kernel's bounds
/// check, and any computed offset, keep the branch and are refused by name.
#[test]
fn a_load_stays_behind_its_branch_on_the_gpu() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::Output;
    let g = passes::optimise(&compile("p_ifload").unwrap_or_else(|e| panic!("{e}"))).unwrap();
    for (x, want) in [(0.75f32, 9.0f32), (0.25, 0.25)] {
        let mut env = Env::default();
        env.buffers.insert(0, [x, 0.0, 0.0, 9.0].map(f32::to_bits).to_vec());
        assert_eq!(run(&g, &env, None).unwrap().outputs[&(Output::Color { target: 0 }, 0)], want.to_bits());
    }
    for n in ["p_ifload_dyn", "k_ifload"] {
        let e = compile(n).expect_err(n).to_string();
        assert!(e.contains("arm with memory access"), "{n}: {e}");
    }
}

/// Premultiplied over: the varying move form gets the blended write (capbl bl3), nothing else changes; other
/// programs and formats are refused by name.
#[test]
fn premultiplied_over_move_form() {
    use smelt_shaderc::isel::{premul_over_move, write_word_allowed};
    let p = varying::select_pixel(&compile("p_mov_np").unwrap()).unwrap();
    // iterator colour: f4b2286a in place of the write, nothing else changes [capbl bl3, capbl2 pc2]
    let w = premul_over_move(&p.words).unwrap();
    let d: Vec<usize> = (0..w.len()).filter(|&i| w[i] != p.words[i]).collect();
    assert_eq!(d, vec![w.len() - 2]);
    assert_eq!(w[w.len() - 2], 0xf4b2_286a);
    let a = varying::select_pixel(&compile("p_mul_np_x").unwrap()).unwrap();
    assert!(premul_over_move(&a.words).is_err());
    assert_eq!(write_word_allowed(0x8012_686a).unwrap(), 0x8012_6c6a);
    assert_eq!(write_word_allowed(0xf4b2_34aa).unwrap(), 0xf4b2_34aa);
    assert!(write_word_allowed(0x8000_0000).is_err());
}

/// mix(a, b, t) = fma(t, b - a, a) and llvm.fmuladd = fma (one rounding), scalar and v2, in the interpreter.
#[test]
fn mix_and_fmuladd_interpreted() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let f = compile("p_mix").unwrap_or_else(|e| panic!("{e}"));
    let g = passes::optimise(&f).unwrap();
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    for (x, y, z) in [(0.0f32, 1.0f32, 0.25f32), (-3.5, 2.0, 0.7), (0.1, 0.3, 1.0), (5.0, -1.0, 0.0)] {
        let mut env = Env::default();
        env.set(key.clone(), &[x, y, z, 0.0].map(f32::to_bits));
        let r = run(&g, &env, None).unwrap();
        let got: Vec<u32> = (0..4)
            .map(|c| r.outputs[&(Output::Color { target: 0 }, c)])
            .collect();
        let mix = |a: f32, b: f32, t: f32| t.mul_add(b - a, a);
        let want = [mix(x, y, z), x.mul_add(y, z), mix(x, y, z), mix(y, x, z)].map(f32::to_bits);
        assert_eq!(got, want, "{x} {y} {z}");
    }
}

/// Fragment dot: mul lane 1, fma lane 0, fma lanes 2, 3 (b22, capintr i_dot prefix chain, capintr2 s_dotord PASS:
/// lanes (2^24, -2^24, 0.5) give 0.5 and lanes (0.5, 2^24, -2^24) give 0, the measured R = 0x80, G = 0).
#[test]
fn fragment_dot_order_interpreted() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::{Input, Op, Output};
    let g = compile("p_dot").unwrap_or_else(|e| panic!("{e}"));
    let key = g
        .insts
        .iter()
        .find_map(|i| match &i.op {
            Op::Input {
                input: i @ Input::Varying { .. },
                ..
            } => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    let t = 16777216.0f32;
    for v in [[t, -t, 0.5, 1.0], [0.1f32, 0.3, -0.7, 1.0], [1.5, 2.25, 3.0, 0.5]] {
        let mut env = Env::default();
        env.set(key.clone(), &v.map(f32::to_bits));
        let r = run(&g, &env, None).unwrap();
        let got: Vec<u32> = (0..4).map(|c| r.outputs[&(Output::Color { target: 0 }, c)]).collect();
        let [x, y, z, w] = v;
        let d3 = |a: f32, b: f32, c: f32| c.mul_add(w, a.mul_add(w, b * w));
        let want = [d3(x, y, z), d3(z, x, y), x.mul_add(x, y * y), w.mul_add(w, z.mul_add(z, x.mul_add(x, y * y)))];
        assert_eq!(got, want.map(f32::to_bits), "{v:?}");
        if v[0] == t {
            assert_eq!((f32::from_bits(got[0]), f32::from_bits(got[1])), (0.5, 0.0));
        }
    }
}

/// iOS's colour x texel x factor with its roundings to half (8ff2dc). `leave` names one of them, or another change, that is not iOS's.
fn rounded_product(factor: bool, leave: &str) -> Func {
    use smelt_shaderc::ir::{BinOp, Input, Op, Output, Scalar, Soft, Stage, Ty};
    let (f32_, i32_) = (Ty::scalar(Scalar::F32), Ty::scalar(Scalar::I32));
    let mut f = Func { name: "rounded_product".into(), stage: Stage::Fragment, insts: vec![] };
    let mut var = |f: &mut Func, key: &str, comp| f.push(f32_, Op::Input { input: Input::Varying { key: key.into(), flat: false, persp: leave == "perspective" }, comp });
    let uv = [0, 1].map(|c| var(&mut f, "a_uv", c));
    let col = [0, 1, 2, 3].map(|c| var(&mut f, "b_colour", c));
    let at = f.push(i32_, Op::Const(vec![Some(0)]));
    let bias = f.push(f32_, Op::LoadBuf { binding: 2, offset: at });
    let at = f.push(i32_, Op::Const(vec![Some(148)]));
    let h = f.push(f32_, Op::LoadHalf { binding: 1, offset: at });
    let round = |f: &mut Func, v, what: &str| if leave == what { v } else { f.push(f32_, Op::Soft(Soft::RoundHalf, vec![v])) };
    let mut out = vec![];
    for k in 0..4 {
        let from = if leave == "alpha" { 3 } else if leave == "order" { 2 - k.min(2) } else { k };
        let s = f.push(f32_, Op::Sample { texture: 3, sampler: 0, coord: uv, lod: None, bias: Some(bias), offset: None, comp: from as _ });
        let (s, c) = (round(&mut f, s, "texel"), round(&mut f, col[k], "colour"));
        let p = f.push(f32_, Op::Bin(BinOp::FMul, c, s));
        let v = if factor && (k < 3 || leave == "factor on alpha") && !(k == 1 && leave == "factor on green") {
            let p = round(&mut f, p, "product");
            f.push(f32_, Op::Bin(BinOp::FMul, h, p))
        } else {
            p
        };
        out.push(if leave == "output" { f.push(f32_, Op::Soft(Soft::RoundHalf, vec![v])) } else { v });
    }
    for (comp, &val) in out.iter().enumerate() {
        f.push(Ty { s: Scalar::I32, lanes: 0 }, Op::Output { output: Output::Color { target: 0 }, comp: comp as _, val });
    }
    f
}

/// The program is the vendor's for a shader of ours that says the same (twins4), whole; any rounding less or elsewhere, and any other state, is refused.
#[test]
fn a_product_rounded_before_its_factor() {
    if !smelt_shaderc::captured::for_tests() {
        return eprintln!("SKIPPED: no $PVRSP/captured");
    }
    use smelt_shaderc::isel::{Blend, BlockWord, ColourState, ROUNDED_PRODUCT_BLOCK_REG as REG};
    let over = Some(Blend { src_rgb: 1, dst_rgb: 5, op_rgb: 0, src_a: 1, dst_a: 5, op_a: 0 });
    let state = |blend, tile_word| ColourState { format: "BGRA8Unorm", blend, write_mask: 0xf, tile_word };
    let h = BlockWord::HalfToF32 { binding: 1, byte: 148 };
    for (blend, name) in [(over, "plain_cs_xr_f_bl_h0921"), (None, "plain_cs_xr_f_h0921")] {
        let p = varying::select_pixel_for(&rounded_product(true, ""), &state(blend, 2)).unwrap();
        // the factor where the program multiplies by it, the flag of the XR decoding 0, the bias behind it
        assert_eq!((p.block_reg, p.block.len(), p.block[0], p.block[6], p.block[7]), (REG, 15, h, BlockWord::Bits(0), BlockWord::F32 { binding: 2, byte: 0 }));
        // the sample reads its bias where the block has it (bits of the register: SOLVER-NOTES, 181 captures)
        let bias: u32 = [10, 8, 11, 6, 12, 13].iter().enumerate().map(|(i, b)| (p.words[4] >> b & 1) << i).sum();
        assert_eq!((p.words[4], bias), (0xc040_1120, REG + 7));
        let e = varying::select_pixel_for(&rounded_product(false, ""), &state(blend, 2)).unwrap_err().to_string();
        assert!(e.contains("half-rounding"), "without a factor nothing was captured: {e}");
        let Some(dump) = std::env::var("PVRSP").ok().map(|d| PathBuf::from(d).join(format!("twins4/out/{name}.va.ta3d"))).filter(|p| p.exists()) else {
            eprintln!("SKIPPED the capture {name}");
            continue;
        };
        let d = load_dump(&dump);
        let e = words(&d, IE, 4);
        let start = words(&d, 0xda_0000_0000 + ((e[0] as u64 & 0x7fff_ffff) << 4), 2);
        assert_eq!(words(&d, 0xe0_0000_0000 + ((start[0] as u64) << 2), p.words.len()), p.words, "{name}");
        let it = varying::douti_block(&p.state.issues).unwrap();
        assert_eq!((start[1], &words(&d, 0xda_0000_0000 + e[3] as u64, it.len())), (p.doutu_hi, &it), "{name}: temporaries and iterators");
        assert_eq!(p.block[11..], words(&d, 0x80_0040_3000, 4).into_iter().map(BlockWord::Bits).collect::<Vec<_>>()[..], "{name}: the literals");
        eprintln!("{name}: the captured program, {} words", p.words.len());
    }
    for leave in ["texel", "colour", "product", "output", "alpha", "order", "perspective", "factor on alpha", "factor on green"] {
        let e = varying::select_pixel_for(&rounded_product(true, leave), &state(over, 2)).unwrap_err().to_string();
        assert!(e.contains("half-rounding"), "{leave}: {e}");
    }
    for (s, why) in [(state(over, 0), "tile word 0"), (ColourState { format: "RGBA8Unorm", ..state(over, 2) }, "RGBA8"), (ColourState { write_mask: 7, ..state(over, 2) }, "write mask 7"), (state(Some(Blend { dst_rgb: 1, ..over.unwrap() }), 2), "added")] {
        assert!(varying::select_pixel_for(&rounded_product(true, ""), &s).is_err(), "{why}");
    }
}
