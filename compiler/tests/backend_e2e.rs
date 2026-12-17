//! Back half, offline: encoders against captured vendor groups, instruction selection end to end
//! (.ll -> IR -> machine ops -> words) against the vendor's captured programs, and the pixel model.
//!
//! Vendor captures are read at run time from the directories in two environment variables and are never
//! stored here:
//!   SMELT_FRAGCAP  batch 1 (an.txt, f00-f11)            e.g. SP/fragcap
//!   SMELT_CAP2     batch 2 (runs.txt, frag/bNN_*.va.ta3d) e.g. SP/cap2
//! Without them the comparisons print SKIPPED and pass. SMELT_CCOWN_OUT=DIR also writes the compiled run list
//! (cc*/k* shaders) for compiler/tools/ccown.py.

use smelt_shaderc::backend::{Confidence, FOp, FSrc, MachineOp, Pvr, Reg};
use smelt_shaderc::interp::{run, Env};
use smelt_shaderc::ir::{Func, Input, Output};
use smelt_shaderc::isel::{self, FragTarget};
use smelt_shaderc::{lower, passes, Error};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn assemble(ll: &Path) -> Vec<u8> {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(ll.file_name().unwrap()).with_extension("bc");
    let st = Command::new("clang").args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"]).arg(ll).arg("-o").arg(&out).status().expect("clang");
    assert!(st.success(), "clang failed on {}", ll.display());
    std::fs::read(out).unwrap()
}
fn compile(dir: &str, name: &str) -> Result<Func, Error> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(dir).join(format!("{name}.ll"));
    passes::optimise(&lower::lower_bytes(&assemble(&p), name)?)
}

// ---------------------------------------------------------------- capture readers
fn load_dump(p: &Path) -> Vec<(u64, Vec<u8>)> {
    let d = std::fs::read(p).unwrap();
    let (mut o, mut b) = (0, vec![]);
    while o + 24 <= d.len() {
        let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
        let (va, ln) = (q(0), q(8) as usize);
        o += 24;
        b.push((va, d[o..o + ln].to_vec()));
        o += ln;
    }
    b
}
fn words(b: &[(u64, Vec<u8>)], a: u64, n: usize) -> Option<Vec<u32>> {
    b.iter().find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64).map(|(va, x)| {
        let o = (a - va) as usize;
        (0..n).map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap())).collect()
    })
}

struct Cap {
    ao: u8,
    prog: Vec<u32>,
    colour: u32,
    pixel: Option<u32>,
}

