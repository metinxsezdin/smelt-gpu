//! The iOS 3-target pass words (passes.rs rules) against the va captures capios / capff2 and the pm2 / pm3 inputs,
//! read at test time from $PVRSP (env.sh; no capture data in git). Skipped when PVRSP is unset.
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
fn word(m: &[(u64, Vec<u8>)], a: u64) -> u32 {
    let (va, x) = m.iter().find(|(va, x)| *va <= a && a + 4 <= va + x.len() as u64).expect("mapped");
    let o = (a - va) as usize;
    u32::from_le_bytes(x[o..o + 4].try_into().unwrap())
}

#[test]
fn ios3_words_match_captures() {
    let at = |f, l| Attachment { format: f, load: l, store: false, memoryless: true, clear: [0; 2] };
    let c0 = Attachment { format: AttFormat::Bgra8, load: LoadOp::Clear, store: true, memoryless: false, clear: [0; 2] };
    let ios = [c0, at(AttFormat::Rgba16f, LoadOp::Clear), at(AttFormat::R32f, LoadOp::Clear)];
    let one = [c0];
    let Ok(b) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let mut seen = 0;
    for (f, a) in [("capios/out/ff1_unpremul.va.ta3d", &ios[..]), ("capios/out/ff2_cmpsel.va.ta3d", &ios),
        ("capff2/out/fv1_max0125.va.ta3d", &ios), ("capff2/out/fv2_nomax.va.ta3d", &ios), ("capff2/out/fv3_ge.va.ta3d", &ios),
        ("capff2/out/fv4_swap.va.ta3d", &ios), ("ios3pm/pm3/tri_va.bin", &ios), ("ios3pm/pm2/tri_va.bin", &one)] {
        let Some(m) = load(&format!("{b}/{f}")) else { continue };
        seen += 1;
        assert_eq!(word(&m, 0xda_0001_d684), tile_mask_word(a).unwrap(), "{f} d684");
        assert_eq!(word(&m, 0xda_0001_d784), eot_desc_word(a).unwrap(), "{f} d784");
        let code = prbg_code(a).unwrap().unwrap_or([0xf400_1000, 0]);
        assert_eq!([word(&m, 0xda_0001_d800), word(&m, 0xda_0001_d804)], code, "{f} d800");
        let ed = word(&m, 0xed_0000_0d18);
        assert_eq!(ed, ed_word2(ed & !(1 << 27), a), "{f} ed bit 27");
    }
    if seen == 0 {
        eprintln!("skipped: no captures under {b}");
    }
}
