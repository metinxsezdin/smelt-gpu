//! Instruction selection for the two program shapes the notes can encode today, and the pixel model.
//!
//! 1. Per-draw fragment program (rawtri slot, ISA-FRAG-NOTES 3-4): `colour = f(uniform vec4, constants)`,
//!    one group per output channel, in channel order, then the pack group G4 and the end word. Each
//!    channel is a move of one uniform float, or ONE float ALU group: mul, add/sub, fma, min, max over
//!    uniform floats and hardware-table constants, with the negates the captures show. Temporaries as the
//!    vendor uses them (see `select_fragment`): abs of one group, fma chains through the C slot, and a group
//!    shared between channels through the f16 halves. Refused: any other use of an intermediate value (an add,
//!    mul, min or max of a computed value, dot written as mul + add), a lone negate, a constant-only channel,
//!    fewer than four channels, varyings.
//! 2. Integer kernel in the batch 3 shell (ALUOWN-NOTES): the shell loads `v[tid + 32k]` into R1..R8,
//!    runs our groups, multiplies each R(k+1) in place by `0x1001 + 34k`, and stores t to `v[256 + tid]`
//!    and R(k+1) to `v[288 + 32k + tid]`. The kernel must store `v[256 + tid] = v[tid+32] - v[tid+64]`
//!    (t, as every shell program so far) and one `v[256 + 32d + tid] = e * (0x1001 + 34(d-1))`, d in 5..8,
//!    where e is `x op y` (add, sub, mul) or `x * y + z` of loaded words. The multiply is the shell's and is
//!    checked, not emitted.

use crate::backend::{FDst, FOp, FSrc, IOp, MachineOp, Reg, TRead};
use crate::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage, V};
use crate::Error;

fn unsup(s: impl Into<String>) -> Error {
    Error::Unsupported(s.into())
}

// ---------------------------------------------------------------- pixel model (ISA-FRAG-NOTES 3.1)

/// f32 -> nearest f16 value (round to nearest even, overflow to infinity), returned as f64 (exact).
pub fn f16_round(x: f32) -> f64 {
    let x = x as f64;
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let e = x.abs().log2().floor().max(-14.0) as i32;
    // guard against log2 rounding at powers of two
    let e = if x.abs() < 2f64.powi(e) {
        e - 1
    } else if x.abs() >= 2f64.powi(e + 1) {
        e + 1
    } else {
        e
    }
    .max(-14);
    let ulp = 2f64.powi(e - 10);
    let q = x / ulp;
    let y = q.round_ties_even() * ulp;
    if y.abs() > 65504.0 {
        x.signum() * f64::INFINITY
    } else {
        y
    }
}

