//! Local check of the HM1 job (pairjob.rs), run only when SMELT_HM_LOCAL names a folder with the local files (vendor
//! data, never in git): alloc.txt, page0.va, hm.json (compiler own_pair_hm), expect.json (expect_hm2.py), sync (hex),
//! ref/ (p6: tri.cmd, tri_va.bin) and out/ (a2, the input checked with gfxreach, ptrcheck and the dry run).
//! The output must equal out/ word for word, and differ from ref/ only in the listed, unreached buffers.
use smelt_cmd::assemble::{by_buffer, diff, Alloc, Page0};
use smelt_cmd::pairjob::{pair_job, PairJob};
use smelt_cmd::snap::Snapshot;
use std::path::Path;

/// Differences to p6 by buffer: all unreached by gfxreach (TARGET4-NOTES 14.1).
const EXPECTED: [(&str, usize); 17] = [
    ("0x8000020000", 118),
    ("0x8000363000", 10),
    ("0x8000370000", 5),
    ("0x8000371000", 4),
    ("0x8000376000", 4),
    ("0xda00010000", 165),
    ("0xda00019000", 127),
    ("0xda0001a000", 847),
    ("0xda0001e000", 232),
    ("0xe000210000", 770),
    ("0xe00023a000", 681),
    ("0xe00023b000", 7063),
    ("0xe000246000", 2332),
    ("0xed00000000", 626),
    ("0xf000010000", 3),
    ("0xf04000f000", 2),
    ("TOTAL", 12989),
];

#[test]
fn hm1_job_local() {
    let Ok(d) = std::env::var("SMELT_HM_LOCAL") else {
        eprintln!("SMELT_HM_LOCAL not set: skipped");
        return;
    };
    let d = Path::new(&d);
    let rd = |n: &str| std::fs::read_to_string(d.join(n)).unwrap();
    let sync = u32::from_str_radix(rd("sync").trim(), 16).unwrap();
    let j = PairJob::from_json(&rd("hm.json"), &rd("expect.json"), sync).unwrap();
    let s = pair_job(
        &j,
        &Alloc::load(&d.join("alloc.txt")).unwrap(),
        &Page0::load(&d.join("page0.va")).unwrap(),
    )
    .unwrap();
    let out = Snapshot::load_tri(&d.join("out")).unwrap();
    assert!(
        diff(&s, &out).is_empty(),
        "differs from out/: {:?}",
        &diff(&s, &out)[..4.min(diff(&s, &out).len())]
    );
    let r = Snapshot::load_tri(&d.join("ref")).unwrap();
    let dd = diff(&s, &r);
    let mut got: Vec<(String, usize)> = by_buffer(&r, &dd)
        .into_iter()
        .map(|(k, n, _)| (k, n))
        .collect();
    got.push(("TOTAL".into(), dd.len()));
    let want: Vec<(String, usize)> = EXPECTED.iter().map(|(k, n)| (k.to_string(), *n)).collect();
    assert_eq!(got, want);
}
