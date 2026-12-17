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
}
