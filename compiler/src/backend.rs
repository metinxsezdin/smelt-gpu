//! The seam to the GPU: which operations the IR needs, how much of each is known on the
//! PowerVR DXT-48-1536 USC (from pvr/ISA-NOTES.md and pvr/ISA-FRAG-NOTES.md), and an encoder for
//! the confirmed ones only. Templates and bit positions are copied from pvr/tools/dis.py / asm.py.

use crate::ir::{BinOp, Func, Input, Op, Output, Scalar};
use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GpuOp {
    IntShl,
    IntAnd,
    IntMul,
    IntSub,
    IntAdd,
    IntOrXor,
    IntShr,
    IntDivRem,
    FAdd,
    FMul,
    FSub,
    FDiv,
    FNeg,
    Compare,
    Select,
    Convert,
    ConstInt,
    ConstFloat,
    VertexAttrRead,
    VaryingRead,
    BuiltinRead,
    BufferLoad,
    BufferStore,
    PositionWrite,
    VaryingWrite,
    /// Float colour -> unorm8 byte of the pixel (`fcvt`), for an RGBA8 target.
    ColorToUnorm8,
    /// Writing the packed pixel out (the group after the conversions, "G4").
    PixelWrite,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Every field the encoder needs is decoded and the form ran on the GPU or was predicted
    /// byte for byte on held-out programs.
    Decoded,
    /// Some fields decoded, others (registers, constants, destinations) not.
    Partly,
    Unknown,
}

pub struct OpInfo {
    pub op: GpuOp,
    pub state: State,
    pub note: &'static str,
}

use GpuOp::*;
use State::*;

/// The table, from the notes as of 2026-12-17.
pub const PVR_OPS: &[OpInfo] = &[
    OpInfo { op: IntShl, state: Decoded, note: "shl t = Ra << Rb, 8 bytes; a 25,36,44,47 b 13,17,34,29; ran on GPU (ISA-NOTES table)" },
    OpInfo { op: IntAnd, state: Decoded, note: "and t = Ra & Rb, 8 bytes; same fields as shl; ran on GPU" },
    OpInfo { op: IntMul, state: Decoded, note: "mul t = Ra * Rb, 12 bytes; a 42,61,57 (3 bits) b 6,16,17,36; ran on GPU" },
    OpInfo { op: IntSub, state: Decoded, note: "sub t = Ra - Rb / Rb - Ra (bits 84,85), 12 bytes; ran on GPU" },
    OpInfo { op: IntAdd, state: Partly, note: "add with one of 10 constants (add.k selector); no register form decoded" },
    OpInfo { op: IntOrXor, state: Unknown, note: "or/xor: one program each (batch 1 pairs), no fields" },
    OpInfo { op: IntShr, state: Partly, note: "shr by constant (29 amounts, source not decoded); no register form" },
    OpInfo { op: IntDivRem, state: Unknown, note: "not captured" },
    OpInfo { op: FAdd, state: Partly, note: "fadd form: first source A decoded (6,12,20), constant operand bits not separated; never run as our code" },
    OpInfo { op: FMul, state: Partly, note: "fmul form: A decoded, B field post hoc (22,32,38), constants unknown; never run as our code" },
    OpInfo { op: FSub, state: Unknown, note: "negated operands proposed (batch 2 b03-b05), not captured" },
    OpInfo { op: FDiv, state: Unknown, note: "not captured" },
    OpInfo { op: FNeg, state: Unknown, note: "not captured" },
    OpInfo { op: Compare, state: Unknown, note: "not captured" },
    OpInfo { op: Select, state: Unknown, note: "not captured" },
    OpInfo { op: Convert, state: Unknown, note: "int<->float conversions not captured" },
    OpInfo { op: ConstInt, state: Partly, note: "constants only inside add.k / shl.k / shr.k selectors; no general move" },
    OpInfo { op: ConstFloat, state: Unknown, note: "0.5/0.125 chosen by a few bits (inferred hardware table, bank/index not separated); PDS-copied words otherwise" },
    OpInfo { op: VertexAttrRead, state: Unknown, note: "no vertex program decoded" },
    OpInfo { op: VaryingRead, state: Unknown, note: "varying captures b24-b29 proposed, not run" },
    OpInfo { op: BuiltinRead, state: Unknown, note: "no builtin read decoded (gl_FragCoord captures b30-b33 proposed, not run)" },
    OpInfo { op: BufferLoad, state: Partly, note: "count/words/stride decoded; destination register inferred; address register fill unknown" },
    OpInfo { op: BufferStore, state: Partly, note: "count/stride/f decoded; store source field not solved" },
    OpInfo { op: PositionWrite, state: Unknown, note: "no vertex program decoded" },
    OpInfo { op: VaryingWrite, state: Unknown, note: "no vertex program decoded" },
    OpInfo { op: ColorToUnorm8, state: Decoded, note: "fcvt.r/g/b/a from shared register sh1-4 (bits 14,21,25); 6 of 6 GPU patches, f01-f03 predicted; sh is PDS-DMA-filled, reading a computed value unknown" },
    OpInfo { op: PixelWrite, state: Partly, note: "G4 group copied from vendor code, fields not decoded (changes with group count)" },
    OpInfo { op: End, state: Decoded, note: "1c070080, or 1c0b0080 1c030080 after a memory group with bit 8; measured" },
];

