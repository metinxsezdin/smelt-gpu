//! The catalogue of proven USC groups: one row per form (operation, operand kind and register range per slot,
//! destination, stage), how it was proven, and the encoder built from decoded fields.
//!
//! Rule of the table: a form without evidence is ABSENT. Rows the older encoder (`backend.rs`) accepts "by class
//! analogy" (a table constant in a slot it was never seen in, negate C of an fma with a register B, a move from the f32
//! temporary without abs) are left out here. Templates are single groups (the constant bits of one form); no run of
//! vendor code longer than one group is stored, except the two fixed fragment groups G4 and the end word.
//!
//! Bit n of a group = bit n%32 of word n/32 (little endian), as in the notes.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// The per-draw fragment program (rawtri slot, ISA-FRAG-NOTES 3-4): float groups that write pixel bytes.
    Fragment,
    /// Vertex float groups whose result goes to a temp read by an output group (TARGET4-NOTES 8.2, I1).
    Vertex,
    /// Integer groups of a compute program inside the batch 3 shell (ISA-ALU-NOTES, ALUOWN-NOTES).
    Kernel,
}

/// The strongest evidence for a row. Ordered weakest to strongest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Proof {
    /// Re-encoded byte for byte on the captures the rule was read from.
    Fit,
    /// Predicted byte for byte on captures not used to make the rule (but dumped before the rule).
    HeldOut,
    /// Predicted byte for byte on captures made after the rule was frozen, scored once.
    Blind,
    /// Ran on the GPU as our own code with the predicted result.
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// A * B
    FMul,
    /// A + C
    FAdd,
    /// A * B + C, one rounding
    FFma,
    /// min(A, C) (Metal fmin: a NaN operand gives the other one)
    FMin,
    FMax,
    /// Convert-form move of C to a pixel byte (fcvt), or of a temporary (abs optional).
    FMov,
    /// G4 (pack the pixel) of the per-draw fragment program; no operands.
    FragPack,
    /// The lone end word of the per-draw fragment program.
    FragEnd,
    /// Integer, wrapping: A + B, A - B, A * B, A << B, A & B.
    IAdd,
    ISub,
    IMul,
    IShl,
    IAnd,
}

/// Operand kinds. Registers are numbered per stage: fragment/vertex shared registers S n, vertex attribute (unified
/// store) registers R n; kernel registers 0 = t, n = Rn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A temporary written by an earlier group. Fragment: the f32 temporary (C field 0, bits 2/36), or an f16 half
    /// (register 0 = low, 1 = high). Kernel: t and R1-R15 (one register file).
    Temp,
    /// Shared register (filled by the PDS DMA: uniforms, and literals the driver places there).
    Shared,
    /// Attribute / input register (vertex: fetched attribute words, unified store R n).
    Attr,
    /// One constant of the hardware table, as f32 bits. Its code is part of the form, not a register field.
    Table(u32),
}

/// One source slot of a form: the kind and the register numbers seen (bit n of `regs` = register n allowed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub kind: Kind,
    pub regs: u64,
}

/// Where a form writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dst {
    /// No destination (G4, end).
    None,
    /// Pixel byte n (bit n of the mask allowed).
    Byte(u64),
    /// Pixel byte n and the f16 half of n's parity (word 2 bit 75).
    ByteKeep(u64),
    /// A temporary register (fragment: the f32 temporary = 0; vertex: temp t = bit 41).
    Temp(u64),
    /// Kernel register (0 = t, n = Rn); vertex: an attribute register R n overwritten by an ALU result (bit 24).
    Reg(u64),
    /// Vertex internal register I n (bits 8+18, n = bit 4): survives until overwritten (BACKEND-NOTES, vertex temporaries).
    Internal(u64),
}

