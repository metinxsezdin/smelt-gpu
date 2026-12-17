//! Back half, offline: encoders against captured vendor groups, instruction selection end to end
//! (.ll -> IR -> machine ops -> words) against the vendor's captured programs, and the pixel model.
//!
//! Vendor captures are read at run time from the directories in two environment variables and are never
//! stored here:
//!   SMELT_FRAGCAP  batch 1 (an.txt, f00-f11)            e.g. SP/fragcap
//!   SMELT_CAP2     batch 2 (runs.txt, frag/bNN_*.va.ta3d) e.g. SP/cap2
//! Without them the comparisons print SKIPPED and pass. SMELT_CCOWN_OUT=DIR also writes the compiled run list
//! (cc*/k* shaders) for compiler/tools/ccown.py.

use smelt_shaderc::backend::{Confidence, FDst, FOp, FSrc, MachineOp, Pvr, Reg, TRead};
use smelt_shaderc::interp::{run, Env};
use smelt_shaderc::ir::{Func, Input, Output};
use smelt_shaderc::isel::{self, FragTarget};
use smelt_shaderc::{lower, passes, Error};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn assemble(ll: &Path) -> Vec<u8> {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(ll.file_name().unwrap())
        .with_extension("bc");
    let st = Command::new("clang")
        .args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"])
        .arg(ll)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("clang");
    assert!(st.success(), "clang failed on {}", ll.display());
    std::fs::read(out).unwrap()
}
fn compile(dir: &str, name: &str) -> Result<Func, Error> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(dir)
        .join(format!("{name}.ll"));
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
    b.iter()
        .find(|(va, x)| *va <= a && a + 4 * n as u64 <= va + x.len() as u64)
        .map(|(va, x)| {
            let o = (a - va) as usize;
            (0..n)
                .map(|i| u32::from_le_bytes(x[o + 4 * i..o + 4 * i + 4].try_into().unwrap()))
                .collect()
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
    let (Ok(f1), Ok(f2)) = (std::env::var("SMELT_FRAGCAP"), std::env::var("SMELT_CAP2")) else {
        return None;
    };
    let mut m = BTreeMap::new();
    // batch 1: an.txt; pixels from GFX-NOTES (also in frag_fields.B1_PIXEL), colour c3965a21
    let b1px: BTreeMap<&str, u32> = [
        ("f00", 0xc3965a21),
        ("f01", 0xc396215a),
        ("f02", 0xc3215a96),
        ("f03", 0x21965ac3),
        ("f09", 0x614b2d10),
        ("f10", 0x95582004),
        ("f11", 0xe3b67a41),
    ]
    .into();
    let mut cur = String::new();
    for l in std::fs::read_to_string(Path::new(&f1).join("an.txt"))
        .ok()?
        .lines()
    {
        if l.starts_with("==") {
            cur = l
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("")[..3]
                .to_string();
        } else if let Some(i) = l.find("e000249680 len ") {
            let hex = l[i..].split(": ").nth(1).unwrap_or("");
            let prog = hex
                .split_whitespace()
                .map(|h| u32::from_le_bytes(u32::from_str_radix(h, 16).unwrap().to_be_bytes()))
                .collect();
            m.insert(
                cur.clone(),
                Cap {
                    ao: 1,
                    prog,
                    colour: 0xc3965a21,
                    pixel: b1px.get(cur.as_str()).copied(),
                },
            );
        }
    }
    // batch 2
    let runs = std::fs::read_to_string(Path::new(&f2).join("runs.txt")).ok()?;
    let mut px = BTreeMap::new();
    for l in runs.lines() {
        let Some(i) = l.find(" frag b") else { continue };
        let n = l[i + 6..i + 9].to_string();
        let Some(j) = l.find("[colour=0x") else {
            continue;
        };
        let col = u32::from_str_radix(&l[j + 10..j + 18], 16).unwrap();
        let got = l
            .find("got 0x")
            .map(|g| u32::from_str_radix(&l[g + 6..g + 14], 16).unwrap())
            .unwrap_or(col);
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
        let Some(pd) = words(&b, 0xda0001f000, 40) else {
            continue;
        };
        let mut cap = None;
        for i in 0..pd.len() - 4 {
            if pd[i] == 0x375020 && pd[i + 1] == 0x80 && (0x92000..0x93000).contains(&pd[i + 4]) {
                let ao = ((pd[i + 2] >> 13) & 0x1fff) as u8;
                let w = words(&b, 0xe000000000 + ((pd[i + 4] as u64) << 2), 64).unwrap();
                let prog: Vec<u32> = w.into_iter().take_while(|&x| x != 0).collect();
                let (colour, got) = px.get(&n).copied().unwrap_or((0, 0));
                cap = Some(Cap {
                    ao,
                    prog,
                    colour,
                    pixel: Some(got),
                });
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
    b.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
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
        Some(
            match i {
                0 => 2.0f32,
                1 => 1.0,
                2 => 0.5,
                6 => 0.25,
                8 => 0.3,
                9 => 0.125,
                13 => 0.75,
                _ => return None,
            }
            .to_bits(),
        )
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
    let src = |notreg: u32, v: u32| {
        if notreg == 1 {
            kidx(v).map(FSrc::K)
        } else {
            Some(FSrc::Sh(v as u8))
        }
    };
    let b = if matches!(op, FOp::Mul | FOp::Fma) {
        Some(src(bit(g, 1), bv)?)
    } else {
        None
    };
    let c = if op != FOp::Mul {
        Some(src(bit(g, 2), cv)?)
    } else {
        None
    };
    if c == Some(FSrc::Sh(0)) || b == Some(FSrc::Sh(0)) || a == 0 {
        return None; // register 0 = a temp
    }
    Some(MachineOp::FAlu {
        op,
        dst: FDst::Byte(ch),
        a,
        b,
        c,
        neg_a: bit(g, 47) == 1,
        neg_c: bit(g, 52) == 1,
    })
}

fn hex(w: &[u32]) -> String {
    w.iter()
        .map(|x| format!("{x:08x}"))
        .collect::<Vec<_>>()
        .join(" ")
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
            if field(grp, &[11, 15]) == 3
                && bit(grp, 3) == 0
                && bit(grp, 75) == 0
                && field(grp, &[6, 12, 20]) == 0
            {
                let s = field(grp, &[14, 21, 25]) as u8;
                if s == 0 {
                    continue;
                }
                mv_total += 1;
                let got = p
                    .encode_tagged(&MachineOp::Fcvt {
                        channel: ch as u8,
                        src: Reg::Sh(s),
                    })
                    .map(|t| to_words(&t.0));
                if got.as_deref() == Ok(&grp[..]) {
                    mv_right += 1;
                } else {
                    eprintln!(
                        "  move miss {n} G{ch}: {} vs {:?}",
                        hex(grp),
                        got.map(|w| hex(&w))
                    );
                }
                continue;
            }
            let Some(m) = decode_falu(grp, ch as u8) else {
                continue;
            };
            total += 1;
            match p.encode_tagged(&m) {
                Ok((b, conf, _)) => {
                    let e = by_conf.entry(format!("{conf:?}")).or_default();
                    e.1 += 1;
                    if to_words(&b) == *grp {
                        right += 1;
                        e.0 += 1;
                    } else {
                        eprintln!(
                            "  MISS {n} G{ch} {m:?}\n     vendor {}\n     ours   {}",
                            hex(grp),
                            hex(&to_words(&b))
                        );
                    }
                }
                Err(e) => refused.push(format!("{n} G{ch}: {e}")),
            }
        }
    }
    eprintln!("float ALU groups re-encoded from their decoded fields: {right} of {total} byte-identical; by confidence {by_conf:?}");
    eprintln!("refused: {} {refused:?}", refused.len());
    eprintln!("move (fcvt) groups: {mv_right} of {mv_total}");
    assert_eq!(
        right + refused.len(),
        total,
        "an encoder disagrees with a captured group"
    );
    assert_eq!(mv_right, mv_total);
}

// ---------------------------------------------------------------- 2./3. fragment shaders end to end
const VENDOR: [&str; 31] = [
    "f00", "f01", "f02", "f03", "f09", "f10", "f11", "b00", "b01", "b02", "b03", "b04", "b05",
    "b06", "b07", "b08", "b09", "b10", "b11", "b12", "b13", "b14", "b15", "b16", "b17", "b18",
    "b19", "b20", "b23", "b21", "b22",
];

/// The program words of a compiled fragment shader, its lowest confidence, and notes.
#[allow(clippy::type_complexity)]
fn frag_words(
    f: &Func,
    ao: u8,
) -> Result<(Vec<MachineOp>, Vec<u32>, Confidence, Vec<String>), Error> {
    let ops = isel::select_fragment_old(f, FragTarget { ao, max_words: 64 })?;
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

/// Pixel predicted for uniform colour `abgr` with the colour at sh`ao`..: the machine operations simulated
/// (isel::simulate, temporaries kept f32), cross-checked against the IR interpreter plus the f16 model.
fn predict_ao(f: &Func, ops: &[MachineOp], abgr: u32, ao: u8) -> Option<u32> {
    let mut sh = [0f32; 8];
    for (k, x) in isel::colour_floats(abgr).iter().enumerate() {
        sh[ao as usize + k] = *x;
    }
    let sim = isel::simulate(ops, &sh, isel::TempModel::F32)?;
    // IR interpreter: f32 channel values, one f16 rounding unless the channel is a move of a uniform
    let mut env = Env::default();
    env.buffers.insert(
        0,
        isel::colour_floats(abgr)
            .iter()
            .map(|x| x.to_bits())
            .collect(),
    );
    let r = run(f, &env, None).unwrap();
    let mut px = 0;
    for ch in 0..4u8 {
        let x = f32::from_bits(r.outputs[&(Output::Color { target: 0 }, ch)]);
        let mv = ops
            .iter()
            .any(|m| matches!(m, MachineOp::Fcvt { channel, .. } if *channel == ch));
        let b = if mv {
            isel::unorm8_move(x)?
        } else {
            isel::unorm8_alu(x)?
        };
        px |= (b as u32) << (8 * ch);
    }
    assert_eq!(sim, px, "machine-op simulation and IR interpreter disagree");
    Some(sim)
}
fn predict(f: &Func, ops: &[MachineOp], abgr: u32) -> Option<u32> {
    predict_ao(f, ops, abgr, 1)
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
                let pred = predict_ao(&f, &ops, c.colour, c.ao);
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
        assert!(
            same >= 30,
            "fewer identical programs than when this test was written"
        );
        assert_eq!(px_ok, px_tot);
    }
}

#[test]
fn fragment_refusals() {
    // things the selection must refuse rather than guess
    let p = Pvr;
    let bad = [
        MachineOp::FAlu {
            op: FOp::Mul,
            dst: FDst::Byte(0),
            a: 1,
            b: Some(FSrc::K(0x3f80_0000)),
            c: None,
            neg_a: false,
            neg_c: false,
        }, // 1.0 in B: class never seen in B
        MachineOp::FAlu {
            op: FOp::Mul,
            dst: FDst::Byte(0),
            a: 1,
            b: Some(FSrc::K(0x4040_0000)),
            c: None,
            neg_a: false,
            neg_c: false,
        }, // 3.0: not in the table
        MachineOp::FAlu {
            op: FOp::Mul,
            dst: FDst::Byte(0),
            a: 1,
            b: Some(FSrc::Sh(2)),
            c: None,
            neg_a: true,
            neg_c: false,
        }, // negated mul
        MachineOp::FAlu {
            op: FOp::Fma,
            dst: FDst::Byte(0),
            a: 1,
            b: Some(FSrc::K(0x3f00_0000)),
            c: Some(FSrc::Sh(2)),
            neg_a: false,
            neg_c: false,
        }, // fma r*k+r
        MachineOp::FAlu {
            op: FOp::Add,
            dst: FDst::Byte(0),
            a: 8,
            b: None,
            c: Some(FSrc::Sh(2)),
            neg_a: false,
            neg_c: false,
        }, // sh8
        MachineOp::IAlu {
            op: smelt_shaderc::backend::IOp::Add,
            dst: Reg::R(7),
            a: Reg::R(1),
            b: Reg::R(2),
            wait: false,
        }, // add without bit 45
    ];
    for m in bad {
        assert!(
            matches!(p.encode_tagged(&m), Err(Error::Encode(_))),
            "{m:?} should be refused"
        );
    }
    // fits are tagged
    let fit = MachineOp::FAlu {
        op: FOp::Add,
        dst: FDst::Byte(0),
        a: 1,
        b: None,
        c: Some(FSrc::K(0x4000_0000)),
        neg_a: false,
        neg_c: false,
    };
    assert_eq!(p.encode_tagged(&fit).unwrap().1, Confidence::Fit);
    // pixel model spot checks (ISA-FRAG-NOTES 3.1): 0x21*0.5 -> 0x10, 0.5 -> 0x80, b23 discriminator
    assert_eq!(isel::unorm8_alu(0x21 as f32 / 255.0 * 0.5), Some(0x10));
    assert_eq!(isel::unorm8_alu(0.5), Some(0x80));
    let c = isel::colour_floats(0x0d0bff07);
    let b23: Vec<u8> = c
        .iter()
        .map(|x| isel::unorm8_alu(x * 0.5).unwrap())
        .collect();
    assert_eq!(b23, [0x03, 0x80, 0x06, 0x07]);
    // temporaries make programs longer than rawtri's 15-word base: refused there, accepted when grown
    for n in ["b01", "b21", "b22b"] {
        let f = compile("frag", n).unwrap();
        assert!(
            isel::select_fragment_old(&f, FragTarget::RAWTRI).is_err(),
            "{n}"
        );
        assert!(
            isel::select_fragment_old(&f, FragTarget::RAWTRI_GROWN).is_ok(),
            "{n}"
        );
    }
    // uses of an intermediate value that were never captured are refused
    for n in ["t_unfused", "t_tempmul", "t_absin", "t_negtemp"] {
        let f = compile("frag", n).unwrap();
        let e = isel::select_fragment_old(&f, FragTarget::RAWTRI_GROWN);
        eprintln!("{n}: {e:?}");
        assert!(matches!(e, Err(Error::Unsupported(_))), "{n}");
    }
    // temp encodings that were never captured are refused
    for m in [
        MachineOp::FAlu {
            op: FOp::Mul,
            dst: FDst::Byte(0),
            a: 1,
            b: Some(FSrc::T),
            c: None,
            neg_a: false,
            neg_c: false,
        }, // T in B
        MachineOp::FAlu {
            op: FOp::Add,
            dst: FDst::Byte(0),
            a: 1,
            b: None,
            c: Some(FSrc::T),
            neg_a: false,
            neg_c: false,
        }, // add reading T
        MachineOp::FMovT {
            channel: 0,
            from: TRead::Half { high: false },
            abs: true,
        }, // abs of a half
    ] {
        assert!(
            matches!(p.encode_tagged(&m), Err(Error::Encode(_))),
            "{m:?} should be refused"
        );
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
            w[i] = if j == d {
                o[i]
            } else {
                v[(32 * (j - 1) + b) as usize].wrapping_mul(isel::shell_mul(j - 1))
            };
        }
    }
    w
}

fn asm_py(expr: &str) -> Option<String> {
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pvr/tools");
    let o = Command::new("python3")
        .arg("-c")
        .arg(format!(
            "import sys; sys.path.insert(0, {:?}); import asm; print({expr})",
            tools
        ))
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

const KERNELS: [(&str, u32); 5] = [
    ("k1_sub_d7", 7),
    ("k2_add_d7", 7),
    ("k3_mad_d7", 7),
    ("k4_mul_d8", 8),
    ("k5_rsub_d5", 5),
];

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
            std::fs::write(
                o.join(format!("{n}.txt")),
                exp.iter().map(|x| format!("{x:08x}\n")).collect::<String>(),
            )
            .unwrap();
        }
    }
}

