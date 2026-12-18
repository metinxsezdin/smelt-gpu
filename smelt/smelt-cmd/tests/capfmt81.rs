//! capfmt81 (2026-12-18 13:14, PHONE-RUNS): c0 BGRA8Unorm_sRGB (MTLPixelFormat 81) alone, clear + 2 opaque draws
//! (srgb_o1/o2) and premultiplied over (srgb_pmclr/pmdraw), 32x32 optimal, against $PVRSP/capfmt81/out (vendor data,
//! never in git). Compared with capfmt a2r10_* (the same shape): only the store code, the FBC word, image state +0 and
//! +0x10 differ; the first three equal BGRA8's (capdc1), +0x10 is 0x110 (BGRA8 0x100). Skipped without PVRSP/captures.
use smelt_cmd::passes::*;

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
fn words(m: &[(u64, Vec<u8>)], a: u64, n: usize) -> Vec<u32> {
    (0..n as u64).map(|i| {
        let a = a + 4 * i;
        let (va, x) = m.iter().find(|(va, x)| *va <= a && a + 4 <= va + x.len() as u64).expect("mapped");
        let o = (a - va) as usize;
        u32::from_le_bytes(x[o..o + 4].try_into().unwrap())
    }).collect()
}
fn inputs() -> IosInputs {
    IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] }
}

/// The clear colours of the captures (gencapfmt81.py: fclr), and the clear values' address (the vendor's layout).
const RUNS: [(&str, [f32; 4], u64); 4] = [
    ("srgb_o1", [0.1, 0.6, 0.9, 1.0], 0x80_0037_6300),
    ("srgb_o2", [0.0; 4], 0x80_0037_6300),
    ("srgb_pmclr", [0.1, 0.6, 0.9, 1.0], 0x80_0037_61c0),
    ("srgb_pmdraw", [0.1, 0.6, 0.9, 1.0], 0x80_0037_6310),
];

#[test]
fn capfmt81_srgb_c0_words() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (n, clr, cv) in RUNS {
        let Some(m) = load(&format!("{sp}/capfmt81/out/{n}.va.ta3d")) else { continue };
        let words_c = srgb_clear_words(clr).unwrap();
        assert_eq!(words(&m, cv, 2), words_c, "{n}: clear values (halves toward zero, linear)");
        // the bg PDS data: the DMA whose source is the clear values (its place moves with the draw count)
        let bg = (0xda_0001_f000u64..0xda_0001_f200).step_by(8)
            .find(|&a| words(&m, a, 2) == [cv as u32, 0x80]).expect("bg DMA 1");
        let mut pl = IosPlaces::rawtex_pm4();
        pl.clear_values = cv;
        pl.second_word = cv + 0x10;
        pl.second_word_base = 0x0400_1100;
        pl.bg_data = bg;
        pl.pr_usc = 0xe0_0024_9400; // found by its fixed words 80010488 0000419c
        pl.ed_base = 0x1000_0101;
        pl.target_state = Some(0xf0_4001_1000);
        let a = [Attachment { format: AttFormat::Bgra8Srgb, load: LoadOp::Clear, store: true, memoryless: false, clear: words_c }];
        let out = ios_pass_atts(32, 32, false, None, &a, &[], &pl, &inputs(), None).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        let mut k = 0;
        for blk in out.iter().filter(|b| b.origin == IosOrigin::Ours) {
            let (mut got, mut want) = (words(&m, blk.va, blk.words.len()), blk.words.clone());
            if blk.va == pl.pr_usc { for i in [2, 3] { got[i] = 0; want[i] = 0; } }
            assert_eq!(got, want, "{n}: {} at {:#x}", blk.name, blk.va);
            k += blk.words.len();
        }
        assert!(k >= 20, "{n}: {k} words");
        // as BGRA8 (capdc1 / build.rs): FBC word, image state +0; the store code 0x0080
        assert_eq!(words(&m, 0xec_0000_0004, 1)[0], 0x8a00_0c00, "{n}");
        assert_eq!(words(&m, 0xf0_4001_1000, 1)[0], 0xf806_2219, "{n}");
        assert_eq!(words(&m, 0xe0_0024_a008, 1)[0], 0x0080_019c, "{n}");
        assert_eq!(words(&m, 0xda_0001_d684, 1)[0], 0x0003_0002, "{n}: 2 tile words");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capfmt81 captures under {sp}"); }
}

#[test]
fn capfmt81_measured_clear_words() {
    assert_eq!(srgb_clear_words([0.1, 0.6, 0.9, 1.0]).unwrap(), [0x38cc_2e66, 0x3c00_3b33]);
    assert_eq!(srgb_clear_words([0.0; 4]).unwrap(), [0, 0]);
    assert!(srgb_clear_words([1.5, 0.0, 0.0, 1.0]).is_err());
    assert!(srgb_clear_words([-0.1, 0.0, 0.0, 1.0]).is_err());
}

#[test]
fn capfmt81_unmeasured_refused() {
    let mut pl = IosPlaces::rawtex_pm4();
    let a = |load, store| [Attachment { format: AttFormat::Bgra8Srgb, load, store, memoryless: false, clear: [0; 2] }];
    let r = |a: &[Attachment], lin: bool, w: u32, pl: &IosPlaces| ios_pass_atts(w, 32, lin, None, a, &[], pl, &inputs(), None).is_err();
    assert!(r(&a(LoadOp::Clear, true), false, 32, &pl), "target state place unknown");
    pl.target_state = Some(0xf0_4001_1000);
    assert!(!r(&a(LoadOp::Clear, true), false, 32, &pl));
    assert!(r(&a(LoadOp::Clear, true), true, 32, &pl), "linear");
    assert!(r(&a(LoadOp::Clear, true), false, 64, &pl), "64x32");
    assert!(r(&a(LoadOp::DontCare, true), false, 32, &pl), "DONT_CARE");
    assert!(r(&a(LoadOp::Clear, false), false, 32, &pl), "not stored (memoryless/resolve shape)");
    let mut three = ios_attachments(0);
    three[0].format = AttFormat::Bgra8Srgb;
    assert!(r(&three, false, 32, &pl), "with c1/c2");
}
