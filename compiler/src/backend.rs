//! The seam to the GPU: which operations the IR needs, how much of each is known on the
//! PowerVR DXT-48-1536 USC (from pvr/ISA-NOTES.md and pvr/ISA-FRAG-NOTES.md), and an encoder for
//! the confirmed ones only. Templates and bit positions are copied from pvr/tools/dis.py / asm.py.

use crate::ir::{BinOp, Func, Input, Op, Output, Scalar, Soft};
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
    /// Metal fabs.
    FAbs,
    /// Metal fmin/fmax.
    FMinMax,
    /// a*b+c, one rounding.
    FFma,
    Compare,
    Select,
    Convert,
    ConstInt,
    ConstFloat,
    VertexAttrRead,
    VaryingRead,
    BuiltinRead,
    TileRead,
    BufferLoad,
    BufferStore,
    PositionWrite,
    VaryingWrite,
    /// Float colour -> unorm8 byte of the pixel (`fcvt`), for an RGBA8 target.
    ColorToUnorm8,
    /// Writing the packed pixel out (the group after the conversions, "G4").
    PixelWrite,
    /// A 2D texture sample (sample.rs).
    TextureSample,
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
    OpInfo { op: IntMul, state: Decoded, note: "mul Rd = Ra * Rb, 12 bytes; a 42,61,57 (3 bits) b 6,16,17,36; dst 19,41,53,59; ran on GPU into t and R7 (ALUOWN p02, p04)" },
    OpInfo { op: IntSub, state: Decoded, note: "sub Rd = Ra - Rb / Rb - Ra (bits 84,85), 12 bytes; dst 19,41,53,59 ran on GPU into R5-R8 (ALUOWN p01, p08-p10)" },
    OpInfo { op: IntAdd, state: Decoded, note: "add Rd = Ra + Rb, 8 bytes = sub's first 8 + bit 63, bit 45; ran on GPU into R7 (ALUOWN p03, p04); vendor bytes 11/11" },
    OpInfo { op: IntOrXor, state: Unknown, note: "or/xor: one program each (batch 1 pairs), no fields" },
    OpInfo { op: IntShr, state: Partly, note: "shr by constant (29 amounts, source not decoded); no register form" },
    OpInfo { op: IntDivRem, state: Unknown, note: "not captured" },
    OpInfo { op: FAdd, state: Decoded, note: "float ALU group, add = A + C (word 0 bit 13); fields from 52+52 captured groups (ISA-FRAG-NOTES 3.3); fsub = add with negate 47/52" },
    OpInfo { op: FMul, state: Decoded, note: "float ALU group, mul = A * B (bit 7); x*0.5 in slots 0/1 ran on GPU as vendor words (p6)" },
    OpInfo { op: FSub, state: Decoded, note: "add with negate bit 47 (-A) or 52 (-C); b03-b05, b21" },
    OpInfo { op: FDiv, state: Unknown, note: "not captured" },
    OpInfo { op: FNeg, state: Partly, note: "only as an operand negate of add (A, C) and fma (C); a lone -x is not captured" },
    OpInfo { op: FAbs, state: Partly, note: "only on a move from the f32 temp: word 2 bit 70 (b21; bit 2 is the temp-read kind, b22) [fit, one capture]" },
    OpInfo { op: FMinMax, state: Decoded, note: "min = bits 13,17,44,53, max = min + 48; A, C as add (b16-b19)" },
    OpInfo { op: FFma, state: Decoded, note: "fma = A * B + C (neither bit 7 nor 13); b13-b15, b20" },
    OpInfo { op: Compare, state: Unknown, note: "not captured" },
    OpInfo { op: Select, state: Unknown, note: "not captured" },
    OpInfo { op: Convert, state: Unknown, note: "int<->float conversions not captured" },
    OpInfo { op: ConstInt, state: Partly, note: "constants only inside add.k / shl.k / shr.k selectors; no general move" },
    OpInfo { op: ConstFloat, state: Partly, note: "7 hardware-table constants as a B/C source index (2.0,1.0,0.5,0.25,0.3,0.125,0.75), with UNKNOWN per-class marker bits; any other constant is refused" },
    OpInfo { op: VertexAttrRead, state: Partly, note: "as a direct move to an output (vertex.rs): R source of the output group, fetch ao packed by location; slots 0-3 ran on GPU (R5-R7), the rest identical to 37 of 37 vendor programs; not as an ALU operand" },
    OpInfo { op: VaryingRead, state: Unknown, note: "b24-b29: DOUTI words decoded (Mesa layout), per-pixel program first words not decoded" },
    OpInfo { op: TileRead, state: Unknown, note: "first read word from fields (INTR-NOTES 7); the unpack groups after it not decoded" },
    OpInfo { op: BuiltinRead, state: Unknown, note: "gl_FragCoord b30-b33 captured, first group not decoded" },
    OpInfo { op: BufferLoad, state: Partly, note: "count/words/stride decoded; destination register inferred; address register fill unknown" },
    OpInfo { op: BufferStore, state: Partly, note: "count/stride/data register (25,26,27) decoded; other bits copied" },
    OpInfo { op: PositionWrite, state: Partly, note: "output group dst slots 0-3 (vertex.rs), ran on GPU (VERTEX-NOTES 10.6); bits 10-11 and 20-23 by a fit rule of unknown meaning; sources: attribute word or literal only" },
    OpInfo { op: VaryingWrite, state: Partly, note: "output groups dst 4-31, packed, smooth before flat (vertex.rs); captures only (cap3/cap4/cap5), not run on GPU; sources: attribute word or literal only" },
    OpInfo { op: ColorToUnorm8, state: Decoded, note: "fcvt.r/g/b/a from shared register sh1-4 (bits 14,21,25); 6 of 6 GPU patches; the float ALU group converts its own result (no separate group)" },
    OpInfo { op: PixelWrite, state: Partly, note: "G4 = pack + store to sh0: one fixed 4-word form for 4 one-channel groups (word-identical in 30 captures, ran unchanged in every rawtri run); fields UNKNOWN, other forms (f04-f08) refused" },
    OpInfo { op: End, state: Decoded, note: "1c070080, or 1c0b0080 1c030080 after a memory group with bit 8; fragment: a lone 1c0b0080; measured" },
];

