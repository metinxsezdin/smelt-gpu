//! examples/compute.rs against pvr/rawcompute.c (run 7: `--submit-own ot_c5_b2end.own 0x100 chain5_same.txt`).
//!
//! rawcompute has no dry mode, and pvr/ is not changed: tests/rawcompute_shim.c includes rawcompute.c unchanged
//! with the system calls replaced by fakes (built with cc at test time). Compared: every bridge packet (pointers,
//! pid, fds masked; handles too in the first pass), the context data and FW command bytes, and every CPU-mapped
//! buffer at the kick. Also: the bridge call order against the phone log of run 7 (raw10/r7.txt), and
//! `rawcompute --check-own` on the file built here.
//!
//! Data: $SMELT_COMPUTE_DATA (scratchpad: own/va.bin, own/chain5.bin, own/chain5_same.txt, own/ot_c5_b2end.own,
//! raw10/r7.txt). Vendor data, never in the repository; skipped when missing.

#[allow(dead_code)]
mod compute {
    include!("../examples/compute.rs");
}

use smelt_kmd::{abi, Packet, Recorder};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn hexbytes(h: &str) -> Vec<u8> {
    (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()).collect()
}

struct CRun {
    pkts: Vec<Packet>,
    ctx: Vec<u8>,
    fw: Vec<u8>,
    mem: BTreeMap<u64, Vec<u8>>,
}

fn parse_c(out: &str) -> CRun {
    let mut r = CRun { pkts: Vec::new(), ctx: Vec::new(), fw: Vec::new(), mem: BTreeMap::new() };
    for l in out.lines() {
        if let Some(rest) = l.strip_prefix("PKT ") {
            let (id, rest) = rest.split_once(" out=").unwrap();
            let (g, f) = id.split_once('.').unwrap();
            let (o, h) = rest.split_once(" IN=").unwrap();
            r.pkts.push(Packet { group: g.parse().unwrap(), func: f.parse().unwrap(), out_size: o.parse().unwrap(), input: hexbytes(h) });
        } else if let Some(h) = l.strip_prefix("CTX ") {
            r.ctx = hexbytes(h);
        } else if let Some(h) = l.strip_prefix("FWCMD ") {
            r.fw = hexbytes(h);
        } else if let Some(rest) = l.strip_prefix("MEM ") {
            let (va, h) = rest.split_once(' ').unwrap();
            r.mem.insert(u64::from_str_radix(va, 16).unwrap(), hexbytes(h));
        }
    }
    r
}

fn key(p: &Packet, handles: bool) -> (u32, u32, usize, Vec<u8>) {
    (p.group, p.func, p.out_size, abi::mask_packet(p.group, p.func, &p.input, handles))
}

fn name(p: &Packet) -> &'static str {
    abi::call_by_id(p.group, p.func).map_or("?", |c| c.name)
}

/// Equal in order up to and including the kick, the same multiset after it. Returns (in order, as a set, moved).
fn compare(c: &[Packet], r: &[Packet], handles: bool) -> (bool, bool, usize) {
    let kick = |v: &[Packet]| v.iter().position(|p| (p.group, p.func) == (129, 8)).map_or(v.len(), |i| i + 1);
    let (kc, kr) = (kick(c), kick(r));
    let head = kc == kr && c[..kc].iter().zip(&r[..kr]).all(|(a, b)| key(a, handles) == key(b, handles));
    if !head {
        if let Some(i) = c[..kc].iter().zip(&r[..kr]).position(|(a, b)| key(a, handles) != key(b, handles)) {
            eprintln!("DIFF #{i}\n  C:    {}\n  Rust: {}", c[i].line(), r[i].line());
        }
    }
    let mut a: Vec<_> = c[kc..].iter().map(|p| key(p, handles)).collect();
    let mut b: Vec<_> = r[kr..].iter().map(|p| key(p, handles)).collect();
    let moved = a.iter().zip(&b).filter(|(x, y)| x != y).count();
    a.sort();
    b.sort();
    (head, a == b, moved)
}

