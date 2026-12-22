//! pvrtex blocks against vendor dumps, word for word. Vendor bytes stay in the scratchpad: SMELT_CAP23 = cap23 fit
//! `out` folder (b_none, b_u), SMELT_K02 = rawtex k02rep folder (tri_va.bin of the q/g runs). Skipped when unset.
use smelt_cmd::texstate::{Allocator, Format, Sampler};
use smelt_platform::pvrtex::*;
use smelt_shaderc::sample::{Coord, Form, Lod, Use};
use std::collections::BTreeMap;

fn load(p: &std::path::Path, hdr: usize) -> BTreeMap<u64, Vec<u32>> {
    let d = std::fs::read(p).unwrap();
    let (mut o, mut m) = (0, BTreeMap::new());
    let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
    while o + hdr <= d.len() {
        let (va, n) = (q(o), q(o + 8) as usize);
        o += hdr;
        m.insert(va, d[o..o + n].chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect());
        o += n;
    }
    m
}
fn rd(m: &BTreeMap<u64, Vec<u32>>, va: u64, n: usize) -> Vec<u32> {
    let (b, w) = m.range(..=va).next_back().unwrap();
    let i = ((va - b) / 4) as usize;
    w[i..i + n].to_vec()
}
fn form(lod: Lod) -> Form { Form { coord: Coord::Varying, lod, use_: Use::Output, textures: 1, offset: (0, 0), binding: 0 } }

#[test]
fn cap23_program_desc_and_entries() {
    let Ok(dir) = std::env::var("SMELT_CAP23") else { eprintln!("SMELT_CAP23 not set, skipped"); return };
    for (name, lod) in [("b_none", Lod::None), ("b_u", Lod::Bias { slot: 1 })] {
        let m = load(&std::path::Path::new(&dir).join(format!("{name}.va.ta3d")), 24);
        let (prog, dma) = program(&form(lod)).unwrap();
        assert_eq!(rd(&m, 0xe0_0024_9600, prog.len()), prog, "{name} program");
        assert_eq!((dma.src_off, dma.dst_shared, dma.words), (0, 0, 2));
        let pair = rd(&m, 0x80_0002_0c00, 2);
        let mut a = Allocator::default();
        let (ii, iva) = a.image().unwrap();
        let (si, sva) = a.sampler().unwrap();
        assert_eq!(pair, vec![ii, si], "{name} descriptor pair");
        // 4x4 RGBA8 optimal image (textiling=0): the texels' VA from the dumped entry, the rest built
        let got = rd(&m, iva, 8);
        let va = got[2] as u64 | ((got[3] & 0xff) as u64) << 32;
        let img = smelt_cmd::texstate::sampled_image(4, 4, va, Format::Rgba8, "rgba", None).unwrap();
        assert_eq!(got, img.to_vec(), "{name} image entry");
        assert_eq!(rd(&m, sva, 4), smelt_cmd::texstate::sampler(&Sampler { aniso: 1, border: 4, ..Default::default() }).unwrap().to_vec(), "{name} sampler");
    }
}

#[test]
fn k02_guest_entries() {
    let Ok(dir) = std::env::var("SMELT_K02") else { eprintln!("SMELT_K02 not set, skipped"); return };
    let m = load(&std::path::Path::new(&dir).join("tri_va.bin"), 24);
    // g2 (own_img.set): 4x4 linear RGBA8 at 0x8000371000, 16-byte rows, sampler as the vendor's; pair 0x1002/0x04000ffe
    let tex = GuestTexture { buf_va: 0x80_0037_1000, buf_size: 0x1000, offset: 0, width: 4, height: 4, format: Format::Rgba8, pitch: 16, levels: 1 };
    let d = plan(&form(Lod::None), &tex, "rgba", &Sampler { aniso: 1, border: 4, ..Default::default() }, &mut Allocator::default()).unwrap();
    assert_eq!(d.image, [0x1806_029c, 0xc00, 0x37_1000, 0x4000_c080, 0, 0, 0, 0]); // own_img.set, ran in g2 (PASS)
    assert_eq!(rd(&m, d.sampler_va, 4), d.sampler.to_vec(), "sampler entry of k02");
    assert_eq!(rd(&m, 0x80_0002_0c00, 2), d.desc_pair.to_vec(), "descriptor pair of k02");
}

#[test]
fn refusals() {
    let mut f = form(Lod::None);
    f.coord = Coord::Computed;
    assert!(program(&f).is_err());
    let tex = GuestTexture { buf_va: 0x80_0037_1000, buf_size: 0x1000, offset: 0, width: 4, height: 4, format: Format::Rgba8, pitch: 16, levels: 2 };
    assert!(plan(&form(Lod::None), &tex, "rgba", &Sampler::default(), &mut Allocator::default()).is_err());
}