/// How the bits of a group are made from the operands.
#[derive(Clone, Debug, PartialEq)]
pub enum Enc {
    /// The float ALU group of the per-draw fragment program (ISA-FRAG-NOTES 3.3/3.5).
    FragFloat,
    /// fcvt move of a shared register to byte n: per-channel template, C field 14, 21, 25.
    FragCvt,
    /// Convert-form move of the f32 temporary (abs) or of an f16 half.
    FragMovT { half: Option<bool>, abs: bool },
    /// Fixed words.
    Fixed(&'static [u32]),
    /// A one-group template with register fields (bit lists per slot A, B, C and the destination).
    Template {
        words: Vec<u32>,
        a: &'static [u32],
        b: &'static [u32],
        c: &'static [u32],
        dst: &'static [u32],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub id: String,
    pub stage: Stage,
    pub op: Op,
    /// Slots A, B, C.
    pub slots: [Option<Slot>; 3],
    pub neg_a: bool,
    pub neg_c: bool,
    pub abs: bool,
    pub dst: Dst,
    pub proof: Proof,
    /// Where the proof comes from.
    pub src: &'static str,
    pub enc: Enc,
}

pub const fn mask(lo: u32, hi: u32) -> u64 {
    let mut m = 0u64;
    let mut i = lo;
    while i <= hi {
        m |= 1 << i;
        i += 1;
    }
    m
}

// ---------------------------------------------------------------- fragment float group (ISA-FRAG-NOTES 3.3)
pub const F_A: [u32; 3] = [6, 12, 20];
pub const F_B: [u32; 3] = [22, 32, 38];
pub const F_C: [u32; 3] = [14, 21, 25];
/// Shared registers a 3-bit fragment field reads: sh1-7 (sh0 is the pack group's output).
const SH17: u64 = mask(1, 7);

/// Hardware-table constants of the fragment float group: (f32 bits, index, class, seen in B, seen in C)
/// [fit, f09 f11 b04-b11 b14 b15 b18-b21]. Class selects marker bits whose meaning is UNKNOWN.
pub const FRAG_K: [(u32, u32, u8, bool, bool); 7] = [
    (0x4000_0000, 0, b'a', true, false), // 2.0
    (0x3f80_0000, 1, b'n', false, true), // 1.0
    (0x3f00_0000, 2, b'a', true, true),  // 0.5
    (0x3e80_0000, 6, b'b', true, true),  // 0.25
    (0x3e99_999a, 8, b'a', true, true),  // 0.3
    (0x3e00_0000, 9, b'g', false, true), // 0.125
    (0x3f40_0000, 13, b'g', true, true), // 0.75
];

fn frag_markers(class: u8, in_b: bool) -> (&'static [u32], &'static [u32]) {
    match (class, in_b) {
        (b'a', true) => (&[40, 58], &[]),
        (b'b', true) => (&[71], &[]),
        (b'g', true) => (&[80], &[10]),
        (b'a', false) => (&[27, 39], &[]),
        (b'b', false) => (&[51], &[]),
        (b'g', false) => (&[79], &[26]),
        _ => (&[], &[]),
    }
}

// ---------------------------------------------------------------- vertex (TARGET4-NOTES 7 F1, 8.2 I1)
/// F1: A weights 1, 2, 4, 8, 16; B the same; C weights 1, 2, 4 (C weight 8/16 unsettled: bit 37 reads C+8 in the
/// fragment notes and weight 16 in TARGET4 8.2, so C stays below 8).
pub const V_A: [u32; 5] = [6, 12, 20, 19, 29];
pub const V_B: [u32; 5] = [22, 32, 38, 40, 50];
pub const V_C: [u32; 3] = [14, 21, 25];
/// Destination temp t of a vertex float group (T1: bit 41).
/// Destination of a vertex group writing the output temp: d = 8 * t + D, D = bits 4, 16, 24 and t = bit 41
/// (the output group reads register D of temp file t; 518/518 output reads).
pub const V_T: [u32; 4] = [4, 16, 24, 41];
/// Destination number D of a vertex group writing I[D] or R[D].
pub const V_D: [u32; 3] = [4, 16, 24];

// ---------------------------------------------------------------- kernel integer (ISA-NOTES, ISA-ALU-NOTES, ALUOWN)
pub const K_DST: [u32; 4] = [19, 41, 53, 59];
pub const K_SUB_A: [u32; 3] = [15, 38, 37];
pub const K_MUL_A: [u32; 3] = [42, 61, 57];
pub const K_B: [u32; 4] = [6, 16, 17, 36];
pub const K_SHL_A: [u32; 4] = [25, 36, 44, 47];
pub const K_SHL_B: [u32; 4] = [13, 17, 34, 29];
pub const K_T: [u32; 0] = [];

pub fn hex_words(h: &str) -> Vec<u32> {
    let b: Vec<u8> = (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
        .collect();
    b.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

pub fn setb(w: &mut [u32], bit: u32, v: bool) {
    let (i, k) = ((bit / 32) as usize, bit % 32);
    w[i] = w[i] & !(1 << k) | (v as u32) << k;
}
pub fn getb(w: &[u32], bit: u32) -> u32 {
    w.get((bit / 32) as usize)
        .map_or(0, |x| (x >> (bit % 32)) & 1)
}
pub fn put(w: &mut [u32], bits: &[u32], v: u32) -> bool {
    if bits.len() < 32 && v >> bits.len() != 0 {
        return false;
    }
    for (i, &b) in bits.iter().enumerate() {
        setb(w, b, (v >> i) & 1 == 1);
    }
    true
}
pub fn get(w: &[u32], bits: &[u32]) -> u32 {
    bits.iter().enumerate().map(|(i, &b)| getb(w, b) << i).sum()
}

fn slot(kind: Kind, regs: u64) -> Option<Slot> {
    Some(Slot { kind, regs })
}

fn frag_rows(v: &mut Vec<Form>) {
    use Kind::*;
    let sh = |r| slot(Shared, r);
    // (op, B options, C options, negate combinations, destinations) as captured (ISA-FRAG-NOTES 3.3, 3.5)
    let kb: Vec<Kind> = FRAG_K.iter().filter(|k| k.3).map(|k| Table(k.0)).collect();
    let kc: Vec<Kind> = FRAG_K.iter().filter(|k| k.4).map(|k| Table(k.0)).collect();
    let bytes = Dst::Byte(mask(0, 3));
    let mut push = |op, b: Option<Kind>, c: Option<Kind>, na, nc, dst, proof, src| {
        let mk = |k: Option<Kind>| {
            k.map(|k| Slot {
                kind: k,
                regs: if matches!(k, Shared) {
                    SH17
                } else if k == Temp {
                    1
                } else {
                    0
                },
            })
        };
        let id = format!(
            "frag.{op:?}.{}{}{}{}.{}",
            kn(b),
            kn(c),
            if na { ".-A" } else { "" },
            if nc { ".-C" } else { "" },
            dn(dst)
        );
        v.push(Form {
            id,
            stage: Stage::Fragment,
            op,
            slots: [sh(SH17), mk(b), mk(c)],
            neg_a: na,
            neg_c: nc,
            abs: false,
            dst,
            proof,
            src,
            enc: Enc::FragFloat,
        });
    };
    let fit = "ISA-FRAG-NOTES 3.3: field model fit 95/95 groups (f00-f11, b00-b23); whole programs 30/31 identical";
    // mul: B register or table constant
    for b in std::iter::once(Shared).chain(kb.iter().copied()) {
        let p = if b == Table(0x3f00_0000) {
            Proof::Gpu
        } else {
            Proof::Fit
        };
        push(
            Op::FMul,
            Some(b),
            None,
            false,
            false,
            bytes,
            p,
            if p == Proof::Gpu {
                "x*0.5 into bytes 0/1 ran (p6, f09 words); cc1-cc4 isel runs"
            } else {
                fit
            },
        );
    }
    // add / min / max: C register or constant; add with any negate (sub)
    for c in std::iter::once(Shared).chain(kc.iter().copied()) {
        for (na, nc) in [(false, false), (true, false), (false, true)] {
            push(Op::FAdd, None, Some(c), na, nc, bytes, Proof::Fit, fit);
        }
        push(
            Op::FMin,
            None,
            Some(c),
            false,
            false,
            bytes,
            Proof::Fit,
            fit,
        );
        push(
            Op::FMax,
            None,
            Some(c),
            false,
            false,
            bytes,
            Proof::Fit,
            fit,
        );
    }
    // fma: B register with C register/constant; B and C constants (with negate C, b20)
    for c in std::iter::once(Shared).chain(kc.iter().copied()) {
        push(
            Op::FFma,
            Some(Shared),
            Some(c),
            false,
            false,
            bytes,
            Proof::Fit,
            fit,
        );
    }
    for b in &kb {
        for c in &kc {
            for nc in [false, true] {
                push(
                    Op::FFma,
                    Some(*b),
                    Some(*c),
                    false,
                    nc,
                    bytes,
                    Proof::Fit,
                    fit,
                );
            }
        }
    }
    // the f32 temporary (ISA-FRAG-NOTES 3.5): fit 7/7 (b01, b22), held out 9/9 (b21, f04 G1)
    let t = "ISA-FRAG-NOTES 3.5: temp groups fit 7/7 (b01, b22), held out 9/9 (b21 all 8 groups, f04 G1)";
    push(
        Op::FMul,
        Some(Shared),
        None,
        false,
        false,
        Dst::Temp(1),
        Proof::HeldOut,
        t,
    );
    push(
        Op::FFma,
        Some(Shared),
        Some(Temp),
        false,
        false,
        Dst::Temp(1),
        Proof::Fit,
        t,
    );
    push(
        Op::FFma,
        Some(Shared),
        Some(Temp),
        false,
        false,
        bytes,
        Proof::Fit,
        t,
    );
    for c in &kc {
        push(
            Op::FAdd,
            None,
            Some(*c),
            false,
            true,
            Dst::Temp(1),
            Proof::Fit,
            t,
        );
    }
    push(
        Op::FMul,
        Some(Shared),
        None,
        false,
        false,
        Dst::ByteKeep(mask(0, 3)),
        Proof::Fit,
        t,
    );
    push(
        Op::FFma,
        Some(Shared),
        Some(Temp),
        false,
        false,
        Dst::ByteKeep(mask(0, 3)),
        Proof::Fit,
        t,
    );
    // moves
    v.push(Form {
        id: "frag.FMov.sh".into(),
        stage: Stage::Fragment,
        op: Op::FMov,
        slots: [None, None, slot(Shared, mask(1, 4))],
        neg_a: false,
        neg_c: false,
        abs: false,
        dst: bytes,
        proof: Proof::Gpu,
        src: "fcvt sh1-4 into all four bytes: rawtri p1-p5 ran",
        enc: Enc::FragCvt,
    });
    let mv = |id: &str, k: Option<Slot>, half: Option<bool>, abs, proof, src| Form {
        id: id.into(),
        stage: Stage::Fragment,
        op: Op::FMov,
        slots: [None, None, k],
        neg_a: false,
        neg_c: false,
        abs,
        dst: bytes,
        proof,
        src,
        enc: Enc::FragMovT { half, abs },
    };
    v.push(mv(
        "frag.FMov.T.abs",
        slot(Temp, 1),
        None,
        true,
        Proof::HeldOut,
        "b21 G1/G3/G5/G7 held out (abs = word 2 bit 70)",
    ));
    v.push(mv(
        "frag.FMov.half.lo",
        slot(Temp, 1 << 0),
        Some(false),
        false,
        Proof::HeldOut,
        "b01 G3 fit, f04 G1 held out",
    ));
    v.push(mv(
        "frag.FMov.half.hi",
        slot(Temp, 1 << 1),
        Some(true),
        false,
        Proof::Fit,
        "bit 79 from b01 G2 only",
    ));
    let fixed = |id: &str, op, w: &'static [u32], src| Form {
        id: id.into(),
        stage: Stage::Fragment,
        op,
        slots: [None; 3],
        neg_a: false,
        neg_c: false,
        abs: false,
        dst: Dst::None,
        proof: Proof::Gpu,
        src,
        enc: Enc::Fixed(w),
    };
    v.push(fixed(
        "frag.G4",
        Op::FragPack,
        &[0x3114_0080, 0x0180_2000, 0x0408_0890, 0x8020_0000],
        "G4 after four one-byte groups: ran unchanged in every rawtri run; fields UNKNOWN",
    ));
    v.push(fixed(
        "frag.end",
        Op::FragEnd,
        &[0x8000_0b1c],
        "lone end word: every rawtri run",
    ));
}

fn kn(k: Option<Kind>) -> String {
    match k {
        None => "_".into(),
        Some(Kind::Shared) => "S".into(),
        Some(Kind::Attr) => "R".into(),
        Some(Kind::Temp) => "T".into(),
        Some(Kind::Table(b)) => format!("K{}", f32::from_bits(b)),
    }
}
fn dn(d: Dst) -> &'static str {
    match d {
        Dst::None => "none",
        Dst::Byte(_) => "byte",
        Dst::ByteKeep(_) => "bytekeep",
        Dst::Temp(_) => "temp",
        Dst::Reg(_) => "reg",
        Dst::Internal(_) => "internal",
    }
}

/// The 13 isolated vertex groups of cap13 (`valu.py itemplates`), result to temp 0 (bit 23, bit 41 = 0).
/// (run, op, A, B, C, negate A, negate C, words). Slots: (kind, allowed registers); a table constant has no field.
fn vertex_rows(v: &mut Vec<Form>) {
    use Kind::*;
    // Registers seen per slot (TARGET4 6.1, 7 F1, 8.2): A: S0-S31 (S32+ needs bit 28, one fit run), R2-R7;
    // B: R0-R7, S0-S9; C: R2-R7, S0-S7 (3-bit field).
    let (sa, ra) = (slot(Shared, mask(0, 31)), slot(Attr, mask(2, 7)));
    let (_sb, rb) = (slot(Shared, mask(0, 9)), slot(Attr, mask(0, 7)));
    let (sc, rc) = (slot(Shared, mask(0, 7)), slot(Attr, mask(2, 7)));
    let k = |x: f32| slot(Table(x.to_bits()), 0);
    let blind = "cap13: I1 fit; blind 1/1 byte for byte (TARGET4 8.2)";
    let fit = "cap13 I1 template, one fit run; register fields F1 (fit 48/48, blind 12/12 in M1)";
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        &str,
        Op,
        [Option<Slot>; 3],
        bool,
        bool,
        &[u32],
        Proof,
        &'static str,
    )> = vec![
        (
            "i11_add_RK",
            Op::FAdd,
            [k(0.5), None, rc],
            false,
            false,
            &[0x1688be2f, 0x80400800],
            Proof::Fit,
            fit,
        ),
        (
            "i08_add_RR",
            Op::FAdd,
            [ra, None, rc],
            false,
            false,
            &[0x04b02e2f, 0x80400800],
            Proof::Fit,
            fit,
        ),
        (
            "i21_fma_RKS",
            Op::FFma,
            [k(0.5), rb, sc],
            false,
            false,
            &[0x14c89e2b, 0x80400001],
            Proof::Fit,
            fit,
        ),
        (
            "i27_fma_RRK",
            Op::FFma,
            [ra, rb, k(0.125)],
            false,
            false,
            &[0x00805e6f, 0x00400029, 0x80008400],
            Proof::Fit,
            fit,
        ),
        (
            "i23_fma_RRS",
            Op::FFma,
            [ra, rb, sc],
            false,
            false,
            &[0x04d01e6b, 0x80400040],
            Proof::Blind,
            blind,
        ),
        (
            "i26_fma_SRK",
            Op::FFma,
            [sa, rb, k(0.25)],
            false,
            false,
            &[0x06e0062f, 0x80480048],
            Proof::Fit,
            fit,
        ),
        (
            "i17_fma_RSS",
            Op::FFma,
            [sa, rb, sc],
            false,
            false,
            &[0x04d8162b, 0x80400040],
            Proof::Blind,
            "cap13: register steps 6/6 held out, blind xi06 1/1 (TARGET4 8.2)",
        ),
        (
            "i03_mul_RK",
            Op::FMul,
            [k(2.0), rb, None],
            false,
            false,
            &[0x14888eaf, 0x80400048],
            Proof::Fit,
            fit,
        ),
        (
            "i06_mul_RS",
            Op::FMul,
            [sa, rb, None],
            false,
            false,
            &[0x048016af, 0x80400048],
            Proof::Blind,
            blind,
        ),
        (
            "i33_nfma_SRR",
            Op::FFma,
            [sa, rb, rc],
            true,
            false,
            &[0x04a0462f, 0x80408040],
            Proof::Fit,
            fit,
        ),
        (
            "i31_sub_RK",
            Op::FAdd,
            [k(0.5), None, rc],
            true,
            false,
            &[0x14a8fe2f, 0x80408800],
            Proof::Fit,
            fit,
        ),
        (
            "i28_sub_RR",
            Op::FAdd,
            [ra, None, rc],
            false,
            true,
            &[0x04b03e2f, 0x80500800],
            Proof::Fit,
            fit,
        ),
        (
            "i30_sub_SR",
            Op::FAdd,
            [sa, None, rc],
            false,
            true,
            &[0x06a0362f, 0x80500800],
            Proof::Fit,
            fit,
        ),
    ];
    for (id, op, slots, na, nc, w, proof, src) in rows {
        let mut words = w.to_vec();
        // clear the register fields of the template (they are rewritten); table slots keep their code
        if slots[0].is_some_and(|s| !matches!(s.kind, Table(_))) {
            put(&mut words, &V_A, 0);
        }
        if slots[1].is_some_and(|s| !matches!(s.kind, Table(_))) {
            put(&mut words, &V_B, 0);
        }
        if slots[2].is_some_and(|s| !matches!(s.kind, Table(_))) {
            put(&mut words, &V_C, 0);
        }
        let fa: &'static [u32] = if slots[0].is_some_and(|s| !matches!(s.kind, Table(_))) {
            &V_A
        } else {
            &[]
        };
        let fb: &'static [u32] = if slots[1].is_some_and(|s| !matches!(s.kind, Table(_))) {
            &V_B
        } else {
            &[]
        };
        let fc: &'static [u32] = if slots[2].is_some_and(|s| !matches!(s.kind, Table(_))) {
            &V_C
        } else {
            &[]
        };
        v.push(Form {
            id: format!("vert.{id}"),
            stage: Stage::Vertex,
            op,
            slots,
            neg_a: na,
            neg_c: nc,
            abs: false,
            // temp 0 is what every I1 template wrote; temp 1 (bit 41) is T1 [fit cap7, M1/P1 alternation]
            dst: Dst::Temp(1 | 1 << 8),
            proof,
            src,
            enc: Enc::Template {
                words,
                a: fa,
                b: fb,
                c: fc,
                dst: &V_T,
            },
        });
    }
}

