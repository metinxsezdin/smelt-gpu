//! capdc1 (2026-12-18, PHONE-RUNS): c0 loadOp DONT_CARE alone (RGBA8 / BGRA8) and the 2-attachment iOS pass (c0 BGRA8
//! clear + c1 RGBA16F), 32x32 / 64x48 / 780x1740, against $PVRSP/capdc1/out (vendor data, never in git), compared with
//! capst c_clr_*. Skipped when PVRSP or the captures are absent.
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
const SIZES: [(u32, u32, u64); 3] = [(32, 32, 0x80_0037_5000), (64, 48, 0x80_0037_d000), (780, 1740, 0x80_018a_6000)];
fn att(format: AttFormat, load: LoadOp, store: bool, memoryless: bool, clear: [u32; 2]) -> Attachment {
    Attachment { format, load, store, memoryless, clear }
}
fn inputs() -> IosInputs {
    IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] }
}
/// The capture's places (the captri19 va layout; the PDS heap and 0xed entry as pm4).
fn places(consts: u64, pr_usc: u64) -> IosPlaces {
    let mut pl = IosPlaces::rawtex_pm4();
    pl.clear_values = consts + 0x1c0;
    pl.second_word = consts + 0x1d0;
    pl.second_word_base = 0x0400_1100;
    pl.bg_data = 0xda_0001_f080;
    pl.usc_word = 0x0009_24e0;
    pl.pr_usc = pr_usc;
    pl.ed_base = 0x1000_0101;
    pl
}
/// Every block of ours equals the capture; pr words 2-3 (the SPM address, the job's) compared apart.
fn check(m: &[(u64, Vec<u8>)], out: &[IosBlock], pl: &IosPlaces, n: &str) -> usize {
    let mut k = 0;
    for blk in out.iter().filter(|b| b.origin == IosOrigin::Ours) {
        let mut got = words(m, blk.va, blk.words.len());
        let mut want = blk.words.clone();
        if blk.va == pl.pr_usc {
            for i in [2, 3] { got[i] = 0; want[i] = 0; }
        }
        assert_eq!(got, want, "{n}: {} at {:#x}", blk.name, blk.va);
        k += blk.words.len();
    }
    k
}

/// c0 DONT_CARE alone, stored: no clear values, no bg DMA, no second DMA word (the vendor leaves out the clear
/// program and its PDS slot: the layout moves up, 205 words differ from c_clr at every size, all relocation); the
/// prbg descriptor word is 0; the tile mask and the partial-render program equal c_clr's.
#[test]
fn capdc1_c0_dontcare_alone() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for f in ["rgba8", "bgra8"] {
        for (w, h, k) in SIZES {
            let n = format!("d_dc_{f}_{w}x{h}");
            let Some(m) = load(&format!("{sp}/capdc1/out/{n}.va.ta3d")) else { continue };
            let fmt = if f == "rgba8" { AttFormat::Rgba8 } else { AttFormat::Bgra8 };
            let pl = places(k, 0xe0_0024_9300);
            let out = ios_pass_atts(w, h, false, None, &[att(fmt, LoadOp::DontCare, true, false, [0; 2])], &[], &pl, &inputs(), None).unwrap();
            assert!(out.iter().all(|b| !b.name.contains("clear") && !b.name.contains("DMA")), "{n}");
            assert_eq!(check(&m, &out, &pl, &n), 1 + 1 + 16 + 1, "{n}");
            // what the vendor leaves out: the clear values, the second word, the bg DMA data stay 0
            assert_eq!(words(&m, k + 0x1c0, 5), [0; 5], "{n}");
            assert_eq!(words(&m, pl.bg_data, 7), [0; 7], "{n}");
            // c_clr at the same size: the same tile mask and pr program (one slot later, 0xe000249400)
            if f == "rgba8" {
                if let Some(c) = load(&format!("{sp}/capst/out.run1/c_clr_{w}x{h}.va.ta3d")) {
                    assert_eq!(words(&c, 0xe0_0024_9400, 16), words(&m, 0xe0_0024_9300, 16), "{n} pr program");
                    assert_eq!(words(&c, 0xda_0001_d684, 1), words(&m, 0xda_0001_d684, 1), "{n} tile mask");
                }
            }
            seen += 1;
        }
    }
    if seen == 0 { eprintln!("skipped: no capdc1 captures under {sp}"); }
}

/// c0 BGRA8 clear stored + c1 RGBA16F (captri19 natt=2), 3 sizes: the multi-attachment words of ios_pass_atts.
/// The 0xed entry word keeps the job's value (10000101, no bit 27 here): not written for 2 attachments.
#[test]
fn capdc1_two_attachments() {
    let Ok(sp) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (w, h, _) in SIZES {
        let n = format!("t_2att_{w}x{h}");
        let Some(m) = load(&format!("{sp}/capdc1/out/{n}.va.ta3d")) else { continue };
        // the constants: the bg DMA 1 source (0xda0001f080) minus 0x1c0, as the vendor laid them out
        let k = (words(&m, 0xda_0001_f080, 1)[0] as u64 | 0x80 << 32) - 0x1c0;
        let pl = places(k, 0xe0_0024_9500);
        let mut a = ios_two_attachments(0xff40_0000);
        a[1].clear = [0, 0x3c00_3404]; // captri19 c1 clear colour (input; RGBA16F words R|G, B|A as h_ld3)
        let out = ios_pass_atts(w, h, false, None, &a, &[], &pl, &inputs(), None).unwrap_or_else(|e| panic!("{n}: {e:?}"));
        assert!(out.iter().all(|b| b.va != pl.ed), "{n}: 0xed word written");
        assert!(check(&m, &out, &pl, &n) >= 25, "{n}");
        assert_eq!(words(&m, pl.ed, 1)[0], 0x1000_0101, "{n}");
        seen += 1;
    }
    if seen == 0 { eprintln!("skipped: no capdc1 t_2att captures under {sp}"); }
}

#[test]
fn capdc1_unmeasured_refused() {
    let pl = IosPlaces::rawtex_pm4();
    let r = |a: &[Attachment]| ios_pass_atts(32, 32, false, None, a, &[], &pl, &inputs(), None).is_err();
    let dc = att(AttFormat::Bgra8, LoadOp::DontCare, true, false, [0; 2]);
    assert!(r(&[att(AttFormat::Bgra8, LoadOp::DontCare, false, false, [0; 2])]), "c0 DONT_CARE not stored");
    let mut two = ios_two_attachments(0);
    two[0] = dc;
    assert!(r(&two), "c0 DONT_CARE with c1");
    let mut two = ios_two_attachments(0);
    two[1].format = AttFormat::R32f;
    assert!(r(&two), "c1 R32F");
    let mut three = ios_attachments(0);
    three[0] = dc;
    assert!(r(&three), "c0 DONT_CARE in the 3-target layout");
}