pub fn info(op: GpuOp) -> &'static OpInfo {
    PVR_OPS.iter().find(|i| i.op == op).expect("every op is in the table")
}

/// The GPU operations a scalar function needs, in first-use order, plus the end group.
pub fn needed_ops(f: &Func) -> Vec<GpuOp> {
    let mut v = vec![];
    let mut add = |o: GpuOp| {
        if !v.contains(&o) {
            v.push(o)
        }
    };
    for inst in &f.insts {
        match &inst.op {
            Op::Const(_) if inst.ty.s == Scalar::F32 => add(ConstFloat),
            Op::Const(_) => add(ConstInt),
            Op::Input { input: Input::VertexAttr { .. }, .. } => add(VertexAttrRead),
            Op::Input { input: Input::Varying { .. }, .. } => add(VaryingRead),
            Op::Input { input: Input::Builtin(_), .. } => add(BuiltinRead),
            Op::LoadBuf { .. } => add(BufferLoad),
            Op::StoreBuf { .. } => add(BufferStore),
            Op::Bin(o, ..) => add(match o {
                BinOp::Shl => IntShl,
                BinOp::And => IntAnd,
                BinOp::Mul => IntMul,
                BinOp::Sub => IntSub,
                BinOp::Add => IntAdd,
                BinOp::Or | BinOp::Xor => IntOrXor,
                BinOp::LShr | BinOp::AShr => IntShr,
                BinOp::UDiv | BinOp::SDiv | BinOp::URem | BinOp::SRem => IntDivRem,
                BinOp::FAdd => FAdd,
                BinOp::FSub => FSub,
                BinOp::FMul => FMul,
                BinOp::FDiv => FDiv,
            }),
            Op::FNeg(_) => add(FNeg),
            Op::Cmp(..) => add(Compare),
            Op::Select(..) => add(Select),
            Op::Cast(..) => add(Convert),
            Op::Output { output: Output::Position, .. } => add(PositionWrite),
            Op::Output { output: Output::Varying { .. }, .. } => add(VaryingWrite),
            Op::Output { output: Output::Color { .. }, .. } => {
                add(ColorToUnorm8);
                add(PixelWrite)
            }
            Op::Extract(..) | Op::Insert(..) | Op::Shuffle(..) => {}
        }
    }
    add(End);
    v
}