pub fn info(op: GpuOp) -> &'static OpInfo {
    PVR_OPS
        .iter()
        .find(|i| i.op == op)
        .expect("every op is in the table")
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
            Op::Input {
                input: Input::VertexAttr { .. },
                ..
            } => add(VertexAttrRead),
            Op::Input {
                input: Input::Varying { .. },
                ..
            } => add(VaryingRead),
            Op::Input {
                input: Input::Builtin(_),
                ..
            } => add(BuiltinRead),
            Op::Input {
                input: Input::ColorIn { .. },
                ..
            } => add(TileRead),
            Op::LoadBuf { .. } | Op::LoadHalf { .. } => add(BufferLoad),
            Op::Soft(Soft::LoadInt { .. }, _) => add(BufferLoad),
            Op::Soft(..) => add(Convert),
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
                BinOp::FMin | BinOp::FMax => FMinMax,
            }),
            Op::FNeg(_) => add(FNeg),
            Op::FAbs(_) => add(FAbs),
            Op::Fma(..) => add(FFma),
            Op::Cmp(..) => add(Compare),
            Op::Select(..) => add(Select),
            Op::Cast(..) => add(Convert),
            Op::Output {
                output: Output::Position | Output::PointSize,
                ..
            } => add(PositionWrite),
            Op::Output {
                output: Output::Varying { .. },
                ..
            } => add(VaryingWrite),
            Op::Output {
                output: Output::Color { .. },
                ..
            } => {
                add(ColorToUnorm8);
                add(PixelWrite)
            }
            Op::Extract(..) | Op::Insert(..) | Op::Shuffle(..) => {}
            Op::Sample { .. } => add(TextureSample),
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

/// Float source of the float ALU group: a shared register (the uniform's float k is in `ao + k`), or
/// a constant of the hardware table, given as its f32 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FSrc {
    Sh(u8),
    K(u32),
    /// The f32 temporary written by a group with destination `FDst::Temp` (C slot only: C field 0, bits 2 and 36; b22).
    T,
}

