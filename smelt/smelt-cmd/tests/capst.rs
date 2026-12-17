//! capst (2026-12-18, DRAWS-NOTES): A8/RG8 image entries, optimal-image refusal, first-draw ISPA bit 25 and the
//! Metal blend rules, against $PVRSP/capst/out (textures, check=tex) and out.run1 (the rest), read at run time
//! (vendor data, never in git). Skipped when PVRSP or the captures are absent.
use smelt_cmd::mtlstate::*;
use smelt_cmd::passes::AttFormat;
use smelt_cmd::texstate::sampled_image;

fn load(p: &str) -> Option<Vec<(u64, Vec<u8>)>> {
    let d = std::fs::read(p).ok()?;
    let (mut o, mut v) = (0, Vec::new());
    let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
    while o + 24 <= d.len() {
        let (va, n) = (q(o), q(o + 8) as usize);
        v.push((va, d[o + 24..o + 24 + n].to_vec()));
        o += 24 + n;
    }
    Some(v)
}
fn rd(m: &[(u64, Vec<u8>)], a: u64, n: usize) -> Vec<u32> {
    let (va, x) = m.iter().find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64).expect("mapped");
    let o = (a - va) as usize;
    (0..n).map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap())).collect()
}
fn image_entry(m: &[(u64, Vec<u8>)]) -> Vec<u32> {
    let d = rd(m, 0x80_0002_0c00, 1)[0];
    rd(m, 0xf0_0000_0000 + 16 * d as u64, 8)
}

#[test]
fn capst_images() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    // (job, Metal pixel format, row pitch; None = optimal)
    for (n, mf, pitch) in [("a_a8_lin", 1, Some(16)), ("a_rg8_lin", 30, Some(32)), ("a_a8_opt", 1, None), ("a_rg8_opt", 30, None),
                           ("b_bgra8_8", 80, None), ("b_bgra8_16", 80, None), ("b_bgra8_32", 80, None),
                           ("b_rgba16f_8", 115, None), ("b_rgba16f_16", 115, None), ("b_rgba16f_32", 115, None)] {
        let Some(m) = load(&format!("{sp}/capst/out/{n}.va.ta3d")) else { continue };
        seen += 1;
        let got = image_entry(&m);
        let size: u32 = n.rsplit('_').next().unwrap().parse().unwrap_or(16);
        let (f, swz) = texture_from_metal(mf, "rgba").unwrap();
        let va = got[2] as u64 | ((got[3] & 0xff) as u64) << 32; // operand: the vendor's allocation
        match sampled_image(size, size, va, f, &swz, pitch) {
            Ok(w) => assert_eq!(got, w.to_vec(), "{n}"),
            Err(e) => {
                // optimal >= 8x8: still refused; the entry has no VA (+8 = 0x10000000), +0xc 2 values
                assert!(pitch.is_none() && e.contains("no VA"), "{n}: {e}");
                assert_eq!(got[2], 0x1000_0000, "{n} +8");
                assert!([0x4000_2000, 0x4000_a000].contains(&got[3]), "{n} +0xc");
                // +0 and +4 follow the plain rule all the same
                let w = sampled_image(size, size, 0, f, &swz, Some(size * f.bpp().unwrap())).unwrap();
                assert_eq!([got[0], got[1]], [w[0] & !7 | 1, w[1]], "{n} +0/+4");
            }
        }
    }
    if seen == 0 { eprintln!("skipped: no capst captures under {sp}"); }
}