/// {name: capture}; names f00..f11 and b00..b33 (frag_fields.py's readers, in Rust).
fn captures() -> Option<BTreeMap<String, Cap>> {
    let (Ok(f1), Ok(f2)) = (std::env::var("SMELT_FRAGCAP"), std::env::var("SMELT_CAP2")) else { return None };
    let mut m = BTreeMap::new();
    // batch 1: an.txt; pixels from GFX-NOTES (also in frag_fields.B1_PIXEL), colour c3965a21
    let b1px: BTreeMap<&str, u32> = [
        ("f00", 0xc3965a21), ("f01", 0xc396215a), ("f02", 0xc3215a96), ("f03", 0x21965ac3), ("f09", 0x614b2d10), ("f10", 0x95582004), ("f11", 0xe3b67a41),
    ]
    .into();
    let mut cur = String::new();
    for l in std::fs::read_to_string(Path::new(&f1).join("an.txt")).ok()?.lines() {
        if l.starts_with("==") {
            cur = l.split_whitespace().nth(1).unwrap_or("").split('.').next().unwrap_or("")[..3].to_string();
        } else if let Some(i) = l.find("e000249680 len ") {
            let hex = l[i..].split(": ").nth(1).unwrap_or("");
            let prog = hex.split_whitespace().map(|h| u32::from_le_bytes(u32::from_str_radix(h, 16).unwrap().to_be_bytes())).collect();
            m.insert(cur.clone(), Cap { ao: 1, prog, colour: 0xc3965a21, pixel: b1px.get(cur.as_str()).copied() });
        }
    }
    // batch 2
    let runs = std::fs::read_to_string(Path::new(&f2).join("runs.txt")).ok()?;
    let mut px = BTreeMap::new();
    for l in runs.lines() {
        let Some(i) = l.find(" frag b") else { continue };
        let n = l[i + 6..i + 9].to_string();
        let Some(j) = l.find("[colour=0x") else { continue };
        let col = u32::from_str_radix(&l[j + 10..j + 18], 16).unwrap();
        let got = l.find("got 0x").map(|g| u32::from_str_radix(&l[g + 6..g + 14], 16).unwrap()).unwrap_or(col);
        px.insert(n, (col, got));
    }
    for e in std::fs::read_dir(Path::new(&f2).join("frag")).ok()? {
        let p = e.ok()?.path();
        let fname = p.file_name()?.to_string_lossy().into_owned();
        if !fname.ends_with(".va.ta3d") {
            continue;
        }
        let n = fname[..3].to_string();
        let b = load_dump(&p);
        let Some(pd) = words(&b, 0xda0001f000, 40) else { continue };
        let mut cap = None;
        for i in 0..pd.len() - 4 {
            if pd[i] == 0x375020 && pd[i + 1] == 0x80 && (0x92000..0x93000).contains(&pd[i + 4]) {
                let ao = ((pd[i + 2] >> 13) & 0x1fff) as u8;
                let w = words(&b, 0xe000000000 + ((pd[i + 4] as u64) << 2), 64).unwrap();
                let prog: Vec<u32> = w.into_iter().take_while(|&x| x != 0).collect();
                let (colour, got) = px.get(&n).copied().unwrap_or((0, 0));
                cap = Some(Cap { ao, prog, colour, pixel: Some(got) });
            }
        }
        if let Some(c) = cap {
            m.insert(n, c);
        }
    }
    Some(m)
}

fn groups(w: &[u32]) -> Vec<Vec<u32>> {
    let (mut g, mut c) = (vec![], vec![]);
    for &x in w {
        c.push(x);
        if x >> 31 == 1 {
            g.push(std::mem::take(&mut c));
        }
    }
    g
}
fn to_words(b: &[u8]) -> Vec<u32> {
    b.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}
fn bit(g: &[u32], k: usize) -> u32 {
    g.get(k / 32).map_or(0, |w| (w >> (k % 32)) & 1)
}
fn field(g: &[u32], bits: &[usize]) -> u32 {
    bits.iter().enumerate().map(|(i, &k)| bit(g, k) << i).sum()
}

/// Decode a captured float ALU group with the notes' fields (A, B+8*b50, C+8*b37, op 7/13/17/48, negates
/// 47/52) and the kind flags (B not a register: bit 1; C not a register: bit 2). None for move/temp forms.
fn decode_falu(g: &[u32], ch: u8) -> Option<MachineOp> {
    let kidx = |i: u32| -> Option<u32> {
        Some(match i {
            0 => 2.0f32,
            1 => 1.0,
            2 => 0.5,
            6 => 0.25,
            8 => 0.3,
            9 => 0.125,
            13 => 0.75,
            _ => return None,
        }
        .to_bits())
    };
    if bit(g, 3) == 1 || bit(g, 75) == 1 || field(g, &[11, 15]) != 0 {
        return None; // temp destination (bit 3), also-write-a-temp (word 2 bit 75, b01/f04), or the move form (11, 15)
    }
    let op = match (bit(g, 7), bit(g, 13), bit(g, 17), bit(g, 48)) {
        (1, 0, 0, 0) => FOp::Mul,
        (0, 1, 0, 0) => FOp::Add,
        (0, 1, 1, 0) => FOp::Min,
        (0, 1, 1, 1) => FOp::Max,
        (0, 0, 0, 0) => FOp::Fma,
        _ => return None,
    };
    let a = field(g, &[6, 12, 20]) as u8;
    let bv = field(g, &[22, 32, 38]) + 8 * bit(g, 50);
    let cv = field(g, &[14, 21, 25]) + 8 * bit(g, 37);
    let src = |notreg: u32, v: u32| if notreg == 1 { kidx(v).map(FSrc::K) } else { Some(FSrc::Sh(v as u8)) };
    let b = if matches!(op, FOp::Mul | FOp::Fma) { Some(src(bit(g, 1), bv)?) } else { None };
    let c = if op != FOp::Mul { Some(src(bit(g, 2), cv)?) } else { None };
    if c == Some(FSrc::Sh(0)) || b == Some(FSrc::Sh(0)) || a == 0 {
        return None; // register 0 = a temp
    }
    Some(MachineOp::FAlu { op, channel: ch, a, b, c, neg_a: bit(g, 47) == 1, neg_c: bit(g, 52) == 1 })
}

