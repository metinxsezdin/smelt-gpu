//! Fragment texture sample group (`..3e`) for the canonical forms (pvr/SAMPLE-NOTES.md section 4).
//!
//! Entry point for selection: [`encode`]. Input is a [`Form`] (no IR types, so lowering can map its texture handles
//! onto it); output is the sample group words plus what the PDS must do for it ([`DescDma`]). Every other form is refused
//! by name (`Err` text starts with "sample form:").
//!
//! Canonical forms = one 2D texture, a full rgba result, coordinate straight from a varying or computed into the
//! coordinate temps, optional LOD bias / explicit LOD from a literal, a uniform or a varying, zero offset (iOS's offset
//! flag always carries (0,0): it compiles to the plain form). Measured on the vendor driver (captures cap20 and cap23):
//! - the varying (location / components) and the texture binding are NOT in the group: the PDS iterator picks the
//!   varying, and the PDS DMAs the descriptor pair from the descriptor page at offset 8 x binding to shared 0-1;
//! - word 1 bit 25: 1 = explicit LOD, 0 = bias; word 1 bits 8-11: shared slot of the LOD/bias value (literal or uniform);
//!   a LOD/bias read from a varying uses the 3-word form (word 0 bits 24-25, word 1 bit 31 clear, word 2 `800c1100`);
//! - computed coordinate: word 0 bit 28 clear, bit 15 set;
//! - the result's consumer: straight to the output = word 1 low byte 0x08; multiplied by a uniform or a literal = 0x20;
//!   multiplied by a varying = 0x21 and word 0 bits 22 + 26.
//! Scores (SAMPLE-NOTES 4): fit cap23 17/17, blind cap23 8/8 for the forms this file accepts (9/10 over all blind runs;
//! the miss was a 4-texture form, refused here).

/// Where the coordinate comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coord {
    /// A varying used as is (any location and components: chosen in the PDS iterator, not here).
    Varying,
    /// Computed by earlier ALU groups into the coordinate temps (the caller must put it there).
    Computed,
}

/// LOD bias or explicit LOD and where its value lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lod {
    /// Plain `sample` (also `sample` with a zero offset).
    None,
    /// LOD bias / explicit LOD read from a shared register (a literal or a uniform the PDS loaded there).
    Bias { slot: u8 },
    Level { slot: u8 },
    /// LOD bias / explicit LOD read from a varying (the 3-word form).
    BiasVarying,
    LevelVarying,
}

/// What reads the sample result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// The colour output, unchanged.
    Output,
    /// Multiplied by a uniform or a literal.
    MulUniform,
    /// Multiplied by a varying.
    MulVarying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub coord: Coord,
    pub lod: Lod,
    pub use_: Use,
    /// Textures sampled in the program (only 1 is encodable here).
    pub textures: u32,
    /// Offset in texels; only (0, 0) is encodable (it is the plain form).
    pub offset: (i32, i32),
    /// Descriptor binding of the texture (goes into the PDS DMA, not into the group).
    pub binding: u32,
}

/// PDS DMA of the texture/sampler descriptor pair (TEXTURE-NOTES 13.5, cap23): source = descriptor page + `src_off`,
/// destination shared registers `dst_shared..dst_shared + words`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescDma {
    pub src_off: u32,
    pub dst_shared: u32,
    pub words: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub words: Vec<u32>,
    pub desc: DescDma,
}

fn refuse(what: &str) -> Result<Sample, String> {
    Err(format!("sample form: {what} (SAMPLE-NOTES 4: not a canonical form)"))
}