/// A machine register. `T` is the ALU result register the notes call t; `R(n)` the registers
/// ALU source fields 1-8 read; `Sh(n)` a shared register (filled by PDS DMA).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    T,
    R(u8),
    Sh(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineOp {
    /// `dst = a op b` for IntShl/IntAnd/IntMul/IntSub.
    Alu { op: GpuOp, dst: Reg, a: Reg, b: Reg },
    /// `dst = b - a` (the sub form with the other negate bit); `op` is ignored (always IntSub).
    RSub { op: GpuOp, dst: Reg, a: Reg, b: Reg },
    /// Pixel byte `channel` (0 = R .. 3 = A) = unorm8(src).
    Fcvt { channel: u8, src: Reg },
    /// End of program. `after_mem_bit8`: the last memory group has bit 8 set.
    End { after_mem_bit8: bool },
}

pub trait Backend {
    fn name(&self) -> &'static str;
    fn ops(&self) -> &'static [OpInfo];
    /// Bytes of one machine operation, or an error for anything not confirmed.
    fn encode(&self, m: &MachineOp) -> Result<Vec<u8>, Error>;
}

pub struct Pvr;

fn set(v: &mut u128, bits: &[u32], x: u32) {
    for (s, &k) in bits.iter().enumerate() {
        *v = *v & !(1u128 << k) | (((x >> s) & 1) as u128) << k;
    }
}

fn template(hex: &str) -> (u128, usize) {
    let b: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mut x = [0u8; 16];
    x[..b.len()].copy_from_slice(&b);
    (u128::from_le_bytes(x), b.len())
}

fn bytes(v: u128, n: usize) -> Vec<u8> {
    v.to_le_bytes()[..n].to_vec()
}

/// ALU source field value: 0 = t, n = Rn. Only t and R1-R8 have ever run.
fn src(r: Reg, width: usize) -> Result<u32, Error> {
    let n = match r {
        Reg::T => 0,
        Reg::R(n @ 1..=8) => n as u32,
        other => return Err(Error::Encode(format!("ALU source {other:?}: only t and R1-R8 are known"))),
    };
    if n >= 1 << width {
        return Err(Error::Encode(format!("ALU source {r:?} does not fit the {width}-bit field")));
    }
    Ok(n)
}

impl Backend for Pvr {
    fn name(&self) -> &'static str {
        "PowerVR DXT-48-1536 USC (pvr/ISA-NOTES.md)"
    }
    fn ops(&self) -> &'static [OpInfo] {
        PVR_OPS
    }
    fn encode(&self, m: &MachineOp) -> Result<Vec<u8>, Error> {
        // (template, a bits, b bits) from dis.py's pattern table.
        let alu = |op: GpuOp| -> Option<(&str, &[u32], &[u32])> {
            Some(match op {
                IntShl => ("783000490510b2a5", &[25, 36, 44, 47], &[13, 17, 34, 29]),
                IntAnd => ("783000000418b6a5", &[25, 36, 44, 47], &[13, 17, 34, 29]),
                IntMul => ("602c121001001003990a0c84", &[42, 61, 57], &[6, 16, 17, 36]),
                IntSub => ("404c921020009001980a2c84", &[15, 38, 37], &[6, 16, 17, 36]),
                _ => return None,
            })
        };
        match *m {
            MachineOp::Alu { dst, .. } | MachineOp::RSub { dst, .. } if dst != Reg::T => {
                Err(Error::Encode(format!("ALU destination {dst:?}: only t is decoded")))
            }
            MachineOp::Alu { op, a, b, .. } | MachineOp::RSub { op, a, b, .. } => {
                let rsub = matches!(m, MachineOp::RSub { .. });
                let op = if rsub { IntSub } else { op };
                let (t, fa, fb) = alu(op).ok_or_else(|| Error::Encode(format!("{op:?}: state {:?}, no encoding", info(op).state)))?;
                let (mut v, n) = template(t);
                set(&mut v, fa, src(a, fa.len())?);
                set(&mut v, fb, src(b, fb.len())?);
                if op == IntSub {
                    set(&mut v, &[84, 85], if rsub { 1 } else { 2 });
                }
                Ok(bytes(v, n))
            }
            MachineOp::Fcvt { channel, src } => {
                let Reg::Sh(s @ 1..=4) = src else {
                    return Err(Error::Encode(format!("fcvt source {src:?}: only shared registers sh1-sh4 were seen")));
                };
                let t = ["238f060400084080", "238f06040008400000050080", "038e020400084080", "038e82040008400000050080"]
                    .get(channel as usize)
                    .ok_or_else(|| Error::Encode(format!("fcvt channel {channel}")))?;
                let (mut v, n) = template(t);
                set(&mut v, &[14, 21, 25], s as u32);
                Ok(bytes(v, n))
            }
            MachineOp::End { after_mem_bit8: false } => Ok(bytes(template("1c070080").0, 4)),
            MachineOp::End { after_mem_bit8: true } => Ok(bytes(template("1c0b00801c030080").0, 8)),
        }
    }
}