/// Where a float ALU group writes (ISA-FRAG-NOTES 3.3/3.4, temporaries decoded 2026-12-17 from b01, b21, b22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FDst {
    /// Pixel byte `n` (slot bits {5,8,18} / +72 / {} / {23}).
    Byte(u8),
    /// Pixel byte `n`, and also the f16 half temporary of the byte's parity (word 2 bit 75; b01 G0/G1, b22 G2).
    ByteKeep(u8),
    /// The f32 temporary only: bit 3 and slot bits {5,8} (b21 G0/G2/G4/G6, b22 G0/G1).
    Temp,
}

/// What a temp move reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TRead {
    /// The f32 temporary (C field 0, bits 2 and 36; b21).
    Temp,
    /// The f16 half kept by an `FDst::ByteKeep` group: low = written from an even byte, high = odd (bits 35 and 36, bit 26
    /// clear, high = bit 79; b01 G2/G3, f04 G1).
    Half { high: bool },
}

/// Operation of the float ALU group (ISA-FRAG-NOTES 3.3). mul = A*B, add/min/max use A and C, fma = A*B+C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FOp {
    Mul,
    Add,
    Fma,
    Min,
    Max,
}

/// Integer ALU group with a destination register (ISA-ALU-NOTES encoding table, ALUOWN-NOTES runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IOp {
    Add,
    /// a - b (negate bit 85)
    Sub,
    /// b - a (negate bit 84)
    RSub,
    Mul,
}

/// How much an encoding is backed. Ordered from most to least.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// These bytes (or a form differing only in fields that ran) ran on the GPU with the predicted result.
    ProvenOnGpu,
    /// Every field and every constant bit of this combination was seen in vendor captures.
    DecodedFromCaptures,
    /// Built from rules that fit the captures, for a combination never seen (named in the note).
    Fit,
}

#[path = "backend/general.rs"]
pub mod general;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineOp {
    /// One word of a group emitted by the general back end (backend::general), with the proof of its form.
    Word { w: u32, conf: Confidence },
    /// `dst = a op b` for IntShl/IntAnd/IntMul/IntSub.
    Alu { op: GpuOp, dst: Reg, a: Reg, b: Reg },
    /// `dst = b - a` (the sub form with the other negate bit); `op` is ignored (always IntSub).
    RSub { op: GpuOp, dst: Reg, a: Reg, b: Reg },
    /// Pixel byte `channel` (0 = R .. 3 = A) = unorm8(src).
    Fcvt { channel: u8, src: Reg },
    /// End of program. `after_mem_bit8`: the last memory group has bit 8 set.
    End { after_mem_bit8: bool },
    /// Pixel byte `channel` = unorm8(op(A, B, C)): the float ALU group of the per-draw fragment program.
    /// `a` is a shared register; `neg_a` / `neg_c` negate A / C (bits 47 / 52).
    FAlu {
        op: FOp,
        dst: FDst,
        a: u8,
        b: Option<FSrc>,
        c: Option<FSrc>,
        neg_a: bool,
        neg_c: bool,
    },
    /// Pixel byte `channel` = unorm8(a temporary), with abs (word 2 bit 70) on the f32 temporary.
    FMovT { channel: u8, from: TRead, abs: bool },
    /// G4 of a per-draw fragment program made of four one-channel groups (pack the pixel into sh0).
    FragPack,
    /// The lone end word of the per-draw fragment program.
    FragEnd,
    /// Integer `dst = a op b` with a destination register; `wait` = bit 45 (set in dependent chains).
    IAlu {
        op: IOp,
        dst: Reg,
        a: Reg,
        b: Reg,
        wait: bool,
    },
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
    let b: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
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
        other => {
            return Err(Error::Encode(format!(
                "ALU source {other:?}: only t and R1-R8 are known"
            )))
        }
    };
    if n >= 1 << width {
        return Err(Error::Encode(format!(
            "ALU source {r:?} does not fit the {width}-bit field"
        )));
    }
    Ok(n)
}