/// unorm8 of an ALU result: one f16 rounding (nearest even), clamp to [0, 1], x255, round half up
/// [fit 180/180 bytes]. NaN gives None (not measured).
pub fn unorm8_alu(x: f32) -> Option<u8> {
    let y = f16_round(x);
    if y.is_nan() {
        return None;
    }
    Some((y.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

/// unorm8 of a moved input (f00-f03, b24: exact): x255 rounded to nearest.
pub fn unorm8_move(x: f32) -> Option<u8> {
    if x.is_nan() {
        return None;
    }
    Some(((x as f64).clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8)
}

/// The uniform the rawtri/captri runs push for colour word `abgr`: byte k / 255 as f32.
pub fn colour_floats(abgr: u32) -> [f32; 4] {
    std::array::from_fn(|k| ((abgr >> (8 * k)) & 255) as f32 / 255.0)
}

// ---------------------------------------------------------------- fragment

/// Where the uniform floats live: float k of the vec4 in shared register `ao + k` (the PDS DMA target).
/// rawtri's slot: ao = 1. Vendor b00-b03, b13, b16, b17: ao = 4.
/// `max_words`: the slot's length. rawtri's base program is 15 words (2+3+2+3 + G4 4 + end 1); `rawtri --patch`
/// accepts any word of the prepared USC buffer (0xe000246000..0xe00024a000, the 608 words after 0xe000249680 hold
/// the program and zeros) if the old words match, at most 64 records of at most 16 words. A longer program grows into
/// those zero words: allowed by the patch, never run (no PDS word holds the length, GFX-NOTES).
#[derive(Clone, Copy, Debug)]
pub struct FragTarget {
    pub ao: u8,
    pub max_words: usize,
}

impl FragTarget {
    /// The rawtri slot: colour at sh1-4, the base program's 15 words.
    pub const RAWTRI: FragTarget = FragTarget {
        ao: 1,
        max_words: 15,
    };
    /// The rawtri slot grown into the zero words after it (at most 64 words here). Growth past 15 words has NOT run
    /// yet: cc5_quarter is the run that tests it, and programs with temporaries need it.
    pub const RAWTRI_GROWN: FragTarget = FragTarget {
        ao: 1,
        max_words: 64,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Leaf {
    Sh(u8),
    K(u32),
}

struct Fx<'a> {
    f: &'a Func,
    t: FragTarget,
    binding: Option<u32>,
}

impl Fx<'_> {
    fn op(&self, v: V) -> &Op {
        &self.f.insts[v as usize].op
    }
    /// A uniform float or a constant, with an optional negate.
    fn term(&mut self, v: V) -> Result<(Leaf, bool), Error> {
        match self.op(v).clone() {
            Op::FNeg(x) => {
                let (l, n) = self.term(x)?;
                Ok((l, !n))
            }
            Op::Const(c) => {
                let b = c[0].ok_or_else(|| unsup("undef constant in a colour"))?;
                // a negative constant is the positive table entry with the negate bit
                Ok((Leaf::K(b & 0x7fff_ffff), b >> 31 == 1))
            }
            Op::LoadBuf { binding, offset } => {
                if self.f.insts[v as usize].ty.s != Scalar::F32 {
                    return Err(unsup("uniform load that is not f32"));
                }
                if *self.binding.get_or_insert(binding) != binding {
                    return Err(unsup("more than one uniform buffer (one PDS DMA is known)"));
                }
                let Op::Const(o) = self.op(offset) else {
                    return Err(unsup("uniform load at a computed offset"));
                };
                let o = o[0].ok_or_else(|| unsup("undef offset"))?;
                if o % 4 != 0 || o / 4 > 3 {
                    return Err(unsup(format!(
                        "uniform load at byte {o}: only the first vec4 is DMA'd"
                    )));
                }
                Ok((Leaf::Sh(self.t.ao + (o / 4) as u8), false))
            }
            other => Err(unsup(format!(
                "colour operand {other:?} needs a temporary (one group per channel)"
            ))),
        }
    }
    fn pos(&mut self, v: V, what: &str) -> Result<Leaf, Error> {
        match self.term(v)? {
            (l, false) => Ok(l),
            (_, true) => Err(unsup(format!("negated {what} operand: never captured"))),
        }
    }
    /// True if `v` is a uniform float or a constant (with negates): an operand a group reads directly.
    fn is_term(&self, v: V) -> bool {
        match self.op(v) {
            Op::FNeg(x) => self.is_term(*x),
            Op::Const(_) | Op::LoadBuf { .. } => true,
            _ => false,
        }
    }
    /// One float ALU group computing `v` into `dst`. An fma whose addend is not a term reads the temporary in C:
    /// the caller must have put the addend there.
    fn single(&mut self, v: V, dst: FDst) -> Result<MachineOp, Error> {
        let src = |l: Leaf| match l {
            Leaf::Sh(r) => FSrc::Sh(r),
            Leaf::K(k) => FSrc::K(k),
        };
        let reg = |l: Leaf| match l {
            Leaf::Sh(r) => Some(r),
            Leaf::K(_) => None,
        };
        match self.op(v).clone() {
            Op::Const(_) => Err(unsup(
                "constant colour channel: the vendor packs it differently (f06-f08), not decoded",
            )),
            Op::FNeg(_) => Err(unsup("lone negate: never captured")),
            Op::Bin(BinOp::FMul, x, y) => {
                let (x, y) = (self.pos(x, "mul")?, self.pos(y, "mul")?);
                // A = the higher register (vendor b00), a constant goes to B
                let (a, b) = match (reg(x), reg(y)) {
                    (Some(p), Some(q)) => (p.max(q), Leaf::Sh(p.min(q))),
                    (Some(p), None) => (p, y),
                    (None, Some(q)) => (q, x),
                    _ => return Err(unsup("constant * constant (not folded)")),
                };
                Ok(MachineOp::FAlu {
                    op: FOp::Mul,
                    dst,
                    a,
                    b: Some(src(b)),
                    c: None,
                    neg_a: false,
                    neg_c: false,
                })
            }
            Op::Bin(o @ (BinOp::FAdd | BinOp::FSub | BinOp::FMin | BinOp::FMax), x, y) => {
                if !self.is_term(x) || !self.is_term(y) {
                    return Err(unsup("add/sub/min/max of a computed value: the temporary was seen only as the fma addend (b22) and in moves"));
                }
                let (fop, minmax) = match o {
                    BinOp::FMin => (FOp::Min, true),
                    BinOp::FMax => (FOp::Max, true),
                    _ => (FOp::Add, false),
                };
                let (x, mut y) = if minmax {
                    (
                        (self.pos(x, "min/max")?, false),
                        (self.pos(y, "min/max")?, false),
                    )
                } else {
                    (self.term(x)?, self.term(y)?)
                };
                if o == BinOp::FSub {
                    y.1 = !y.1;
                }
                // A = the higher register; C = the other register or the constant
                let ((a, na), (c, nc)) = match (reg(x.0), reg(y.0)) {
                    (Some(p), Some(q)) if p >= q => ((p, x.1), y),
                    (Some(_), Some(q)) => ((q, y.1), x),
                    (Some(p), None) => ((p, x.1), y),
                    (None, Some(q)) => ((q, y.1), x),
                    _ => return Err(unsup("constant op constant (not folded)")),
                };
                Ok(MachineOp::FAlu {
                    op: fop,
                    dst,
                    a,
                    b: None,
                    c: Some(src(c)),
                    neg_a: na,
                    neg_c: nc,
                })
            }
            Op::Fma(x, y, z) => {
                let (x, y) = (
                    self.pos(x, "fma multiplicand")?,
                    self.pos(y, "fma multiplicand")?,
                );
                let (c, nc) = if self.is_term(z) {
                    let (l, n) = self.term(z)?;
                    (src(l), n)
                } else {
                    (FSrc::T, false)
                };
                let (a, b) = match (reg(x), reg(y)) {
                    (Some(p), Some(q)) => (p.max(q), Leaf::Sh(p.min(q))),
                    (Some(p), None) => (p, y),
                    (None, Some(q)) => (q, x),
                    _ => return Err(unsup("fma of two constants (not folded)")),
                };
                Ok(MachineOp::FAlu {
                    op: FOp::Fma,
                    dst,
                    a,
                    b: Some(src(b)),
                    c: Some(c),
                    neg_a: false,
                    neg_c: nc,
                })
            }
            Op::FAbs(_) => Err(unsup(
                "abs inside an expression: only abs of the whole channel was captured (b21)",
            )),
            other => Err(unsup(format!("{other:?} has no decoded group"))),
        }
    }
    /// Groups leaving `v` in the f32 temporary: one group, or an fma chain (each link reads the previous one in C, b22).
    fn emit_temp(&mut self, v: V, out: &mut Vec<MachineOp>) -> Result<(), Error> {
        if let Op::Fma(_, _, z) = *self.op(v) {
            if !self.is_term(z) {
                self.emit_temp(z, out)?;
            }
        }
        if self.is_term(v) {
            return Err(unsup(
                "a uniform or constant moved to the temporary: never captured",
            ));
        }
        out.push(self.single(v, FDst::Temp)?);
        Ok(())
    }
    fn channel(&mut self, ch: u8, v: V) -> Result<Vec<MachineOp>, Error> {
        match self.op(v).clone() {
            Op::LoadBuf { .. } => {
                let Leaf::Sh(r) = self.pos(v, "moved")? else {
                    unreachable!()
                };
                Ok(vec![MachineOp::Fcvt {
                    channel: ch,
                    src: Reg::Sh(r),
                }])
            }
            Op::FAbs(x) => {
                // b21: the value into the temporary, then a move with abs
                let mut out = vec![];
                self.emit_temp(x, &mut out)?;
                out.push(MachineOp::FMovT {
                    channel: ch,
                    from: TRead::Temp,
                    abs: true,
                });
                Ok(out)
            }
            Op::Fma(_, _, z) if !self.is_term(z) => {
                let mut out = vec![];
                self.emit_temp(z, &mut out)?;
                out.push(self.single(v, FDst::Byte(ch))?);
                Ok(out)
            }
            _ => self
                .single(v, FDst::Byte(ch))
                .map(|m| vec![m])
                .map_err(|e| match e {
                    Error::Unsupported(s) => unsup(format!("colour channel {ch}: {s}")),
                    e => e,
                }),
        }
    }
}

/// Machine operations of the per-draw fragment program for an optimised scalar fragment function.
///
/// Temporaries (ISA-FRAG-NOTES 3.3/3.4, decoded 2026-12-17): one f32 temporary, written by groups with bit 3 and read
/// in C of an fma or by a move (abs: `abs(e)`, fma chains `fma(a, b, e)` with `e` one group or another such chain); and
/// two f16 halves, each written next to a pixel byte (bit 75) and read by a move: a channel whose single group equals an
/// earlier channel's reads that channel's half (b01), when no f32 temporary is used in the program and the half (the
/// writer byte's parity) is still free.
/// A per-draw fragment program and the literal words the driver must DMA into its shared registers.
#[derive(Clone, Debug, PartialEq)]
pub struct FragProgram {
    pub ops: Vec<MachineOp>,
    /// (shared register, bits): literals of the general back end, at `ao + 4 ..= 7`.
    pub literals: Vec<(u8, u32)>,
    /// True if the general back end (backend::general) made it, false for the old path.
    pub general: bool,
}

/// The general back end first, the old selection as fallback when it refuses. Both refusals are named when both
/// refuse.
pub fn select_fragment_prog(f: &Func, t: FragTarget) -> Result<FragProgram, Error> {
    crate::passes::soft(f)?;
    if f.insts.iter().any(|i| {
        matches!(
            i.op,
            Op::Input {
                input: Input::ColorIn { .. },
                ..
            }
        )
    }) {
        // the read word is built from fields; what consumes it is not decoded yet
        let w = first_tile_read(f, "BGRA8Unorm")?;
        return Err(unsup(format!(
            "in-place read: read word {w:08x} from fields (INTR-NOTES 7), but the groups that unpack it into channels \
             and the tile write of a computed result (ATTACH-NOTES 8.2) are not decoded"
        )));
    }
    if let Some(r) = single_sample_program(f, &ColourState { format: "BGRA8Unorm", blend: None, write_mask: 0xf, tile_word: 0 }) {
        let b = r?.block;
        return Err(unsup(format!(
            "{} [single sample program built, constant block {b:?}: the PixelProgram has no constant-block field yet]",
            crate::varying::SAMPLE_REFUSAL
        )));
    }
    if f.insts.iter().any(|i| matches!(i.op, Op::Sample { .. })) {
        // the fixed-template generator for this shape plugs in here; sample::chain_from stays test-only
        let c = sample_sum(f)?;
        return Err(unsup(format!(
            "{} [shape: {} samples of texture {}, weighted sum to colour 0; waits for the template generator]",
            crate::varying::SAMPLE_REFUSAL,
            c.samples.len(),
            c.texture
        )));
    }
    use crate::backend::general;
    use crate::backend::Confidence;
    let gt = general::Target::Fragment {
        ao: t.ao,
        literal_base: t.ao + 4,
        max_words: t.max_words,
    };
    let general_err = match general::compile(f, &gt) {
        Ok(p) => {
            let mut ops = vec![];
            for g in &p.groups {
                let conf = match g.form.proof {
                    general::catalogue::Proof::Gpu => Confidence::ProvenOnGpu,
                    _ => Confidence::DecodedFromCaptures,
                };
                ops.extend(g.words.iter().map(|&w| MachineOp::Word { w, conf }));
            }
            return Ok(FragProgram {
                ops,
                literals: p.literals,
                general: true,
            });
        }
        Err(Error::Unsupported(s)) => s,
        Err(e) => return Err(e),
    };
    match select_fragment_old(f, t) {
        Ok(ops) => Ok(FragProgram {
            ops,
            literals: vec![],
            general: false,
        }),
        Err(Error::Unsupported(s)) => Err(Error::Unsupported(format!(
            "{s} (general back end: {general_err})"
        ))),
        Err(e) => Err(e),
    }
}

/// Open bits of an output write word (INTR-NOTES 11, intr.py e18373f): 8-14, 16, 20-23.
pub const WRITE_OPEN_BITS: u32 = 0x7f00 | 1 << 16 | 0xf0_0000;

/// The write-word table (a180a67ee73be1ea0, intr.py e18373f): form = word & !open bits -> the one word allowed. A form is
/// allowed when an own run passed with its word, or the vendor used that exact word in 2+ different programs.
pub const WRITE_WORDS: [(u32, u32, bool, &str); 5] = [
    (
        0x8002_006a,
        0x8012_6c6a,
        true,
        "own runs passed (blurBL, HM1; single-sample fin_rgb_ours, fin_a_ours 1024/1024), 35 vendor programs",
    ),
    (0xf402_00aa, 0xf4b2_34aa, true, "own runs q6/q7/g3 passed"),
    (0x8000_00aa, 0x8000_76aa, true, "vendor word in 2 programs"),
    (
        0xf402_006a,
        0xf4b2_2c6a,
        true,
        "vendor word for an ALU colour in 2 programs (capbl2 pc1, pc3; intr e2a9d32), no own run; the iterator \
         form f4b2286a (after 0000029c 80040000) is in 2 more (bl3_vary_pm, pc2)",
    ),
    (
        0x8002_00ea,
        0x8053_60ea,
        false,
        "one own run passed (fma2own, with the vendor's program words), no program of ours emits it yet",
    ),
];

/// The allowed write word of `w`'s form, or the named refusal.
pub fn write_word_allowed(w: u32) -> Result<u32, Error> {
    match WRITE_WORDS.iter().find(|x| x.0 == w & !WRITE_OPEN_BITS) {
        Some(&(_, word, true, _)) => Ok(word),
        Some(&(_, word, false, why)) => Err(unsup(format!("write word {word:08x}: {why}"))),
        None => Err(unsup(format!(
            "write word {w:08x}: its form is not in the write-word table"
        ))),
    }
}

/// Blend factors and operations of a colour target, numbered as Metal does (MTLBlendFactor, MTLBlendOperation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blend {
    pub src_rgb: u8,
    pub dst_rgb: u8,
    pub src_a: u8,
    pub dst_a: u8,
    pub op_rgb: u8,
    pub op_a: u8,
}

impl Blend {
    /// one, oneMinusSourceAlpha, add for colour and alpha: every blended iOS pipeline but 98 binds (run1)
    pub const PREMUL_OVER: Blend = Blend { src_rgb: 1, dst_rgb: 5, src_a: 1, dst_a: 5, op_rgb: 0, op_a: 0 };
}

/// The state of colour target 0 that changes the per-pixel program. The vendor compiles another program for a blended
/// target than for an unblended one (learn4: 22 of 23 twins differ in more than the write word), so a program is only
/// valid for the state it was selected for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourState<'a> {
    pub format: &'a str,
    /// None: blending off
    pub blend: Option<Blend>,
    pub write_mask: u8,
    /// Where the pass keeps this colour in the tile: 0 alone, 2 with RGBA16F behind it (the vendor's rule for dynamic rendering; the pass's
    /// end-of-tile program says it).
    pub tile_word: u8,
}

impl ColourState<'_> {
    /// Refuses by name every state without captures. -> premultiplied over is on
    pub fn check(&self) -> Result<bool, Error> {
        if !READ_FORMATS.contains(&self.format) {
            return Err(unsup(format!("colour state: {} target not captured", self.format)));
        }
        if self.write_mask != 0xf {
            return Err(unsup(format!("colour state: write mask {:#x} not captured", self.write_mask)));
        }
        if !matches!(self.tile_word, 0 | 2) {
            return Err(unsup(format!("colour state: tile word {} not captured", self.tile_word)));
        }
        if self.tile_word != 0 && self.format != "BGRA8Unorm" {
            return Err(unsup(format!("colour state: {} at tile word {} not captured", self.format, self.tile_word)));
        }
        match self.blend {
            None => Ok(false),
            Some(Blend::PREMUL_OVER) => Ok(true),
            Some(b) => Err(unsup(format!("colour state: blending {b:?}: only premultiplied over is captured"))),
        }
    }
}

/// The write words whose program was captured with the colour at tile word 0 and at word 2 [learn7, blind: 26 programs with one and with two
/// targets behind, 52 of 52 with every bit compared]: bit 18 of the write word is set at word 2 and nothing else changes, nor do the
/// temporaries, the iterators or the 0xed entry's word 2 (52 of 52).
pub const TILE_WORD_2: [u32; 12] = [
    0x8012_686a, 0x8012_6c6a, 0x8013_686a, 0x8213_686a, 0x8052_60ea, 0x8053_60ea, 0xf4b2_286a, 0xf4b2_2c6a, 0xf4b3_286a, 0xf4b3_a86a, 0xf4f3_a0ea, 0xf6b3_286a,
];

/// `words`, a per-pixel program that writes tile word 0 once as its last act, for a colour at `tile_word`.
pub fn at_tile_word(mut words: Vec<u32>, tile_word: u8) -> Result<Vec<u32>, Error> {
    if tile_word == 0 {
        return Ok(words);
    }
    let n = words.len();
    let known = n > 2 && words[n - 1] == 0x8000_031c && TILE_WORD_2.contains(&words[n - 2]);
    if tile_word != 2 || !known {
        let w = words.iter().rev().nth(1).copied().unwrap_or(0);
        return Err(unsup(format!("colour state: tile word {tile_word} with write word {w:08x} not captured")));
    }
    words[n - 2] |= 1 << 18;
    Ok(words)
}

/// Refusal of a blended program that is not one of the captured shapes. The rule that would give it (output groups
/// saturate) failed its blind test (learn5: 34 of 35 and 19 of 22), so it is not in the compiler.
pub fn no_blended_capture(what: &str) -> Error {
    unsup(format!("premultiplied over: {what}: not one of the blended programs proven in learn4 and learn5 (the general saturate rule is not confirmed)"))
}

/// Premultiplied over of the varying move form (varying::MOVE_TAIL): its write word `8012686a` becomes `f4b2286a`, nothing
/// else changes [meas capbl bl3, capbl2 pc2; predicted: learn4 bl_col, learn5 with three targets].
pub fn premul_over_move(words: &[u32]) -> Result<Vec<u32>, Error> {
    let n = words.len();
    let mv = &crate::varying::MOVE_TAIL;
    if n != 1 + mv.len() || words[0] & 0xffff != crate::varying::MOVE_START & 0xffff || words[1..] != mv[..] {
        return Err(no_blended_capture("a program that is not the moved varying"));
    }
    write_word_allowed(0xf4b2_286a)?;
    let mut w = words.to_vec();
    w[n - 2] = 0xf4b2_286a;
    Ok(w)
}

/// A float group with the saturate bit (75) set. Dropped trailing words are the defaults `00400808` and `00000400`, the
/// end mark is bit 31 of the last word. Only for the groups where a captured program has it: which groups those are is
/// part of each shape below, not a rule.
pub(crate) fn saturate(g: &[u32]) -> Vec<u32> {
    let mut w = g.to_vec();
    *w.last_mut().unwrap() &= !(1 << 31);
    w.extend(&[0x0040_0808, 0x0000_0400][w.len() - 1..]);
    w[2] |= 1 << 31 | 1 << 11;
    w
}

/// Tile layout offset and size of a single 8-bit 4-channel colour target: offset 0, one word.
pub const READ_FORMATS: [&str; 2] = ["BGRA8Unorm", "RGBA8Unorm"];

fn rev3(o: u32) -> u32 {
    (o & 1) << 2 | (o & 2) | (o >> 2 & 1)
}

/// The tile read word of the first in-place read in a program (INTR-NOTES 7, ATTACH-NOTES 8.2): `802008ac`
/// | rev3(off) << 13 | 0x400 for 2 words | dest 1 = bit 12, dest 2 = bit 8, dest 3 = both. The format is not in the word.
pub fn tile_read_word(off: u32, words: u32, dest: u32) -> Result<u32, Error> {
    // offsets 4 to 7 would set bit 13, which is the register's in other reads (the path programs, bits 12, 8, 13): no capture of a first read has them
    if off > 3 || !(1..=2).contains(&words) || (words == 2 && off & 1 == 1) {
        return Err(unsup(format!(
            "tile read at offset {off} of {words} words: not captured"
        )));
    }
    let d = match dest {
        0 => 0,
        1 => 0x1000,
        2 => 0x100,
        3 => 0x1100,
        _ => {
            return Err(unsup(format!(
                "tile read into register {dest}: not decoded"
            )))
        }
    };
    Ok(0x8020_08ac | rev3(off) << 13 | if words == 2 { 0x400 } else { 0 } | d)
}

/// The first in-place read of a single 8-bit colour target (`format`, colour 0 only): its read word, or the named
/// refusal (another attachment, a second attachment written, another format).
pub fn first_tile_read(f: &Func, format: &str) -> Result<u32, Error> {
    let mut targets = std::collections::BTreeSet::new();
    for i in &f.insts {
        match &i.op {
            Op::Input {
                input: Input::ColorIn { target },
                ..
            } => {
                targets.insert(*target);
            }
            Op::Output {
                output: Output::Color { target },
                ..
            } if *target != 0 => {
                return Err(unsup(
                    "in-place read with two attachments: only a single colour target captured",
                ));
            }
            _ => {}
        }
    }
    if targets.len() > 1 {
        return Err(unsup(
            "second in-place read (another attachment): its form (8021466c, 802477ec) not decoded",
        ));
    }
    if let Some(t) = targets.first().filter(|t| **t != 0) {
        return Err(unsup(format!(
            "in-place read of colour {t}: only colour 0 of a single target captured"
        )));
    }
    if !READ_FORMATS.contains(&format) {
        return Err(unsup(format!(
            "in-place read of a {format} target: only BGRA8/RGBA8 captured here"
        )));
    }
    tile_read_word(0, 1, 0)
}

/// One coordinate axis of a summed sample: the varying component alone, or `first + second` (operand order kept).
#[derive(Clone, Debug, PartialEq)]
pub enum Axis {
    Varying {
        comp: u8,
    },
    /// `off_first`: the offset is the first operand of the add.
    Add {
        comp: u8,
        off: Off,
        off_first: bool,
    },
}

/// The offset added to a varying component.
#[derive(Clone, Debug, PartialEq)]
pub enum Off {
    /// A literal (f32 bits); 0 in the blur.
    Lit(u32),
    /// uniform f32 at (binding, byte) x literal; `uniform_first`: the uniform is the first operand of the multiply.
    Scaled {
        binding: u32,
        byte: u32,
        k: u32,
        uniform_first: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SumSample {
    pub axes: [Axis; 2],
}

/// The colour expression, the same for all four components, with operand order kept.
#[derive(Clone, Debug, PartialEq)]
pub enum SumExpr {
    Sample(usize),
    Lit(u32),
    Mul(Box<SumExpr>, Box<SumExpr>),
    Add(Box<SumExpr>, Box<SumExpr>),
}

/// Weighted sums of samples of one texture (the blur / downsample shape), for the fixed-template generator.
/// Samples are numbered in program order. Nothing is rewritten: sums of samples times one literal stay grouped.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleSum {
    pub texture: u32,
    /// The varying the coordinates come from.
    pub varying: String,
    /// Explicit LOD from a uniform (binding, byte offset); None: no LOD.
    pub lod: Option<(u32, u32)>,
    pub samples: Vec<SumSample>,
    pub expr: SumExpr,
}

fn const_bits(f: &Func, v: crate::ir::V) -> Option<u32> {
    match &f.insts[v as usize].op {
        Op::Const(c) if c.len() == 1 => c[0],
        _ => None,
    }
}

fn uniform_word(f: &Func, v: crate::ir::V) -> Option<(u32, u32)> {
    match &f.insts[v as usize].op {
        Op::LoadBuf { binding, offset } => Some((*binding, const_bits(f, *offset)?)),
        _ => None,
    }
}

/// One sample (one texture, one coordinate, one bias) of a varying coordinate, bias from a uniform word: the most
/// frequent iOS sampling form (run1: 27,740 binds, all with the bias a float uniform). What reads the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingleSample {
    pub form: crate::sample::Form,
    /// the coordinate varying is iterated with perspective (picks the start word, [`sample_start`])
    pub persp: bool,
    /// the coordinate is clamp(uv, lo, hi): lo.x, lo.y, hi.x, hi.y
    pub clamp: Option<[BlockWord; 4]>,
    /// colour 0 blends (premultiplied over)
    pub blend: bool,
    /// sampled channels (bit per component)
    pub channels: u8,
    /// colour output channel -> where it comes from
    pub outs: [SingleOut; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleOut {
    /// the sample's channel, unchanged
    Chan(u8),
    /// the sample's channel times a half uniform (binding, byte)
    MulHalf(u8, u32, u32),
    /// the constant 1.0
    One,
    /// anything else
    Other,
}

/// `None` when the function is not a single-sample program; else the recognised form, or the refusal naming the
/// first part that is not proven (sample.rs encodes the full-rgba group; the consumer groups come from the backend).
pub fn single_sample(f: &Func) -> Option<Result<SingleSample, Error>> {
    use crate::ir::V;
    let mut key = None;
    let mut chans = 0u8;
    let mut comp_of = std::collections::BTreeMap::<V, u8>::new();
    for (i, x) in f.insts.iter().enumerate() {
        if let Op::Sample {
            texture,
            sampler,
            coord,
            lod,
            bias,
            offset,
            comp,
        } = &x.op
        {
            let k = (*texture, *sampler, *coord, *lod, *bias, *offset);
            if *key.get_or_insert(k) != k {
                return None;
            }
            chans |= 1 << comp;
            comp_of.insert(i as V, *comp as u8);
        }
    }
    let (_, _, coord, lod, bias, offset) = key?;
    Some((|| {
        let vary = |v: V| {
            matches!(
                f.insts[v as usize].op,
                Op::Input {
                    input: Input::Varying { .. },
                    ..
                }
            )
        };
        let clamp = clamped(f, coord);
        if clamp.is_none() && !(vary(coord[0]) && vary(coord[1])) {
            return Err(unsup(
                "single sample: computed coordinate (captured: a varying, or clamp(varying, uniform, uniform))",
            ));
        }
        if offset.is_some() || lod.is_some() {
            return Err(unsup(
                "single sample: offset or explicit LOD (this form: bias only)",
            ));
        }
        let b = bias.ok_or_else(|| unsup("single sample without bias: not this form"))?;
        if uniform_word(f, b).is_none() && const_bits(f, b).is_none() {
            return Err(unsup("single sample: bias that is neither a uniform word nor a constant"));
        }
        let mut outs = [SingleOut::Other; 4];
        for x in &f.insts {
            if let Op::Output {
                output: crate::ir::Output::Color { target },
                comp,
                val,
            } = &x.op
            {
                if *target != 0 {
                    return Err(unsup(
                        "single sample: output to a colour target other than 0",
                    ));
                }
                let o = if let Some(&c) = comp_of.get(val) {
                    SingleOut::Chan(c)
                } else if let Op::Bin(BinOp::FMul, a, s) = f.insts[*val as usize].op {
                    match (&f.insts[a as usize].op, comp_of.get(&s)) {
                        (Op::LoadHalf { binding, offset }, Some(&c)) => const_bits(f, *offset)
                            .map_or(SingleOut::Other, |o| SingleOut::MulHalf(c, *binding, o)),
                        _ => SingleOut::Other,
                    }
                } else if const_bits(f, *val) == Some(1f32.to_bits()) {
                    SingleOut::One
                } else {
                    SingleOut::Other
                };
                outs[*comp as usize] = o;
            }
        }
        // the captured shapes only (fin_a, fin_rgb, captex2 x_id / x_rrr / x_aaaa; vendor runs PASS). The channel set
        // does reach the group: an r-only read emits another sample group (x_rrr), alpha-only does not (fin_a)
        let h = match outs[0] {
            SingleOut::MulHalf(_, b, o) => (b, o),
            _ => (u32::MAX, 0),
        };
        let m = |c| SingleOut::MulHalf(c, h.0, h.1);
        let ch = SingleOut::Chan;
        let a_shape = chans == 0x8 && outs == [m(3), m(3), m(3), ch(3)];
        let rgb_shape = chans == 0xf && outs == [m(0), m(1), m(2), ch(3)];
        let rrr_shape = chans == 0x1 && outs == [m(0), m(0), m(0), ch(0)];
        let id_shape = chans == 0xf && outs == [ch(0), ch(1), ch(2), ch(3)];
        // one channel on all four outputs: the h * s.a (h * s.r) x3 program with h = 1.0, exact in f32
        let splat_shape = (chans == 0x8 && outs == [ch(3); 4]) || (chans == 0x1 && outs == [ch(0); 4]);
        let abgr_shape = chans == 0xf && outs == [m(3), m(2), m(1), ch(0)];
        let one_shape = chans == 0x7 && outs == [m(0), m(1), m(2), SingleOut::One];
        if !(a_shape || rgb_shape || rrr_shape || id_shape || splat_shape || abgr_shape || one_shape) {
            return Err(unsup(format!(
                "single sample: channels {chans:#x}, outputs {outs:?}: only h*s.a x3, s.a (fin_a), h*s.rgb, s.a \
                 (fin_rgb), h*s.r x3, s.r (x_rrr), these with h = 1, h*s.abg, s.r, h*s.rgb, 1.0 and s.rgba (x_id) are captured"
            )));
        }
        if clamp.is_some() && !(id_shape || one_shape) {
            return Err(unsup(
                "single sample with a clamped coordinate: only s.rgba (cl_id) and h*s.rgb, 1.0 (cl_f1) are captured more than once",
            ));
        }
        let form = crate::sample::Form {
            coord: if clamp.is_some() { crate::sample::Coord::Computed } else { crate::sample::Coord::Varying },
            // bias slot 13 with the bias (and h) uniforms loaded [meas fin_a, fin_rgb, captex2]; other layouts: not captured
            lod: crate::sample::Lod::Bias { slot: 13 },
            use_: if id_shape {
                crate::sample::Use::Output
            } else {
                crate::sample::Use::MulUniform
            },
            textures: 1,
            offset: (0, 0),
            binding: 0,
        };
        let persp = f
            .insts
            .iter()
            .any(|x| matches!(x.op, Op::Input { input: Input::Varying { persp: true, .. }, .. }));
        Ok(SingleSample {
            form,
            persp,
            clamp,
            blend: false,
            channels: chans,
            outs,
        })
    })())
}

/// `min(max(uv.x, lo.x), hi.x)` and the same for y, uv one varying's components 0 and 1, the bounds float uniforms
fn clamped(f: &Func, coord: [V; 2]) -> Option<[BlockWord; 4]> {
    let two = |v: V, op: BinOp| match f.insts[v as usize].op {
        Op::Bin(o, a, b) if o == op => {
            // the uniform on either side (min and max commute)
            [(a, b), (b, a)].into_iter().find_map(|(x, u)| uniform_word(f, u).map(|(binding, byte)| (x, BlockWord::F32 { binding, byte })))
        }
        _ => None,
    };
    let mut r = [BlockWord::Bits(0); 4];
    let mut key = None;
    for k in 0..2 {
        let (m, hi) = two(coord[k], BinOp::FMin)?;
        let (v, lo) = two(m, BinOp::FMax)?;
        match &f.insts[v as usize].op {
            Op::Input { input: Input::Varying { key: name, .. }, comp } if *comp as usize == k && *key.get_or_insert(name) == name => {}
            _ => return None,
        }
        (r[k], r[2 + k]) = (lo, hi);
    }
    Some(r)
}

/// Calculations with constants of a draw, by the bytes of their operands in one buffer. The steps and roundings are `smelt_cmd::draws::Made`'s, which has the same names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    /// The product of two halves, rounded to a half.
    Product([u32; 2]),
    /// 1 / a, 1 / max(1 - a, .0001) and 1 + a of a half.
    Over(u32),
    OverRest(u32),
    OneMore(u32),
    /// iOS's rounded corner, of three floats there (its kind where x and where y is the larger, its radius): how far it reaches, 1 over that, and how far its box is drawn in.
    CornerReach(u32),
    OverCornerReach(u32),
    CornerInset(u32),
}

/// One word of the per-draw constant block the command side builds at commit (smelt-cmd draws::ConstSrc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockWord {
    F32 { binding: u32, byte: u32 },
    HalfToF32 { binding: u32, byte: u32 },
    /// What a program works out of the draw's constants alone, once a draw and not once a pixel, as f32.
    Made { binding: u32, made: Made },
    /// A constant of the shader (f32 bits).
    Bits(u32),
    /// One of two constants, by a flag of the draw: the first if any bit of `mask` is set in the `bits`-bit integer there.
    Flag { binding: u32, byte: u32, bits: u8, mask: u32, set: [u32; 2] },
    /// The GPU's address of byte `byte` of a buffer, its low or its high word: for a program that loads from memory by itself, up to `len` bytes from there on. Known to whoever builds the job alone.
    Address { binding: u32, byte: u32, len: u32, high: bool },
}

/// Per-pixel program of `s.rgb * (s.a * x + y) * z, s.a` without perspective, x y z and the bias in registers 12 to 15 [learn4 pm_mad, pm_mad_bl;
/// at tile word 2 with one and two targets behind, blind, every bit: learn8]. -> words, temporaries
fn premul_program(blend: bool) -> (Vec<u32>, u32) {
    let mut w = vec![0xa000_804c, 0x3008_303e, 0xc040_0d60, 0x0e5c_4729, 0x8040_0801, 0xc400_868d, 0xc444_87bd, 0x4404_87ad, 0x8040_0809];
    w.extend(if blend {
        [0x0418_1685, 0x0040_0808, 0x8000_0c00, 0x0458_1685, 0x0040_080c, 0x8000_0d00, 0x0418_1695, 0x0040_080c, 0x8000_0c00, 0x04a2_ce13, 0x0040_0a08, 0x8000_0d00].to_vec()
    } else {
        [0x8418_1685, 0x0458_1685, 0x0040_080c, 0x8000_0500, 0x0418_1695, 0x8040_080c, 0x04a2_ce13, 0x0040_0a08, 0x8000_0500].to_vec()
    });
    w.extend([0x8001_01dc, if blend { 0xf4b3_286a } else { 0x8013_686a }, 0x8000_031c]);
    (w, 4)
}

/// `h * (flag ? s.rgb * s.a : s.rgb), s.a`, the flag a bit of an integer of the draw: iOS premultiplies so a texture that is not. The captured
/// [`premul_program`] with x = flag, y = 1 - flag, z = h.
///
/// **In f32, off by at most one:** iOS multiplies twice in half and rounds twice; with the flag set and h other than 1 about 0.5 % of all values differ by one
/// step of 255, none by more. So it is no equal program ([`in_f32`]).
pub fn premul_flag_program(f: &Func, c: &ColourState) -> Option<Result<SinglePixel, Error>> {
    let op = |v: V| &f.insts[v as usize].op;
    let sample = |v: V, comp: u8| matches!(op(v), Op::Sample { comp: k, .. } if *k == comp);
    // nonzero test of (integer & mask), either way round
    let flag = |v: V| -> Option<(u32, u32, u8, u32)> {
        let Op::Cmp(crate::ir::Cmp::INe, a, b) = *op(v) else { return None };
        let x = if const_bits(f, b) == Some(0) { a } else if const_bits(f, a) == Some(0) { b } else { return None };
        let (x, mask) = match *op(x) {
            Op::Bin(BinOp::And, a, b) => (if const_bits(f, b).is_some() { a } else { b }, const_bits(f, b).or(const_bits(f, a))?),
            _ => (x, u32::MAX),
        };
        let Op::Soft(crate::ir::Soft::LoadInt { binding, bits }, a) = op(x) else { return None };
        Some((binding.to_owned(), const_bits(f, a[0])?, *bits, mask))
    };
    let mut outs = [None; 4];
    for i in &f.insts {
        match &i.op {
            Op::Output { output: Output::Color { target: 0 }, comp, val } if *comp < 4 => outs[*comp as usize] = Some(*val),
            Op::Output { .. } | Op::StoreBuf { .. } => return None,
            Op::Soft(what, _) if !matches!(what, crate::ir::Soft::LoadInt { .. }) => return None,
            _ => {}
        }
    }
    let alpha = outs[3].filter(|&v| sample(v, 3))?;
    let mut same = None; // factor and flag, one for the three channels
    for k in 0..3u8 {
        let Op::Bin(BinOp::FMul, a, b) = *op(outs[k as usize]?) else { return None };
        let (h, sel) = if half_word(f, a).is_some() { (a, b) } else { (b, a) };
        let Op::Select(cond, t, e) = *op(sel) else { return None };
        let Op::Bin(BinOp::FMul, x, y) = *op(t) else { return None };
        if !(sample(e, k) && ((x, y) == (e, alpha) || (y, x) == (e, alpha))) || *same.get_or_insert((half_word(f, h)?, flag(cond)?)) != (half_word(f, h)?, flag(cond)?) {
            return None;
        }
    }
    let ((hb, ho), (binding, byte, bits, mask)) = same?;
    // one sample: a varying's x and y, a bias
    let Op::Sample { texture, sampler, coord, lod: None, bias: Some(bias), offset: None, .. } = *op(alpha) else { return None };
    if f.insts.iter().any(|i| matches!(i.op, Op::Sample { texture: t, sampler: s, coord: c, lod, bias: b, offset, .. } if (t, s, c, lod, b, offset) != (texture, sampler, coord, None, Some(bias), None))) {
        return None;
    }
    let var = |v: V| match op(v) {
        Op::Input { input: Input::Varying { key, flat: false, persp: false }, comp } => Some((key, *comp)),
        _ => None,
    };
    let (u, v) = (var(coord[0])?, var(coord[1])?);
    if u.0 != v.0 || (u.1, v.1) != (0, 1) {
        return None;
    }
    let bias = uniform_word(f, bias).map(|(binding, byte)| BlockWord::F32 { binding, byte }).or(const_bits(f, bias).map(BlockWord::Bits))?;
    Some((|| {
        let blend = c.check()?;
        if c.format != "BGRA8Unorm" {
            return Err(unsup(format!("premultiply by a flag on a {} target: captured on BGRA8 only", c.format)));
        }
        let (words, doutu_hi) = premul_program(blend);
        let one = 1f32.to_bits();
        let word = |set| BlockWord::Flag { binding, byte, bits, mask, set };
        Ok(SinglePixel { words, block: vec![word([one, 0]), word([0, one]), BlockWord::HalfToF32 { binding: hb, byte: ho }, bias], block_reg: PREMUL_BLOCK_REG, doutu_hi })
    })())
}

/// The register of [`premul_flag_program`]'s block.
pub const PREMUL_BLOCK_REG: u32 = 12;

/// Whether a program computes in f32 what its shader rounds more than once in half, so that a pixel may be off by one step. Such a program is not counted as
/// one we can draw.
pub fn in_f32(block: &[BlockWord]) -> bool {
    block.iter().any(|w| matches!(w, BlockWord::Flag { .. }))
}

/// (binding, byte) of a half loaded at a constant offset
fn half_word(f: &Func, v: V) -> Option<(u32, u32)> {
    match f.insts[v as usize].op {
        Op::LoadHalf { binding, offset } => Some((binding, const_bits(f, offset)?)),
        _ => None,
    }
}

/// The single-sample program in the fin layout plus its constant block: word 0 = the bias (f32), word 1 = h (half
/// widened exactly to f32 at commit). The command side DMAs the block where fin's one uniform block lands; the
/// program reads them where fin_a / fin_rgb do (bias slot 13, h register FIN_H_REG). Other shapes: refused by name.
pub fn single_sample_program(f: &Func, c: &ColourState) -> Option<Result<SinglePixel, Error>> {
    // a bias written in the shader is a word of the block too: the program reads it where it reads a uniform one
    let bias = f.insts.iter().find_map(|x| match x.op {
        Op::Sample { bias: Some(b), .. } => uniform_word(f, b)
            .map(|(binding, byte)| BlockWord::F32 { binding, byte })
            .or_else(|| const_bits(f, b).map(BlockWord::Bits)),
        _ => None,
    });
    single_sample(f).map(|r| {
        let mut s = r?;
        s.blend = c.check()?;
        let bw = bias.ok_or_else(|| unsup("single sample: bias neither a uniform word nor a constant"))?;
        let h = match s.outs[0] {
            SingleOut::MulHalf(_, hb, ho) => Some(BlockWord::HalfToF32 { binding: hb, byte: ho }),
            _ => None,
        };
        let one = s.outs[3] == SingleOut::One;
        let abgr = s.outs[3] == SingleOut::Chan(0) && s.channels == 0xf;
        // what was only captured on BGRA8 (learn4, learn5) is given out for BGRA8 only
        let id = !one && !abgr && s.outs[0] == SingleOut::Chan(0) && s.channels == 0xf;
        if c.format != "BGRA8Unorm" && (one || abgr || (s.blend && (s.clamp.is_some() || id && s.persp || s.channels == 0x1))) {
            return Err(unsup(format!("this sample program on a {} target: captured on BGRA8 only", c.format)));
        }
        if let Some(b) = s.clamp {
            let mut block = [&b[..], &[bw]].concat();
            let words = if one { clamp_one_program(&s)? } else { clamp_id_program(&s)? };
            block.extend(h.filter(|_| one));
            return Ok(SinglePixel { words, block, block_reg: CLAMP_BLOCK_REG, doutu_hi: if one || s.blend { 4 } else { 2 } });
        }
        let (words, doutu_hi) = match (s.channels, s.outs[0]) {
            _ if one => (sample_one_program(&s)?, 4),
            _ if abgr => (sample_abgr_program(&s)?, 6),
            (0x8, _) => (fin_a_program(&s)?, 4),
            (0x1, _) => (fin_rrr_program(&s)?, 4),
            (_, SingleOut::MulHalf(..)) => (fin_rgb_program(&s)?, 4),
            _ => (fin_id_program(&s)?, if s.blend { 4 } else { 2 }),
        };
        // the second block word: h widened, 1.0 when one channel goes to all outputs, or (s.rgba, not read) the bias
        // again so the block keeps fin's 2-word shape
        let w1 = h.unwrap_or(if s.channels != 0xf { BlockWord::Bits(1f32.to_bits()) } else { bw });
        Ok(SinglePixel {
            words,
            block: vec![bw, w1],
            block_reg: FIN_BLOCK_REG,
            doutu_hi,
        })
    })
}

/// A single-sample per-pixel program, its constant block and its DOUTU high word (temporary register count, as the
/// vendor set it per program: fin_a/fin_rgb/x_rrr 4, x_id/x_aaaa 2, x_bgra 6, x_vc 10 [meas]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinglePixel {
    pub words: Vec<u32>,
    pub block: Vec<BlockWord>,
    /// shared register of block word 0
    pub block_reg: u32,
    pub doutu_hi: u32,
}