#[test]
fn compute_equals_rawcompute_run7() {
    let Some(d) = std::env::var_os("SMELT_COMPUTE_DATA").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_COMPUTE_DATA to the scratchpad folder with own/ and raw10/ (vendor data, not in the repo)");
        return;
    };
    let own = d.join("own");
    let need = ["va.bin", "chain5.bin", "chain5_same.txt", "ot_c5_b2end.own"];
    if let Some(m) = need.iter().find(|f| !own.join(f).is_file()) {
        eprintln!("SKIP: no own/{m} in {}", d.display());
        return;
    }
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rawcompute");
    std::fs::create_dir_all(&tmp).unwrap();
    let exe = tmp.join("rawcompute_shim");
    let pvr = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pvr");
    let shim = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rawcompute_shim.c");
    let built = Command::new("cc").args(["-O1", "-w", "-I"]).arg(&pvr).arg("-o").arg(&exe).arg(&shim).status();
    if !matches!(built, Ok(s) if s.success()) {
        eprintln!("SKIP: could not build the rawcompute harness with cc");
        return;
    }
    // Inputs: the vendor va.bin, the file that ran, and an expect file equal to the input pattern (nothing runs,
    // so the words stay as written and rawcompute goes through its whole clean-up).
    std::fs::copy(own.join("va.bin"), tmp.join("va.bin")).unwrap();
    std::fs::copy(own.join("ot_c5_b2end.own"), tmp.join("ran.own")).unwrap();
    let seeds: String = (0..1024).map(|i| format!("{:08x}\n", smelt_compute::seed(i))).collect();
    std::fs::write(tmp.join("seeds.txt"), seeds).unwrap();
    let c = Command::new(&exe).args(["--submit-own", "ran.own", "0x100", "seeds.txt"]).current_dir(&tmp).output().unwrap();
    let cout = String::from_utf8_lossy(&c.stdout);
    assert!(c.status.success() && cout.contains("RESULT words=1024"), "harness run failed:\n{cout}{}", String::from_utf8_lossy(&c.stderr));
    let mut cr = parse_c(&cout);
    // Diagnostics rawcompute sends after the wait (DEVMEMGETFAULTADDRESS 6.29, GETDEVICESTATUS 1.11): read-only, not
    // part of the job; smelt-kmd does not send them.
    let diag = cr.pkts.iter().filter(|p| matches!((p.group, p.func), (6, 29) | (1, 11))).count();
    cr.pkts.retain(|p| !matches!((p.group, p.func), (6, 29) | (1, 11)));

    let rd = |f: &str| std::fs::read(own.join(f)).unwrap();
    let inp = compute::load(&rd("va.bin"), &rd("chain5.bin"), &String::from_utf8_lossy(&rd("chain5_same.txt"))).expect("load");
    let rec = Recorder::new(false);
    let log = rec.packets.clone();
    let out = compute::run(Box::new(rec), &inp, true).expect("compute::run");
    let ours = log.borrow();

    let mut checks: Vec<(String, bool)> = Vec::new();
    for handles in [false, true] {
        let (head, tail, moved) = compare(&cr.pkts, &ours, !handles);
        let w = if handles { "handles compared" } else { "handles masked" };
        checks.push((format!("packets up to the kick, in order ({w})"), head));
        checks.push((format!("clean-up packets, same set ({w}; {moved} of them at another place)"), tail));
    }
    checks.push((format!("packet count {} (C, {diag} diagnostics left out) / {} (Rust)", cr.pkts.len(), ours.len()), cr.pkts.len() == ours.len()));
    checks.push(("context data bytes".into(), cr.ctx == out.ctx_data && !cr.ctx.is_empty()));
    checks.push(("FW command bytes".into(), cr.fw == out.fw_cmd && cr.fw.len() == 0x78));
    let ours_mem: BTreeMap<u64, Vec<u8>> = out.mem.iter().cloned().collect();
    let vas: Vec<String> = cr.mem.keys().map(|v| format!("{v:#x}")).collect();
    checks.push((format!("GPU memory at the kick: {} buffers {}", cr.mem.len(), vas.join(" ")), cr.mem == ours_mem));
    for (va, b) in &cr.mem {
        if ours_mem.get(va) != Some(b) {
            eprintln!("  memory differs at {va:#x}");
        }
    }

    // The phone log of run 7: names of the bridge calls in order.
    if let Ok(log7) = std::fs::read_to_string(d.join("raw10/r7.txt")) {
        let phone: Vec<&str> = log7.lines().filter_map(|l| l.strip_prefix("ok ")).filter(|n| !n.contains(' ')).collect();
        let rust: Vec<&str> = ours.iter().map(name).collect();
        let k = |v: &[&str]| v.iter().position(|n| *n == "RGXKICKCDM").map_or(v.len(), |i| i + 1);
        let head = k(&phone) == k(&rust) && phone[..k(&phone)] == rust[..k(&rust)];
        let (mut a, mut b) = (phone[k(&phone)..].to_vec(), rust[k(&rust)..].to_vec());
        let moved = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        a.sort();
        b.sort();
        checks.push((format!("call names vs phone log r7.txt up to the kick ({} calls)", k(&phone)), head));
        checks.push((format!("call names vs phone log after the kick, same set ({moved} at another place)"), a == b));
    } else {
        eprintln!("SKIP part: no raw10/r7.txt");
    }

    // rawcompute's own pre-submit check on the file built here.
    std::fs::write(tmp.join("rust.own"), inp.job.to_va_bin()).unwrap();
    let chk = Command::new(&exe).args(["--check-own", "rust.own", "0x100"]).current_dir(&tmp).output().unwrap();
    checks.push(("rawcompute --check-own on the Rust file, mask 0x100".into(),
        chk.status.success() && String::from_utf8_lossy(&chk.stdout).contains("DONE")));

    let right = checks.iter().filter(|c| c.1).count();
    for (what, ok) in &checks {
        println!("{} {what}", if *ok { "OK  " } else { "DIFF" });
    }
    println!("rawcompute comparison: {right} of {} checks", checks.len());
    assert_eq!(right, checks.len());
}
