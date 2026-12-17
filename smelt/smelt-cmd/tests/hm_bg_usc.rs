//! HM1 background USC program 0xe000249400 +0..+0xc: our size.rs words for the 32x32 target with rawtex's own SPM
//! buffer (0x8000372000) equal the HM1 capture (own instruction words only, no vendor shader data).
#[test]
fn hm1_bg_usc_words() {
    assert_eq!(
        smelt_cmd::size::usc_spm_words(0x1000, 0x80_0037_2000),
        [0x0000_019c, 0x8000_0440, 0x6520_019c, 0x8000_4420]
    );
}