/// Recognise the shape, or refuse naming the term that differs. Only colour target 0 may be written.
pub fn sample_sum(f: &Func) -> Result<SampleSum, Error> {
    use crate::ir::V;
    let mut varying: Option<String> = None;
    let mut axis = |v: V| -> Result<Axis, Error> {
        let var = |v: V, varying: &mut Option<String>| match &f.insts[v as usize].op {
            Op::Input {
                input: Input::Varying { key, .. },
                comp,
            } => {
                if varying.get_or_insert_with(|| key.clone()) != key {
                    return None;
                }
                Some(*comp as u8)
            }
            _ => None,
        };
        if let Some(c) = var(v, &mut varying) {
            return Ok(Axis::Varying { comp: c });
        }
        let off = |o: V| -> Option<Off> {
            if let Some(b) = const_bits(f, o) {
                return Some(Off::Lit(b));
            }
            match f.insts[o as usize].op {
                Op::Bin(BinOp::FMul, x, y) => {
                    if let (Some((binding, byte)), Some(k)) = (uniform_word(f, x), const_bits(f, y))
                    {
                        return Some(Off::Scaled {
                            binding,
                            byte,
                            k,
                            uniform_first: true,
                        });
                    }
                    let ((binding, byte), k) = (uniform_word(f, y)?, const_bits(f, x)?);
                    Some(Off::Scaled {
                        binding,
                        byte,
                        k,
                        uniform_first: false,
                    })
                }
                _ => None,
            }
        };
        if let Op::Bin(BinOp::FAdd, x, y) = f.insts[v as usize].op {
            if let (Some(o), Some(c)) = (off(x), var(y, &mut varying)) {
                return Ok(Axis::Add {
                    comp: c,
                    off: o,
                    off_first: true,
                });
            }
            if let (Some(c), Some(o)) = (var(x, &mut varying), off(y)) {
                return Ok(Axis::Add {
                    comp: c,
                    off: o,
                    off_first: false,
                });
            }
        }
        Err(unsup(
            "summed sample coordinate that is not varying (+ uniform x literal or literal)",
        ))
    };
    let mut samples: Vec<([V; 2], SumSample)> = vec![];
    let mut texture = None;
    let mut lod = None;
    let mut which = std::collections::BTreeMap::<V, (usize, u8)>::new();
    for (i, inst) in f.insts.iter().enumerate() {
        if let Op::Sample {
            texture: t,
            coord,
            lod: l,
            bias,
            offset,
            comp,
            ..
        } = &inst.op
        {
            if *texture.get_or_insert(*t) != *t {
                return Err(unsup("sample sum over two textures: not captured"));
            }
            if offset.is_some() || bias.is_some() {
                return Err(unsup(
                    "sample sum with a texel offset or bias: not captured",
                ));
            }
            let l = match l {
                Some(v) => Some(
                    uniform_word(f, *v)
                        .ok_or_else(|| unsup("sample LOD that is not a uniform word"))?,
                ),
                None => None,
            };
            if *lod.get_or_insert(l) != l {
                return Err(unsup("sample sum with two LODs"));
            }
            let k = match samples.iter().position(|x| x.0 == *coord) {
                Some(k) => k,
                None => {
                    let s = SumSample {
                        axes: [axis(coord[0])?, axis(coord[1])?],
                    };
                    samples.push((*coord, s));
                    samples.len() - 1
                }
            };
            which.insert(i as V, (k, *comp));
        }
    }
    fn tree(
        f: &Func,
        v: V,
        comp: u8,
        which: &std::collections::BTreeMap<V, (usize, u8)>,
    ) -> Result<SumExpr, Error> {
        if let Some(&(k, c)) = which.get(&v) {
            return if c == comp {
                Ok(SumExpr::Sample(k))
            } else {
                Err(unsup("sample sum mixing components"))
            };
        }
        match f.insts[v as usize].op {
            Op::Const(_) => const_bits(f, v)
                .map(SumExpr::Lit)
                .ok_or_else(|| unsup("sample sum with a vector literal")),
            Op::Bin(BinOp::FAdd, a, b) => Ok(SumExpr::Add(
                Box::new(tree(f, a, comp, which)?),
                Box::new(tree(f, b, comp, which)?),
            )),
            Op::Bin(BinOp::FMul, a, b) => {
                let (x, y) = (tree(f, a, comp, which)?, tree(f, b, comp, which)?);
                if !matches!(x, SumExpr::Lit(_)) && !matches!(y, SumExpr::Lit(_)) {
                    return Err(unsup("sample sum term that is not literal x samples"));
                }
                Ok(SumExpr::Mul(Box::new(x), Box::new(y)))
            }
            _ => Err(unsup(
                "sample sum term that is not add, literal multiply or sample",
            )),
        }
    }
    let mut expr: [Option<SumExpr>; 4] = Default::default();
    for inst in &f.insts {
        if let Op::Output { output, comp, val } = &inst.op {
            if *output != (Output::Color { target: 0 }) {
                return Err(unsup(format!(
                    "sample sum writing {output:?}: only colour 0 captured"
                )));
            }
            expr[*comp as usize & 3] = Some(tree(f, *val, *comp, &which)?);
        }
    }
    let e0 = expr[0]
        .clone()
        .ok_or_else(|| unsup("sample sum without colour component 0"))?;
    if expr.iter().any(|e| e.as_ref() != Some(&e0)) {
        return Err(unsup(
            "sample sum with a different expression or weight per component",
        ));
    }
    Ok(SampleSum {
        texture: texture.unwrap_or(0),
        varying: varying.unwrap_or_default(),
        lod: lod.flatten(),
        samples: samples.into_iter().map(|x| x.1).collect(),
        expr: e0,
    })
}