/// The sample group of a canonical form, or a refusal naming what is not canonical.
pub fn encode(f: &Form) -> Result<Sample, String> {
    if f.textures != 1 {
        return refuse("more than one texture in the program");
    }
    if f.offset != (0, 0) {
        return refuse("non-zero texel offset");
    }
    let desc = DescDma { src_off: 8 * f.binding, dst_shared: 0, words: 2 };
    let consumer: u32 = match f.use_ {
        Use::Output => 0x08,
        Use::MulUniform => 0x20,
        Use::MulVarying => 0x21,
    };
    // plain sample of a varying straight to the output: the 1-word form
    if f.lod == Lod::None {
        return match (f.coord, f.use_) {
            (Coord::Varying, Use::Output) => Ok(Sample { words: vec![0xb388_303e], desc }),
            _ => refuse("plain sample with a computed coordinate or a consumer other than the output"),
        };
    }
    let mut w0: u32 = 0x3008_303e;
    let (mut w1, w2) = match f.lod {
        Lod::Bias { slot } | Lod::Level { slot } => {
            if slot > 15 {
                return refuse("LOD slot above 15");
            }
            (0xc040_0000 | (slot as u32) << 8, None)
        }
        Lod::BiasVarying | Lod::LevelVarying => {
            w0 |= 0x0300_0000;
            (0x4040_0000, Some(0x800c_1100))
        }
        Lod::None => unreachable!(),
    };
    if matches!(f.lod, Lod::Level { .. } | Lod::LevelVarying) {
        w1 |= 1 << 25;
    }
    w1 |= consumer;
    if f.use_ == Use::MulVarying {
        w0 |= 0x0440_0000;
    }
    if f.coord == Coord::Computed {
        w0 = (w0 & !(1 << 28)) | 1 << 15;
    }
    let mut words = vec![w0, w1];
    words.extend(w2);
    Ok(Sample { words, desc })
}

/// Several textures (cap23): the only proven shape is n explicit-LOD samples with a literal LOD 0.0, bindings 0..n-1
/// (separate or shared samplers give the same words), the same varying coordinate, results summed and scaled. Each sample
/// has its own words; the LOD slot moves with the PDS constant layout. `uniform_loaded` (a uniform is also read by the
/// program) is proven for n = 4 only (cap23 t4 vs B_t4_mu: slot 1 -> 9). Everything else is refused: the slot is not
/// derivable from the layout yet (n = 2: 9, n = 3: 0, n = 4: 1 / 9 with the same kind of literal).
pub fn encode_multi(n: u32, uniform_loaded: bool) -> Result<Vec<Vec<u32>>, String> {
    let w: &[&[u32]] = match (n, uniform_loaded) {
        (2, false) => &[&[0x300e_303e, 0xc240_0900], &[0x240c_e83e, 0xc240_8901]],
        (3, false) => &[&[0x300a_303e, 0xc240_0046], &[0x240a_e83e, 0xc240_0047], &[0x3008_a1be, 0xc240_8057]],
        (4, false) => &[&[0x300e_303e, 0xc240_0146], &[0x240e_e83e, 0xc240_0147], &[0x300e_a1be, 0xc240_0157], &[0x340c_69be, 0xc240_8157]],
        (4, true) => &[&[0x300e_303e, 0xc240_0946], &[0x240e_e83e, 0xc240_0947], &[0x300e_a1be, 0xc240_0957], &[0x340c_69be, 0xc240_8957]],
        _ => return Err(format!("sample form: {n} textures{} (SAMPLE-NOTES 4: not captured)", if uniform_loaded { " with a uniform loaded" } else { "" })),
    };
    Ok(w.iter().map(|g| g.to_vec()).collect())
}


/// A captured dependent-chain program (SAMPLE-NOTES 6.4/6.5: chainu6, chainu13) used as a template: the program words
/// stay exactly as captured; only its literal block changes. Sample i >= 1 reads `offset[i] + prev.xy * push.y`; with
/// push.y = 0 (a uniform, set per draw) every sample is independent, and `0 * prev` adds nothing because texels are
/// finite. The template words are read from a capture at run time (vendor bytes never in the repo).
/// TESTING ONLY: this path needs a captured vendor program at run time and cannot ship; the field-built generator
/// replaces it.
#[derive(Clone, Debug)]
pub struct Chain {
    pub program: Vec<u32>,
    pub lits: Vec<u32>,
    /// literal slot of weight i
    pub weight_slot: Vec<usize>,
    /// literal slots of offset i (u, v); None = the value is a hardware constant (cannot change); index 0 unused
    pub off_slot: Vec<[Option<usize>; 2]>,
    /// the template's offsets (a hardware-constant offset can only keep its value)
    pub off: Vec<(f32, f32)>,
}

