//! Metal state -> our state (mtlstate.rs). The capture check reads the vendor sampler entries at run time from
//! SMELT_TEXFIX (scratchpad, never in git; see tests/texstate.rs) and is skipped without it.
use smelt_cmd::mtlstate::*;
use smelt_cmd::texstate::sampler;

fn ms(minf: u32, s: u32, t: u32, border: u32) -> MtlSampler {
    MtlSampler { min_filter: minf, mag_filter: minf, mip_filter: 0, s, t, r: 0, max_anisotropy: 1, normalized: true,
                 compare: 0, lod_average: false, reduction: 0, lod_min: 0.0, lod_max: f32::MAX, lod_bias: 0.0, border }
}

#[test]
fn home_screen_samplers_and_refusals() {
    // the three home-screen samplers
    for (m, u) in [(ms(0, 0, 0, 0), 2), (ms(1, 0, 0, 0), 2), (ms(0, 4, 4, 0), 3)] {
        let s = sampler_from_metal(&m).unwrap();
        assert_eq!((s.u, s.v, s.mip, s.maxlod, s.border), (u, u, 0, 0.0, 0));
    }
    assert!(sampler_from_metal(&MtlSampler { mip_filter: 2, ..ms(1, 0, 0, 0) }).is_err());
    assert!(sampler_from_metal(&ms(0, 1, 1, 0)).is_err());
    assert!(sampler_from_metal(&MtlSampler { max_anisotropy: 4, ..ms(1, 0, 0, 0) }).is_err());
}

#[test]
fn metal_samplers_equal_captured_entries() {
    let Ok(p) = std::env::var("SMELT_TEXFIX") else { eprintln!("SMELT_TEXFIX not set, skipped"); return };
    let back = |vk: u32| match vk { 0 => 2, 1 => 3, 2 => 0, 3 => 5, _ => unreachable!() };
    let mut n = 0;
    for l in std::fs::read_to_string(p).unwrap().lines().filter(|l| l.starts_with("sampler")) {
        let (l, name) = l.split_once("  # ").unwrap();
        let (a, w) = l.split_once(" : ").unwrap();
        let a: Vec<&str> = a.split(' ').collect();
        let f = |i: usize| a[i].parse::<u32>().unwrap();
        // Metal-expressible, non-mipmapped captured samplers: mag == min, maxlod 0, no aniso, normalised
        if f(1) != f(2) || f(3) != 0 || a[7] != "0" || f(8) > 1 || f(9) != 0 || a[6] != "0" { continue; }
        let m = MtlSampler { s: back(f(4)), t: back(f(5)), r: back(f(4)), border: f(10) / 2, ..ms(f(1), 0, 0, 0) };
        let want: Vec<u32> = w.split(' ').map(|x| u32::from_str_radix(x, 16).unwrap()).collect();
        assert_eq!(sampler(&sampler_from_metal(&m).unwrap()).unwrap().to_vec(), want, "sampler {name}");
        n += 1;
    }
    eprintln!("{n} captured samplers equal via Metal");
    assert!(n >= 10);
}

#[test]
fn blends() {
    let pm = MtlBlend { enabled: true, src_rgb: 1, dst_rgb: 5, src_a: 1, dst_a: 5, op_rgb: 0, op_a: 0, write_mask: 15 };
    assert_eq!(blend_from_metal(&pm, true), Ok(Blend::PremulOver));
    assert!(blend_from_metal(&pm, false).is_err());
    assert_eq!(blend_from_metal(&MtlBlend { enabled: false, ..pm }, true), Ok(Blend::Off));
    assert_eq!(blend_from_metal(&MtlBlend { enabled: false, write_mask: 0, ..pm }, false), Ok(Blend::NoWrite));
    // R32F additive red-only (home screen c2) and erase (Zero, 1-SA): refused
    assert!(blend_from_metal(&MtlBlend { src_rgb: 1, dst_rgb: 1, src_a: 1, dst_a: 0, write_mask: 8, ..pm }, false).is_err());
    assert!(blend_from_metal(&MtlBlend { src_rgb: 0, src_a: 0, ..pm }, true).is_err());
}

#[test]
fn rects() {
    let r = scissor_from_metal(653, 1613, 41, 47, 780, 1740).unwrap();
    assert_eq!(smelt_cmd::draws::rect_words(r), [653 | 694 << 16, 1613 | 1660 << 16]);
    assert!(viewport_from_metal(0.0, 0.0, 780.0, 1740.0, 0.0, 1.0, 780, 1740).is_ok());
    assert!(viewport_from_metal(0.5, 0.0, 10.0, 10.0, 0.0, 1.0, 780, 1740).is_err());
    assert!(viewport_from_metal(0.0, 0.0, 10.0, 10.0, 0.0, 0.5, 780, 1740).is_err());
    assert!(scissor_from_metal(0, 0, 781, 10, 780, 1740).is_err());
}