/// The fragment run list for rawtri (cc*): words, kick colour and expected pixel, for tools/ccown.py.
/// SMELT_CCOWN_OUT gets cc1-cc4 (15 words, ran 2026-12-17); SMELT_CCOWN2_OUT gets the second list: growth past the
/// 15-word base (cc5) and the temporaries (cc6-cc10). Every expected pixel is the same under both temporary models
/// (f32 temporary / per-op f16) for the chosen kick colour; the test checks that.
#[test]
fn fragment_run_list() {
    let out = std::env::var("SMELT_CCOWN_OUT").ok().map(PathBuf::from);
    let out2 = std::env::var("SMELT_CCOWN2_OUT").ok().map(PathBuf::from);
    let list: [(&str, &str, u32, bool); 10] = [
        ("cc1_move", "cc1_move", 0xc3965a21, false),
        ("cc2_half", "cc2_half", 0x0d0bff07, false),
        ("cc3_add", "cc3_add", 0xc3965a21, false),
        ("cc4_mix", "cc4_mix", 0xc3965a21, false),
        ("cc5_quarter", "cc5_quarter", 0xc3965a21, true),
        ("cc6_keep", "cc6_keep", 0xc3965a21, true),
        ("cc7_b01", "b01", 0xc3965a21, true),
        ("cc8_fmachain", "cc8_fmachain", 0xc3965a21, true),
        ("cc9_dot", "cc9_dot", 0x00406080, true),
        ("cc10_abs", "b21", 0xc3965a21, true),
    ];
    for (n, src, kick, grown) in list {
        let f = compile("frag", src).unwrap_or_else(|e| panic!("{n}: {e}"));
        if grown {
            assert!(
                isel::select_fragment_old(&f, FragTarget::RAWTRI).is_err(),
                "{n} fits 15 words: belongs in the first list"
            );
        }
        let (ops, w, conf, notes) = frag_words(&f, 1).unwrap_or_else(|e| panic!("{n}: {e}"));
        let px = predict(&f, &ops, kick).unwrap();
        let mut sh = [0f32; 8];
        sh[1..5].copy_from_slice(&isel::colour_floats(kick));
        let alt = isel::simulate(&ops, &sh, isel::TempModel::PerOpF16).unwrap();
        assert_eq!(
            px, alt,
            "{n}: the two temporary models disagree for this colour"
        );
        let tags: Vec<String> = ops
            .iter()
            .map(|m| format!("{:?}", Pvr.encode_tagged(m).unwrap().1))
            .collect();
        eprintln!(
            "{n}: {} words, {conf:?}, kick {kick:08x} expect {px:08x}: {}  [{}] {notes:?}",
            w.len(),
            hex(&w),
            tags.join(",")
        );
        if let Some(o) = if grown { &out2 } else { &out } {
            std::fs::create_dir_all(o).unwrap();
            let s = format!("kick {kick:08x}\nexpect {px:08x}\nconfidence {conf:?}\ngroups {}\nwords {}\nnotes {}\n", tags.join(","), hex(&w), notes.join(" | "));
            std::fs::write(o.join(format!("{n}.frag")), s).unwrap();
        }
    }
}