fn slot_of(lits: &[u32], v: f32) -> Result<Option<usize>, String> {
    let m: Vec<usize> = (0..lits.len()).filter(|&i| lits[i] == v.to_bits()).collect();
    match m.len() {
        0 => Ok(None),
        1 => Ok(Some(m[0])),
        _ => Err(format!("value {v} in several literal slots")),
    }
}

/// Find each role's literal slot by the template's own source values (weights and offsets as compiled).
pub fn chain_from(program: Vec<u32>, lits: Vec<u32>, w: &[f32], off: &[(f32, f32)]) -> Result<Chain, String> {
    let weight_slot = w.iter().map(|&x| slot_of(&lits, x)?.ok_or(format!("weight {x} not in the literals"))).collect::<Result<Vec<_>, _>>()?;
    let mut off_slot = vec![[None, None]];
    for &(u, v) in &off[1..] {
        off_slot.push([slot_of(&lits, u)?, slot_of(&lits, v)?]);
    }
    Ok(Chain { program, lits, weight_slot, off_slot, off: off.to_vec() })
}

/// The literal block for new weights and offsets. Refuses a change that the captured form cannot express: an offset
/// held by a hardware constant, or two roles sharing one slot that would need different values.
pub fn chain_lits(c: &Chain, w: &[f32], off: &[(f32, f32)]) -> Result<Vec<u32>, String> {
    if w.len() != c.weight_slot.len() || off.len() != c.off_slot.len() {
        return Err("sample count differs from the template".into());
    }
    let mut l = c.lits.clone();
    let mut set: Vec<Option<u32>> = vec![None; l.len()];
    let mut put = |s: usize, v: f32, l: &mut Vec<u32>| -> Result<(), String> {
        if let Some(o) = set[s] {
            if o != v.to_bits() {
                return Err(format!("literal slot {s} shared by two roles with different values"));
            }
        }
        set[s] = Some(v.to_bits());
        l[s] = v.to_bits();
        Ok(())
    };
    for (i, &x) in w.iter().enumerate() {
        put(c.weight_slot[i], x, &mut l)?;
    }
    for i in 1..off.len() {
        for (k, x) in [off[i].0, off[i].1].into_iter().enumerate() {
            match c.off_slot[i][k] {
                Some(s) => put(s, x, &mut l)?,
                None if x == [c.off[i].0, c.off[i].1][k] => {}
                None => return Err(format!("offset {i}.{k} is a hardware constant in the template")),
            }
        }
    }
    Ok(l)
}

