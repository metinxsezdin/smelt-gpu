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
                // optimal >= 8x8: still refused; VA in 0xec table entry 1 (+8 = 0x10000000), +0xc 2 values
                assert!(pitch.is_none() && e.contains("0xec table"), "{n}: {e}");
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
        ("f_bgra8_b7", 0x80_0037_5000, Bgra8, b(true, 0, 5, 0, 5, 15), Some(true)), // erase: alpha-only DMA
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
                    AttBlend::Plain(Blend::PremulOver) | AttBlend::Programmed | AttBlend::ProgrammedAlphaOnly => true,
                    x => panic!("{n}: {x:?}"),
                };
                assert_eq!((on, ispa >> 25 & 1 == 1), (bit, bit), "{n}");
            }
        }
        // the same tuples on c1/c2 stay refused (captured on c0 only)
        if want == Some(true) && fmt == Rgba16f { assert!(blend_for_attachment(&mb, fmt, 2).is_err(), "{n} c2"); }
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

/// The 10-bit targets built by build.rs (desc::Format::A2b10g10r10 / A2r10g10b10), every built buffer block and USC
/// bit patch against the capfmt va dumps word for word (the commands are not in a va dump). The format words (target
/// state, FBC entry, SPM state, and the layout behind the PDS addresses: 8-byte SPM pixels) must be right. The
/// words that still differ are the captri job's own (two draws, float colours, its clear program: constants, VDM,
/// state record, TDM stream, bg/eot PDS data); they must differ identically for A2B10G10R10 and A2R10G10B10, so no
/// format-dependent word is left.
#[test]
fn capfmt_targets_built() {
    use smelt_cmd::{build, Desc, Format, Target, Tiling};
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let diffs = |m: &[(u64, Vec<u8>)], f: Format| -> Vec<String> {
        let mut d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Optimal, format: f });
        assert!(build(&d, &[0; 0xf8 / 4], 0).is_ok(), "10-bit built (3D +0xf8 measured, capmix2 l_fmt_*)");
        d.force = true;
        let b = build(&d, &[0; 0xf8 / 4], 0).expect("build");
        let mapped = |a: u64, n: usize| m.iter().any(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64);
        let mut v = Vec::new();
        let mut checked = 0;
        for p in &b.mem {
            let n = p.block.words.len();
            if !mapped(p.va, n) { continue; } // copy source state, TDM PDS data: not in the dump
            checked += 1;
            for (i, (g, w)) in rd(m, p.va, n).iter().zip(&p.block.words).enumerate() {
                if g != w { v.push(format!("{} {:#x} +{:#x}: {:08x} built {:08x}", p.block.name, p.va, 4 * i, g, w)); }
            }
        }
        for bp in b.bits.iter().filter(|bp| mapped(bp.va, 1)) {
            let g = rd(m, bp.va, 1)[0];
            if g & bp.mask != bp.value & bp.mask { v.push(format!("USC bits {:#x}: {g:08x} built {:08x}/{:08x}", bp.va, bp.value, bp.mask)); }
        }
        assert!(checked >= 8, "{checked} blocks in the dump");
        v
    };
    let mut seen = 0;
    for k in ["o1", "o2", "pmclr", "pmdraw"] {
        let (Some(b), Some(r)) = (load(&format!("{sp}/capfmt/out/a2b10_{k}.va.ta3d")), load(&format!("{sp}/capfmt/out/a2r10_{k}.va.ta3d"))) else { continue };
        seen += 1;
        let (db, dr) = (diffs(&b, Format::A2b10g10r10), diffs(&r, Format::A2r10g10b10));
        for w in &db { println!("{k}: {w}"); }
        let own = ["constants ", "VDM control stream", "state record", "TDM stream", "background PDS data", "end-of-tile PDS data"];
        let bad: Vec<_> = db.iter().chain(&dr).filter(|w| !own.iter().any(|o| w.starts_with(o))).collect();
        assert!(bad.is_empty(), "{k}: {bad:?}");
        assert_eq!(db, dr, "{k}: A2B10G10R10 and A2R10G10B10 differ in other words than the format ones");
        // the RGBA8 build misses the format words on the same dump
        assert!(diffs(&b, Format::Rgba8).iter().any(|w| w.starts_with("colour target image state")), "{k}");
    }
    for t in [Target { width: 64, height: 64, tiling: Tiling::Optimal, format: Format::A2r10g10b10 },
              Target { width: 32, height: 32, tiling: Tiling::Linear, format: Format::A2b10g10r10 }] {
        assert!(Desc::new(t).check().is_err(), "{t:?}");
    }
    if seen == 0 { eprintln!("skipped: no capfmt captures under {sp}"); }
}