/// Every captured group that writes or reads a temporary, re-encoded from a hand decode. Fit set: b01 and b22 (the
/// rules were written from them). Held out: b21 (all 8 groups; the abs bit 70 was chosen with b21 G1 in view, so
/// b21 G1 is not a test of it) and f04 G1. f04 G2/G3 are left out: f04 has another G4 (`71140020`) and other slot bits.
#[test]
fn temp_groups_vs_captures() {
    let Some(caps) = captures() else {
        eprintln!("SKIPPED: set SMELT_FRAGCAP and SMELT_CAP2");
        return;
    };
    use FDst::*;
    let fa = |op, dst, a, b: Option<FSrc>, c: Option<FSrc>, nc| MachineOp::FAlu {
        op,
        dst,
        a,
        b,
        c,
        neg_a: false,
        neg_c: nc,
    };
    let mv = |ch, from, abs| MachineOp::FMovT {
        channel: ch,
        from,
        abs,
    };
    let half = |high| TRead::Half { high };
    let k5 = Some(FSrc::K(0x3f00_0000));
    let mut cases: Vec<(&str, usize, bool, MachineOp)> = vec![
        (
            "b01",
            0,
            true,
            fa(FOp::Mul, ByteKeep(0), 7, Some(FSrc::Sh(4)), None, false),
        ),
        (
            "b01",
            1,
            true,
            fa(FOp::Mul, ByteKeep(1), 6, Some(FSrc::Sh(5)), None, false),
        ),
        ("b01", 2, true, mv(2, half(true), false)),
        ("b01", 3, true, mv(3, half(false), false)),
        (
            "b22",
            0,
            true,
            fa(FOp::Mul, Temp, 2, Some(FSrc::Sh(2)), None, false),
        ),
        (
            "b22",
            1,
            true,
            fa(FOp::Fma, Temp, 1, Some(FSrc::Sh(1)), Some(FSrc::T), false),
        ),
        (
            "b22",
            2,
            true,
            fa(
                FOp::Fma,
                ByteKeep(0),
                3,
                Some(FSrc::Sh(3)),
                Some(FSrc::T),
                false,
            ),
        ),
        ("f04", 1, false, mv(1, half(false), false)),
    ];
    for k in 0..4u8 {
        cases.push((
            "b21",
            2 * k as usize,
            false,
            fa(FOp::Add, Temp, k + 1, None, k5, true),
        ));
        cases.push(("b21", 2 * k as usize + 1, false, mv(k, TRead::Temp, true)));
    }
    let (mut fit, mut fit_ok, mut held, mut held_ok) = (0, 0, 0, 0);
    for (n, gi, is_fit, m) in cases {
        let g = groups(&caps[n].prog);
        let ours = to_words(&Pvr.encode_tagged(&m).unwrap().0);
        let ok = ours == g[gi];
        if is_fit {
            fit += 1;
            fit_ok += ok as u32;
        } else {
            held += 1;
            held_ok += ok as u32;
        }
        if !ok {
            eprintln!(
                "  MISS {n} G{gi} {m:?}\n     vendor {}\n     ours   {}",
                hex(&g[gi]),
                hex(&ours)
            );
        }
    }
    eprintln!("temp groups: fit {fit_ok} of {fit}; held out {held_ok} of {held}");
    assert_eq!((fit_ok, held_ok), (fit, held));
}