fn hex(w: &[u32]) -> String {
    w.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- 1. encoders against captured groups
#[test]
fn encoders_vs_captured_groups() {
    let Some(caps) = captures() else {
        eprintln!("SKIPPED: set SMELT_FRAGCAP and SMELT_CAP2 to the capture directories");
        return;
    };
    let p = Pvr;
    let (mut right, mut total, mut refused) = (0, 0, vec![]);
    let mut by_conf: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let (mut mv_right, mut mv_total) = (0, 0);
    for (n, c) in &caps {
        if n.as_str() > "b23" && n.starts_with('b') {
            continue; // varyings / FragCoord: other program
        }
        let g = groups(&c.prog);
        if g.len() < 6 || g.len() > 6 {
            continue; // only the one-group-per-channel programs (G0-G3, G4, end)
        }
        for (ch, grp) in g[..4].iter().enumerate() {
            // moves: the convert form with S = source (fcvt encoder), only sh1-4 exists in it
            if field(grp, &[11, 15]) == 3 && bit(grp, 3) == 0 && bit(grp, 75) == 0 && field(grp, &[6, 12, 20]) == 0 {
                let s = field(grp, &[14, 21, 25]) as u8;
                if s == 0 {
                    continue;
                }
                mv_total += 1;
                let got = p.encode_tagged(&MachineOp::Fcvt { channel: ch as u8, src: Reg::Sh(s) }).map(|t| to_words(&t.0));
                if got.as_deref() == Ok(&grp[..]) {
                    mv_right += 1;
                } else {
                    eprintln!("  move miss {n} G{ch}: {} vs {:?}", hex(grp), got.map(|w| hex(&w)));
                }
                continue;
            }
            let Some(m) = decode_falu(grp, ch as u8) else { continue };
            total += 1;
            match p.encode_tagged(&m) {
                Ok((b, conf, _)) => {
                    let e = by_conf.entry(format!("{conf:?}")).or_default();
                    e.1 += 1;
                    if to_words(&b) == *grp {
                        right += 1;
                        e.0 += 1;
                    } else {
                        eprintln!("  MISS {n} G{ch} {m:?}\n     vendor {}\n     ours   {}", hex(grp), hex(&to_words(&b)));
                    }
                }
                Err(e) => refused.push(format!("{n} G{ch}: {e}")),
            }
        }
    }
    eprintln!("float ALU groups re-encoded from their decoded fields: {right} of {total} byte-identical; by confidence {by_conf:?}");
    eprintln!("refused: {} {refused:?}", refused.len());
    eprintln!("move (fcvt) groups: {mv_right} of {mv_total}");
    assert_eq!(right + refused.len(), total, "an encoder disagrees with a captured group");
    assert_eq!(mv_right, mv_total);
}

// ---------------------------------------------------------------- 2./3. fragment shaders end to end
const VENDOR: [&str; 31] = [
    "f00", "f01", "f02", "f03", "f09", "f10", "f11", "b00", "b01", "b02", "b03", "b04", "b05", "b06", "b07", "b08", "b09", "b10", "b11", "b12", "b13", "b14",
    "b15", "b16", "b17", "b18", "b19", "b20", "b23", "b21", "b22",
];

/// The program words of a compiled fragment shader, its lowest confidence, and notes.
fn frag_words(f: &Func, ao: u8) -> Result<(Vec<MachineOp>, Vec<u32>, Confidence, Vec<String>), Error> {
    let ops = isel::select_fragment(f, FragTarget { ao, max_words: 64 })?;
    let p = Pvr;
    let (mut w, mut conf, mut notes) = (vec![], Confidence::ProvenOnGpu, vec![]);
    for m in &ops {
        let (b, c, n) = p.encode_tagged(m)?;
        w.extend(to_words(&b));
        conf = conf.max(c);
        if !n.is_empty() {
            notes.push(n);
        }
    }
    Ok((ops, w, conf, notes))
}

/// Pixel predicted for uniform colour `abgr`: the interpreter gives the f32 channel values, the f16 model
/// (moves exact) gives the bytes.
fn predict(f: &Func, ops: &[MachineOp], abgr: u32) -> Option<u32> {
    let mut env = Env::default();
    env.buffers.insert(0, isel::colour_floats(abgr).iter().map(|x| x.to_bits()).collect());
    let r = run(f, &env, None).unwrap();
    let mut px = 0;
    for ch in 0..4u8 {
        let x = f32::from_bits(r.outputs[&(Output::Color { target: 0 }, ch)]);
        let b = match ops[ch as usize] {
            MachineOp::Fcvt { .. } => isel::unorm8_move(x)?,
            _ => isel::unorm8_alu(x)?,
        };
        px |= (b as u32) << (8 * ch);
    }
    Some(px)
}

#[test]
fn fragment_shaders_vs_vendor_programs() {
    let caps = captures();
    if caps.is_none() {
        eprintln!("SKIPPED vendor comparison: set SMELT_FRAGCAP and SMELT_CAP2; compiling only");
    }
    let (mut same, mut cmp, mut px_ok, mut px_tot) = (0, 0, 0, 0);
    for n in VENDOR {
        let f = match compile("frag", n) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("{n}: not compiled: {e}");
                cmp += caps.is_some() as u32;
                continue;
            }
        };
        let Some(c) = caps.as_ref().and_then(|m| m.get(n)) else {
            let r = frag_words(&f, 1).map(|t| hex(&t.1));
            eprintln!("{n}: (no capture) {r:?}");
            continue;
        };
        cmp += 1;
        match frag_words(&f, c.ao) {
            Ok((ops, w, conf, _)) => {
                let eq = w == c.prog;
                same += eq as u32;
                let pred = predict(&f, &ops, c.colour);
                if let (Some(p), Some(g)) = (pred, c.pixel) {
                    for k in 0..4 {
                        px_tot += 1;
                        px_ok += ((p >> (8 * k)) & 255 == (g >> (8 * k)) & 255) as u32;
                    }
                }
                eprintln!(
                    "{n}: ao {} {} ({conf:?}); pixel for {:08x}: predicted {:08x?}, measured {:08x?}",
                    c.ao,
                    if eq { "IDENTICAL to the vendor program".to_string() } else { format!("DIFFERS\n     vendor {}\n     ours   {}", hex(&c.prog), hex(&w)) },
                    c.colour,
                    pred,
                    c.pixel
                );
            }
            Err(e) => eprintln!("{n}: refused: {e}"),
        }
    }
    if caps.is_some() {
        eprintln!("programs identical to the vendor's: {same} of {cmp}; predicted pixel bytes right: {px_ok} of {px_tot}");
        assert!(same >= 27, "fewer identical programs than when this test was written");
        assert_eq!(px_ok, px_tot);
    }
}