/// Single-attachment c0 LOAD (passes::build_load) against capst c_ld_* at 32x32, 64x48, 780x1740 word for word: the
/// reload program is read from each capture (vendor code, the same bytes in all three), every other built word must
/// differ from the load dump exactly where the clear build differs from the clear dump (the job's own words).
#[test]
fn capst_c0_load_built() {
    use smelt_cmd::{build, Desc, Format, Target, Tiling};
    use smelt_cmd::passes::{build_load, RELOAD_PROG_WORDS};
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let diffs = |m: &[(u64, Vec<u8>)], b: &smelt_cmd::Built| -> (Vec<String>, usize) {
        let mapped = |a: u64, n: usize| m.iter().any(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64);
        let (mut v, mut words) = (Vec::new(), 0);
        for p in &b.mem {
            let n = p.block.words.len();
            if !mapped(p.va, n) { continue; }
            words += n;
            for (i, (g, w)) in rd(m, p.va, n).iter().zip(&p.block.words).enumerate() {
                if g != w { v.push(format!("{} {:#x} +{:#x}", p.block.name, p.va, 4 * i)); }
            }
        }
        (v, words)
    };
    let mut prog: Option<Vec<u32>> = None;
    let mut seen = 0;
    for (w, h) in [(32, 32), (64, 48), (780, 1740)] {
        let (Some(ld), Some(cl)) = (load(&format!("{sp}/capst/out.run1/c_ld_{w}x{h}.va.ta3d")), load(&format!("{sp}/capst/out.run1/c_clr_{w}x{h}.va.ta3d"))) else { continue };
        seen += 1;
        let p = rd(&ld, smelt_cmd::fixed::U_BG, RELOAD_PROG_WORDS);
        if let Some(q) = &prog { assert_eq!(&p, q, "{w}x{h}: reload program not the same bytes"); }
        prog = Some(p.clone());
        let mut d = Desc::new(Target { width: w, height: h, tiling: Tiling::Optimal, format: Format::Rgba8 });
        d.clear = rd(&cl, d.layout.consts + 0x1c0, 1)[0];
        let geom = [0; 0xf8 / 4];
        let bl = build_load(&d, &geom, 0, &p).expect("build_load");
        let bc = build(&d, &geom, 0).expect("build");
        let ((dl, nl), (dc, _)) = (diffs(&ld, &bl), diffs(&cl, &bc));
        assert!(nl >= 100, "{w}x{h}: {nl} words checked");
        eprintln!("{w}x{h}: {nl} words, {} job-own diffs", dl.len());
        assert_eq!(dl, dc, "{w}x{h}: load build differs from c_ld elsewhere than the clear build from c_clr");
        // the load words themselves
        assert_eq!(rd(&ld, d.layout.consts + 0x1c0, 1)[0], 0x0400_1100);
        assert_eq!(rd(&ld, d.layout.target_state + 0x40, 10), rd(&ld, d.layout.target_state, 10), "{w}x{h}");
        assert!(dl.iter().all(|s| !s.starts_with("second target") && !s.starts_with("reload")), "{w}x{h}: {dl:?}");
    }
    assert!(build_load(&Desc::new(Target { width: 32, height: 32, tiling: Tiling::Optimal, format: Format::Rgba8 }), &[0; 0xf8 / 4], 0, &[0; 5]).is_err());
    if seen == 0 { eprintln!("skipped: no capst c_ld captures under {sp}"); }
}