/// Varying state against the captures: DOUTI blocks (PDS 0xda0001dc00, or 0xda0001dc80 when the uniform DMA program
/// is there too) and the fragment entry of the PDS indirect-state heap (0xed00000d10). Fit: f00, b24, b28. Held out:
/// f07, b25, b26, b27, b30, b31, b32. b24-b28 are described from their compiled IR (varying::describe), b30-b32
/// (gl_FragCoord) by hand.
#[test]
#[allow(clippy::type_complexity)]
fn varying_state_vs_captures() {
    use smelt_shaderc::varying::{self, Issue, Shade};
    let (Ok(f1), Ok(f2)) = (std::env::var("SMELT_FRAGCAP"), std::env::var("SMELT_CAP2")) else {
        eprintln!("SKIPPED: set SMELT_FRAGCAP and SMELT_CAP2");
        return;
    };
    let find = |dir: &str, n: &str| -> Vec<(u64, Vec<u8>)> {
        let d = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path());
        let p = d
            .into_iter()
            .find(|p| {
                p.file_name().unwrap().to_string_lossy().starts_with(n)
                    && p.to_string_lossy().ends_with(".va.ta3d")
            })
            .unwrap();
        load_dump(&p)
    };
    let frag2 = format!("{f2}/frag");
    let w = Issue {
        dest: 0,
        offset: 0,
        comps: 1,
        shade: Shade::Gouraud,
        perspective: false,
        last: false,
    };
    // (name, issues, dma (code, data words), iterator block)
    let mut cases: Vec<(&str, bool, Vec<Issue>, Option<(u32, u32)>, Option<u32>)> = vec![];
    for (n, src) in [
        ("b24", "v24"),
        ("b26", "v26"),
        ("b28", "v28"),
        ("b25", "v25"),
    ] {
        let f = compile("vary", src).unwrap_or_else(|e| panic!("{src}: {e}"));
        let st = varying::describe(&f).unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(
            isel::select_fragment_old(&f, FragTarget::RAWTRI_GROWN).is_err(),
            "varying programs are refused"
        );
        cases.push((
            n,
            matches!(n, "b24" | "b28"),
            st.issues,
            None,
            Some(0x1dc00),
        ));
    }
    let z = Issue {
        dest: 1,
        offset: 2,
        comps: 1,
        shade: Shade::Gouraud,
        perspective: false,
        last: true,
    };
    let wl = Issue { last: true, ..w };
    cases.push(("b31", false, vec![w, z], None, Some(0x1dc00)));
    cases.push(("b32", false, vec![wl], Some((0x1dc00, 4)), Some(0x1dc80)));
    // b27 v0*c: v0 as b24, plus the colour DMA
    let b27 = cases[0].2.clone();
    cases.push(("b27", false, b27, Some((0x1dc00, 4)), Some(0x1dc80)));
    cases.push(("b30", false, vec![], None, None));
    cases.push(("f00", true, vec![], Some((0x1dc00, 6)), None));
    cases.push(("f07", false, vec![], Some((0x1dc00, 3)), None));
    let (mut fit, mut fit_ok, mut held, mut held_ok) = (0, 0, 0, 0);
    for (n, is_fit, issues, dma, blk) in cases {
        let b = if n.starts_with('f') {
            find(&f1, n)
        } else {
            find(&frag2, n)
        };
        let mut checks = vec![];
        if let Some(a) = blk {
            let ours = varying::douti_block(&issues).unwrap();
            let got = words(&b, 0xda00000000 + a as u64, ours.len()).unwrap();
            checks.push(("DOUTI block", ours, got));
        }
        let ours = varying::indirect_entry(
            0x1db80,
            dma.map(|d| d.0),
            dma.map_or(0, |d| d.1),
            blk,
            &issues,
        )
        .to_vec();
        checks.push(("indirect entry", ours, words(&b, 0xed00000d10, 4).unwrap()));
        for (what, ours, got) in checks {
            let ok = ours == got;
            if is_fit {
                fit += 1;
                fit_ok += ok as u32;
            } else {
                held += 1;
                held_ok += ok as u32;
            }
            eprintln!(
                "{n} {what}: {} {}{}",
                if ok { "IDENTICAL" } else { "DIFFERS" },
                hex(&got),
                if ok {
                    String::new()
                } else {
                    format!("\n   ours {}", hex(&ours))
                }
            );
        }
    }
    eprintln!("varying state words: fit {fit_ok} of {fit}; held out {held_ok} of {held}");
    assert_eq!(fit_ok, fit);
}

