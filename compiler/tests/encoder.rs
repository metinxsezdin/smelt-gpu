//! The encoder against the notes' own disassembler (pvr/tools/dis.py, run unmodified): every
//! encoded group must disassemble to the intended operation. Anything not confirmed must fail.

use smelt_shaderc::backend::{Backend, GpuOp, MachineOp, Pvr, Reg, State, PVR_OPS};
use std::path::Path;
use std::process::Command;

fn dis(bytes: &[u8]) -> Option<String> {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pvr/tools/dis.py");
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let o = Command::new("python3").arg(&tool).arg(hex).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).into_owned();
    Some(s)
}

fn line_after_words(s: &str) -> String {
    // "     0: 78300049 0510b2a5                    shl  t = R4 << R5"
    let t = s
        .lines()
        .next()
        .unwrap_or("")
        .split(':')
        .skip(1)
        .collect::<Vec<_>>()
        .join(":");
    t.split_whitespace()
        .skip_while(|w| w.len() == 8 && w.chars().all(|c| c.is_ascii_hexdigit()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn alu_forms_match_dis() {
    let p = Pvr;
    let cases: Vec<(MachineOp, String)> = vec![
        (
            MachineOp::Alu {
                op: GpuOp::IntShl,
                dst: Reg::T,
                a: Reg::R(1),
                b: Reg::R(2),
            },
            "shl t = R1 << R2".into(),
        ),
        (
            MachineOp::Alu {
                op: GpuOp::IntShl,
                dst: Reg::T,
                a: Reg::R(8),
                b: Reg::T,
            },
            "shl t = R8 << t".into(),
        ),
        (
            MachineOp::Alu {
                op: GpuOp::IntAnd,
                dst: Reg::T,
                a: Reg::R(3),
                b: Reg::R(7),
            },
            "and t = R3 & R7".into(),
        ),
        (
            MachineOp::Alu {
                op: GpuOp::IntMul,
                dst: Reg::T,
                a: Reg::R(6),
                b: Reg::R(8),
            },
            "mul t = R6 * R8".into(),
        ),
        (
            MachineOp::Alu {
                op: GpuOp::IntSub,
                dst: Reg::T,
                a: Reg::R(2),
                b: Reg::R(5),
            },
            "sub t = R2 - R5".into(),
        ),
        (
            MachineOp::RSub {
                op: GpuOp::IntSub,
                dst: Reg::T,
                a: Reg::R(2),
                b: Reg::R(5),
            },
            "sub t = R5 - R2".into(),
        ),
        (
            MachineOp::Fcvt {
                channel: 0,
                src: Reg::Sh(3),
            },
            "fcvt pixel.r = unorm8(sh3)".into(),
        ),
        (
            MachineOp::Fcvt {
                channel: 1,
                src: Reg::Sh(1),
            },
            "fcvt pixel.g = unorm8(sh1)".into(),
        ),
        (
            MachineOp::Fcvt {
                channel: 2,
                src: Reg::Sh(4),
            },
            "fcvt pixel.b = unorm8(sh4)".into(),
        ),
        (
            MachineOp::Fcvt {
                channel: 3,
                src: Reg::Sh(2),
            },
            "fcvt pixel.a = unorm8(sh2)".into(),
        ),
    ];
    let Some(_) = dis(&[0x1c, 0x07, 0x00, 0x80]) else {
        eprintln!("SKIPPED: python3 not available");
        return;
    };
    for (m, want) in cases {
        let b = p.encode(&m).unwrap();
        let got = line_after_words(&dis(&b).unwrap());
        assert_eq!(got, want, "{m:?}");
    }
    let end = dis(&p
        .encode(&MachineOp::End {
            after_mem_bit8: false,
        })
        .unwrap())
    .unwrap();
    assert!(end.contains("end of program"), "{end}");
}

#[test]
fn unconfirmed_is_refused() {
    let p = Pvr;
    let bad = [
        MachineOp::Alu {
            op: GpuOp::IntShl,
            dst: Reg::R(1),
            a: Reg::R(1),
            b: Reg::R(2),
        }, // destination other than t
        MachineOp::Alu {
            op: GpuOp::IntAnd,
            dst: Reg::T,
            a: Reg::R(9),
            b: Reg::R(2),
        }, // R9 never run
        MachineOp::Alu {
            op: GpuOp::IntMul,
            dst: Reg::T,
            a: Reg::R(8),
            b: Reg::R(2),
        }, // mul a is 3 bits
        MachineOp::Alu {
            op: GpuOp::IntSub,
            dst: Reg::T,
            a: Reg::Sh(1),
            b: Reg::R(2),
        }, // shared reg in ALU
        MachineOp::Alu {
            op: GpuOp::FAdd,
            dst: Reg::T,
            a: Reg::R(1),
            b: Reg::R(2),
        }, // partly known
        MachineOp::Alu {
            op: GpuOp::IntAdd,
            dst: Reg::T,
            a: Reg::R(1),
            b: Reg::R(2),
        },
        MachineOp::Fcvt {
            channel: 0,
            src: Reg::R(1),
        },
        MachineOp::Fcvt {
            channel: 0,
            src: Reg::Sh(5),
        },
        MachineOp::Fcvt {
            channel: 4,
            src: Reg::Sh(1),
        },
    ];
    for m in bad {
        assert!(p.encode(&m).is_err(), "{m:?} should be refused");
    }
}

#[test]
fn only_decoded_ops_have_encodings() {
    let decoded: Vec<GpuOp> = PVR_OPS
        .iter()
        .filter(|i| i.state == State::Decoded)
        .map(|i| i.op)
        .collect();
    assert_eq!(
        decoded,
        [
            GpuOp::IntShl,
            GpuOp::IntAnd,
            GpuOp::IntMul,
            GpuOp::IntSub,
            GpuOp::IntAdd,
            GpuOp::FAdd,
            GpuOp::FMul,
            GpuOp::FSub,
            GpuOp::FMinMax,
            GpuOp::FFma,
            GpuOp::ColorToUnorm8,
            GpuOp::End
        ]
    );
    // (IntAdd and the float ops are encoded through MachineOp::IAlu / FAlu, see tests/backend_e2e.rs.)
    for i in PVR_OPS.iter().filter(|i| i.state != State::Decoded) {
        let m = MachineOp::Alu {
            op: i.op,
            dst: Reg::T,
            a: Reg::R(1),
            b: Reg::R(2),
        };
        assert!(Pvr.encode(&m).is_err(), "{:?}", i.op);
    }
}