/// ios_pass_load load blocks equal build_load's words for capst c_ld_*.
#[test]
fn ios_pass_load_matches_build_load() {
    use smelt_cmd::{build::target_state, Desc, Format, Target, Tiling};
    use smelt_cmd::passes::*;
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let Some(ld) = load(&format!("{sp}/capst/out.run1/c_ld_32x32.va.ta3d")) else { return eprintln!("skipped: no c_ld capture") };
    let d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Optimal, format: Format::Rgba8 });
    let reload: [u32; RELOAD_PROG_WORDS] = rd(&ld, smelt_cmd::fixed::U_BG, RELOAD_PROG_WORDS).try_into().unwrap();
    let bl = build_load(&d, &[0; 0xf8 / 4], 0, &reload).unwrap();
    let ts = target_state(&d);
    let mut pl = IosPlaces::rawtex_pm4();
    pl.clear_values = d.layout.consts + 0x1d0;
    pl.second_word = d.layout.consts + 0x1d0;
    let inp = IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] };
    let l = IosLoad { reload, target_state_va: d.layout.target_state, state: ts.words[..8].try_into().unwrap() };
    let out = ios_pass_load(32, 32, true, Some(0x80_003b_8000), 0, &[], &pl, &inp, Some(&l)).unwrap();
    let find = |va: u64| bl.mem.iter().find(|p| p.va == va).unwrap_or_else(|| panic!("{va:#x}")).block.words.clone();
    let k = find(d.layout.consts);
    let blk = |n: &str| out.iter().find(|b| b.name == n).unwrap();
    assert_eq!(blk("clear values").words[0], k[0x1c0 / 4]);
    assert_eq!(blk("second DMA word").words[0] & 4, 4);
    assert_eq!(blk("second target image state").words, find(d.layout.target_state + 0x40));
    assert_eq!(blk("reload program").words, find(smelt_cmd::fixed::U_BG));
    assert_eq!(blk("reload program").va, smelt_cmd::fixed::U_BG);
    // the capture itself
    assert_eq!(rd(&ld, d.layout.target_state + 0x40, 10), blk("second target image state").words);
    assert_eq!(rd(&ld, d.layout.consts + 0x1d0, 1)[0] & 4, 4);
    assert_eq!(k[0x1d0 / 4] & 4, 4);
    let m = smelt_cmd::mtlstate::load_op_from_metal;
    assert!(m(1) == Ok(LoadOp::Load) && m(2) == Ok(LoadOp::Clear) && m(0).is_err());
}

/// capmix2 h_ld3_* (c0 LOAD in a 3-target pass, 3 sizes, va): the clear values start with the 04001100 marker in c0's
/// place, the word 0x10 after them is the emit word | 4, as ios_pass_load builds them.
#[test]
fn ios_pass_load_marker_h_ld3() {
    use smelt_cmd::passes::*;
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, k) in [("32x32", 0x80_0037_d000u64), ("64x48", 0x80_0039_7000), ("128x96", 0x80_0040_0000)] {
        let Some(m) = load(&format!("{sp}/capmix2/out/h_ld3_{n}_va.va.ta3d")) else { continue };
        let mut pl = IosPlaces::rawtex_pm4();
        pl.clear_values = k + 0x1c0;
        pl.second_word = k + 0x1d0;
        pl.second_word_base = 0x0400_1100;
        let inp = IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] };
        let l = IosLoad { reload: [0; RELOAD_PROG_WORDS], target_state_va: 0, state: [0; 8] };
        let out = ios_pass_load(32, 32, false, None, 0, &[], &pl, &inp, Some(&l)).unwrap();
        let blk = |s: &str| out.iter().find(|b| b.name == s).unwrap().clone();
        let cv = blk("clear values");
        assert_eq!(cv.va, k + 0x1c0);
        let cap = rd(&m, k + 0x1c0, 4);
        assert_eq!((cv.words.len(), cv.words[0], cv.words[1], cv.words[3]), (4, cap[0], cap[1], cap[3]), "{n}");
        assert_eq!(blk("second DMA word").words, rd(&m, k + 0x1d0, 1), "{n}");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capmix2 h_ld3 captures"); }
}

/// 3D command word (log mode: "CMD 130.10 3D size=N HEX").
fn log3d(p: &str) -> Option<Vec<u32>> {
    let t = std::fs::read_to_string(p).ok()?;
    let l = t.lines().find(|l| l.starts_with("CMD 130.10 3D "))?;
    let h = l.split_whitespace().nth(4)?;
    Some((0..h.len() / 8).map(|i| u32::from_le_bytes(u32::from_str_radix(&h[8 * i..8 * i + 8], 16).unwrap().to_be_bytes())).collect())
}