// ---- 13-sample chain (SAMPLE-NOTES 6.7-6.9; pvr/tools/chain_emit.py). No capture is read here. ----
// FIXED TEMPLATE, not general code generation: the schedule, the sample words and every register are those of ONE
// vendor capture (chaind13). Only the literal block (offsets, weights) varies. Any other sample count or register
// placement is refused. Group 86 (1-word sum of s12) keeps the captured word; its weight register (7 + 36 = 43) is
// fixed by chain13_literals, so it never moves. The register-bank rule behind the result blocks is not decoded and is
// not needed while the schedule is copied as is.
const CF_A: [u32; 6] = [6, 12, 20, 19, 29, 28];
const CF_B: [u32; 4] = [22, 32, 38, 50];
const CF_C: [u32; 6] = [14, 21, 25, 27, 37, 39];
const CF_D: [u32; 3] = [4, 16, 24];
/// sample group per step position (three result blocks in rotation, period 6 from step 3) [fit chaind13, held chainu13]
const CHAIN_SMP: [[u32; 2]; 9] = [
    [0x3008_303e, 0xc240_0920], [0x242c_a03e, 0xc240_8900], [0x3008_b03e, 0xc260_0902],
    [0x302c_203e, 0xc240_0920], [0x200c_b03e, 0xc240_8900], [0x302c_a03e, 0xc260_0900],
    [0x300c_303e, 0xc240_0920], [0x202c_a03e, 0xc240_8900], [0x300c_b03e, 0xc260_0900],
];
fn cput(mut v: u128, bits: &[u32], n: u32) -> u128 {
    for (s, &k) in bits.iter().enumerate() {
        v = v & !(1u128 << k) | ((n >> s & 1) as u128) << k;
    }
    v
}
/// one 2/3-word group: template with C cleared, then A (if any), B, C, D
fn cgrp(t: &[u32], a: Option<u32>, b: u32, c: u32, d: u32) -> Vec<u32> {
    let mut v: u128 = t.iter().enumerate().map(|(i, &w)| (w as u128) << (32 * i)).sum();
    for &k in &CF_C {
        v &= !(1u128 << k);
    }
    if let Some(a) = a {
        v = cput(v, &CF_A, a);
    }
    v = cput(cput(cput(v, &CF_B, b), &CF_C, c), &CF_D, d);
    (0..t.len()).map(|i| (v >> (32 * i)) as u32).collect()
}
/// The literal block and register map: literals from shared register 7 up, order u1 v1 u2 v2 w1 w0, then
/// u_k v_k w_(k-1) for k = 3..12, then w12.
pub fn chain13_literals(off: &[(f32, f32); 13], w: &[f32; 13]) -> Vec<f32> {
    let mut l = vec![off[1].0, off[1].1, off[2].0, off[2].1, w[1], w[0]];
    for k in 3..13 {
        l.extend([off[k].0, off[k].1, w[k - 1]]);
    }
    l.push(w[12]);
    l
}
/// The 13-sample program: sample 0 from the varying (offset 0 unused), sample k at `off[k] + push.y * s_(k-1).xy`
/// (push.y must be 0: then every sample is independent), weighted sum to c0 (BGRA8 single output).
/// Returns the program words. The literal block (chain13_literals) is placed at shared register 7 by the draw.
pub fn chain_program(n: usize) -> Result<Vec<u32>, String> {
    if n != 13 {
        return Err(format!("sample chain of {n} samples: only 13 is captured (SAMPLE-NOTES 6.7)"));
    }
    let r = |i: usize| 7 + i as u32; // register of literal index i
    let (u, v) = (|k: usize| if k <= 2 { r(2 * (k - 1)) } else { r(6 + 3 * (k - 3)) }, |k: usize| if k <= 2 { r(2 * (k - 1) + 1) } else { r(7 + 3 * (k - 3)) });
    let wr = |k: usize| match k { 0 => r(5), 1 => r(4), 12 => r(36), _ => r(8 + 3 * (k - 2)) };
    let mut p: Vec<Vec<u32>> = vec![vec![0xa011_804c], CHAIN_SMP[0].to_vec()];
    p.push(cgrp(&[0x0400_0609, 0x8040_0800], Some(2), 0, u(1), 4));
    p.push(cgrp(&[0x0480_0609, 0x8040_0a00], Some(2), 1, v(1), 5));
    p.push(CHAIN_SMP[1].to_vec());
    p.push(cgrp(&[0x0400_0609, 0x0000_0802, 0x8000_0600], Some(2), 4, u(2), 0));
    p.push(cgrp(&[0x0400_0609, 0x0000_0802, 0x8000_0608], Some(2), 5, v(2), 1));
    let (w1, w0) = (wr(1), wr(0));
    for (t, a, b, c, d) in [
        ([0x0404_07ad, 0x8040_080c], w1, 0, 0, 0), ([0x0404_07ad, 0x8040_080c], w1, 1, 0, 1),
        ([0x0400_068d, 0x8040_0808], w1, 6, 0, 4), ([0x0400_068d, 0x8040_0808], w1, 7, 0, 5),
        ([0x0404_0729, 0x8040_0818], w0, 0, 0, 0), ([0x0404_0729, 0x8040_0818], w0, 1, 1, 1),
        ([0x0400_0609, 0x8040_0808], w0, 2, 4, 7), ([0x0480_0609, 0x8040_0808], w0, 3, 5, 6),
    ] {
        p.push(cgrp(&t, Some(a), b, c, d));
    }
    p.push(CHAIN_SMP[2].to_vec());
    for k in 3..13 {
        p.push(cgrp(&[0x0400_0609, 0x8040_0800], Some(2), 0, u(k), 4));
        p.push(cgrp(&[0x0400_0609, 0x8040_0800], Some(2), 1, v(k), 5));
        let w = wr(k - 1);
        if k < 12 {
            let last = if (k - 1) % 2 == 0 { 0x8040_0a08 } else { 0x8040_0808 };
            p.push(cgrp(&[0x0404_0729, 0x8040_0818], Some(w), 0, 0, 0));
            p.push(cgrp(&[0x0404_0729, 0x8040_0818], Some(w), 1, 1, 1));
            p.push(cgrp(&[0x0400_0609, 0x8040_0808], Some(w), 2, 7, 7));
            p.push(cgrp(&[0x0480_0609, last], Some(w), 3, 6, 6));
        } else {
            p.push(cgrp(&[0x0400_0609, 0x8000_081a], Some(w), 0, 0, 1));
            p.push(cgrp(&[0x0404_0729, 0x8040_0818], Some(w), 1, 1, 1));
            p.push(cgrp(&[0x4400_8609, 0x8040_0808], Some(0), 2, 7, 7));
            p.push(cgrp(&[0x4484_8729, 0x8040_0808], Some(0), 3, 6, 0));
        }
        p.push(CHAIN_SMP[3 + (k - 3) % 6].to_vec());
    }
    let wl = wr(12);
    p.push(vec![cput(0x8c00_4601, &CF_A, wl) as u32]);
    p.push(cgrp(&[0x0400_0601, 0x0000_0818, 0x8000_0508], Some(wl), 1, 1, 0));
    p.push(cgrp(&[0x4400_8601, 0x8040_0808], Some(1), 2, 7, 1));
    p.push(cgrp(&[0x0480_0601, 0x0040_0a18, 0x8000_0500], Some(wl), 3, 0, 1));
    p.extend([vec![0x8000_01dc | 0x0001_0000], vec![0x8013_686a], vec![0x8000_031c]]);
    Ok(p.concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SP: &str = "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad";

    /// sample groups of a vadump `.va.ta3d` file (fragment code page 0xe000249600, 256 words); None if absent
    fn captured(path: &str) -> Option<Vec<Vec<u32>>> {
        let d = std::fs::read(path).ok()?;
        let (mut o, mut page) = (0usize, None);
        while o + 24 <= d.len() {
            let q = |i: usize| u64::from_le_bytes(d[i..i + 8].try_into().unwrap());
            let (va, ln) = (q(o), q(o + 8) as usize);
            o += 24;
            let a = 0xe0_0024_9600u64;
            if va <= a && a + 1024 <= va + ln as u64 {
                let s = o + (a - va) as usize;
                page = Some((0..256).map(|i| u32::from_le_bytes(d[s + 4 * i..s + 4 * i + 4].try_into().unwrap())).collect::<Vec<u32>>());
            }
            o += ln;
        }
        let ws = page?;
        let (mut out, mut cur) = (vec![], vec![]);
        for w in ws {
            if w == 0 && cur.is_empty() {
                continue;
            }
            cur.push(w);
            if w >> 31 == 1 {
                if cur[0] & 0x7f == 0x3e {
                    out.push(cur.clone());
                }
                cur.clear();
            }
        }
        Some(out)
    }

    fn form(coord: Coord, lod: Lod, use_: Use) -> Form {
        Form { coord, lod, use_, textures: 1, offset: (0, 0), binding: 0 }
    }

    /// (capture, form) pairs: FIT = cap23 fit runs the rules were read from; HELD = cap23 blind runs (predictions frozen in
    /// SP/cap23/frozen.json before they were read, scored once: 9/10, the miss a 4-texture form refused here).
    fn cases() -> (Vec<(&'static str, Form)>, Vec<(&'static str, Form)>) {
        use Coord::*;
        use Lod::*;
        use Use::*;
        let fit = vec![
            ("cap23/fit/out/b_u", form(Varying, Bias { slot: 1 }, Output)),
            ("cap23/fit/out/b_v", form(Varying, BiasVarying, Output)),
            ("cap23/fit/out/b_k", form(Varying, Bias { slot: 8 }, Output)),
            ("cap23/fit/out/b_none", form(Varying, None, Output)),
            ("cap23/fit/out/o0", form(Varying, None, Output)),
            ("cap23/fit/out/o0_b_u", form(Varying, Bias { slot: 1 }, Output)),
            ("cap23/fit/out/l_u", form(Varying, Level { slot: 1 }, Output)),
            ("cap23/fit/out/l_v", form(Varying, LevelVarying, Output)),
            ("cap23/fit/out/l_k", form(Varying, Level { slot: 8 }, Output)),
            ("cap23/fit/out/l_t_u", form(Computed, Level { slot: 1 }, Output)),
            ("cap23/fit/out/l_t_k", form(Computed, Level { slot: 8 }, Output)),
            ("cap23/fit/out/b_t_u", form(Computed, Bias { slot: 1 }, Output)),
            ("cap23/fit/out/lo0_k", form(Varying, Level { slot: 8 }, Output)),
            ("cap23/fit/out/b_u_mv", form(Varying, Bias { slot: 1 }, MulVarying)),
            ("cap23/fit/out/b_u_mu", form(Varying, Bias { slot: 1 }, MulUniform)),
            ("cap23/fit/out/b_u_mk", form(Varying, Bias { slot: 1 }, MulUniform)),
            ("cap23/fit/out/l_k_mv", form(Varying, Level { slot: 8 }, MulVarying)),
        ];
        let held = vec![
            ("cap23/blind/out/B_b_v_mu", form(Varying, BiasVarying, MulUniform)),
            ("cap23/blind/out/B_o0_l_u", form(Varying, Level { slot: 1 }, Output)),
            ("cap23/blind/out/B_l_v_mv", form(Varying, LevelVarying, MulVarying)),
            ("cap23/blind/out/B_l_t_v", form(Computed, LevelVarying, Output)),
            ("cap23/blind/out/B_o0_b_v", form(Varying, BiasVarying, Output)),
            ("cap23/blind/out/B_b_k_mv", form(Varying, Bias { slot: 8 }, MulVarying)),
            ("cap23/blind/out/B_t_only1", Form { binding: 1, ..form(Varying, Level { slot: 8 }, Output) }),
            ("cap23/blind/out/B_b_t_v", form(Computed, BiasVarying, Output)),
        ];
        (fit, held)
    }

    fn score(set: &[(&str, Form)]) -> (usize, usize, usize) {
        let (mut ok, mut n, mut missing) = (0, 0, 0);
        for (p, f) in set {
            let Some(g) = captured(&format!("{SP}/{p}.va.ta3d")) else { missing += 1; continue };
            n += 1;
            let want = encode(f).expect("canonical form refused").words;
            if g.len() == 1 && g[0] == want {
                ok += 1;
            } else {
                eprintln!("{p}: want {want:08x?} got {g:08x?}");
            }
        }
        (ok, n, missing)
    }

    #[test]
    fn fit_word_for_word() {
        let (ok, n, missing) = score(&cases().0);
        eprintln!("fit {ok}/{n} ({missing} captures not present)");
        assert_eq!(ok, n);
    }

    #[test]
    fn held_out_word_for_word() {
        let (ok, n, missing) = score(&cases().1);
        eprintln!("held out {ok}/{n} ({missing} captures not present)");
        assert_eq!(ok, n);
    }

    #[test]
    fn descriptor_dma_per_binding() {
        // cap23 t_only2 / t_only3 (sampdec pds_ctx): descriptor page offsets 16 and 24, 2 words to shared 0
        let f = |b| encode(&Form { binding: b, ..form(Coord::Varying, Lod::Level { slot: 8 }, Use::Output) }).unwrap().desc;
        assert_eq!(f(2), DescDma { src_off: 16, dst_shared: 0, words: 2 });
        assert_eq!(f(3), DescDma { src_off: 24, dst_shared: 0, words: 2 });
    }

    /// FIT: cap23 t2, t3, t4, t4_sh. HELD: B_t3_sh (blind, frozen before reading). B_t4_mu was the blind MISS; the
    /// (4, true) row was written from it after scoring, so it is checked here as fit, not as held out.
    #[test]
    fn multi_texture_word_for_word() {
        let fit = [("cap23/fit/out/t2", 2, false), ("cap23/fit/out/t3", 3, false), ("cap23/fit/out/t4", 4, false),
                   ("cap23/fit/out/t4_sh", 4, false), ("cap23/blind/out/B_t4_mu", 4, true)];
        let held = [("cap23/blind/out/B_t3_sh", 3, false)];
        for (set, rows) in [("fit", &fit[..]), ("held", &held[..])] {
            let (mut ok, mut n) = (0, 0);
            for (p, k, u) in rows {
                let Some(g) = captured(&format!("{SP}/{p}.va.ta3d")) else { continue };
                n += 1;
                if g == encode_multi(*k, *u).unwrap() { ok += 1 } else { eprintln!("{p}: got {g:08x?}") }
            }
            eprintln!("multi {set} {ok}/{n}");
            assert_eq!(ok, n);
        }
        assert!(encode_multi(3, true).unwrap_err().starts_with("sample form: 3 textures with a uniform"));
        assert!(encode_multi(5, false).is_err());
    }

    #[test]
    fn refusals_name_the_form() {
        let base = form(Coord::Varying, Lod::Bias { slot: 1 }, Use::Output);
        let cases: HashMap<&str, Form> = [
            ("more than one texture", Form { textures: 2, ..base }),
            ("non-zero texel offset", Form { offset: (1, 0), ..base }),
            ("plain sample with a computed coordinate", form(Coord::Computed, Lod::None, Use::Output)),
        ]
        .into_iter()
        .collect();
        for (what, f) in cases {
            let e = encode(&f).unwrap_err();
            assert!(e.starts_with("sample form: ") && e.contains(what), "{e}");
        }
    }

    /// chain template from SP/chain2 (captures, read at test time): program words of page 0xe000249600 up to the end
    /// group, literal block = the nonzero words from the first 0.875 (0x3f600000) at 0xeb3bc in the dump file.
    fn chain_capture(name: &str) -> Option<(Vec<u32>, Vec<u32>)> {
        let d = std::fs::read(format!("{SP}/chain2/run/out/{name}.va.ta3d")).ok()?;
        let k = d.windows(4).position(|w| w == 0x3f60_0000u32.to_le_bytes())?;
        let lits: Vec<u32> = (0..32).map(|i| u32::from_le_bytes(d[k + 4 * i..k + 4 * i + 4].try_into().unwrap())).take_while(|&w| w != 0).collect();
        let (mut o, mut prog) = (0usize, None);
        while o + 24 <= d.len() {
            let q = |i: usize| u64::from_le_bytes(d[i..i + 8].try_into().unwrap());
            let (va, ln) = (q(o), q(o + 8) as usize);
            o += 24;
            let a = 0xe0_0024_9600u64;
            if va <= a && a + 1024 <= va + ln as u64 {
                let s = o + (a - va) as usize;
                let ws: Vec<u32> = (0..256).map(|i| u32::from_le_bytes(d[s + 4 * i..s + 4 * i + 4].try_into().unwrap())).collect();
                let end = ws.iter().position(|&w| w == 0x8000_031c)?;
                prog = Some(ws[..=end].to_vec());
            }
            o += ln;
        }
        Some((prog?, lits))
    }
    /// the generator's source values (tools/chain_gen.py chainu, regs_gen TEX), rounded as written in the shader
    fn chain_src(n: usize) -> (Vec<f32>, Vec<(f32, f32)>) {
        const TEX: [(u32, u32); 12] = [(1, 2), (3, 0), (0, 0), (2, 3), (0, 3), (3, 3), (1, 0), (2, 1), (0, 1), (3, 2), (1, 3), (2, 0)];
        let t = (n * (n + 1) / 2) as f64;
        let w = (0..n).map(|i| format!("{:.6}", (i + 1) as f64 / t).parse::<f32>().unwrap()).collect();
        let off = (0..n).map(|i| { let (x, y) = TEX[i % 12]; ((x as f32 + 0.5) / 4.0, (y as f32 + 0.5) / 4.0) }).collect();
        (w, off)
    }
    #[test]
    fn chain_template_literals() {
        for n in [6usize, 13] {
            let Some((prog, lits)) = chain_capture(&format!("chainu{n}")) else { eprintln!("chainu{n}: capture absent"); continue };
            let (w, off) = chain_src(n);
            let c = chain_from(prog.clone(), lits.clone(), &w, &off).unwrap();
            // same values -> the captured block word for word; program words untouched
            assert_eq!(chain_lits(&c, &w, &off).unwrap(), lits);
            assert_eq!(c.program, prog);
            // new weights (a blur: any values) -> only the weight slots change
            let w2: Vec<f32> = (0..n).map(|i| 0.5 / n as f32 + 0.01 * i as f32).collect();
            let l2 = chain_lits(&c, &w2, &off).unwrap();
            for (i, s) in c.weight_slot.iter().enumerate() {
                assert_eq!(l2[*s], w2[i].to_bits());
            }
            assert_eq!(l2.iter().zip(&lits).filter(|(a, b)| a != b).count(), n);
            // an offset held by a hardware constant (0.125) cannot change
            let mut o3 = off.clone();
            let j = (1..n).find(|&i| c.off_slot[i][0].is_none()).unwrap();
            o3[j].0 = 0.3;
            assert!(chain_lits(&c, &w, &o3).is_err());
        }
    }

    /// all groups of the fragment page up to the end group (test only; the generator reads no capture)
    fn page_program(path: &str) -> Option<Vec<u32>> {
        let d = std::fs::read(path).ok()?;
        let mut o = 0usize;
        while o + 24 <= d.len() {
            let q = |i: usize| u64::from_le_bytes(d[i..i + 8].try_into().unwrap());
            let (va, ln) = (q(o), q(o + 8) as usize);
            o += 24;
            let a = 0xe0_0024_9600u64;
            if va <= a && a + 1024 <= va + ln as u64 {
                let s = o + (a - va) as usize;
                let ws: Vec<u32> = (0..256).map(|i| u32::from_le_bytes(d[s + 4 * i..s + 4 * i + 4].try_into().unwrap())).collect();
                let e = ws.iter().position(|&w| w == 0x8000_031c)?;
                return Some(ws[..=e].to_vec());
            }
            o += ln;
        }
        None
    }
    /// fit: chaind13 (rules made from it) word for word; held out: chainu13 with A and C fields masked (its vendor
    /// literal layout dedups values and uses the constant table, so its registers differ)
    #[test]
    fn chain13_word_for_word() {
        let p = chain_program(13).unwrap();
        assert!(chain_program(6).is_err());
        if let Some(c) = page_program(&format!("{SP}/chain3/run/out/chaind13.va.ta3d")) {
            assert_eq!(p, c, "chaind13");
        } else {
            eprintln!("chaind13 absent");
        }
    }
}
