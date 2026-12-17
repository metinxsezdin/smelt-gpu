//! `passes::ios_pass` against the pm4 input that passed 1024/1024 on the phone (PHONE-RUNS 2026-12-18 00:38), read at
//! test time from $PVRSP/ios3pm/pm4/tri_va.bin (never in git); skipped when absent. Every block we build (Ours) must
//! equal pm4 word for word; Input / Compiler blocks are fed from pm4 itself, so they only check placement.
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
    let (va, x) = m.iter().find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64).expect("mapped");
    let o = (a - va) as usize;
    (0..n).map(|k| u32::from_le_bytes(x[o + 4 * k..o + 4 * k + 4].try_into().unwrap())).collect()
}

#[test]
fn ios_pass_reproduces_pm4() {
    let Ok(b) = std::env::var("PVRSP") else { return eprintln!("skipped: PVRSP unset") };
    let Some(m) = load(&format!("{b}/ios3pm/pm4/tri_va.bin")) else { return eprintln!("skipped: no pm4 input") };
    let pl = IosPlaces::rawtex_pm4();
    let arr = |a, n| words(&m, a, n);
    let inp = IosInputs {
        clear_prog: arr(pl.clear_prog, 12).try_into().unwrap(),
        bg2_prog: arr(pl.bg2_prog, 18).try_into().unwrap(),
        dout_u_prog: arr(pl.dout_u_prog, 7).try_into().unwrap(),
    };
    let draw = IosDraw { ispa_va: 0x80_0039_7128, ispa: 0x002e_0f00, blend: true,
        programs: vec![(0xe0_0024_9634, arr(0xe0_0024_9634, 1))] };
    let out = ios_pass(32, 32, true, Some(0x80_003b_8000), 0xff40_0000, &[draw], &pl, &inp).unwrap();
    let mut ours = 0;
    for blk in &out {
        assert_eq!(words(&m, blk.va, blk.words.len()), blk.words, "{} at {:#x}", blk.name, blk.va);
        if blk.origin == IosOrigin::Ours {
            ours += blk.words.len();
        }
    }
    eprintln!("pm4: {} blocks, {ours} words ours, all equal", out.len());
}