fn dummy_pixel_program(block: Vec<smelt_shaderc::isel::BlockWord>, uniform: Option<smelt_shaderc::varying::UniformDma>) -> smelt_shaderc::varying::PixelProgram {
    smelt_shaderc::varying::PixelProgram {
        words: vec![],
        doutu_hi: 0,
        state: smelt_shaderc::varying::State { issues: vec![], st14_bit31: false },
        uniform,
        block,
        block_reg: smelt_shaderc::isel::FIN_BLOCK_REG,
    }
}

#[test]
fn block_word_mapping_and_commit() {
    use smelt_cmd::draws::{BoundBuf, ConstBlock, ConstSrc};
    use smelt_shaderc::isel::BlockWord;
    use smelt_shaderc::varying::UniformDma;

    let bw_f32 = BlockWord::F32 { binding: 1, byte: 4 };
    let bw_h0 = BlockWord::HalfToF32 { binding: 2, byte: 2 };
    let bw_h1 = BlockWord::HalfToF32 { binding: 2, byte: 6 };
    assert_eq!(const_src(BlockWord::Bits(7)), ConstSrc::Bits(7));
    assert_eq!(const_src(bw_f32), ConstSrc::F32 { binding: 1, byte: 4 });
    assert_eq!(const_src(bw_h0), ConstSrc::HalfToF32 { binding: 2, byte: 2 });
    assert_eq!(
        const_block(&[bw_f32, bw_h0, bw_h1]),
        ConstBlock {
            words: vec![
                ConstSrc::F32 { binding: 1, byte: 4 },
                ConstSrc::HalfToF32 { binding: 2, byte: 2 },
                ConstSrc::HalfToF32 { binding: 2, byte: 6 },
            ],
        }
    );

    let mut b1 = [0u8; 16];
    let bias_bits = (-1.25f32).to_bits();
    b1[4..8].copy_from_slice(&bias_bits.to_le_bytes());
    let mut b2 = [0u8; 8];
    b2[2..4].copy_from_slice(&0x3800u16.to_le_bytes()); // 0.5f16 -> 0x3f00_0000
    b2[6..8].copy_from_slice(&0x3c00u16.to_le_bytes()); // 1.0f16 -> 0x3f80_0000

    let bound = |i: u32| match i {
        1 => Some(BoundBuf { bytes: &b1, gpu_writable: false }),
        2 => Some(BoundBuf { bytes: &b2, gpu_writable: false }),
        _ => None,
    };

    let prog = dummy_pixel_program(vec![bw_f32, bw_h0, bw_h1], None);
    let committed = commit_pixel_block(&prog, &bound).unwrap();
    assert_eq!(committed, vec![bias_bits, 0x3f00_0000, 0x3f80_0000]);

    // Refusals: unbound binding
    let p_unbound = dummy_pixel_program(vec![BlockWord::F32 { binding: 9, byte: 0 }], None);
    assert!(commit_pixel_block(&p_unbound, &bound).is_err());

    // Refusals: gpu_writable == true
    let bound_writable = |i: u32| (i == 1).then_some(BoundBuf { bytes: &b1, gpu_writable: true });
    assert!(commit_pixel_block(&dummy_pixel_program(vec![bw_f32], None), &bound_writable).is_err());

    // Refusals: misaligned offset (F32 at 2, HalfToF32 at 1)
    assert!(commit_pixel_block(&dummy_pixel_program(vec![BlockWord::F32 { binding: 1, byte: 2 }], None), &bound).is_err());
    assert!(commit_pixel_block(&dummy_pixel_program(vec![BlockWord::HalfToF32 { binding: 2, byte: 1 }], None), &bound).is_err());

    // Refusals: out-of-range
    assert!(commit_pixel_block(&dummy_pixel_program(vec![BlockWord::F32 { binding: 1, byte: 16 }], None), &bound).is_err());
    assert!(commit_pixel_block(&dummy_pixel_program(vec![BlockWord::HalfToF32 { binding: 2, byte: 8 }], None), &bound).is_err());

    // Refusals: empty block
    assert!(commit_pixel_block(&dummy_pixel_program(vec![], None), &bound).is_err());

    // Refusals: prog.uniform.is_some()
    let p_uni = dummy_pixel_program(vec![bw_f32], Some(UniformDma { binding: 1, offset: 4, words: 1 }));
    assert!(commit_pixel_block(&p_uni, &bound).is_err());
}