/// Vertex groups that keep a value for later groups (no forwarding; BACKEND-NOTES "vertex temporaries").
/// Limited to what was seen: writers into I0/I1 (bits 8+18) and R4/R5 (bit 24), readers of I through A bit 30,
/// B bit 34, C bits 35/36, and of R4/R5 through A bit 11 / the plain C field. Templates are single cap8 x_t3/x_t4 groups.
fn vertex_temp_rows(v: &mut Vec<Form>) {
    use Kind::*;
    let src = "cap8 x_t3/x_t4 templates; rule fit 20/20, held out 40/40 component values (emulator), blind 1 miss (C bank)";
    let s = slot(Shared, mask(0, 31));
    let rb = slot(Attr, mask(0, 7));
    let r45 = slot(Attr, mask(4, 5));
    let i01 = slot(Temp, mask(0, 1));
    #[allow(clippy::type_complexity)]
    let rows: Vec<(&str, Op, [Option<Slot>; 3], [u32; 3], Dst, &'static [u32])> = vec![
        ("w_mul_SR_I", Op::FMul, [s, rb, None], [0x040407af, 0x80400048, 0], Dst::Internal(mask(0, 1)), &V_D),
        ("w_mul_SR_R", Op::FMul, [s, rb, None], [0x054006ff, 0x80400048, 0], Dst::Reg(mask(4, 5)), &V_D),
        ("x_add_RI_T", Op::FAdd, [r45, None, i01], [0x05902e6b, 0x80400818, 0], Dst::Temp(1 << 4), &V_T),
        ("x_add_IR_T", Op::FAdd, [i01, None, r45], [0x4780e67f, 0x80400a00, 0], Dst::Temp(1 << 13), &V_T),
        ("x_mul_RI_T", Op::FMul, [r45, i01, None], [0x05900ead, 0x80400a0c, 0], Dst::Temp(1 << 12), &V_T),
    ];
    for (id, op, slots, w, dst, dbits) in rows {
        let mut words = vec![w[0], w[1]];
        let fa: &'static [u32] = if slots[0].is_some() { &V_A } else { &[] };
        let fb: &'static [u32] = if slots[1].is_some() { &V_B } else { &[] };
        let fc: &'static [u32] = if slots[2].is_some() { &V_C } else { &[] };
        for f in [fa, fb, fc, dbits] {
            put(&mut words, f, 0);
        }
        v.push(Form {
            id: format!("vert.{id}"),
            stage: Stage::Vertex,
            op,
            slots,
            neg_a: false,
            neg_c: false,
            abs: false,
            dst,
            proof: Proof::HeldOut,
            src,
            enc: Enc::Template { words, a: fa, b: fb, c: fc, dst: dbits },
        });
    }
}

