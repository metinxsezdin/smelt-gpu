//! Format::Rgba16f at the sizes of passes::RGBA16F_SIZES (227429f): FBC entry 0 +0 and target state +0 against cap28
//! [meas, words read from SP/cap28/out s1-s4], and the refusals that stay (SPM state +0x20 at other sizes, the run).
use smelt_cmd::build::{fbc_entry, target_state};
use smelt_cmd::{Desc, Format, Target, Tiling};

fn desc(w: u32, h: u32) -> Desc {
    Desc::new(Target { width: w, height: h, tiling: Tiling::Optimal, format: Format::Rgba16f })
}

#[test]
fn rgba16f_fbc_and_image_state_per_size() {
    // (w, h, FBC entry 0 +0, target state +0) [cap28 s1 390x102, s2 92x20, s3/s4 832x1792]
    for (w, h, fbc, st) in [(390, 102, 0x8000_36f8u32, 0x280e_0299u32), (92, 20, 0x8000_36f1, 0xd80e_0299), (832, 1792, 0x8000_37f0, 0xf80e_0299)] {
        let d = desc(w, h);
        assert_eq!(d.layout.image, 0x80_0036_f000);
        assert_eq!(fbc_entry(&d).get(0), fbc, "{w}x{h} FBC +0");
        assert_eq!(fbc_entry(&d).get(4), 0x8a04_1c00, "{w}x{h} FBC +4");
        assert_eq!(target_state(&d).get(0), st, "{w}x{h} target +0");
        let e = d.check().unwrap_err().to_string();
        assert!(e.contains("SPM state +0x20 whole word measured at 32x32 optimal only"), "{e}");
    }
    let mut d = desc(74, 6); // below the rule's 20-pixel side (64x64 is inside the rule since 36db112)
    assert!(d.check().unwrap_err().to_string().contains("not in passes::RGBA16F_SIZES"));
    d = desc(32, 32);
    assert!(d.check().unwrap_err().to_string().contains("TDM readback command"));
}
