//! The packets of examples/tri.rs must equal those of `rawtri --dry --kick` (pvr/rawtri.c, built here with `cc`),
//! with user pointers, kernel handles, pid and timeline fds masked (nonzero -> 1, so null-ness still counts).
//!
//! Needs the vendor inputs tri.cmd and tri_va.bin in $SMELT_TRI_DATA (never in the repository); skipped otherwise.

#[allow(dead_code)]
mod tri {
    include!("../examples/tri.rs");
}

use smelt_kmd::{abi, Recorder};
use std::path::{Path, PathBuf};
use std::process::Command;

fn parse(line: &str) -> Option<(u32, u32, usize, Vec<u8>)> {
    let rest = line.strip_prefix("PKT ")?;
    let (id, rest) = rest.split_once(" out=")?;
    let (g, f) = id.split_once('.')?;
    let (out, hex) = rest.split_once(" IN=")?;
    let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)).collect::<Result<Vec<_>, _>>().ok()?;
    Some((g.parse().ok()?, f.parse().ok()?, out.parse().ok()?, bytes))
}

#[test]
fn tri_packets_equal_rawtri_dry() {
    let Some(data) = std::env::var_os("SMELT_TRI_DATA").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_TRI_DATA to the folder with tri.cmd and tri_va.bin (vendor data, not in the repo)");
        return;
    };
    if !data.join("tri.cmd").is_file() || !data.join("tri_va.bin").is_file() {
        eprintln!("SKIP: no tri.cmd / tri_va.bin in {}", data.display());
        return;
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pvr/rawtri.c");
    let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rawtri_host");
    let built = Command::new("cc").args(["-O1", "-w", "-o"]).arg(&exe).arg(&src).status();
    if !matches!(built, Ok(s) if s.success()) {
        eprintln!("SKIP: could not build {} with cc", src.display());
        return;
    }
    let c = Command::new(&exe).args(["--dry", "--kick"]).current_dir(&data).output().expect("run rawtri --dry");
    let c_pkts: Vec<_> = String::from_utf8_lossy(&c.stdout).lines().filter_map(parse).collect();
    assert!(!c_pkts.is_empty(), "rawtri --dry printed no packets");

    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let r = tri::run(Box::new(rec), &data, 0xff00_00ff, 0);
    assert!(r.is_ok(), "tri::run: {r:?}");
    let ours = log.borrow();

    // Both sides hand out the same fake handles in the same way, so the strict pass (handles not masked) also
    // checks which object each call names: clean-up order, heap of each buffer, HWRT set of the kick.
    for handles in [true, false] {
        let mut equal = 0;
        for (i, (c, o)) in c_pkts.iter().zip(ours.iter()).enumerate() {
            let same = c.0 == o.group && c.1 == o.func && c.2 == o.out_size
                && abi::mask_packet(c.0, c.1, &c.3, handles) == abi::mask_packet(o.group, o.func, &o.input, handles);
            if same {
                equal += 1;
            } else if i - equal < 5 {
                eprintln!("DIFF #{i}\n  C:    PKT {}.{} out={} IN={:02x?}\n  Rust: {}", c.0, c.1, c.2, c.3, o.line());
            }
        }
        let what = if handles { "handles masked" } else { "handles compared" };
        println!("packets equal ({what}): {equal} of {} (C) / {} (Rust)", c_pkts.len(), ours.len());
        assert_eq!(c_pkts.len(), ours.len(), "packet count");
        assert_eq!(equal, c_pkts.len(), "packets differ ({what})");
    }
}