fn kernel_rows(v: &mut Vec<Form>) {
    use Kind::Temp;
    // registers: 0 = t, n = Rn. Sources t and R1-R8 ran; the mul first source has 3 bits (t, R1-R7).
    let s8 = slot(Temp, mask(0, 8));
    let s7 = slot(Temp, mask(0, 7));
    let ran = 1 | mask(5, 8); // t, R5-R8 written by our own runs (ALUOWN p01-p10)
    let seen = mask(1, 4); // R1-R4: vendor captures only (ISA-ALU-NOTES batch 4)
    let sub = hex_words("404c921020009001980a2c84");
    let mul = hex_words("602c121001001003990a0c84");
    // 8-byte add = sub's first 8 bytes + bit 63 (end of group), bit 45 set (ISA-ALU-NOTES batch 4, ALUOWN p03)
    let mut add = sub[..2].to_vec();
    setb(&mut add, 63, true);
    let mut sub45 = sub.clone();
    put(&mut sub45, &[84, 85], 2);
    let mut mul45 = mul.clone();
    // bit 45 (set in dependent chains; p04 had it on every group and ran) on every arithmetic group we emit
    for w in [&mut add, &mut sub45, &mut mul45] {
        setb(w, 45, true);
    }
    for (dregs, proof, src) in [
        (ran, Proof::Gpu, "ALUOWN p01-p04, p08-p10: dst t, R5-R8 ran (8/8 runs, 1024/1024 words)"),
        (seen, Proof::Fit, "ISA-ALU-NOTES batch 4: destination field read off vendor groups (dst R1-R4), not run as ours"),
    ] {
        for (op, w, fa) in [(Op::ISub, &sub45, &K_SUB_A), (Op::IMul, &mul45, &K_MUL_A), (Op::IAdd, &add, &K_SUB_A)] {
            let mut words = w.clone();
            put(&mut words, &K_DST, 0);
            put(&mut words, fa, 0);
            put(&mut words, &K_B, 0);
            v.push(Form {
                id: format!("kern.{op:?}.{}", if proof == Proof::Gpu { "ran" } else { "vendor" }),
                stage: Stage::Kernel,
                op,
                slots: [s7, s8, None], // A: 3-bit field (t, R1-R7) for sub, add and mul
                neg_a: false,
                neg_c: false,
                abs: false,
                dst: Dst::Reg(dregs),
                proof,
                src,
                enc: Enc::Template { words, a: fa, b: &K_B, c: &[], dst: &K_DST },
            });
        }
    }
    // shl / and: result in t only (dis.py templates; own runs, ISA-NOTES table)
    for (op, h) in [
        (Op::IShl, "783000490510b2a5"),
        (Op::IAnd, "783000000418b6a5"),
    ] {
        let mut words = hex_words(h);
        put(&mut words, &K_SHL_A, 0);
        put(&mut words, &K_SHL_B, 0);
        v.push(Form {
            id: format!("kern.{op:?}.t"),
            stage: Stage::Kernel,
            op,
            slots: [s8, s8, None],
            neg_a: false,
            neg_c: false,
            abs: false,
            dst: Dst::Reg(1),
            proof: Proof::Gpu,
            src: "ISA-NOTES table: t = Ra op Rb, own runs (56 / 50 programs)",
            enc: Enc::Template {
                words,
                a: &K_SHL_A,
                b: &K_SHL_B,
                c: &[],
                dst: &K_T,
            },
        });
    }
}