/// Both fragment paths on the same shaders: where the general back end (tried first by select_fragment_prog) and
/// the old selection both accept, the group interpreter's pixel equals the old simulation's (colour 0xc3965a80).
#[test]
fn general_and_old_fragment_paths_agree() {
    use smelt_shaderc::backend::general::catalogue::Stage as GStage;
    use smelt_shaderc::backend::general::sim::{run, State};
    let kick = 0xc396_5a80u32;
    let (mut both, mut general_only) = (0, 0);
    for n in VENDOR {
        let f = compile("frag", n).unwrap();
        let t = FragTarget {
            ao: 1,
            max_words: 64,
        };
        let Ok(p) = isel::select_fragment_prog(&f, t) else {
            continue;
        };
        if !p.general {
            continue;
        }
        let words: Vec<u32> = p
            .ops
            .iter()
            .map(|m| match m {
                MachineOp::Word { w, .. } => *w,
                _ => unreachable!(),
            })
            .collect();
        let mut s = State {
            sh: vec![0; 8],
            ..Default::default()
        };
        for (k, x) in isel::colour_floats(kick).iter().enumerate() {
            s.sh[1 + k] = x.to_bits();
        }
        for &(r, b) in &p.literals {
            s.sh[r as usize] = b;
        }
        run(GStage::Fragment, &words, &mut s).unwrap_or_else(|e| panic!("{n}: {e}"));
        let ours: Option<Vec<u8>> = s
            .bytes
            .iter()
            .map(|b| b.and_then(|b| isel::unorm8_alu(f32::from_bits(b))))
            .collect();
        let Ok(old) = isel::select_fragment_old(&f, t) else {
            general_only += 1;
            continue;
        };
        let mut sh = [0f32; 8];
        sh[1..5].copy_from_slice(&isel::colour_floats(kick));
        let o = isel::simulate(&old, &sh, isel::TempModel::F32);
        let ours = ours.map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        assert_eq!(ours, o, "{n}: general vs old path");
        both += 1;
    }
    eprintln!("general and old path agree on {both} programs; general only: {general_only}");
    assert!(both > 0);
}