/// As [`select_fragment_prog`]; a program that needs literal words is refused here (callers that DMA them use
/// `select_fragment_prog`).
/// [`select_fragment`] for a colour target 0 in state `c`. The per-draw program has no blended capture of a program we emit:
/// only an 8-bit target with blending off and all channels written is accepted.
pub fn select_fragment_for(f: &Func, t: FragTarget, c: &ColourState) -> Result<Vec<MachineOp>, Error> {
    if c.check()? {
        return Err(no_blended_capture("a per-draw program"));
    }
    if c.tile_word != 0 {
        return Err(unsup(format!("a per-draw program with the colour at tile word {} not captured", c.tile_word)));
    }
    select_fragment(f, t)
}

/// The per-draw program for blending off; [`select_fragment_for`] takes the state of the target.
pub fn select_fragment(f: &Func, t: FragTarget) -> Result<Vec<MachineOp>, Error> {
    let p = select_fragment_prog(f, t)?;
    if !p.literals.is_empty() {
        return Err(unsup(
            "literal words for the shared registers: use select_fragment_prog and DMA them",
        ));
    }
    Ok(p.ops)
}

/// The old per-draw fragment selection (uniform colour programs).
pub fn select_fragment_old(f: &Func, t: FragTarget) -> Result<Vec<MachineOp>, Error> {
    crate::passes::soft(f)?;
    if f.stage != Stage::Fragment || !f.is_scalar() {
        return Err(Error::Invalid(
            "select_fragment needs an optimised scalar fragment function".into(),
        ));
    }
    let mut out = [None; 4];
    for inst in &f.insts {
        match &inst.op {
            Op::Output {
                output: Output::Color { target: 0 },
                comp,
                val,
            } if *comp < 4 => out[*comp as usize] = Some(*val),
            Op::Output { output, .. } => return Err(unsup(format!("output {output:?}"))),
            Op::StoreBuf { .. } => return Err(unsup("buffer store in a fragment shader")),
            Op::Input {
                input: Input::Varying { .. },
                ..
            } => return Err(unsup(crate::varying::REFUSAL)),
            Op::Input { input, .. } => return Err(unsup(format!("input {input:?}"))),
            _ => {}
        }
    }
    let mut cx = Fx {
        f,
        t,
        binding: None,
    };
    let mut chans = vec![];
    for (ch, v) in out.iter().enumerate() {
        let v = v.ok_or_else(|| {
            unsup(format!(
                "colour channel {ch} not written: G4 for fewer channels is not decoded"
            ))
        })?;
        chans.push(cx.channel(ch as u8, v)?);
    }
    // a channel computed exactly like an earlier one reads that channel's f16 half (b01; b22 does it after an fma chain)
    let shared = share_halves(&chans);
    let chans = shared.unwrap_or(chans);
    let mut ops: Vec<MachineOp> = chans.into_iter().flatten().collect();
    ops.push(MachineOp::FragPack);
    ops.push(MachineOp::FragEnd);
    let p = crate::backend::Pvr;
    let n: usize = ops
        .iter()
        .map(|m| p.encode_tagged(m).map(|t| t.0.len() / 4))
        .sum::<Result<_, _>>()?;
    if n > t.max_words {
        return Err(unsup(format!(
            "program of {n} words does not fit the {}-word slot",
            t.max_words
        )));
    }
    Ok(ops)
}