fn make_fin_rgb_func(bias_binding: u32, bias_byte: u32, h_binding: u32, h_byte: u32) -> smelt_shaderc::ir::Func {
    use smelt_shaderc::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage, Ty};

    let mut f = Func { name: "fin_rgb".into(), stage: Stage::Fragment, insts: vec![] };
    let f32_ty = Ty::scalar(Scalar::F32);
    let i32_ty = Ty::scalar(Scalar::I32);
    let uv = || Input::Varying { key: "uv".into(), flat: false, persp: true };
    let u = f.push(f32_ty, Op::Input { input: uv(), comp: 0 });
    let v = f.push(f32_ty, Op::Input { input: uv(), comp: 1 });

    let bias_off = f.push(i32_ty, Op::Const(vec![Some(bias_byte)]));
    let bias = f.push(f32_ty, Op::LoadBuf { binding: bias_binding, offset: bias_off });
    let h_off = f.push(i32_ty, Op::Const(vec![Some(h_byte)]));
    let h = f.push(f32_ty, Op::LoadHalf { binding: h_binding, offset: h_off });

    let sample = |f: &mut Func, comp: u8| {
        f.push(f32_ty, Op::Sample { texture: 0, sampler: 0, coord: [u, v], lod: None, bias: Some(bias), offset: None, comp })
    };
    let sr = sample(&mut f, 0);
    let sg = sample(&mut f, 1);
    let sb = sample(&mut f, 2);
    let sa = sample(&mut f, 3);

    let mr = f.push(f32_ty, Op::Bin(BinOp::FMul, h, sr));
    let mg = f.push(f32_ty, Op::Bin(BinOp::FMul, h, sg));
    let mb = f.push(f32_ty, Op::Bin(BinOp::FMul, h, sb));
    for (comp, val) in [(0u8, mr), (1, mg), (2, mb), (3, sa)] {
        f.push(Ty::NONE, Op::Output { output: Output::Color { target: 0 }, comp, val });
    }
    f
}

#[test]
fn fin_pixel_program_to_frag_job() {
    use smelt_cmd::draws::{BoundBuf, Dma, Src};
    use smelt_shaderc::isel::BlockWord;
    use smelt_shaderc::varying::{self, UniformDma};

    let func = make_fin_rgb_func(1, 4, 2, 6);
    let prog = varying::select_pixel(&func).unwrap();
    assert!(prog.uniform.is_none());
    assert_eq!(
        prog.block,
        vec![BlockWord::F32 { binding: 1, byte: 4 }, BlockWord::HalfToF32 { binding: 2, byte: 6 }]
    );

    let mut b1 = [0u8; 16];
    let bias_bits = (-0.5f32).to_bits();
    b1[4..8].copy_from_slice(&bias_bits.to_le_bytes());
    let mut b2 = [0u8; 16];
    b2[6..8].copy_from_slice(&0x3800u16.to_le_bytes()); // 0.5f16 -> 0x3f00_0000

    let bound = |i: u32| match i {
        1 => Some(BoundBuf { bytes: &b1, gpu_writable: false }),
        2 => Some(BoundBuf { bytes: &b2, gpu_writable: false }),
        _ => None,
    };
    let committed = commit_pixel_block(&prog, &bound).unwrap();
    assert_eq!(committed, vec![bias_bits, 0x3f00_0000]);

    let block_va = 0x80_0037_2000;
    let desc_va = 0x80_0002_0c00;
    let shared_lits = vec![0x5555_5556, 0x3f00_0000, 0x3f80_0000, 6, 0, 0];
    let draw = fin_frag_job(&prog, block_va, desc_va, shared_lits.clone(), 6).unwrap();

    assert_eq!(
        draw.frag,
        vec![
            Dma { src: Src::Va(block_va), dst: 7, words: 2 },
            Dma { src: Src::Va(desc_va), dst: 0, words: 7 },
        ]
    );
    assert!(!draw.frag_doutu);
    assert_eq!(draw.lits.len(), 1);
    assert_eq!(draw.lits[0], shared_lits);
    assert_eq!(draw.vs_outputs, 6);

    // Refusals: block.len() != 2
    let mut p_one = prog.clone();
    p_one.block.pop();
    assert!(fin_frag_job(&p_one, block_va, desc_va, shared_lits.clone(), 6).is_err());

    let mut p_three = prog.clone();
    p_three.block.push(BlockWord::F32 { binding: 1, byte: 0 });
    assert!(fin_frag_job(&p_three, block_va, desc_va, shared_lits.clone(), 6).is_err());

    // Refusals: a program that reads its block elsewhere (the varying multiply form reads it at sh0)
    let mut p_reg = prog.clone();
    p_reg.block_reg = 0;
    assert!(fin_frag_job(&p_reg, block_va, desc_va, shared_lits.clone(), 6).unwrap_err().contains("sh0"));

    // Refusals: uniform.is_some()
    let mut p_uni = prog;
    p_uni.uniform = Some(UniformDma { binding: 1, offset: 4, words: 1 });
    assert!(fin_frag_job(&p_uni, block_va, desc_va, shared_lits, 6).is_err());
}