/// t_unfused through the general back end (b22 stays refused): the words' simulation equals the IR interpreter bit for bit in
/// f32 (before unorm8) on many inputs. t_unfused (x * 0.5 + 0.25): the multiply by 0.5 is exact for normal x, so a
/// fused and an unfused result can differ only where x * 0.5 is inexact (subnormal x); those inputs are included.
#[test]
fn general_path_matches_interpreter_on_t_unfused() {
    use smelt_shaderc::interp::{run, Env};
    use smelt_shaderc::ir::Output;
    use smelt_shaderc::isel::{select_fragment_prog, simulate_words_f32, FragTarget};
    let mut xs: Vec<f32> = vec![
        0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 0.3, 1e-3, 255.5, 1e30, -1e30,
    ];
    xs.extend([1u32, 3, 5, 0x7f_ffff, 0x0040_0001, 0x8000_0001, 0x8000_0003].map(f32::from_bits)); // subnormal
    let mut r = 0x1234_5678u32;
    for _ in 0..400 {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        let x = f32::from_bits(r);
        if x.is_finite() {
            xs.push(x);
        }
    }
    assert!(select_fragment_prog(
        &compile("frag", "b22").unwrap(),
        FragTarget {
            ao: 1,
            max_words: 64
        }
    )
    .is_err());
    for name in ["t_unfused"] {
        let f = compile("frag", name).unwrap();
        let p = select_fragment_prog(
            &f,
            FragTarget {
                ao: 1,
                max_words: 64,
            },
        )
        .unwrap();
        assert!(
            p.general && p.literals.is_empty(),
            "{name}: general path, no literals"
        );
        let (mut n, mut fused_differs) = (0, 0);
        for w in xs.windows(4) {
            let c = [w[0], w[1], w[2], w[3]];
            let mut env = Env::default();
            env.buffers.insert(0, c.map(f32::to_bits).to_vec());
            let want = run(&f, &env, None).unwrap();
            let mut sh = [0f32; 8];
            sh[1..5].copy_from_slice(&c);
            let got = simulate_words_f32(&p.ops, &sh).unwrap();
            for ch in 0..4u8 {
                let e = want.outputs[&(Output::Color { target: 0 }, ch)];
                assert_eq!(got[ch as usize], e, "{name} {c:?} channel {ch}");
                if name == "t_unfused" && c[ch as usize].mul_add(0.5, 0.25).to_bits() != e {
                    fused_differs += 1;
                }
            }
            n += 1;
        }
        eprintln!("{name}: {n} inputs equal; fused would differ on {fused_differs} channels");
    }
}