/// Channels whose groups equal an earlier channel's (up to the byte written) become a move from that channel's f16
/// half; the writer's last group gets bit 75. None if nothing is shared, or if a group writing the f32 temporary would
/// follow the first bit-75 group (whether the halves and the f32 temporary are one register is not known).
fn share_halves(chans: &[Vec<MachineOp>]) -> Option<Vec<Vec<MachineOp>>> {
    let norm = |c: &[MachineOp]| -> Option<Vec<MachineOp>> {
        let mut v = c.to_vec();
        match v.last_mut()? {
            MachineOp::FAlu {
                dst: dst @ FDst::Byte(_),
                ..
            } => *dst = FDst::Byte(0),
            _ => return None,
        }
        Some(v)
    };
    let mut out = chans.to_vec();
    let mut writer: [Option<usize>; 2] = [None; 2];
    let mut any = false;
    for j in 1..chans.len() {
        let Some(kj) = norm(&chans[j]) else { continue };
        // the first equal channel is never itself a reader
        let Some(i) = (0..j).find(|&i| norm(&chans[i]).as_ref() == Some(&kj)) else {
            continue;
        };
        let half = i & 1;
        if writer[half].is_some_and(|w| w != i) {
            continue; // that half already holds another value
        }
        writer[half] = Some(i);
        if let Some(MachineOp::FAlu { dst, .. }) = out[i].last_mut() {
            *dst = FDst::ByteKeep(i as u8);
        }
        out[j] = vec![MachineOp::FMovT {
            channel: j as u8,
            from: TRead::Half { high: half == 1 },
            abs: false,
        }];
        any = true;
    }
    let flat: Vec<&MachineOp> = out.iter().flatten().collect();
    let first = flat.iter().position(|m| {
        matches!(
            m,
            MachineOp::FAlu {
                dst: FDst::ByteKeep(_),
                ..
            }
        )
    })?;
    if !any
        || flat[first + 1..].iter().any(|m| {
            matches!(
                m,
                MachineOp::FAlu {
                    dst: FDst::Temp,
                    ..
                } | MachineOp::FMovT {
                    from: TRead::Temp,
                    ..
                }
            )
        })
    {
        return None;
    }
    Some(out)
}

/// Value models for a temporary (ISA-FRAG-NOTES 3.1 leaves per-op vs final-only f16 rounding open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempModel {
    /// The f32 temporary keeps f32; every ALU-written byte (and a move from the f32 temporary) gets one f16 rounding.
    F32,
    /// Every ALU result, the f32 temporary included, is rounded to f16.
    PerOpF16,
}

/// The pixel a per-draw fragment program writes, simulated on its machine operations (independent of the IR).
/// `sh[k]` = shared register k. None for NaN or an operation outside this program shape.
pub fn simulate(ops: &[MachineOp], sh: &[f32; 8], model: TempModel) -> Option<u32> {
    if ops.iter().any(|m| matches!(m, MachineOp::Word { .. })) {
        // the general back end's words: its simulator (one f32 temporary model; the general path never uses halves)
        return simulate_words(ops, sh).ok();
    }
    let (mut t, mut half, mut px) = (0f32, [0f32; 2], 0u32);
    for m in ops {
        let val = |s: FSrc| match s {
            FSrc::Sh(r) => sh[r as usize],
            FSrc::K(k) => f32::from_bits(k),
            FSrc::T => t,
        };
        match *m {
            MachineOp::Fcvt {
                channel,
                src: Reg::Sh(r),
            } => px |= (unorm8_move(*sh.get(r as usize)?)? as u32) << (8 * channel),
            MachineOp::FAlu {
                op,
                dst,
                a,
                b,
                c,
                neg_a,
                neg_c,
            } => {
                let a = if neg_a {
                    -sh[a as usize]
                } else {
                    sh[a as usize]
                };
                let c = c.map(|c| if neg_c { -val(c) } else { val(c) });
                let r = match op {
                    FOp::Mul => a * val(b?),
                    FOp::Add => a + c?,
                    FOp::Min => a.min(c?),
                    FOp::Max => a.max(c?),
                    FOp::Fma => a.mul_add(val(b?), c?),
                };
                match dst {
                    FDst::Temp => {
                        t = if model == TempModel::PerOpF16 {
                            f16_round(r) as f32
                        } else {
                            r
                        }
                    }
                    FDst::Byte(ch) | FDst::ByteKeep(ch) => {
                        px |= (unorm8_alu(r)? as u32) << (8 * ch);
                        if let FDst::ByteKeep(_) = dst {
                            half[(ch & 1) as usize] = f16_round(r) as f32;
                        }
                    }
                }
            }
            MachineOp::FMovT { channel, from, abs } => {
                let x = match from {
                    TRead::Temp => t,
                    TRead::Half { high } => half[high as usize],
                };
                let x = if abs { x.abs() } else { x };
                px |= (unorm8_alu(x)? as u32) << (8 * channel);
            }
            MachineOp::FragPack | MachineOp::FragEnd => {}
            _ => return None,
        }
    }
    Some(px)
}

/// The f32 bits of the four pixel channels a general back-end program computes, before the unorm8 conversion.
pub fn simulate_words_f32(ops: &[MachineOp], sh: &[f32; 8]) -> Result<[u32; 4], String> {
    let words = ops
        .iter()
        .map(|m| match m {
            MachineOp::Word { w, .. } => Ok(*w),
            o => Err(format!(
                "{o:?} mixed with general back-end words: not simulated"
            )),
        })
        .collect::<Result<Vec<u32>, String>>()?;
    let mut st = crate::backend::general::sim::State {
        sh: sh.iter().map(|x| x.to_bits()).collect(),
        temp: vec![0; 8],
        ..Default::default()
    };
    crate::backend::general::sim::run(
        crate::backend::general::catalogue::Stage::Fragment,
        &words,
        &mut st,
    )?;
    let mut out = [0u32; 4];
    for (ch, b) in st.bytes.iter().enumerate() {
        out[ch] = b.ok_or_else(|| format!("pixel byte {ch} not written"))?;
    }
    Ok(out)
}

/// The pixel of a general back-end fragment program (all `MachineOp::Word`), or the named reason it cannot be
/// predicted.
pub fn simulate_words(ops: &[MachineOp], sh: &[f32; 8]) -> Result<u32, String> {
    let bytes = simulate_words_f32(ops, sh)?;
    let mut px = 0u32;
    for (ch, b) in bytes.iter().enumerate() {
        let u = unorm8_alu(f32::from_bits(*b))
            .ok_or_else(|| format!("pixel byte {ch}: unorm8 of {b:08x} not measured"))?;
        px |= (u as u32) << (8 * ch);
    }
    Ok(px)
}

// ---------------------------------------------------------------- integer kernel in the batch 3 shell

/// The shell's in-place multiplier of R(k+1).
pub fn shell_mul(k: u32) -> u32 {
    0x1001 + 34 * k
}

/// t = R2 - R3, the first group of every shell program (and the spacer of the a*b+c chain).
pub const SHELL_T0: MachineOp = MachineOp::IAlu {
    op: IOp::Sub,
    dst: Reg::T,
    a: Reg::R(2),
    b: Reg::R(3),
    wait: false,
};

struct Kx<'a> {
    f: &'a Func,
}