#[test]
fn fragment_refusals() {
    // things the selection must refuse rather than guess
    let p = Pvr;
    let bad = [
        MachineOp::FAlu { op: FOp::Mul, channel: 0, a: 1, b: Some(FSrc::K(0x3f80_0000)), c: None, neg_a: false, neg_c: false }, // 1.0 in B: class never seen in B
        MachineOp::FAlu { op: FOp::Mul, channel: 0, a: 1, b: Some(FSrc::K(0x4040_0000)), c: None, neg_a: false, neg_c: false }, // 3.0: not in the table
        MachineOp::FAlu { op: FOp::Mul, channel: 0, a: 1, b: Some(FSrc::Sh(2)), c: None, neg_a: true, neg_c: false },           // negated mul
        MachineOp::FAlu { op: FOp::Fma, channel: 0, a: 1, b: Some(FSrc::K(0x3f00_0000)), c: Some(FSrc::Sh(2)), neg_a: false, neg_c: false }, // fma r*k+r
        MachineOp::FAlu { op: FOp::Add, channel: 0, a: 8, b: None, c: Some(FSrc::Sh(2)), neg_a: false, neg_c: false },          // sh8
        MachineOp::IAlu { op: smelt_shaderc::backend::IOp::Add, dst: Reg::R(7), a: Reg::R(1), b: Reg::R(2), wait: false },      // add without bit 45
    ];
    for m in bad {
        assert!(matches!(p.encode_tagged(&m), Err(Error::Encode(_))), "{m:?} should be refused");
    }
    // fits are tagged
    let fit = MachineOp::FAlu { op: FOp::Add, channel: 0, a: 1, b: None, c: Some(FSrc::K(0x4000_0000)), neg_a: false, neg_c: false };
    assert_eq!(p.encode_tagged(&fit).unwrap().1, Confidence::Fit);
    // pixel model spot checks (ISA-FRAG-NOTES 3.1): 0x21*0.5 -> 0x10, 0.5 -> 0x80, b23 discriminator
    assert_eq!(isel::unorm8_alu(0x21 as f32 / 255.0 * 0.5), Some(0x10));
    assert_eq!(isel::unorm8_alu(0.5), Some(0x80));
    let c = isel::colour_floats(0x0d0bff07);
    let b23: Vec<u8> = c.iter().map(|x| isel::unorm8_alu(x * 0.5).unwrap()).collect();
    assert_eq!(b23, [0x03, 0x80, 0x06, 0x07]);
    // shaders that need temporaries are refused (b01 is compiled but differs: the vendor shares x*w)
    for (n, want) in [("b01", true)] {
        let f = compile("frag", n).unwrap();
        assert_eq!(isel::select_fragment(&f, FragTarget::RAWTRI).is_ok(), want, "{n}");
    }
}

