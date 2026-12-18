//! `passes::ios_pass_atts` with c0 alone (RGBA8 / BGRA8) against pm2 (one BGRA8 c0, 32x32, ran on the phone,
//! PHONE-RUNS 2026-12-18 00:07), read at test time from $PVRSP/ios3pm/pm2 (never in git). Skipped when absent.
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
fn c0(f: AttFormat, l: LoadOp) -> Attachment {
    Attachment { format: f, load: l, store: true, memoryless: false, clear: [0xff40_0000, 0] }
}
fn inputs() -> IosInputs {
    IosInputs { clear_prog: [0; 12], bg2_prog: [0; 18], dout_u_prog: [0; 7] }
}

#[test]
fn ios_pass_c0_alone_matches_pm2_and_rgba8_equals_bgra8() {
    let pl = IosPlaces::rawtex_pm4();
    let draw = IosDraw { ispa_va: 0x80_0039_7128, ispa: 0x002e_0f00, blend: true, programs: vec![] };
    let one = |f| ios_pass_atts(32, 32, true, None, &[c0(f, LoadOp::Clear)], &[draw.clone()], &pl, &inputs(), None).unwrap();
    let (bg, rg) = (one(AttFormat::Bgra8), one(AttFormat::Rgba8));
    assert_eq!(bg.iter().map(|b| (b.va, &b.words)).collect::<Vec<_>>(), rg.iter().map(|b| (b.va, &b.words)).collect::<Vec<_>>());
    let Ok(b) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let Some(m) = load(&format!("{b}/ios3pm/pm2/tri_va.bin")) else { return eprintln!("skipped: no pm2 input") };
    for blk in &bg {
        let mut got = words(&m, blk.va, blk.words.len());
        let mut want = blk.words.clone();
        if blk.va == pl.pr_usc {
            // words 2-3 carry the SPM buffer, the job's own (pm2's is not ours to name): compared apart.
            for k in [2, 3] { got[k] = 0; want[k] = 0; }
        }
        assert_eq!(got, want, "{} at {:#x}", blk.name, blk.va);
    }
}

#[test]
fn ios_pass_unmeasured_shapes_are_refused() {
    let pl = IosPlaces::rawtex_pm4();
    let r = |a: &[Attachment]| ios_pass_atts(32, 32, true, None, a, &[], &pl, &inputs(), None).is_err();
    assert!(r(&[c0(AttFormat::Bgra8, LoadOp::Load)]), "c0 LOAD alone (build_load's shape)");
    assert!(r(&[c0(AttFormat::Rgba16f, LoadOp::Clear)]), "c0 RGBA16F");
    assert!(r(&[c0(AttFormat::Bgra8, LoadOp::Clear), c0(AttFormat::Rgba8, LoadOp::Clear)]), "two targets");
    let mut a = ios_attachments(0);
    a[0].format = AttFormat::Rgba8;
    assert!(!r(&a), "3-target layout with c0 RGBA8");
}