impl Kx<'_> {
    fn op(&self, v: V) -> &Op {
        &self.f.insts[v as usize].op
    }
    /// offset = s * tid + c, or None.
    fn affine(&self, v: V) -> Option<(u32, u32)> {
        Some(match self.op(v) {
            Op::Const(c) => (0, c[0]?),
            Op::Input {
                input: Input::Builtin(b),
                comp: 0,
            } if b == "thread_position_in_grid" => (1, 0),
            Op::Bin(BinOp::Add, a, b) => {
                let (a, b) = (self.affine(*a)?, self.affine(*b)?);
                (a.0.wrapping_add(b.0), a.1.wrapping_add(b.1))
            }
            Op::Bin(BinOp::Mul, a, b) => match (self.affine(*a)?, self.affine(*b)?) {
                ((0, k), (s, c)) | ((s, c), (0, k)) => (s.wrapping_mul(k), c.wrapping_mul(k)),
                _ => return None,
            },
            Op::Bin(BinOp::Shl, a, b) => match (self.affine(*a)?, self.affine(*b)?) {
                ((s, c), (0, k)) if k < 32 => (s << k, c << k),
                _ => return None,
            },
            _ => return None,
        })
    }
    /// A loaded word v[tid + 32k] -> R(k+1).
    fn reg(&self, v: V) -> Result<u8, Error> {
        match self.op(v) {
            Op::LoadBuf { binding: 0, offset } => match self.affine(*offset) {
                Some((4, c)) if c % 128 == 0 && c / 128 < 8 => Ok((c / 128 + 1) as u8),
                o => Err(unsup(format!(
                    "load at {o:?}: the shell loads only v[tid + 32k], k < 8"
                ))),
            },
            other => Err(unsup(format!(
                "kernel operand {other:?}: only loaded words (no temporaries yet)"
            ))),
        }
    }
}

fn sorted(a: u8, b: u8) -> (Reg, Reg) {
    (Reg::R(a.min(b)), Reg::R(a.max(b)))
}

/// Our groups for the batch 3 shell (T0 first), for an optimised scalar kernel of the form above.
pub fn select_shell_kernel(f: &Func) -> Result<Vec<MachineOp>, Error> {
    crate::passes::soft(f)?;
    if f.stage != Stage::Kernel || !f.is_scalar() {
        return Err(Error::Invalid(
            "select_shell_kernel needs an optimised scalar kernel".into(),
        ));
    }
    let k = Kx { f };
    let (mut t_ok, mut res) = (false, None);
    for inst in &f.insts {
        let Op::StoreBuf {
            binding,
            offset,
            val,
        } = &inst.op
        else {
            continue;
        };
        if *binding != 0 {
            return Err(unsup("store to a buffer other than 0 (the shell has one)"));
        }
        match k.affine(*offset) {
            Some((4, 1024)) => {
                // t must be R2 - R3, as the shell programs that ran
                let Op::Bin(BinOp::Sub, x, y) = k.op(*val) else {
                    return Err(unsup("v[256 + tid] must be v[tid+32] - v[tid+64] (t)"));
                };
                if (k.reg(*x)?, k.reg(*y)?) != (2, 3) {
                    return Err(unsup("v[256 + tid] must be v[tid+32] - v[tid+64] (t)"));
                }
                t_ok = true;
            }
            Some((4, c)) if (1024 + 128 * 5..=1024 + 128 * 8).contains(&c) && c % 128 == 0 => {
                if res.is_some() {
                    return Err(unsup("more than one result store"));
                }
                let d = ((c - 1024) / 128) as u8;
                // the shell's multiply by 0x1001 + 34(d-1)
                let Op::Bin(BinOp::Mul, e, m) = k.op(*val) else {
                    return Err(unsup("result store without the shell multiply"));
                };
                let (e, m) = match (k.op(*e), k.op(*m)) {
                    (_, Op::Const(c)) => (*e, c[0]),
                    (Op::Const(c), _) => (*m, c[0]),
                    _ => return Err(unsup("result store without the shell multiply")),
                };
                if m != Some(shell_mul(d as u32 - 1)) {
                    return Err(unsup(format!(
                        "result multiplier {m:?} is not the shell's {:#x}",
                        shell_mul(d as u32 - 1)
                    )));
                }
                res = Some((d, e));
            }
            o => {
                return Err(unsup(format!(
                    "store at {o:?}: the shell stores t and R1..R8 only; results go to R5-R8"
                )))
            }
        }
    }
    if !t_ok {
        return Err(unsup("no t store: every shell program writes t = R2 - R3"));
    }
    let (d, e) = res.ok_or_else(|| unsup("no result store"))?;
    let dst = Reg::R(d);
    let mut ops = vec![SHELL_T0];
    match k.op(e).clone() {
        Op::Bin(BinOp::Add, x, y) => {
            // a*b + c: mul, spacer, add, all with bit 45 (ALUOWN p04, ran)
            let mulside = |v: V| matches!(k.op(v), Op::Bin(BinOp::Mul, ..));
            let (m, z) = if mulside(x) {
                (Some(x), y)
            } else if mulside(y) {
                (Some(y), x)
            } else {
                (None, y)
            };
            if let Some(m) = m {
                let Op::Bin(BinOp::Mul, p, q) = k.op(m).clone() else {
                    unreachable!()
                };
                let (p, q, z) = (k.reg(p)?, k.reg(q)?, k.reg(z)?);
                if z == d {
                    return Err(unsup(
                        "a*b + c with c in the destination register (overwritten by the multiply)",
                    ));
                }
                let (a, b) = sorted(p, q);
                let (a2, b2) = sorted(d, z);
                ops.push(MachineOp::IAlu {
                    op: IOp::Mul,
                    dst,
                    a,
                    b,
                    wait: true,
                });
                ops.push(MachineOp::IAlu {
                    op: IOp::Sub,
                    dst: Reg::T,
                    a: Reg::R(2),
                    b: Reg::R(3),
                    wait: true,
                });
                ops.push(MachineOp::IAlu {
                    op: IOp::Add,
                    dst,
                    a: a2,
                    b: b2,
                    wait: true,
                });
            } else {
                let (a, b) = sorted(k.reg(x)?, k.reg(y)?);
                ops.push(MachineOp::IAlu {
                    op: IOp::Add,
                    dst,
                    a,
                    b,
                    wait: true,
                });
            }
        }
        Op::Bin(BinOp::Sub, x, y) => {
            let (x, y) = (k.reg(x)?, k.reg(y)?);
            let op = if x <= y { IOp::Sub } else { IOp::RSub };
            let (a, b) = sorted(x, y);
            ops.push(MachineOp::IAlu {
                op,
                dst,
                a,
                b,
                wait: false,
            });
        }
        Op::Bin(BinOp::Mul, x, y) => {
            let (a, b) = sorted(k.reg(x)?, k.reg(y)?);
            ops.push(MachineOp::IAlu {
                op: IOp::Mul,
                dst,
                a,
                b,
                wait: false,
            });
        }
        other => {
            return Err(unsup(format!(
                "kernel expression {other:?}: only add, sub, mul and a*b+c of loaded words"
            )))
        }
    }
    Ok(ops)
}

// ---------------------------------------------------------------- single sample x uniform: the fin_rgb program

/// Field bits of the fragment ALU groups (a0ad2b3c573c5d2e5, fin/fin2): A = first source (shared register),
/// B = second source, C = move source, D = destination (D0 = channels 0/1, D1 = 2/3 as f16 halves).
pub const FA: [usize; 7] = [6, 12, 20, 19, 29, 28, 46];
pub const FB: [usize; 5] = [22, 32, 38, 40, 50];
pub const FC: [usize; 6] = [14, 21, 25, 27, 37, 39];
pub const FD: [usize; 3] = [4, 16, 24];
/// Varying-iteration start with a varying coordinate and no perspective [meas learn3: 27 programs].
pub const SAMPLE_START: u32 = 0xa000_804c;

/// The start word of the single-sample programs: with perspective bits 16 and 20 are set as well (rule I1), and nothing
/// else in the program changes [meas: 4 pairs of whole captured programs, test `sample_start_pairs`]. The iterator state
/// (varying::describe) must match: only a perspective varying has the W issue the set bits read.
pub fn sample_start(persp: bool) -> u32 {
    SAMPLE_START | if persp { 1 << 16 | 1 << 20 } else { 0 }
}
/// The move of a sample channel into an output half: constant bits with C = D = 0 [seen fin_rgb, fin_a, f2_amv
/// identically; meaning UNKNOWN].
pub const MOVE_GROUP: [u32; 3] = [0x0482_8e03, 0x0040_0a08, 0x8000_0500];
/// h's shared register in the fin layout (bias + h in one block) [meas fin_rgb; weight-register rule, blur C].
pub const FIN_H_REG: u32 = 8;
/// Shared register of word 0 of the constant block in that layout (the bias) [meas fin_rgb, fin_a].
pub const FIN_BLOCK_REG: u32 = 7;

/// The per-pixel program of the fin_rgb shape (out = h * s.rgb, s.a; f32 h in the bias's block, one PDS DMA): start,
/// sample group (sample::encode), the 3 multiply groups (varying::MUL_GROUP forms, A = h, B = channel), the alpha
/// move, then `800101dc`, the write word of form 8002006a and the end. Everything else is refused by name.
pub fn fin_rgb_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    let h = match s.outs[0] {
        SingleOut::MulHalf(_, b, o) => (b, o),
        _ => return Err(unsup("fin_rgb program: not the h*s.rgb, s.a shape")),
    };
    let m = |c| SingleOut::MulHalf(c, h.0, h.1);
    if s.channels != 0xf || s.outs != [m(0), m(1), m(2), SingleOut::Chan(3)] {
        return Err(unsup("fin_rgb program: not the h*s.rgb, s.a shape"));
    }
    blended_np(s, "h*s.rgb, s.a")?;
    let sg = crate::sample::encode(&s.form).map_err(unsup)?;
    let mut w = vec![sample_start(s.persp)];
    w.extend(sg.words);
    for c in 0..3u32 {
        let mut g = crate::varying::MUL_GROUP[c as usize].to_vec();
        // MUL_GROUP 2 already carries D bit 4 (D1); clear it so D is set by field
        g[0] &= !(1 << FD[0]);
        crate::varying::put(&mut g, &FA, FIN_H_REG, "A (h register)")?;
        crate::varying::put(&mut g, &FB, c, "B (sample channel)")?;
        crate::varying::put(&mut g, &FD, c / 2, "D (output half)")?;
        w.extend(if s.blend { saturate(&g) } else { g });
    }
    let mut g = MOVE_GROUP.to_vec();
    crate::varying::put(&mut g, &FC, 3, "C (sample channel)")?;
    crate::varying::put(&mut g, &FD, 1, "D (output half)")?;
    w.extend(if s.blend { saturate(&g) } else { g });
    w.extend(alu_tail(s.blend)?);
    Ok(w)
}

/// The tail of an ALU colour in output registers 0 and 1: `800101dc`, the write word, end. Blended: the very word of the captured
/// programs (f4b3286a); that its open bits do not matter was only shown for unblended writes.
fn alu_tail(blend: bool) -> Result<[u32; 3], Error> {
    Ok([0x8001_01dc, if blend { 0xf4b3_286a } else { write_word_allowed(0x8012_6c6a)? }, 0x8000_031c])
}

/// The blended fin_rgb and fin_a programs are proven without perspective only: whole captures bl0raf and bl0aaf (learn4), the
/// same again, predicted, with three targets and on RGBA8 (learn5).
fn blended_np(s: &SingleSample, what: &str) -> Result<(), Error> {
    if s.blend && s.persp {
        return Err(no_blended_capture(&format!("{what} with perspective")));
    }
    Ok(())
}

/// fin_a writer forms (a0ad2b3c573c5d2e5: fitted fin_a, held out ios_a, 4/4 with fields masked). Constant bits with the
/// fields clear; meaning of the constant bits UNKNOWN.
/// - the product h * s.a: 3-word multiply, B = sample channel, D = output half; its multiplier register is not in A for
///   every layout (ios_a), so only the fin layout's value is emitted (FIN_H_REG through A, as captured);
pub const FIN_A_MUL: [u32; 3] = [0x0404_07a5, 0x0040_0808, 0x8000_0c00];
/// - the 3-word copy of the product into D0 (no field set in the capture);
pub const FIN_A_COPY0: [u32; 3] = [0x0000_ae0b, 0x0040_8818, 0x8002_4500];
/// - the 1-word copy into D1 (D field = 1).
pub const FIN_A_COPY1: u32 = 0x8002_8e03;

