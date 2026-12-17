//! The built records must equal, byte for byte, what `pvr/tools/pds.py own` makes (run at test time) and the
//! files that ran on the phone (runs 3-7 of pvr/PDS-NOTES.md section 9). The vendor-layout build must equal the
//! structures in the 6 compute captures.
//!
//! Data: $SMELT_COMPUTE_DATA = the scratchpad folder with own/ (chain5.bin, *.own) and pvrcompute/out/*.va. Vendor
//! data, never in the repository; skipped (with a SKIP message, shown with --nocapture) when missing.

use smelt_compute::{build, read_records, Block2, Buf, Code, Record, Spec, Tail, OWN_LAYOUT, VENDOR_CONSTS, VENDOR_LAYOUT,
    VENDOR_SHADER, VENDOR_SHADER_LEN};
use std::path::{Path, PathBuf};
use std::process::Command;

fn data() -> Option<PathBuf> {
    let Some(d) = std::env::var_os("SMELT_COMPUTE_DATA").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_COMPUTE_DATA to the folder with own/ and pvrcompute/out/ (vendor data, not in the repo)");
        return None;
    };
    if !d.join("own/chain5.bin").is_file() {
        eprintln!("SKIP: no own/chain5.bin in {}", d.display());
        return None;
    }
    Some(d)
}

fn pds_py() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pvr/tools/pds.py")
}

const BUF: [Buf; 1] = [Buf { va: 0x80_0036_f000, size: 0x1000 }];

#[test]
fn own_files_equal_pds_py_and_the_files_that_ran() {
    let Some(d) = data() else { return };
    let code = std::fs::read(d.join("own/chain5.bin")).expect("chain5.bin");
    let k1 = [0x2023, 0x1045, 0x1067, 0x1089, 0x10ab, 0x10cd, 0x10ef, 0x400];
    let vendor = Code::At { va: VENDOR_SHADER, len: VENDOR_SHADER_LEN };
    let base = Spec { code: vendor, workgroups: 1, buffers: &BUF, constants: &VENDOR_CONSTS, tail: Tail::Ours, block2: Block2::Vendor,
        layout: OWN_LAYOUT };
    let mut moved = OWN_LAYOUT;
    moved.stream = VENDOR_LAYOUT.stream;
    let c5 = d.join("own/chain5.bin").to_string_lossy().into_owned();
    // (file, ran on the phone, pds.py arguments, spec)
    let cases: Vec<(&str, &str, Vec<&str>, Spec)> = vec![
        ("vt.own", "run 3", vec!["--tail", "vendor"], Spec { tail: Tail::Vendor, ..base }),
        ("vt_s.own", "never ran", vec!["--tail", "vendor", "--stream", "0x8000371000"], Spec { tail: Tail::Vendor, layout: moved, ..base }),
        ("ot.own", "run 4", vec![], base),
        ("ot_k1.own", "run 5", vec!["--consts", "0x2023,0x1045,0x1067,0x1089,0x10ab,0x10cd,0x10ef,0x400"], Spec { constants: &k1, ..base }),
        ("ot_chain5.own", "run 6", vec!["--code", &c5], Spec { code: Code::Own(&code), ..base }),
        ("ot_c5_b2end.own", "run 7", vec!["--code", &c5, "--b2", "end"], Spec::new(&code, 1, &BUF, &VENDOR_CONSTS)),
    ];
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (mut right, mut total) = (0, 0);
    for (name, ran, args, spec) in &cases {
        let ours = build(spec).expect("build").to_va_bin();
        let out = tmp.join(format!("py_{name}"));
        let st = Command::new("python3").arg(pds_py()).arg("own").arg(&out).args(args).output().expect("python3");
        assert!(st.status.success(), "pds.py own {name}: {}", String::from_utf8_lossy(&st.stderr));
        let py = std::fs::read(&out).expect("pds.py output");
        let same_py = py == ours;
        total += 1;
        right += same_py as u32;
        let file = d.join("own").join(name);
        let same_file = std::fs::read(&file).ok().map(|f| f == ours);
        if same_file.is_some() {
            total += 1;
            right += (same_file == Some(true)) as u32;
        }
        println!("{name:16} ({ran:9}) {} bytes: pds.py {}, file {}", ours.len(), if same_py { "SAME" } else { "DIFF" },
            match same_file { Some(true) => "SAME", Some(false) => "DIFF", None => "missing" });
        if !same_py {
            first_diff(&read_records(&py).unwrap(), &read_records(&ours).unwrap());
        }
    }
    println!("own files: {right} of {total} byte for byte");
    assert_eq!(right, total);
}