// ---------------------------------------------------------------- float ALU group (ISA-FRAG-NOTES 3.3)
// Field positions are bit n of the group = bit n%32 of word n/32.
const F_A: [u32; 3] = [6, 12, 20];
const F_B: [u32; 3] = [22, 32, 38];
const F_C: [u32; 3] = [14, 21, 25];
/// Bits set in every float ALU group we have seen. UNKNOWN meaning: word 0 bits 0, 9, 10, 26, word 1 bit 54,
/// and word 2 bit 74 when there is a word 2.
const F_ALWAYS: [u32; 5] = [0, 9, 10, 26, 54];
/// Constant class of the hardware table entry; selects UNKNOWN marker bits per slot (see `markers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KClass {
    /// 1.0: no marker in C (never seen in B).
    N,
    /// 2.0, 0.5, 0.3.
    Alpha,
    /// 0.25.
    Beta,
    /// 0.125, 0.75.
    Gamma,
}
/// The constant table: (f32 bits, index, class, seen in slot B, seen in slot C). Index and classes from
/// f09, f11, b04-b11, b14, b15, b18-b21 (ISA-FRAG-NOTES 3.3).
const KTAB: [(u32, u32, KClass, bool, bool); 7] = [
    (0x4000_0000, 0, KClass::Alpha, true, false), // 2.0 (B: b07, b20)
    (0x3f80_0000, 1, KClass::N, false, true),     // 1.0 (C: b04)
    (0x3f00_0000, 2, KClass::Alpha, true, true),  // 0.5 (B: f09, b14, b23; C: b10, b18-b21)
    (0x3e80_0000, 6, KClass::Beta, true, true),   // 0.25 (B: b06; C: b14)
    (0x3e99_999a, 8, KClass::Alpha, true, true),  // 0.3 (B: b09; C: b11)
    (0x3e00_0000, 9, KClass::Gamma, false, true), // 0.125 (C: f11, b12, b15)
    (0x3f40_0000, 13, KClass::Gamma, true, true), // 0.75 (B: b08; C: b05)
];

/// (bits to set, bits to clear) for a constant of class `k` in slot B (`in_b`) or C. All UNKNOWN in meaning.
fn markers(k: KClass, in_b: bool) -> Option<(&'static [u32], &'static [u32])> {
    Some(match (k, in_b) {
        (KClass::Alpha, true) => (&[40, 58], &[]),
        (KClass::Beta, true) => (&[71], &[]),
        (KClass::Gamma, true) => (&[80], &[10]),
        (KClass::N, true) => return None,
        (KClass::N, false) => (&[], &[]),
        (KClass::Alpha, false) => (&[27, 39], &[]),
        (KClass::Beta, false) => (&[51], &[]),
        (KClass::Gamma, false) => (&[79], &[26]),
    })
}

/// The constants the float ALU group can read, as f32 bits (for instruction selection).
pub fn float_constants() -> impl Iterator<Item = u32> {
    KTAB.iter().map(|k| k.0)
}

fn freg(r: u8, what: &str) -> Result<u32, Error> {
    if (1..=7).contains(&r) {
        Ok(r as u32)
    } else {
        Err(Error::Encode(format!(
            "float ALU {what} sh{r}: only shared registers 1-7 were seen (3-bit field)"
        )))
    }
}