/// Every proven form.
pub fn catalogue() -> &'static [Form] {
    static C: OnceLock<Vec<Form>> = OnceLock::new();
    C.get_or_init(|| {
        let mut v = vec![];
        frag_rows(&mut v);
        vertex_rows(&mut v);
        vertex_temp_rows(&mut v);
        kernel_rows(&mut v);
        v
    })
}

// ---------------------------------------------------------------- encoding

/// One operand as encoded: the register number (ignored for a table constant).
pub type Regs = [Option<u8>; 3];

fn allowed(m: u64, r: u8) -> bool {
    r < 64 && (m >> r) & 1 == 1
}

/// Words of `f` with source registers `r` (A, B, C) and destination `d`. None if a register is outside the row's
/// ranges or the row's encoder cannot hold it.
pub fn encode(f: &Form, r: Regs, d: u8) -> Option<Vec<u32>> {
    for (s, x) in f.slots.iter().zip(r) {
        match (s, x) {
            (
                Some(Slot {
                    kind: Kind::Table(_),
                    ..
                }),
                _,
            ) => {}
            (Some(s), Some(x)) if allowed(s.regs, x) => {}
            (None, None) => {}
            _ => return None,
        }
    }
    let dm = match f.dst {
        Dst::None => 1,
        Dst::Byte(m) | Dst::ByteKeep(m) | Dst::Temp(m) | Dst::Reg(m) | Dst::Internal(m) => m,
    };
    if !allowed(dm, d) {
        return None;
    }
    match &f.enc {
        Enc::Fixed(w) => Some(w.to_vec()),
        Enc::Template {
            words,
            a,
            b,
            c,
            dst,
        } => {
            let mut w = words.clone();
            for (bits, x) in [(a, r[0]), (b, r[1]), (c, r[2])] {
                if !bits.is_empty() && !put(&mut w, bits, x? as u32) {
                    return None;
                }
            }
            if !put(&mut w, dst, d as u32) {
                return None;
            }
            Some(w)
        }
        Enc::FragCvt => {
            let t = [
                "238f060400084080",
                "238f06040008400000050080",
                "038e020400084080",
                "038e82040008400000050080",
            ];
            let mut w = hex_words(t[d as usize]);
            put(&mut w, &F_C, r[2]? as u32);
            Some(w)
        }
        Enc::FragMovT { half, abs } => Some(frag_movt(d, *half, *abs)),
        Enc::FragFloat => frag_float(f, r, d),
    }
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

fn finish(mut v: u128, byte_odd: bool) -> Vec<u32> {
    let three = byte_odd || (v >> 64) as u32 & !(1 << 10) != 0;
    let n = if three { 3 } else { 2 };
    if three {
        v &= !(1 << 63);
    } else {
        v &= (1u128 << 64) - 1;
    }
    v |= 1 << (n * 32 - 1);
    (0..n).map(|i| (v >> (32 * i)) as u32).collect()
}

fn frag_movt(ch: u8, half: Option<bool>, abs: bool) -> Vec<u32> {
    let mut v: u128 = 0;
    for k in [0u32, 1, 9, 10, 11, 15, 17, 26, 43, 54, 74] {
        v |= 1 << k;
    }
    match half {
        None => {
            v |= (1 << 2) | (1 << 36);
            if abs {
                v |= 1 << 70;
            }
        }
        Some(high) => {
            v |= (1 << 35) | (1 << 36);
            v &= !(1 << 26);
            if high {
                v |= 1 << 79;
            }
        }
    }
    slot_bits(&mut v, ch);
    finish(v, ch & 1 == 1)
}

fn frag_float(f: &Form, r: Regs, d: u8) -> Option<Vec<u32>> {
    let mut v: u128 = 0;
    for k in [0u32, 9, 10, 26, 54, 74] {
        v |= 1 << k;
    }
    v |= match f.op {
        Op::FMul => 1 << 7,
        Op::FAdd => 1 << 13,
        Op::FFma => 0,
        Op::FMin => (1 << 13) | (1 << 17) | (1 << 44) | (1 << 53),
        Op::FMax => (1 << 13) | (1 << 17) | (1 << 44) | (1 << 53) | (1 << 48),
        _ => return None,
    };
    let kb = f.slots[1].map(|s| s.kind);
    let kc = f.slots[2].map(|s| s.kind);
    if kb != Some(Kind::Shared) {
        v |= (1 << 1) | (1 << 43);
    }
    match kc {
        Some(Kind::Temp) => v |= (1 << 2) | (1 << 36),
        Some(Kind::Shared) => {}
        _ => v |= (1 << 2) | (1 << 35),
    }
    let setf = |v: &mut u128, bits: &[u32], x: u32| {
        for (i, &b) in bits.iter().enumerate() {
            *v = *v & !(1u128 << b) | (((x >> i) & 1) as u128) << b;
        }
    };
    setf(&mut v, &F_A, r[0]? as u32);
    let mut clear: u128 = 0;
    for (k, x, in_b) in [(kb, r[1], true), (kc, r[2], false)] {
        let (field, hi): (&[u32], u32) = if in_b { (&F_B, 50) } else { (&F_C, 37) };
        match k {
            Some(Kind::Shared) => setf(&mut v, field, x? as u32),
            Some(Kind::Table(bits)) => {
                let &(_, idx, cls, _, _) = FRAG_K.iter().find(|t| t.0 == bits)?;
                setf(&mut v, field, idx & 7);
                setf(&mut v, &[hi], idx >> 3);
                let (on, off) = frag_markers(cls, in_b);
                for &b in on {
                    v |= 1 << b;
                }
                for &b in off {
                    clear |= 1 << b;
                }
            }
            _ => {}
        }
    }
    v &= !clear;
    if f.neg_a {
        v |= 1 << 47;
    }
    if f.neg_c {
        v |= 1 << 52;
    }
    let byte = !matches!(f.dst, Dst::Temp(_));
    if byte {
        slot_bits(&mut v, d);
    } else {
        v |= (1 << 3) | (1 << 5) | (1 << 8);
    }
    if matches!(f.dst, Dst::ByteKeep(_)) {
        v |= 1 << 75;
    }
    Some(finish(v, byte && d & 1 == 1))
}

/// Decode one group of `stage` with the catalogue alone: the form, source registers and destination whose encoding
/// equals `words`. Used by the group interpreter, so emitted bytes are executed as the table reads them.
pub fn decode(stage: Stage, words: &[u32]) -> Option<(&'static Form, Regs, u8)> {
    for f in catalogue().iter().filter(|f| f.stage == stage) {
        let fields: [&[u32]; 3] = match &f.enc {
            Enc::Template { a, b, c, .. } => [a, b, c],
            Enc::FragFloat => [&F_A, &F_B, &F_C],
            Enc::FragCvt => [&[], &[], &F_C],
            _ => [&[], &[], &[]],
        };
        let mut r: Regs = [None; 3];
        for i in 0..3 {
            r[i] = match f.slots[i] {
                None
                | Some(Slot {
                    kind: Kind::Table(_),
                    ..
                }) => None,
                // a temp slot without a field (fragment): its one register is fixed by the form
                Some(Slot {
                    kind: Kind::Temp,
                    regs,
                }) if fields[i].is_empty() || f.enc == Enc::FragFloat => {
                    Some(regs.trailing_zeros() as u8)
                }
                Some(_) => Some(get(words, fields[i]) as u8),
            };
        }
        let dm = match f.dst {
            Dst::None => 1,
            Dst::Byte(m) | Dst::ByteKeep(m) | Dst::Temp(m) | Dst::Reg(m) | Dst::Internal(m) => m,
        };
        for d in 0..64u8 {
            if (dm >> d) & 1 == 0 {
                continue;
            }
            if encode(f, r, d).as_deref() == Some(words) {
                return Some((f, r, d));
            }
        }
    }
    None
}