#[test]
fn capst_first_draw_blend() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let b = |e: bool, s, d, sa, da, mask| MtlBlend { enabled: e, src_rgb: s, dst_rgb: d, src_a: sa, dst_a: da, op_rgb: 0, op_a: 0, write_mask: mask };
    use AttFormat::*;
    // (job, consts, format, Metal blend of the (only / first) pipeline, expected ISPA bit 25)
    let jobs = [
        ("c_clr_32x32", 0x80_0037_5000u64, Rgba8, b(false, 1, 0, 1, 0, 15), Some(false)),
        ("d_b3_first", 0x80_0037_5000, Rgba8, b(true, 1, 5, 1, 5, 15), Some(true)),
        ("d_b1_first", 0x80_0037_5000, Rgba8, b(true, 4, 5, 1, 5, 15), Some(true)),
        ("e_r32f_m15", 0x80_0037_5000, R32f, b(false, 1, 0, 1, 0, 15), Some(false)),
        ("e_r32f_m1", 0x80_0037_5000, R32f, b(false, 1, 0, 1, 0, 8), Some(true)),
        ("e_r32f_m1add", 0x80_0037_5000, R32f, b(true, 1, 1, 1, 1, 8), Some(true)),
        ("e_r32f_m1add2", 0x80_0037_5000, R32f, b(true, 1, 1, 1, 1, 8), Some(true)),
        ("f_bgra8_b4", 0x80_0037_5000, Bgra8, b(true, 2, 3, 1, 0, 15), Some(true)),
        ("f_bgra8_b5", 0x80_0037_5000, Bgra8, b(true, 8, 0, 1, 0, 15), Some(true)),
        ("f_bgra8_b7", 0x80_0037_5000, Bgra8, b(true, 0, 5, 0, 5, 15), None), // erase: refused (DMA form)
        ("g_f16_pm50", 0x80_0037_8000, Rgba16f, b(true, 1, 5, 1, 5, 15), Some(true)),
        ("g_f16_pm25", 0x80_0037_8000, Rgba16f, b(true, 1, 5, 1, 5, 15), Some(true)),
    ];
    let mut seen = 0;
    for (n, consts, fmt, mb, want) in jobs {
        let Some(m) = load(&format!("{sp}/capst/out.run1/{n}.va.ta3d")) else { continue };
        seen += 1;
        let ispa = rd(&m, consts + 0x118, 1)[0];
        assert_eq!(ispa & !(1 << 25), smelt_cmd::draws::ISPA, "{n}");
        let r = blend_for_attachment(&mb, fmt, 0);
        match want {
            None => { assert!(r.is_err(), "{n}"); assert!(ispa >> 25 & 1 == 1, "{n}"); }
            Some(bit) => {
                let on = match r.unwrap_or_else(|e| panic!("{n}: {e}")) {
                    AttBlend::Plain(Blend::Off) => false,
                    AttBlend::Plain(Blend::PremulOver) | AttBlend::Programmed => true,
                    x => panic!("{n}: {x:?}"),
                };
                assert_eq!((on, ispa >> 25 & 1 == 1), (bit, bit), "{n}");
            }
        }
        // the same tuples on c1/c2 stay refused (captured on c0 only)
        if want == Some(true) && fmt != Rgba8 && fmt != Bgra8 { assert!(blend_for_attachment(&mb, fmt, 2).is_err(), "{n} c2"); }
    }
    if seen == 0 { eprintln!("skipped: no capst captures under {sp}"); }
}

#[test]
fn metal_textures() {
    use smelt_cmd::texstate::Format;
    assert_eq!(texture_from_metal(1, "rgba").unwrap(), (Format::R8, "000r".into()));
    assert_eq!(texture_from_metal(1, "aaaa").unwrap(), (Format::R8, "rrrr".into()));
    assert_eq!(texture_from_metal(30, "rgba").unwrap(), (Format::Rg8, "rgba".into()));
    assert!(texture_from_metal(204, "rgba").is_err());
}

#[test]
fn capfmt_targets() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let pm = MtlBlend { enabled: true, src_rgb: 1, dst_rgb: 5, src_a: 1, dst_a: 5, op_rgb: 0, op_a: 0, write_mask: 15 };
    let mut seen = 0;
    for (n, mf, blended) in [("a2b10_o1", 90, None), ("a2b10_o2", 90, None), ("a2b10_pmclr", 90, Some(0x118)), ("a2b10_pmdraw", 90, Some(0x2a8)),
                             ("a2r10_o1", 94, None), ("a2r10_o2", 94, None), ("a2r10_pmclr", 94, Some(0x118)), ("a2r10_pmdraw", 94, Some(0x2a8))] {
        let Some(m) = load(&format!("{sp}/capfmt/out/{n}.va.ta3d")) else { continue };
        seen += 1;
        let t = target10_from_metal(mf).unwrap();
        let st = rd(&m, 0xf0_4001_1000, 5);
        assert_eq!((st[0] & 0x07ff_ffff, st[4]), (t.image_state0_low, t.image_state_10), "{n} target state");
        assert_eq!(rd(&m, 0xec_0000_0004, 1)[0], t.ec_word, "{n} ec");
        if let Some(o) = blended {
            assert_eq!(rd(&m, 0x80_0037_6000 + o, 1)[0], smelt_cmd::draws::ISPA | 1 << 25, "{n} ISPA");
            assert_eq!(blend_for_target10(&pm, 0), Ok(AttBlend::Programmed));
        }
    }
    if let Some(m) = load(&format!("{sp}/capfmt/out/r32f_add.va.ta3d")) {
        seen += 1;
        assert_eq!(rd(&m, 0x80_0037_52a8, 1)[0], smelt_cmd::draws::ISPA | 1 << 25);
        let add = MtlBlend { src_rgb: 1, dst_rgb: 1, src_a: 1, dst_a: 1, ..pm };
        assert_eq!(blend_for_attachment(&add, AttFormat::R32f, 0), Ok(AttBlend::Programmed));
        assert_eq!(blend_for_attachment(&MtlBlend { src_a: 1, dst_a: 0, write_mask: 8, ..add }, AttFormat::R32f, 0), Ok(AttBlend::Programmed));
        assert!(blend_for_attachment(&add, AttFormat::R32f, 2).is_err());
    }
    assert!(blend_for_target10(&MtlBlend { src_rgb: 4, ..pm }, 0).is_err());
    if seen == 0 { eprintln!("skipped: no capfmt captures under {sp}"); }
}