/// The float ALU group and how much of it is backed.
fn falu(
    op: FOp,
    dst: FDst,
    a: u8,
    b: Option<FSrc>,
    c: Option<FSrc>,
    na: bool,
    nc: bool,
) -> Result<(Vec<u8>, Confidence, String), Error> {
    use FSrc::*;
    let e = |m: String| Err(Error::Encode(m));
    let ch = match dst {
        FDst::Byte(c) | FDst::ByteKeep(c) if c <= 3 => c,
        FDst::Temp => 0,
        _ => return e(format!("float ALU destination {dst:?}")),
    };
    let kind = |x: Option<FSrc>| match x {
        None => 'n',
        Some(Sh(_)) => 'r',
        Some(K(_)) => 'k',
        Some(T) => 't',
    };
    if b == Some(T) {
        return e("the temporary in slot B: never captured (only in C, b22)".into());
    }
    let (bk, ck) = (kind(b), kind(c));
    // source-kind signatures seen in the captures
    let seen = matches!(
        (op, bk, ck),
        (FOp::Mul, 'r' | 'k', 'n')
            | (FOp::Add | FOp::Min | FOp::Max, 'n', 'r' | 'k')
            | (FOp::Fma, 'r', 'r' | 'k' | 't')
            | (FOp::Fma, 'k', 'k')
    );
    if !seen {
        return e(format!(
            "float ALU {op:?} with B {bk}, C {ck}: source kinds never captured"
        ));
    }
    let mut conf = Confidence::DecodedFromCaptures;
    let mut note = String::new();
    match (op, na, nc) {
        (_, false, false) | (FOp::Add, _, _) => {}
        (FOp::Fma, false, true) if (bk, ck) == ('k', 'k') => {}
        (FOp::Fma, false, true) => {
            conf = Confidence::Fit;
            note += "negate C on fma seen only with B and C constants (b20); ";
        }
        _ => {
            return e(format!(
                "float ALU {op:?} with negate A={na} C={nc}: never captured"
            ))
        }
    }
    let mut v: u128 = 0;
    for k in F_ALWAYS {
        v |= 1 << k;
    }
    v |= 1 << 74; // word 2 base, only kept for 3-word groups
    match op {
        FOp::Mul => v |= 1 << 7,
        FOp::Add => v |= 1 << 13,
        FOp::Fma => {}
        FOp::Min => v |= (1 << 13) | (1 << 17) | (1 << 44) | (1 << 53),
        FOp::Max => v |= (1 << 13) | (1 << 17) | (1 << 44) | (1 << 53) | (1 << 48),
    }
    // kind flags [fit, all 104 groups]: B not a register = bits 1 and 43; C not a register = bits 2 and 35
    if bk != 'r' {
        v |= (1 << 1) | (1 << 43);
    }
    if ck == 't' {
        // C = the f32 temporary: C field 0, bits 2 and 36, not 35 (b22 G1/G2) [decoded]
        v |= (1 << 2) | (1 << 36);
    } else if ck != 'r' {
        v |= (1 << 2) | (1 << 35);
    }
    set(&mut v, &F_A, freg(a, "A")?);
    let mut clear: u128 = 0;
    for (x, in_b) in [(b, true), (c, false)] {
        let (field, hi): (&[u32], u32) = if in_b { (&F_B, 50) } else { (&F_C, 37) };
        match x {
            None => {}
            Some(Sh(r)) => set(&mut v, field, freg(r, if in_b { "B" } else { "C" })?),
            Some(T) => {}
            Some(K(bits)) => {
                let Some(&(_, idx, cls, sb, sc)) = KTAB.iter().find(|t| t.0 == bits) else {
                    return e(format!(
                        "float constant {} ({bits:#010x}) is not in the captured table",
                        f32::from_bits(bits)
                    ));
                };
                let Some((on, off)) = markers(cls, in_b) else {
                    return e(format!(
                        "constant {} in slot B: its class was never seen in B",
                        f32::from_bits(bits)
                    ));
                };
                if !(if in_b { sb } else { sc }) {
                    conf = Confidence::Fit;
                    note += &format!(
                        "constant {} in slot {} only by class analogy; ",
                        f32::from_bits(bits),
                        if in_b { 'B' } else { 'C' }
                    );
                }
                set(&mut v, field, idx & 7);
                set(&mut v, &[hi], idx >> 3);
                for &k in on {
                    v |= 1 << k;
                }
                for &k in off {
                    clear |= 1 << k;
                }
            }
        }
    }
    v &= !clear;
    if na {
        v |= 1 << 47;
    }
    if nc {
        v |= 1 << 52;
    }
    // output byte (slot) bits; odd bytes have word 2 bit 72 [meas, ISA-FRAG-NOTES 1]
    let byte = dst != FDst::Temp;
    if byte {
        slot_bits(&mut v, ch);
    } else {
        // temporary only: bit 3 with slot bits 5 and 8, no 18 (b21, b22) [decoded]
        v |= (1 << 3) | (1 << 5) | (1 << 8);
    }
    if let FDst::ByteKeep(_) = dst {
        v |= 1 << 75;
    }
    // combinations of destination and op seen in the captures
    let seen_dst = match dst {
        FDst::Byte(_) => true,
        FDst::ByteKeep(_) => matches!((op, bk, ck), (FOp::Mul, 'r', 'n') | (FOp::Fma, 'r', 't')),
        FDst::Temp => matches!(
            (op, bk, ck, na, nc),
            (FOp::Mul, 'r', 'n', false, false)
                | (FOp::Fma, 'r', 't', false, false)
                | (FOp::Add, 'n', 'k', false, true)
        ),
    };
    if !seen_dst {
        conf = conf.max(Confidence::Fit);
        note += &format!("{op:?} into {dst:?}: destination bits seen only with other ops; ");
    }
    let three = (byte && ch & 1 == 1) || (v >> 64) as u32 & !(1 << 10) != 0; // anything in word 2 beyond the base bit 74
    let n = if three { 12 } else { 8 };
    v |= 1 << (n * 8 - 1); // end of group
    if three {
        v &= !(1 << 63);
    } else {
        v &= (1u128 << 64) - 1;
    }
    // proven: x*0.5 in slots 0/1 reading its own channel = the f09 G0/G1 words that ran in p6
    if dst == FDst::Byte(ch)
        && op == FOp::Mul
        && b == Some(K(0x3f00_0000))
        && ch < 2
        && a == ch + 1
        && !na
    {
        conf = Confidence::ProvenOnGpu;
    }
    Ok((bytes(v, n), conf, note))
}

