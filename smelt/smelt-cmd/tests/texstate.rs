//! Word-for-word check of the texture-state builders against the captured entries. The fixture holds vendor state
//! words, so it lives in the scratchpad, never in the repository: SMELT_TEXFIX=<texfix.txt> (written by
//! `pvr/tools/texstate.py texfix OUT cap6/out cap9/out cap9base/out`). Without it the capture test is skipped.
use smelt_cmd::texstate::*;

fn hex(s: &str) -> u32 { u32::from_str_radix(s, 16).unwrap() }

#[test]
fn captured_entries_word_for_word() {
    let Ok(p) = std::env::var("SMELT_TEXFIX") else { eprintln!("SMELT_TEXFIX not set, skipped"); return };
    let (mut ni, mut ns, mut nsp) = (0, 0, 0);
    for l in std::fs::read_to_string(p).unwrap().lines() {
        let (l, name) = l.split_once("  # ").unwrap();
        let (a, w) = l.split_once(" : ").unwrap();
        let a: Vec<&str> = a.split(' ').collect();
        let want: Vec<u32> = w.split(' ').map(hex).collect();
        if a[0] == "image" {
            let pitch: u32 = a[5].parse().unwrap();
            let va = u64::from_str_radix(a[6].trim_start_matches("0x"), 16).unwrap();
            let got = sampled_image(a[1].parse().unwrap(), a[2].parse().unwrap(), va, Format::by_name(a[3]).unwrap(), a[4],
                                    if pitch == 0 { None } else { Some(pitch) }).unwrap();
            assert_eq!(got.to_vec(), want, "image {name}"); ni += 1;
        } else {
            let f = |i: usize| a[i].parse::<u32>().unwrap();
            let s = Sampler { mag: f(1), min: f(2), mip: f(3), u: f(4), v: f(5), w: f(4), bias: a[6].parse().unwrap(),
                              maxlod: a[7].parse().unwrap(), aniso: f(8), unnorm: f(9), border: f(10) };
            assert_eq!(sampler(&s).unwrap().to_vec(), want, "sampler {name}"); ns += 1;
            if name.starts_with("sp_") { nsp += 1; }
        }
    }
    eprintln!("{ni} images, {ns} samplers equal ({nsp} capsamp1)");
    assert!(ni > 50 && ns > 50);
    assert!(nsp == 0 || nsp == 20, "capsamp1 has 20 sampler jobs, fixture has {nsp}");
}

#[test]
fn refusals_and_allocation() {
    assert!(Format::by_name("rg16f").unwrap_err().contains("rg16f"));
    assert!(sampled_image(64, 64, 0x1000, Format::Rgba8, "rgba", None).is_err()); // optimal other form
    assert!(sampled_image(32, 32, 0x1000, Format::Rgba8, "rgba", Some(64)).is_err()); // pitch < row
    assert!(sampled_image(4, 4, 0x1000, Format::Astc4x4, "rgba", Some(64)).is_err()); // linear ASTC
    let mut a = Allocator::default();
    assert_eq!(a.image().unwrap(), (0x1002, 0xf0_0001_0020));
    assert_eq!(a.sampler().unwrap(), (0x0400_0ffe, 0xf0_4000_ffe0));
}

#[test]
fn guest_images() {
    // the own_img entry of the phone runs: 4x4 RGBA8, 16-byte rows, at 0x8000371000
    let e = guest_linear_image(0x80_0037_1000, 0x1000, 0, 4, 4, Format::Rgba8, "rgba", 16, 1).unwrap();
    assert_eq!(e[..4], [0x1806_029c, 0xc00, 0x37_1000, 0x4000_c080]);
    assert!(guest_linear_image(0x80_0037_1000, 0x1000, 0, 64, 64, Format::Rgba8, "rgba", 256, 1).is_err()); // too big
    assert!(guest_linear_image(0x80_0037_1000, 0x1000, 0, 4, 4, Format::Rgba8, "rgba", 16, 3).is_err()); // mips
    assert!(guest_linear_image(0x80_0037_1000, 0x1000, 0, 4, 4, Format::Astc4x4, "rgba", 16, 1).is_err());
}

#[test]
fn sampler_refusals_named() {
    let b = Sampler { aniso: 1, border: 4, ..Default::default() };
    for (s, what) in [(Sampler { aniso: 3, ..b }, "aniso 3"), (Sampler { maxlod: 3.0, ..b }, "maxlod 3"),
                      (Sampler { maxlod: 0.5, ..b }, "maxlod 0.5"), (Sampler { bias: 0.25, ..b }, "lodbias 0.25"),
                      (Sampler { bias: 3.0, ..b }, "lodbias 3"), (Sampler { u: 2, w: 0, ..b }, "address mode W"),
                      (Sampler { v: 4, ..b }, "address mode 4")] {
        let e = sampler(&s).unwrap_err();
        assert!(e.starts_with(what), "{what}: {e}");
    }
    assert!(sampler(&Sampler { u: 3, v: 3, w: 3, ..b }).is_ok());
}

#[test]
fn a8_captured_words_and_refusals() {
    assert_eq!(Format::by_name("a8").unwrap(), Format::A8);
    // cap6 f03_a8 (4x4 optimal) and capst a_a8_lin (16x16 linear, pitch 16): exact captured words.
    assert_eq!(sampled_image(4, 4, 0x80_0037_1000, Format::A8, "rgba", None).unwrap(),
               [0x1800_5b41, 0x0000_0c00, 0x0037_1000, 0x4000_0080, 0x0000_0100, 0, 0, 0]);
    assert_eq!(sampled_image(16, 16, 0x80_0037_0000, Format::A8, "rgba", Some(16)).unwrap(),
               [0x7800_5b44, 0x0000_3c00, 0x0037_0000, 0x4003_c080, 0x0000_0100, 0, 0, 0]);
    assert_eq!(sampled_image(16, 16, 0x80_0037_0000, Format::A8, "rgba", Some(16)).unwrap(),
               sampled_image(16, 16, 0x80_0037_0000, Format::R8, "000r", Some(16)).unwrap());
    // capa8 sizes (16x16, 64x32, 333x179): linear w0 (layout 4 vs opt 1), w1, w4-w6 match all 6 capa8 captures.
    for (w, h, w0_opt, w1) in [(16, 16, 0x7800_5b41, 0x0000_3c00), (64, 32, 0xf800_5b41, 0x0000_7c01),
                               (333, 179, 0x6000_5b41, 0x0002_c80a)] {
        let lin = sampled_image(w, h, 0x80_0037_0000, Format::A8, "rgba", Some(w)).unwrap();
        assert_eq!((lin[0] & !7 | 1, lin[1], lin[4], lin[5], lin[6]), (w0_opt, w1, 0x100, 0, 0));
        // Optimal >= 8x8 is FBC-compressed (ec1[0] low bits 1 vs 2 unmeasured) -> refused by name.
        assert!(sampled_image(w, h, 0x80_0037_0000, Format::A8, "rgba", None).is_err());
        assert!(optimal_fbc_image(w, h, 0x80_0037_0000, Format::A8, "rgba").unwrap_err().contains("A8"));
    }
    // capa8 samplers: nearest (0) and linear (mag=1, min=1 -> 0x500).
    let near = Sampler { aniso: 1, border: 4, ..Default::default() };
    let lin = Sampler { mag: 1, min: 1, ..near };
    assert_eq!(sampler(&near).unwrap(), [0xfff, 0x000, 2, 0]);
    assert_eq!(sampler(&lin).unwrap(), [0xfff, 0x500, 2, 0]);
}