/// capmix2 l_fmt_* (log, 32x32 optimal FBC c0): our 3D +0xf8/+0xfc equal the capture for BGRA8, RGBA8 and both
/// 10-bit formats (A2R10G10B10 = the BGRA8 bit 11, A2B10G10R10 = the RGBA8 bit 17).
#[test]
fn capmix2_3d_format_bit() {
    use smelt_cmd::{build, Desc, Format, Target, Tiling};
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, f) in [("bgra8", Format::Bgra8), ("rgba8", Format::Rgba8), ("a2r10", Format::A2r10g10b10), ("a2b10", Format::A2b10g10r10)] {
        let Some(c) = log3d(&format!("{sp}/capmix2/out/l_fmt_{n}.log")) else { continue };
        let d = Desc::new(Target { width: 32, height: 32, tiling: Tiling::Optimal, format: f });
        let b = build(&d, &[0; 0xf8 / 4], 0).expect("build");
        assert_eq!((b.d3.get(0xf8), b.d3.get(0xfc)), (c[0xf8 / 4], c[0xfc / 4]), "{n}");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capmix2 l_fmt logs"); }
}

/// capmix2 l_ld_* / l_clr_* (log, one c0 attachment, 32x32 and 64x48): +0x4c/+0x50 = 0x47500 with LOAD (build_load),
/// 0x47540 with CLEAR (build); h_ld3_* (c0 LOAD, c1/c2 CLEAR in memory) keep bit 6 (passes::bit6_4c).
#[test]
fn capmix2_3d_bit6() {
    use smelt_cmd::passes::*;
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, ld) in [("l_ld_32x32", true), ("l_ld_64x48", true), ("l_clr_32x32", false), ("l_clr_64x48", false)] {
        let Some(c) = log3d(&format!("{sp}/capmix2/out/{n}.log")) else { continue };
        let d = smelt_cmd::Desc::new(smelt_cmd::Target { width: 32, height: 32, tiling: smelt_cmd::Tiling::Optimal, format: smelt_cmd::Format::Rgba8 });
        let b = if ld { build_load(&d, &[0; 0xf8 / 4], 0, &[0; RELOAD_PROG_WORDS]).unwrap() } else { smelt_cmd::build(&d, &[0; 0xf8 / 4], 0).unwrap() };
        assert_eq!((b.d3.get(0x4c), b.d3.get(0x50)), (c[0x4c / 4], c[0x50 / 4]), "{n}");
        seen += 1;
    }
    for n in ["h_ld3_32x32_log", "h_ld3_64x48_log"] {
        let Some(c) = log3d(&format!("{sp}/capmix2/out/{n}.log")) else { continue };
        let m = |format, load, memoryless| Attachment { format, load, store: true, memoryless, clear: [0; 2] };
        let a = [m(AttFormat::Bgra8, LoadOp::Load, false), m(AttFormat::Rgba16f, LoadOp::Clear, false), m(AttFormat::R32f, LoadOp::Clear, false)];
        assert_eq!(bit6_4c(&a), c[0x4c / 4] & 0x40 != 0, "{n}");
        assert!(!bit6_4c(&ios_attachments(0).map(|mut x| { if x.format == AttFormat::Bgra8 { x.load = LoadOp::Load } x })));
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capmix2 l_ld/l_clr logs"); }
}

/// capmix2 a_c1_* (c1 RGBA16F premul over) and a_c2_* (c2 R32F One/One mask R) in the 3-target pass, 3 runs each,
/// PASS on the phone: accepted as Programmed, and the draw ISPA (consts + 0x118) has bit 25 in all six.
#[test]
fn capmix2_c1_c2_blend() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let b = |e: bool, s, d, sa, da, mask| MtlBlend { enabled: e, src_rgb: s, dst_rgb: d, src_a: sa, dst_a: da, op_rgb: 0, op_a: 0, write_mask: mask };
    assert_eq!(blend_for_attachment(&b(true, 1, 5, 1, 5, 15), AttFormat::Rgba16f, 1), Ok(AttBlend::Programmed));
    assert_eq!(blend_for_attachment(&b(true, 1, 1, 1, 1, 8), AttFormat::R32f, 2), Ok(AttBlend::Programmed));
    assert!(blend_for_attachment(&b(true, 1, 5, 1, 5, 15), AttFormat::Rgba16f, 2).is_err());
    let mut seen = 0;
    for (n, consts) in [("a_c1_pm0", 0x80_0037_e000u64), ("a_c1_pm1", 0x80_0037_e000), ("a_c1_pm2", 0x80_0037_e000),
        ("a_c2_add0", 0x80_0037_d000), ("a_c2_add1", 0x80_0037_d000), ("a_c2_add2", 0x80_0037_d000)] {
        let Some(m) = load(&format!("{sp}/capmix2/out/{n}.va.ta3d")) else { continue };
        assert_eq!(rd(&m, consts + 0x118, 1)[0], smelt_cmd::draws::ISPA | 1 << 25, "{n}");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capmix2 a_* captures"); }
}