fn slot_bits(v: &mut u128, ch: u8) {
    for k in match ch {
        0 | 1 => &[5u32, 8, 18][..],
        2 => &[][..],
        _ => &[23][..],
    } {
        *v |= 1 << k;
    }
    if ch & 1 == 1 {
        *v |= 1 << 72;
    }
}

/// The convert-form group reading a temporary (b01 G2/G3, b21 G1/G3/G5/G7; f04 G1 agrees).
fn fmovt(ch: u8, from: TRead, abs: bool) -> Result<(Vec<u8>, Confidence, String), Error> {
    if ch > 3 {
        return Err(Error::Encode(format!("temp move channel {ch}")));
    }
    let mut v: u128 = 0;
    // convert-form base (f00 G0-G3 without the S field and slot) [meas]
    for k in [0u32, 1, 9, 10, 11, 15, 17, 26, 43, 54, 74] {
        v |= 1 << k;
    }
    let (mut conf, mut note) = (Confidence::DecodedFromCaptures, String::new());
    match (from, abs) {
        (TRead::Temp, a) => {
            v |= (1 << 2) | (1 << 36);
            if a {
                v |= 1 << 70;
                conf = Confidence::Fit;
                note += "abs = word 2 bit 70 from one capture (b21; bit 2 is the temp-read kind, as in b22); ";
            } else {
                conf = Confidence::Fit;
                note += "move from the f32 temporary seen only with abs (b21); ";
            }
        }
        (TRead::Half { .. }, true) => {
            return Err(Error::Encode(
                "abs on a half-temporary move: never captured".into(),
            ))
        }
        (TRead::Half { high }, false) => {
            v |= (1 << 35) | (1 << 36);
            v &= !(1 << 26);
            if high {
                v |= 1 << 79;
                conf = Confidence::Fit;
                note += "high half = bit 79 from one capture (b01 G2); ";
            }
        }
    }
    slot_bits(&mut v, ch);
    let three = ch & 1 == 1 || (v >> 64) as u32 & !(1 << 10) != 0;
    let n = if three { 12 } else { 8 };
    if !three {
        v &= (1u128 << 64) - 1;
    }
    v |= 1 << (n * 8 - 1);
    Ok((bytes(v, n), conf, note))
}