fn first_diff(a: &[Record], b: &[Record]) {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            let i = x.data.iter().zip(&y.data).position(|(p, q)| p != q);
            eprintln!("  first difference: record {:#x} / {:#x}, flags {:#x} / {:#x}, byte {:?}", x.va, y.va, x.flags, y.flags, i);
            return;
        }
    }
    eprintln!("  records: {} vs {}", a.len(), b.len());
}

fn rd(recs: &[Record], a: u64, n: usize) -> Vec<u32> {
    for r in recs {
        if r.va <= a && a + 4 * n as u64 <= r.va + r.data.len() as u64 {
            let o = (a - r.va) as usize;
            return r.data[o..o + 4 * n].as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
        }
    }
    panic!("{a:#x} not in dump");
}

/// pds.py `check`: the builder with the vendor's addresses, inputs read back from each capture.
#[test]
fn vendor_layout_equals_the_captures() {
    let Some(d) = data() else { return };
    let mut files: Vec<PathBuf> = std::fs::read_dir(d.join("pvrcompute/out")).map(|r| r.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "va")).collect()).unwrap_or_default();
    files.sort();
    if files.is_empty() {
        eprintln!("SKIP: no pvrcompute/out/*.va");
        return;
    }
    let l = VENDOR_LAYOUT;
    let mut ok = 0;
    for f in &files {
        let b = read_records(&std::fs::read(f).unwrap()).unwrap();
        let (kd, desc, sd, s) = (rd(&b, l.k_data, 6), rd(&b, l.desc, 3), rd(&b, l.sd_data, 6), rd(&b, l.stream, 16));
        let shader = smelt_compute::USC_HEAP + ((kd[4] as u64) << 2);
        let len = ((kd[0] as u64) << 2) + smelt_compute::USC_HEAP + 4 - shader;
        let consts_va = sd[0] as u64 | (sd[1] as u64) << 32;
        let consts = rd(&b, consts_va, (sd[2] & 0xfff) as usize);
        let bufs = [Buf { va: desc[0] as u64 | (desc[1] as u64) << 32, size: desc[2] }];
        let mut lay = l;
        lay.consts = consts_va;
        let spec = Spec { code: Code::At { va: shader, len: len as u32 }, workgroups: s[11] + 1, buffers: &bufs, constants: &consts,
            tail: Tail::Vendor, block2: Block2::Vendor, layout: lay };
        let w = smelt_compute::build_words(&spec).expect("build");
        // The words pds.py build makes (its data areas are not padded); the stream must end after 5 blocks.
        let mut bad = Vec::new();
        for (a, n) in [(l.k_code, 5), (l.k_data, 6), (l.sd_code, 2), (l.sd_data, 6), (l.desc, 3), (l.stream, 40), (consts_va, consts.len())] {
            if w[&a][..n] != rd(&b, a, n)[..] {
                bad.push(format!("{a:#x}"));
            }
        }
        if rd(&b, l.stream + 0xa0, 8).iter().any(|&x| x != 0) {
            bad.push("stream continues past 0xa0".into());
        }
        println!("{:10} wg {} len {len}: {}", f.file_name().unwrap().to_string_lossy(), s[11] + 1,
            if bad.is_empty() { "SAME".into() } else { format!("DIFF {bad:?}") });
        ok += bad.is_empty() as usize;
    }
    println!("captures: {ok} of {} reproduced", files.len());
    assert_eq!(ok, files.len());
}