/// Erase (Zero, 1-SA, BGRA8 c0): capst f_bgra8_b7 and capmix2 b_erase_40/80/c0 (alpha 0x80, 0x40, 0x80, 0xc0). Our
/// layout with `erase_prog` and the capture's colour words gives the capture's fragment PDS block (8 words at
/// 0xda0001f020), colour words and ISPA | bit 25 word for word; RGBA8 erase stays refused (not captured).
#[test]
fn capmix2_erase_built() {
    use smelt_cmd::draws::*;
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mb = MtlBlend { enabled: true, src_rgb: 0, dst_rgb: 5, src_a: 0, dst_a: 5, op_rgb: 0, op_a: 0, write_mask: 15 };
    assert_eq!(blend_for_attachment(&mb, AttFormat::Bgra8, 0), Ok(AttBlend::ProgrammedAlphaOnly));
    assert!(blend_for_attachment(&mb, AttFormat::Rgba8, 0).is_err());
    let mut seen = 0;
    for p in ["capst/out.run1/f_bgra8_b7", "capmix2/out/b_erase_40", "capmix2/out/b_erase_80", "capmix2/out/b_erase_c0"] {
        let Some(m) = load(&format!("{sp}/{p}.va.ta3d")) else { continue };
        let c = rd(&m, 0x80_0037_5020, 4);
        let d = DrawIn { push: [0; 7], colour: c.clone().try_into().unwrap(), count: 3, first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
        let pr = Programs::vendor32();
        let pipe = Pipe { blend: true, ..Pipe::of(&pr) };
        let o = layout_prog(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &pr, &[Some(erase_prog())]);
        let fs = PDS + o.state0.1 as u64;
        let (a, w) = o.objects.iter().find(|(a, w)| *a <= fs && fs + 32 <= a + 4 * w.len() as u64).expect("frag block");
        let i = ((fs - a) / 4) as usize;
        assert_eq!(fs, 0xda_0001_f020, "{p}");
        assert_eq!(w[i..i + 8].to_vec(), rd(&m, fs, 8), "{p}");
        assert!(o.objects.iter().any(|x| x.0 == 0x80_0037_5020 && x.1 == c), "{p}");
        assert!(o.objects.iter().any(|x| x.0 == o.state0.0 + 8 && x.1 == rd(&m, 0x80_0037_5118, 1)), "{p}");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no erase captures"); }
}

/// capmix3 (2026-12-18): optimal BGRA8 textures 8/16/32 into targets 8/16/32 — image entry and FBCDC table entry 1
/// word for word; the texel page is compressed (header bytes then blocks), not the linear pattern.
#[test]
fn capmix3_optimal_textures() {
    use smelt_cmd::texstate::{optimal_fbc_image, Format};
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, tw) in [("t_8in8", 8), ("t_8in16", 8), ("t_16in8", 16), ("t_16in16", 16), ("t_16in32", 16), ("t_16in32_dl", 16),
                    ("t_32in16", 32), ("t_32in32", 32)] {
        let Some(m) = load(&format!("{sp}/capmix3/out/{n}.va.ta3d")) else { continue };
        seen += 1;
        let tab = rd(&m, 0xec_0000_0010, 4);
        let va = ((tab[0] & !1) as u64) << 8;
        let (e, t) = optimal_fbc_image(tw, tw, va, Format::Bgra8, "rgba").unwrap();
        assert_eq!(image_entry(&m), e.to_vec(), "{n} image entry");
        assert_eq!(tab, t.to_vec(), "{n} table entry 1");
        // target entry 0 bit 31 follows the target size, not the texture
        let rn: u32 = n.trim_end_matches("_dl").rsplit("in").next().unwrap().parse().unwrap();
        assert_eq!(rd(&m, 0xec_0000_0004, 1)[0] >> 31, (rn > 8) as u32, "{n} target bit");
        if n.ends_with("_dl") { continue } // device-local texels not dumped
        let p = rd(&m, va + 0x100, 1)[0]; // first compressed block, never texel (0,0) = 0xff000000
        assert_ne!(p, 0xff00_0000, "{n}: texels stored plain");
    }
    if seen == 0 { eprintln!("skipped: no capmix3 captures under {sp}"); }
}

/// capmix3 s1/s2/s3 + capmix2 s_a2*_3t: end-of-tile program with a 10-bit c0, word for word.
#[test]
fn capmix3_ten_bit_store() {
    use smelt_cmd::passes::*;
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (p, f) in [("capmix3/out/s1_a2r10", 0), ("capmix3/out/s1_a2b10", 1), ("capmix3/out/s2_a2r10", 0), ("capmix3/out/s2_a2b10", 1),
                   ("capmix3/out/s3_a2r10_64x48", 0), ("capmix3/out/s3_a2b10_64x48", 1), ("capmix2/out/s_a2r10_3t", 0), ("capmix2/out/s_a2b10_3t", 1)] {
        let Some(m) = load(&format!("{sp}/{p}.va.ta3d")) else { continue };
        seen += 1;
        let a = |format| Attachment { format, load: LoadOp::Clear, store: true, memoryless: false, clear: [0, 0] };
        let n = p.as_bytes()[p.rfind('/').unwrap() + 2]; // '1' '2' '3' or '_' (3 targets)
        let mut atts = vec![a([AttFormat::A2r10g10b10, AttFormat::A2b10g10r10][f])];
        if n != b'1' { atts.push(a(AttFormat::Rgba16f)); }
        if n == b'3' || n == b'_' { atts.push(a(AttFormat::R32f)); }
        let b = eot_program(&atts, None).unwrap();
        assert_eq!(rd(&m, 0xe0_0024_a000, b.words.len()), b.words, "{p}");
    }
    if seen == 0 { eprintln!("skipped: no 10-bit store captures under {sp}"); }
}

/// 10-bit clear words (2026-12-18): in every capfmt / capmix2 / capmix3 10-bit capture the first end-of-tile DMA (PDS
/// +0x10 VA, +0x18 `9000000n`) reads two words that are the RGBA16F packing R|G<<16, B|A<<16 of the float clear colour,
/// identical for A2R10G10B10 and A2B10G10R10 (no swizzle). Only two colours exist in the captures (0.1,0.6,0.9,1 and
/// 0,0,0,0), and 0.6 -> 0x38cc is the half rounded toward zero, which `half_clear_words` (nearest, 0x38cd) does not
/// give: rounding / any 10-bit quantising is NOT settled, so clears stay caller input. This pins what was captured.
#[test]
fn capfmt_ten_bit_clear_words() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (d, jobs) in [("capfmt", "capfmt"), ("capmix2", "capmix2"), ("capmix3", "capmix3"), ("capfbc", "capfbc")] {
        let Ok(txt) = std::fs::read_to_string(format!("{sp}/{jobs}/jobs.txt")) else { continue };
        for l in txt.lines().filter(|l| l.contains("fmt0=a2") && l.contains("fclr=")) {
            let name = l.split(' ').next().unwrap();
            let Some(m) = load(&format!("{sp}/{d}/out/{name}.va.ta3d")) else { continue };
            let fclr = l.split("fclr=").nth(1).unwrap().split(' ').next().unwrap();
            let c: Vec<f32> = fclr.split(',').map(|v| v.parse().unwrap()).collect();
            let want = smelt_cmd::passes::ten_bit_clear_words([c[0], c[1], c[2], c[3]]).unwrap();
            let mut found = Vec::new();
            for (va, x) in &m {
                for i in 2..x.len() / 4 - 1 {
                    let w = |k: usize| u32::from_le_bytes(x[4 * k..4 * k + 4].try_into().unwrap());
                    let (v, n) = (w(i), w(i) & 0xfff);
                    if v & 0xffff_f000 == 0x9000_0000 && matches!(n, 2 | 4 | 5) && w(i - 1) == 0x80 && w(i + 1) == 0 && *va >> 32 == 0xda {
                        found.push(rd(&m, 0x80_0000_0000 + w(i - 2) as u64, 2));
                    }
                }
            }
            assert_eq!(found.len(), 1, "{name}: clear DMA");
            assert_eq!(found[0], want, "{name}");
            seen += 1;
        }
    }
    if seen == 0 { eprintln!("skipped: no 10-bit captures under {sp}"); }
    else { eprintln!("{seen} 10-bit clear words checked"); }
}