/// Integer ALU with a destination: templates and fields from pvr/tools/asm.py (`op`, `alu`). Bits of the template
/// outside a, b, dst, negate (84/85), 45 and 63 are copied and their meaning is UNKNOWN; bits 18 and 87 are the ones the
/// vendor sets differently by context (bit 18 = 1 iff the program ends with the store, bit 87 with the first load
/// `4ec1`, ISA-ALU-NOTES batch 4) and are left as in the batch 3 shell programs that ran.
fn ialu(
    op: IOp,
    dst: Reg,
    a: Reg,
    b: Reg,
    wait: bool,
) -> Result<(Vec<u8>, Confidence, String), Error> {
    let d = match dst {
        Reg::T => 0,
        Reg::R(n @ 1..=15) => n as u32,
        other => return Err(Error::Encode(format!("ALU destination {other:?}"))),
    };
    let (t, fa, fb): (&str, &[u32], &[u32]) = match op {
        IOp::Mul => ("602c121001001003990a0c84", &[42, 61, 57], &[6, 16, 17, 36]),
        _ => ("404c921020009001980a2c84", &[15, 38, 37], &[6, 16, 17, 36]),
    };
    let (mut v, mut n) = template(t);
    set(&mut v, fa, src(a, fa.len())?);
    set(&mut v, fb, src(b, fb.len())?);
    match op {
        IOp::Sub => set(&mut v, &[84, 85], 2),
        IOp::RSub => set(&mut v, &[84, 85], 1),
        IOp::Add => {
            if !wait {
                return Err(Error::Encode(
                    "8-byte add without bit 45: every vendor add and our run had it".into(),
                ));
            }
            v &= (1u128 << 64) - 1;
            v |= 1 << 63;
            n = 8;
        }
        IOp::Mul => {}
    }
    set(&mut v, &[19, 41, 53, 59], d);
    if wait {
        v |= 1 << 45;
    }
    let ran_dst = matches!(dst, Reg::T | Reg::R(5..=8));
    let conf = match op {
        IOp::RSub if dst != Reg::T => Confidence::DecodedFromCaptures,
        _ if ran_dst => Confidence::ProvenOnGpu,
        _ => Confidence::DecodedFromCaptures,
    };
    let note = if conf == Confidence::ProvenOnGpu {
        String::new()
    } else {
        format!("{op:?} into {dst:?}: vendor form, not run as ours")
    };
    Ok((bytes(v, n), conf, note))
}

impl Pvr {
    /// Bytes, confidence, and a note on what is not backed.
    pub fn encode_tagged(&self, m: &MachineOp) -> Result<(Vec<u8>, Confidence, String), Error> {
        let p = |b: Vec<u8>| Ok((b, Confidence::ProvenOnGpu, String::new()));
        match *m {
            MachineOp::FAlu {
                op,
                dst,
                a,
                b,
                c,
                neg_a,
                neg_c,
            } => falu(op, dst, a, b, c, neg_a, neg_c),
            MachineOp::FMovT { channel, from, abs } => fmovt(channel, from, abs),
            MachineOp::IAlu {
                op,
                dst,
                a,
                b,
                wait,
            } => ialu(op, dst, a, b, wait),
            MachineOp::FragPack => Ok((
                bytes(template("80001431002080019008080400002080").0, 16),
                Confidence::ProvenOnGpu,
                "vendor words, ran unchanged in every rawtri run; fields UNKNOWN".into(),
            )),
            MachineOp::FragEnd => p(bytes(template("1c0b0080").0, 4)),
            MachineOp::Word { w, conf } => Ok((w.to_le_bytes().to_vec(), conf, String::new())),
            _ => self
                .encode(m)
                .map(|b| (b, Confidence::ProvenOnGpu, String::new())),
        }
    }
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
            MachineOp::FAlu { .. }
            | MachineOp::FMovT { .. }
            | MachineOp::IAlu { .. }
            | MachineOp::FragPack
            | MachineOp::Word { .. }
            | MachineOp::FragEnd => self.encode_tagged(m).map(|t| t.0),
            MachineOp::Alu { dst, .. } | MachineOp::RSub { dst, .. } if dst != Reg::T => Err(
                Error::Encode(format!("ALU destination {dst:?}: only t is decoded")),
            ),
            MachineOp::Alu { op, a, b, .. } | MachineOp::RSub { op, a, b, .. } => {
                let rsub = matches!(m, MachineOp::RSub { .. });
                let op = if rsub { IntSub } else { op };
                let (t, fa, fb) = alu(op).ok_or_else(|| {
                    Error::Encode(format!("{op:?}: state {:?}, no encoding", info(op).state))
                })?;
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
                    return Err(Error::Encode(format!(
                        "fcvt source {src:?}: only shared registers sh1-sh4 were seen"
                    )));
                };
                let t = [
                    "238f060400084080",
                    "238f06040008400000050080",
                    "038e020400084080",
                    "038e82040008400000050080",
                ]
                .get(channel as usize)
                .ok_or_else(|| Error::Encode(format!("fcvt channel {channel}")))?;
                let (mut v, n) = template(t);
                set(&mut v, &[14, 21, 25], s as u32);
                Ok(bytes(v, n))
            }
            MachineOp::End {
                after_mem_bit8: false,
            } => Ok(bytes(template("1c070080").0, 4)),
            MachineOp::End {
                after_mem_bit8: true,
            } => Ok(bytes(template("1c0b00801c030080").0, 8)),
        }
    }
}
