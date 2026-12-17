//! Interpreter of emitted groups. It does not look at how a program was built: it splits the words into groups
//! (bit 31 of a group's last word), decodes each one with the catalogue's field tables (`catalogue::decode`) and runs
//! it on a register file. Every group reads registers as they were before it (no forwarding is modelled).

use super::catalogue::{decode, Dst, Form, Kind, Op, Regs, Slot, Stage};

/// Split program words into groups.
pub fn groups(words: &[u32]) -> Vec<Vec<u32>> {
    let (mut g, mut c) = (vec![], vec![]);
    for &x in words {
        c.push(x);
        if x >> 31 == 1 {
            g.push(std::mem::take(&mut c));
        }
    }
    if !c.is_empty() {
        g.push(c);
    }
    g
}

#[derive(Clone, Debug, Default)]
pub struct State {
    /// Shared registers (f32/u32 bits).
    pub sh: Vec<u32>,
    /// Attribute registers (vertex).
    pub attr: Vec<u32>,
    /// Temporaries: fragment f32 temporary = 0; vertex t0/t1; kernel t = 0, Rn = n.
    pub temp: Vec<u32>,
    /// Vertex internal registers I0/I1 (written with bits 8+18, read with A bit 30 / B bit 34 / C bits 35-36).
    pub internal: Vec<u32>,
    /// Pixel bytes as the f32 values converted (before the unorm8 conversion).
    pub bytes: [Option<u32>; 4],
    pub packed: bool,
    pub ended: bool,
}

fn src(f: &Form, i: usize, r: Option<u8>, s: &State) -> Result<u32, String> {
    let Some(Slot { kind, .. }) = f.slots[i] else {
        return Ok(0);
    };
    let r = r.map(|x| x as usize);
    let rd = |v: &Vec<u32>, what: &str| {
        r.and_then(|r| v.get(r).copied())
            .ok_or_else(|| format!("{}: {what} register {r:?} not set", f.id))
    };
    match kind {
        Kind::Table(b) => Ok(b),
        Kind::Shared => rd(&s.sh, "shared"),
        Kind::Attr => rd(&s.attr, "attribute"),
        Kind::Temp => {
            if let super::catalogue::Enc::FragMovT { half: Some(_), .. } = f.enc {
                return Err(format!("{}: f16 half reads are not modelled", f.id));
            }
            if f.stage == Stage::Vertex {
                return rd(&s.internal, "internal");
            }
            rd(&s.temp, "temporary")
        }
    }
}

fn exec(f: &Form, r: Regs, d: u8, s: &mut State) -> Result<(), String> {
    let neg = |x: u32, n: bool| if n { x ^ 0x8000_0000 } else { x };
    let a = neg(src(f, 0, r[0], s)?, f.neg_a);
    let b = src(f, 1, r[1], s)?;
    let c = neg(src(f, 2, r[2], s)?, f.neg_c);
    let (fa, fb, fc) = (f32::from_bits(a), f32::from_bits(b), f32::from_bits(c));
    let res = match f.op {
        Op::FMul => (fa * fb).to_bits(),
        Op::FAdd => (fa + fc).to_bits(),
        Op::FFma => fa.mul_add(fb, fc).to_bits(),
        Op::FMin => fa.min(fc).to_bits(),
        Op::FMax => fa.max(fc).to_bits(),
        Op::FMov => {
            if f.abs {
                c & 0x7fff_ffff
            } else {
                c
            }
        }
        Op::IAdd => a.wrapping_add(b),
        Op::ISub => a.wrapping_sub(b),
        Op::IMul => a.wrapping_mul(b),
        Op::IShl if b >= 32 => return Err("shl by 32 or more".into()),
        Op::IShl => a << b,
        Op::IAnd => a & b,
        Op::FragPack => {
            if s.bytes.iter().any(|x| x.is_none()) || s.packed {
                return Err("G4 before all four bytes, or twice".into());
            }
            s.packed = true;
            return Ok(());
        }
        Op::FragEnd => {
            s.ended = true;
            return Ok(());
        }
    };
    match f.dst {
        Dst::Byte(_) | Dst::ByteKeep(_) => {
            if s.packed || s.bytes[d as usize].replace(res).is_some() {
                return Err(format!("byte {d} written twice or after G4"));
            }
        }
        Dst::Reg(_) if f.stage == Stage::Vertex => {
            if s.attr.len() <= d as usize {
                s.attr.resize(d as usize + 1, 0);
            }
            s.attr[d as usize] = res;
        }
        Dst::Internal(_) => {
            if s.internal.len() <= d as usize {
                s.internal.resize(d as usize + 1, 0);
            }
            s.internal[d as usize] = res;
        }
        Dst::Temp(_) | Dst::Reg(_) => {
            if s.temp.len() <= d as usize {
                s.temp.resize(d as usize + 1, 0);
            }
            s.temp[d as usize] = res;
        }
        Dst::None => {}
    }
    Ok(())
}

/// Run `words` of `stage` on `s`. Returns the forms executed, in order.
pub fn run(stage: Stage, words: &[u32], s: &mut State) -> Result<Vec<&'static str>, String> {
    let mut ids = vec![];
    for g in groups(words) {
        if s.ended {
            return Err("group after the end word".into());
        }
        let (f, r, d) =
            decode(stage, &g).ok_or_else(|| format!("group {:08x?} is not a catalogue form", g))?;
        exec(f, r, d, s)?;
        ids.push(f.id.as_str());
    }
    Ok(ids)
}