/// The per-pixel program of the fin_a shape (out = h * s.a in rgb, s.a in alpha; f32 h in the bias's block, the fin
/// layout only): start, sample group, product, two copies, alpha move, `800101dc`, write (form 8002006a), end.
pub fn fin_a_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    // h * s.a, or s.a itself (h = 1.0 in the block)
    let m = s.outs[0];
    if !matches!(m, SingleOut::MulHalf(3, ..) | SingleOut::Chan(3)) || s.channels != 0x8 || s.outs != [m, m, m, SingleOut::Chan(3)] {
        return Err(unsup("fin_a program: not the h*s.a x3, s.a shape"));
    }
    blended_np(s, "h*s.a x3, s.a")?;
    let sg = crate::sample::encode(&s.form).map_err(unsup)?;
    let mut w = vec![sample_start(s.persp)];
    w.extend(sg.words);
    let mut g = FIN_A_MUL.to_vec();
    crate::varying::put(&mut g, &FA, FIN_H_REG, "A (h register, fin layout only)")?;
    crate::varying::put(&mut g, &FB, 3, "B (sample channel)")?;
    w.extend(g);
    w.extend(FIN_A_COPY0);
    let mut g = vec![FIN_A_COPY1];
    crate::varying::put(&mut g, &FD, 1, "D (output half)")?;
    w.extend(g);
    // blended: the product is saturated already, only the moved alpha changes
    let mut g = MOVE_GROUP.to_vec();
    crate::varying::put(&mut g, &FC, 3, "C (sample channel)")?;
    crate::varying::put(&mut g, &FD, 1, "D (output half)")?;
    w.extend(if s.blend { saturate(&g) } else { g });
    w.extend(alu_tail(s.blend)?);
    Ok(w)
}

/// Sample group of an r-only read (bias slot 13, consumer 0x20): the result lands in register 2 (x_rrr's B = C = 2)
/// [meas captex2 x_rrr only; word 0 bits 13/22/29 differ from the full-rgba 3008303e, meaning UNKNOWN].
pub const R_ONLY_SAMPLE: [u32; 2] = [0x1048_103e, 0xc040_0d20];
/// Register of the r-only sample result [meas x_rrr: mul B = 2, move C = 2].
pub const R_ONLY_REG: u32 = 2;

/// The per-pixel program of the x_rrr shape (out = h * s.r x3, s.r): fin_a's program with the r-only sample group and
/// B = C = 2 (the register the r-only group writes). Fields: A = FIN_H_REG, B/C = source register, D = output half.
pub fn fin_rrr_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    let m = s.outs[0];
    if !matches!(m, SingleOut::MulHalf(0, ..) | SingleOut::Chan(0)) || s.channels != 0x1 || s.outs != [m, m, m, SingleOut::Chan(0)] || s.form.use_ != crate::sample::Use::MulUniform
    {
        return Err(unsup("x_rrr program: not the h*s.r x3, s.r shape"));
    }
    if s.form.lod != (crate::sample::Lod::Bias { slot: 13 }) {
        return Err(unsup("x_rrr program: bias slot other than 13 not captured"));
    }
    let mut w = vec![sample_start(s.persp)];
    w.extend(R_ONLY_SAMPLE);
    let mut g = FIN_A_MUL.to_vec();
    crate::varying::put(&mut g, &FA, FIN_H_REG, "A (h register, fin layout only)")?;
    crate::varying::put(&mut g, &FB, R_ONLY_REG, "B (sample register)")?;
    w.extend(g);
    w.extend(FIN_A_COPY0);
    let mut g = vec![FIN_A_COPY1];
    crate::varying::put(&mut g, &FD, 1, "D (output half)")?;
    w.extend(g);
    let mut g = MOVE_GROUP.to_vec();
    crate::varying::put(&mut g, &FC, R_ONLY_REG, "C (sample register)")?;
    crate::varying::put(&mut g, &FD, 1, "D (output half)")?;
    // blended: as fin_a, only the moved alpha changes [learn6 yrrf_bl, yrrf_sm_bl, predicted]
    w.extend(if s.blend { saturate(&g) } else { g });
    w.extend(alu_tail(s.blend)?);
    Ok(w)
}

/// The per-pixel program of the x_id shape (out = s.rgba, bias slot 13): start, sample group (sample::encode, consumer
/// 0x08), then the iterator-colour tail of varying::MOVE_TAIL (`800101dc 0000029c 80040000 8012686a` end) [meas
/// captex2 x_id, word for word].
pub fn fin_id_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    let c = SingleOut::Chan;
    if s.channels != 0xf || s.outs != [c(0), c(1), c(2), c(3)] || s.form.use_ != crate::sample::Use::Output {
        return Err(unsup("x_id program: not the s.rgba shape"));
    }
    let mut w = vec![sample_start(s.persp)];
    if s.blend {
        // bias register 7 (bits 10, 8, 11), result to ALU and output: consumer 0x28
        w.extend([0x3008_303e, 0xc040_0d28]);
        w.extend(SAT_MOVES.concat());
        w.extend([0x8001_01dc, 0xf4b3_a86a, 0x8000_031c]);
        return Ok(w);
    }
    let sg = crate::sample::encode(&s.form).map_err(unsup)?;
    w.extend(sg.words);
    w.extend(&crate::varying::MOVE_TAIL[1..]);
    Ok(w)
}

/// Shared register of the clamped programs' block: lo.x, lo.y, hi.x, hi.y in 11-14, the bias in 15 [meas learn4 cl_id].
pub const CLAMP_BLOCK_REG: u32 = 11;
/// The two groups per axis, max(uv.k, lo.k) then min(that, hi.k), with A = 0 [meas cl_id, cl_16, cl_id_sm; cl_yx has the same
/// words with other A registers]. Everything but A: constant bits.
pub const CLAMP_GROUPS: [[u32; 2]; 4] = [
    [0x0406_272b, 0x8061_1808],
    [0x0402_260b, 0x8060_1818],
    [0x0406_672b, 0x8061_1808],
    [0x0482_261b, 0x8060_1818],
];

/// The per-pixel program of `texture(t, clamp(uv, lo, hi), bias)` straight to the output: start word, clamp, sample, the
/// iterator-colour tail with the write word of this output register [meas learn4: cl_id and cl_16 (no perspective) and
/// cl_id_sm (perspective), whole programs; the word 805260ea ends five different vendor programs].
///
/// Blended: the four saturating moves of [`SAT_MOVES`] [cl_id_bl (learn4), predicted with perspective and three targets in learn5].
pub fn clamp_id_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    let c = SingleOut::Chan;
    if s.clamp.is_none() || s.channels != 0xf || s.outs != [c(0), c(1), c(2), c(3)] {
        return Err(unsup("clamped program: not the s.rgba shape"));
    }
    let mut w = clamp_start(s)?;
    if s.blend {
        w.extend([0x2008_b03e, 0xc040_8d48]);
        w.extend(SAT_MOVES.concat());
        w.extend([0x8001_01dc, 0xf4f3_a0ea, 0x8000_031c]);
        return Ok(w);
    }
    // the group of s.rgba with a computed coordinate and the bias in register 15 (bits 10, 8, 11 and 6)
    w.extend([0x2008_b03e, 0xc040_0d48]);
    w.extend([0x8001_01dc, 0x0000_029c, 0x8010_0000, 0x8052_60ea, 0x8000_031c]);
    Ok(w)
}

/// Start word and the two groups per axis of a clamped coordinate
fn clamp_start(s: &SingleSample) -> Result<Vec<u32>, Error> {
    let mut w = vec![0xa000_124c | if s.persp { 1 << 16 | 1 << 20 } else { 0 }];
    for (g, a) in CLAMP_GROUPS.iter().zip([0, 2, 1, 3]) {
        let mut g = g.to_vec();
        crate::varying::put(&mut g, &FA[..4], CLAMP_BLOCK_REG + a, "A (bound)")?;
        w.extend(g);
    }
    Ok(w)
}

/// Blended s.rgba: the four sample channels moved to the output with saturate, instead of the direct tail [meas bl_id, cl_id_bl
/// and their predicted learn5 repeats; identical in all of them].
pub const SAT_MOVES: [[u32; 3]; 4] = [
    [0x0003_8e03, 0x0040_0808, 0x8000_0c00],
    [0x0003_8e03, 0x0040_0808, 0x8000_8d00],
    [0x0003_ce13, 0x0040_0808, 0x8000_0c00],
    [0x0083_ce13, 0x0040_0a08, 0x8000_8d00],
];

/// Multiplies of h * s.rgb with the alpha set to 1.0 between them, A (h's register) = 0: s.r, s.g, the constant, s.b
/// [meas a1_f and cl_f1; again, predicted, with perspective and three targets].
const ONE_GROUPS: [&[u32]; 4] = [
    &[0x8400_0685],
    &[0x0440_0685, 0x0040_0808, 0x8000_0500],
    &[0x0a02_8e17, 0x0040_0808, 0x8000_8500],
    &[0x0480_0695, 0x8040_0a09],
];

fn one_groups(h_reg: u32) -> Result<Vec<u32>, Error> {
    let mut w = vec![];
    for (k, g) in ONE_GROUPS.iter().enumerate() {
        let mut g = g.to_vec();
        if k != 2 {
            crate::varying::put(&mut g, &FA[..5], h_reg, "A (h register)")?;
        }
        w.extend(g);
    }
    Ok(w)
}

fn not_blended(s: &SingleSample, what: &str) -> Result<(), Error> {
    if s.blend { Err(no_blended_capture(what)) } else { Ok(()) }
}

/// out = h * s.rgb, 1.0
pub fn sample_one_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    not_blended(s, "h*s.rgb, 1.0")?;
    // three channels read: word 0 bit 13 clear; bias register 7
    let mut w = vec![sample_start(s.persp), 0x3008_103e, 0xc040_0d20];
    w.extend(one_groups(FIN_H_REG)?);
    w.extend([0x8001_01dc, 0x8013_686a, 0x8000_031c]);
    Ok(w)
}

/// The same with a clamped coordinate: bounds in 11-14, bias in 15, h in 16, as captured (cl_f1)
pub fn clamp_one_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    not_blended(s, "clamped h*s.rgb, 1.0")?;
    let mut w = clamp_start(s)?;
    w.extend([0x2008_903e, 0xc040_8d40]);
    w.extend(one_groups(CLAMP_BLOCK_REG + 5)?);
    w.extend([0x8001_01dc, 0x8053_60ea, 0x8000_031c]);
    Ok(w)
}

/// out = h * s.abg, s.r: three multiplies and a move into output registers 4 and 5 [meas captex2 x_bgra, learn4 sw_f; predicted: with
/// perspective, with three targets, and blended (sw_f_bl) with three targets].
pub fn sample_abgr_program(s: &SingleSample) -> Result<Vec<u32>, Error> {
    blended_np(s, "h*s.abg, s.r")?;
    let mut w = vec![sample_start(s.persp), 0x3008_303e, 0xc040_0d20];
    let muls: [&[u32]; 3] = [&[0x0540_0685, 0x8040_0809], &[0x0500_0685, 0x0040_0809, 0x8000_0500], &[0x8540_0695]];
    for g in muls {
        let mut g = g.to_vec();
        crate::varying::put(&mut g, &FA, FIN_H_REG, "A (h register)")?;
        w.extend(if s.blend { saturate(&g) } else { g });
    }
    let g = [0x0582_8e13, 0x0040_0a08, 0x8000_0500];
    w.extend(if s.blend { saturate(&g) } else { g.to_vec() });
    w.extend([0x8001_01dc, if s.blend { 0xf6b3_286a } else { 0x8213_686a }, 0x8000_031c]);
    Ok(w)
}

/// Shared register of the colour x sample program's block: the four factors in 11-14, the bias in 15 [meas pc_aa32, pc_ra32].
pub const COLOUR_SAMPLE_BLOCK_REG: u32 = 11;

/// out.k = colour.k * s.k (or s.a) * factor.k: start word, sample, the four products into temporaries, the four multiplies by the
/// block, tail. -> (words, temps word). [One factor for all: learn3 p1aaf_k, p1raf_k; a factor per channel: 7 of 7 predicted in
/// learn4; blended pc_aa_bl, pc_ra_bl, predicted with three targets in learn5.]
pub fn colour_sample_program(alpha_only: bool, persp: bool, blend: bool) -> Result<(Vec<u32>, u32), Error> {
    if blend && persp {
        return Err(no_blended_capture("colour * sample * factors with perspective"));
    }
    let mut w = vec![0xa000_884c | if persp { 1 << 16 | 1 << 20 } else { 0 }];
    let products: &[u32] = if alpha_only {
        &[0x3448_303e, 0xc040_0d60, 0x0440_968d, 0x0000_0908, 0x8000_0608, 0x0444_97ed, 0x8040_080c, 0x0450_869d, 0x8040_080c, 0x0454_87fd, 0x8040_080c]
    } else {
        &[0x3448_303e, 0xc040_0d61, 0x0440_968d, 0x8040_0849, 0x0404_97ed, 0x8040_0908, 0x0450_869d, 0x8040_0908, 0x0414_87fd, 0x8040_0909]
    };
    w.extend(products);
    let muls: [&[u32]; 4] = [&[0x8400_0685], &[0x0400_0685, 0x0040_080c, 0x8000_0500], &[0x8440_0695], &[0x04c0_0695, 0x0040_0a0c, 0x8000_0500]];
    for (k, g) in muls.iter().enumerate() {
        let mut g = g.to_vec();
        crate::varying::put(&mut g, &FA[..4], COLOUR_SAMPLE_BLOCK_REG + k as u32, "A (factor)")?;
        w.extend(if blend { saturate(&g) } else { g });
    }
    w.extend([0x8001_01dc, if blend { 0xf4b3_286a } else { 0x8013_686a }, 0x8000_031c]);
    Ok((w, if alpha_only { 10 } else { 12 }))
}