// ---------------------------------------------------------------- 4. kernels in the batch 3 shell
fn seed(i: u32) -> u32 {
    let mut i = (i + 1).wrapping_mul(0x9E3779B1);
    i ^= i >> 15;
    i = i.wrapping_mul(0x85EBCA77);
    i ^ i >> 13
}

/// Expected 1024 words of the shell running our groups: the interpreter gives our two stores per tid, the
/// shell gives the other product slots (R(k+1) * multiplier) and leaves the rest of v.
fn shell_expect(f: &Func, d: u32) -> Vec<u32> {
    let v: Vec<u32> = (0..1024).map(seed).collect();
    let mut w = v.clone();
    for b in 0..32u32 {
        let mut env = Env::default();
        env.buffers.insert(0, v.clone());
        env.set(Input::Builtin("thread_position_in_grid".into()), &[b]);
        let r = run(f, &env, None).unwrap();
        let o = &r.buffers[&0];
        w[(256 + b) as usize] = o[(256 + b) as usize];
        for j in 1..=8u32 {
            let i = (256 + 32 * j + b) as usize;
            w[i] = if j == d { o[i] } else { v[(32 * (j - 1) + b) as usize].wrapping_mul(isel::shell_mul(j - 1)) };
        }
    }
    w
}

fn asm_py(expr: &str) -> Option<String> {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pvr/tools");
    let o = Command::new("python3").arg("-c").arg(format!("import sys; sys.path.insert(0, {:?}); import asm; print({expr})", tools)).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

const KERNELS: [(&str, u32); 5] = [("k1_sub_d7", 7), ("k2_add_d7", 7), ("k3_mad_d7", 7), ("k4_mul_d8", 8), ("k5_rsub_d5", 5)];

#[test]
fn shell_kernels() {
    let p = Pvr;
    // the same groups through pvr/tools/asm.py (alu(), the generator of the ALUOWN runs)
    let want: BTreeMap<&str, &str> = [
        ("k1_sub_d7", "asm.alu('sub', 2, 3, 0, 2).hex() + asm.alu('sub', 4, 5, 7, 2).hex()"),
        ("k2_add_d7", "asm.alu('sub', 2, 3, 0, 2).hex() + asm.alu('add', 4, 5, 7, extra=(45,)).hex()"),
        ("k3_mad_d7", "asm.alu('sub', 2, 3, 0, 2).hex() + asm.alu('mul', 4, 5, 7, extra=(45,)).hex() + asm.alu('sub', 2, 3, 0, 2, (45,)).hex() + asm.alu('add', 6, 7, 7, extra=(45,)).hex()"),
        ("k4_mul_d8", "asm.alu('sub', 2, 3, 0, 2).hex() + asm.alu('mul', 2, 7, 8).hex()"),
        ("k5_rsub_d5", "asm.alu('sub', 2, 3, 0, 2).hex() + asm.alu('sub', 1, 8, 5, 1).hex()"),
    ]
    .into();
    let out = std::env::var("SMELT_CCOWN_OUT").ok().map(PathBuf::from);
    for (n, d) in KERNELS {
        let f = compile("kern", n).unwrap_or_else(|e| panic!("{n}: {e}"));
        let ops = isel::select_shell_kernel(&f).unwrap_or_else(|e| panic!("{n}: {e}"));
        let mut hexs = String::new();
        let mut lines = vec![];
        for m in &ops {
            let (b, c, note) = p.encode_tagged(m).unwrap();
            let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
            lines.push(format!("{h} {c:?} {m:?} {note}"));
            hexs += &h;
        }
        match asm_py(want[n]) {
            Some(py) => assert_eq!(hexs, py, "{n}: our groups differ from asm.py's"),
            None => eprintln!("SKIPPED asm.py comparison (python3/pvr tools)"),
        }
        eprintln!("{n}:\n  {}", lines.join("\n  "));
        let exp = shell_expect(&f, d);
        if let Some(o) = out.as_ref().filter(|_| n != "k5_rsub_d5") {
            // k5 (RSub into a register, never run) is not in the 8-run list
            std::fs::create_dir_all(o).unwrap();
            std::fs::write(o.join(format!("{n}.groups")), lines.join("\n") + "\n").unwrap();
            std::fs::write(o.join(format!("{n}.txt")), exp.iter().map(|x| format!("{x:08x}\n")).collect::<String>()).unwrap();
        }
    }
}

/// The fragment run list for rawtri (cc*): words, kick colour and expected pixel, for tools/ccown.py.
#[test]
fn fragment_run_list() {
    let out = std::env::var("SMELT_CCOWN_OUT").ok().map(PathBuf::from);
    for (n, kick) in [("cc1_move", 0xc3965a21u32), ("cc2_half", 0x0d0bff07), ("cc3_add", 0xc3965a21), ("cc4_mix", 0xc3965a21), ("cc5_quarter", 0xc3965a21)] {
        let f = compile("frag", n).unwrap_or_else(|e| panic!("{n}: {e}"));
        if n == "cc5_quarter" {
            // 17 words: refused by the rawtri slot (15); kept out of the run list
            let e = isel::select_fragment(&f, FragTarget::RAWTRI).unwrap_err();
            eprintln!("{n}: {e}");
            continue;
        }
        let (ops, w, conf, notes) = frag_words(&f, 1).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert!(isel::select_fragment(&f, FragTarget::RAWTRI).is_ok());
        let px = predict(&f, &ops, kick).unwrap();
        let tags: Vec<String> = ops.iter().map(|m| format!("{:?}", Pvr.encode_tagged(m).unwrap().1)).collect();
        eprintln!("{n}: {} words, {conf:?}, kick {kick:08x} expect {px:08x}: {}  [{}] {notes:?}", w.len(), hex(&w), tags.join(","));
        if let Some(o) = &out {
            std::fs::create_dir_all(o).unwrap();
            let s = format!("kick {kick:08x}\nexpect {px:08x}\nconfidence {conf:?}\ngroups {}\nwords {}\n", tags.join(","), hex(&w));
            std::fs::write(o.join(format!("{n}.frag")), s).unwrap();
        }
    }
}