/// The program of [`crate::varying::select_pixel_for`]'s `factor * half(half(colour) * half(s))`: colour times sample rounded to half, then the factor, the texel not
/// rounded by itself. Captured whole, with and without blending, at tile word 2 with two targets behind [twins4 cs_xr: in four pictures 0 of 4,096 pixels off
/// that arithmetic, 117 to 438 off one rounding]. The factor is register 11. Register 17 is 0: the program then jumps over the decoding of XR formats that iOS's shader has
/// and ours only for its effect on the compiler; what it would read lies in 22 to 25.
pub const ROUNDED_PRODUCT_BLOCK_REG: u32 = 11;
pub const ROUNDED_PRODUCT_LITERALS: [u32; 4] = [0x447f_c000, 0xc3c0_0000, 0x441f_c000, 0x3b00_807f];
pub fn rounded_product_program(blend: bool) -> Result<(Vec<u32>, u32), Error> {
    Ok((crate::captured::get(if blend { "rounded-product-blended" } else { "rounded-product" })?, 0xa))
}

#[cfg(test)]
mod fin_tests {
    use super::*;
    const SP: &str = "/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17";

    /// fragment program of a vadump `.va.ta3d` (page 0xe000249600) up to the end group; None if absent (local only)
    fn captured(path: &str) -> Option<Vec<u32>> {
        let d = std::fs::read(path).ok()?;
        let mut o = 0usize;
        while o + 24 <= d.len() {
            let q = |i: usize| u64::from_le_bytes(d[i..i + 8].try_into().unwrap());
            let (va, ln) = (q(o), q(o + 8) as usize);
            o += 24;
            let a = 0xe0_0024_9600u64;
            if va <= a && a + 1024 <= va + ln as u64 {
                let s = o + (a - va) as usize;
                let ws: Vec<u32> = (0..256)
                    .map(|i| u32::from_le_bytes(d[s + 4 * i..s + 4 * i + 4].try_into().unwrap()))
                    .collect();
                let e = ws.iter().position(|&w| w == 0x8000_031c)?;
                let st = ws.iter().position(|&w| w != 0)?;
                return Some(ws[st..=e].to_vec());
            }
            o += ln;
        }
        None
    }

    /// word for word against the fin_rgb capture, the write word compared by form (the capture's 8013686a and our
    /// canonical 80126c6a share form 8002006a; bits 10/16 do not matter for unblended writes, w1/w2)
    fn same(w: &[u32], name: &str) {
        let Some(c) = captured(&format!("{SP}/fin/run/out/{name}.va.ta3d")) else {
            eprintln!("{name} capture absent: skipped");
            return;
        };
        assert_eq!(w.len(), c.len(), "{name}");
        for (i, (a, b)) in w.iter().zip(&c).enumerate() {
            if *a == 0x8012_6c6a {
                assert_eq!(
                    a & !WRITE_OPEN_BITS,
                    b & !WRITE_OPEN_BITS,
                    "{name} write form"
                );
            } else {
                assert_eq!(a, b, "{name} word {i}: {a:08x} vs {b:08x}");
            }
        }
    }

    #[test]
    fn fin_a_matches_capture() {
        let m = SingleOut::MulHalf(3, 0, 4);
        let s = SingleSample {
            form: crate::sample::Form {
                coord: crate::sample::Coord::Varying,
                lod: crate::sample::Lod::Bias { slot: 13 },
                use_: crate::sample::Use::MulUniform,
                textures: 1,
                offset: (0, 0),
                binding: 0,
            },
            persp: true,
            clamp: None,
            blend: false,
            channels: 0x8,
            outs: [m, m, m, SingleOut::Chan(3)],
        };
        same(&fin_a_program(&s).unwrap(), "fin_a");
        let mut t = s.clone();
        t.channels = 0xf;
        assert!(fin_a_program(&t).is_err());
    }

    #[test]
    fn fin_rgb_matches_capture() {
        let s = SingleSample {
            form: crate::sample::Form {
                coord: crate::sample::Coord::Varying,
                lod: crate::sample::Lod::Bias { slot: 13 },
                use_: crate::sample::Use::MulUniform,
                textures: 1,
                offset: (0, 0),
                binding: 0,
            },
            persp: true,
            clamp: None,
            blend: false,
            channels: 0xf,
            outs: [
                SingleOut::MulHalf(0, 0, 4),
                SingleOut::MulHalf(1, 0, 4),
                SingleOut::MulHalf(2, 0, 4),
                SingleOut::Chan(3),
            ],
        };
        let w = fin_rgb_program(&s).unwrap();
        let Some(c) = captured(&format!("{SP}/fin/run/out/fin_rgb.va.ta3d")) else {
            eprintln!("fin_rgb capture absent: skipped");
            return;
        };
        assert_eq!(w.len(), c.len());
        for (i, (a, b)) in w.iter().zip(&c).enumerate() {
            if *a == 0x8012_6c6a {
                assert_eq!(a & !WRITE_OPEN_BITS, b & !WRITE_OPEN_BITS, "write form");
            } else {
                assert_eq!(a, b, "word {i}: {a:08x} vs {b:08x}");
            }
        }
        // other shapes refused by name
        let mut t = s.clone();
        t.outs[3] = SingleOut::MulHalf(3, 0, 4);
        assert!(fin_rgb_program(&t).is_err());
    }
    fn form(use_: crate::sample::Use) -> crate::sample::Form {
        crate::sample::Form {
            coord: crate::sample::Coord::Varying,
            lod: crate::sample::Lod::Bias { slot: 13 },
            use_,
            textures: 1,
            offset: (0, 0),
            binding: 0,
        }
    }

    /// captex2 (vendor, 2026-12-18 01:04, all PASS): GPU-address dumps made from the logs in intrdec/captex2
    fn same_x(w: &[u32], name: &str) {
        let Some(c) = captured(&format!("{SP}/intrdec/captex2/{name}.va.ta3d")) else {
            eprintln!("{name} capture absent: skipped");
            return;
        };
        assert_eq!(w.len(), c.len(), "{name}");
        for (i, (a, b)) in w.iter().zip(&c).enumerate() {
            if *a == 0x8012_6c6a {
                assert_eq!(a & !WRITE_OPEN_BITS, b & !WRITE_OPEN_BITS, "{name} write form");
            } else {
                assert_eq!(a, b, "{name} word {i}: {a:08x} vs {b:08x}");
            }
        }
    }

    #[test]
    fn x_rrr_matches_capture() {
        let m = SingleOut::MulHalf(0, 0, 4);
        let s = SingleSample {
            form: form(crate::sample::Use::MulUniform),
            persp: true,
            clamp: None,
            blend: false,
            channels: 0x1,
            outs: [m, m, m, SingleOut::Chan(0)],
        };
        same_x(&fin_rrr_program(&s).unwrap(), "x_rrr");
        let mut t = s.clone();
        t.outs[3] = SingleOut::Chan(3);
        assert!(fin_rrr_program(&t).is_err());
    }

    #[test]
    fn x_id_matches_capture() {
        let c = SingleOut::Chan;
        let s = SingleSample {
            form: form(crate::sample::Use::Output),
            persp: true,
            clamp: None,
            blend: false,
            channels: 0xf,
            outs: [c(0), c(1), c(2), c(3)],
        };
        let w = fin_id_program(&s).unwrap();
        same_x(&w, "x_id");
        // the exact captured write word, not only its form
        assert_eq!(w[w.len() - 2], 0x8012_686a);
        let mut t = s.clone();
        t.outs = [c(2), c(1), c(0), c(3)];
        assert!(fin_id_program(&t).is_err());
    }

    /// bias register field of the sample group's second word (weights 1, 2, 4, 8) [52 of 54 captured programs with one
    /// biased sample read back the register their DMA fills; the other two: register 16 (bit 12) and an unread DMA list]
    const BIAS_REG: [usize; 4] = [10, 8, 11, 6];

    /// our program with the bias and h registers of another captured layout: only these two decoded fields are rewritten
    fn relayout(w: &[u32], bias: u32, h: u32) -> Vec<u32> {
        let set = |x: &mut u32, bits: &[usize], v: u32| {
            for (i, b) in bits.iter().enumerate() {
                *x = *x & !(1 << b) | (v >> i & 1) << b;
            }
        };
        let mut w = w.to_vec();
        set(&mut w[2], &BIAS_REG, bias);
        for x in &mut w[3..] {
            // the multiply groups' first words, recognised by the h register in A
            let a = (0..4).map(|i| (*x >> FA[i] & 1) << i).sum::<u32>();
            if matches!(*x & 0x3f, 0x05 | 0x15 | 0x25) && *x & 0x80 != 0 && a == FIN_H_REG {
                set(x, &FA[..4], h);
            }
        }
        w
    }

    fn single(persp: bool, channels: u8, outs: [SingleOut; 4]) -> SingleSample {
        let id = matches!(outs[0], SingleOut::Chan(_)) && channels == 0xf;
        SingleSample {
            form: form(if id { crate::sample::Use::Output } else { crate::sample::Use::MulUniform }),
            persp,
            clamp: None,
            blend: false,
            channels,
            outs,
        }
    }

    fn whole(w: &[u32], path: &str) -> bool {
        let Some(c) = captured(&format!("{SP}/{path}.va.ta3d")) else {
            eprintln!("{path} absent: skipped");
            return false;
        };
        assert_eq!(w.len(), c.len(), "{path}");
        for (i, (a, b)) in w.iter().zip(&c).enumerate() {
            let open = if i == w.len() - 2 { WRITE_OPEN_BITS } else { 0 };
            assert_eq!(a & !open, b & !open, "{path} word {i}: {a:08x} vs {b:08x}");
        }
        true
    }

    /// Whole captured programs that differ in nothing but the interpolation of the coordinate: exactly bits 16 and 20 of
    /// the start word change (rule I1 in the sampling family).
    #[test]
    fn sample_start_pairs() {
        for (smooth, np) in [
            ("cap23/fit/out/b_none", "learn3/out/f_s_nobias_id"),
            ("cap23/fit/out/b_k", "learn3/out/f_s_kbias_id"),
            ("finios/run/out/ios_rgb", "learn3/out/f_p0rah_same"),
            ("finios/run/out/ios_a", "learn3/out/f_p0aah_same"),
        ] {
            let c = |n: &str| captured(&format!("{SP}/{n}.va.ta3d"));
            let (Some(a), Some(b)) = (c(smooth), c(np)) else {
                eprintln!("{smooth} / {np} absent: skipped");
                continue;
            };
            assert_eq!((a[0], b[0]), (sample_start(true), sample_start(false)), "{smooth} / {np}");
            assert_eq!(a[1..], b[1..], "{smooth} / {np}");
        }
    }

    /// The no_perspective programs against learn3, word for word, in the register layout of those captures
    #[test]
    fn no_perspective_programs_match_learn3() {
        let (c, m) = (SingleOut::Chan, |k| SingleOut::MulHalf(k, 0, 4));
        let rgb = fin_rgb_program(&single(false, 0xf, [m(0), m(1), m(2), c(3)])).unwrap();
        let a = fin_a_program(&single(false, 0x8, [m(3), m(3), m(3), c(3)])).unwrap();
        let id = fin_id_program(&single(false, 0xf, [c(0), c(1), c(2), c(3)])).unwrap();
        let n = [
            whole(&relayout(&rgb, 12, 11), "learn3/out/f_p0raf_same"),
            whole(&relayout(&a, 12, 11), "learn3/out/f_p0aaf_same"),
            whole(&relayout(&id, 11, 0), "learn3/out/f_p0ra_same"),
        ];
        eprintln!("compared {}", n.iter().filter(|x| **x).count());
        // the relayout itself changes nothing but registers: the fin layout gives the program back
        assert_eq!(relayout(&rgb, 7, FIN_H_REG), rgb);
    }

    /// One channel on all outputs is the h * s.a program with h = 1.0 in the block
    #[test]
    fn splat_is_the_h_program_with_one() {
        let (c, m) = (SingleOut::Chan, |k| SingleOut::MulHalf(k, 0, 4));
        for (ch, k) in [(0x8, 3), (0x1, 0)] {
            let of = |outs| {
                let s = single(false, ch, outs);
                if ch == 0x8 { fin_a_program(&s) } else { fin_rrr_program(&s) }
            };
            assert_eq!(of([c(k); 4]).unwrap(), of([m(k), m(k), m(k), c(k)]).unwrap());
            assert!(of([c(1); 4]).is_err());
        }
    }
}
