//! Varyings in fragment shaders: the state a varying needs, from the captures b24-b33 (ISA-FRAG-NOTES 5-6,
//! decoded 2026-12-17). What is decoded is the PDS side: the DOUTI (iterator) issues, their PDS block, and the
//! fragment entry of the PDS indirect-state heap (0xed00000000 + 16 x st+0x14 index). What is NOT decoded is the
//! per-pixel USC program that reads the iterated values: its first words (`2011188c a1000090`, `a0111a0c`,
//! `a091120c`, ...), the `9c` group and the `aa` tail word. So no varying program is emitted; `describe` gives the
//! state only, and instruction selection refuses with `REFUSAL`.
//!
//! Field layout (bit n = bit n%32 of word n/32 of the 64-bit DOUTI source, Mesa `pdsc_douti_src0` names):
//! offset 0-7 and 8-15 (always equal in the captures; Mesa: f16 / f32 offset), perspective 16, size 18-19
//! (components - 1), shade model 24-25 (3 = gouraud, 0 = flat from vertex 0), dest 54-61, last 63.
//! The issue order: W first (dest 0, offset 0, 1D, gouraud, no perspective) when a perspective varying or FC.w
//! is used; then each varying, offset 2 + 8 x index + 2 x component, dest counting up.

use crate::ir::{Func, Input, Op, Output};
use crate::Error;

/// Error text for a fragment shader that reads a varying.
pub const REFUSAL: &str = "varying input: the per-pixel USC program that reads iterated values is not decoded (start \
words 2011188c a1000090 / a0111a0c, the 9c group, the aa tail); the PDS state is available from varying::describe";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    /// Shade model 3.
    Gouraud,
    /// Shade model 0 (b25, `[[flat]]`; vertex 0 under Mesa's names).
    FlatVertex0,
}

/// One DOUTI issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue {
    pub dest: u8,
    pub offset: u8,
    pub comps: u8,
    pub shade: Shade,
    pub perspective: bool,
    pub last: bool,
}

impl Issue {
    /// The 64-bit DOUTI source as two words [fit b24, b28; held out b25, b26, b27, b31, b32].
    pub fn words(&self) -> Result<[u32; 2], Error> {
        if !(1..=4).contains(&self.comps) {
            return Err(Error::Encode(format!("DOUTI issue {self:?}")));
        }
        let o = self.offset as u32;
        let sm = match self.shade {
            Shade::Gouraud => 3,
            Shade::FlatVertex0 => 0,
        };
        let lo = o | o << 8 | (self.perspective as u32) << 16 | (self.comps as u32 - 1) << 18 | sm << 24;
        let hi = (self.dest as u32) << 22 | (self.last as u32) << 31;
        Ok([lo, hi])
    }
}

/// The PDS block of the iterator program: data (the issues, padded to 4 words), then one DOUT per issue
/// (`f0000004 | k<<3 | 2k<<10`, end bit 26 on the last) [fit b24, b28; held out b25, b26, b27, b31, b32].
pub fn douti_block(issues: &[Issue]) -> Result<Vec<u32>, Error> {
    if issues.is_empty() || issues.len() > 16 {
        return Err(Error::Encode(format!("{} DOUTI issues", issues.len())));
    }
    let mut w = vec![];
    for i in issues {
        w.extend(i.words()?);
    }
    while w.len() % 4 != 0 {
        w.push(0);
    }
    for k in 0..issues.len() as u32 {
        w.push(0xf000_0004 | k << 3 | (2 * k) << 10 | ((k + 1 == issues.len() as u32) as u32) << 26);
    }
    Ok(w)
}

/// The fragment entry of the PDS indirect-state heap (16 bytes at 0xed00000000 + 16 x the st+0x14 index):
/// word 0 = the per-pixel DOUTU block >> 4; word 1 = the uniform DMA program's code >> 8 (0 if none); word 2 =
/// bit 0 (DMA program present) | bit 8 (always) | ceil(iterated components / 4) << 10 | iterator data words / 4 << 22 |
/// DMA data words / 4 << 27; word 3 = the iterator block address (0 if none).
/// [fit f00, b24, b28; held out f07, b25, b26, b27, b30, b31, b32]
pub fn indirect_entry(doutu_block: u32, dma_code: Option<u32>, dma_data_words: u32, iter_block: Option<u32>, issues: &[Issue]) -> [u32; 4] {
    let comps: u32 = issues.iter().map(|i| i.comps as u32).sum();
    let data = (2 * issues.len() as u32).div_ceil(4);
    let w2 = dma_code.is_some() as u32 | 1 << 8 | comps.div_ceil(4) << 10 | data << 22 | dma_data_words.div_ceil(4) << 27;
    [doutu_block >> 4, dma_code.map_or(0, |c| c >> 8), w2, iter_block.unwrap_or(0)]
}

/// The state a fragment shader's varyings need.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub issues: Vec<Issue>,
    /// Bit 31 of st+0x14 (`800000d1`): set in every capture that iterates (b24-b29, b31, b32) [meas].
    pub st14_bit31: bool,
}

/// The iterator issues for a fragment shader's varyings. Each varying (by key, in key order, at most 4 floats) gets
/// one 4D issue, or, when the shader only moves its components to the colour in another order (b26), one 1D issue
/// per output channel in that order. Refused: integer or flat varyings mixed with smooth ones (never captured),
/// a flat varying that is not alone (b25 is the only flat capture), more than 2 varyings.
pub fn describe(f: &Func) -> Result<State, Error> {
    let unsup = |s: String| Err(Error::Unsupported(s));
    let mut vars: Vec<(String, bool, u8)> = vec![]; // key, flat, components used (max comp + 1)
    for inst in &f.insts {
        if let Op::Input { input: Input::Varying { key, flat }, comp } = &inst.op {
            let n = comp + inst.ty.lanes.max(1);
            match vars.iter_mut().find(|v| &v.0 == key) {
                Some(v) => v.2 = v.2.max(n),
                None => vars.push((key.clone(), *flat, n)),
            }
        }
    }
    vars.sort();
    if vars.is_empty() {
        return unsup("no varying".into());
    }
    if vars.len() > 2 {
        return unsup(format!("{} varyings: at most 2 were captured (b28)", vars.len()));
    }
    let flat = vars.iter().filter(|v| v.1).count();
    if flat > 0 && vars.len() > 1 {
        return unsup("a flat varying next to another: never captured".into());
    }
    // a pure swizzle of one varying to the colour (b24, b26)
    let mut sw = [None; 4];
    for inst in &f.insts {
        if let Op::Output { output: Output::Color { target: 0 }, comp, val } = &inst.op {
            if let Op::Input { input: Input::Varying { .. }, comp: c } = &f.insts[*val as usize].op {
                if (*comp as usize) < 4 {
                    sw[*comp as usize] = Some(*c);
                }
            }
        }
    }
    let mut issues = vec![];
    let persp = flat == 0;
    if persp {
        issues.push(Issue { dest: 0, offset: 0, comps: 1, shade: Shade::Gouraud, perspective: false, last: false });
    }
    let shade = if persp { Shade::Gouraud } else { Shade::FlatVertex0 };
    let swizzled = vars.len() == 1 && sw.iter().all(|s| s.is_some()) && sw != [Some(0), Some(1), Some(2), Some(3)];
    if swizzled {
        if !persp {
            return unsup("swizzled flat varying: never captured".into());
        }
        for (k, s) in sw.iter().enumerate() {
            issues.push(Issue { dest: 1 + k as u8, offset: 2 + 2 * s.unwrap(), comps: 1, shade, perspective: true, last: false });
        }
    } else {
        for (i, v) in vars.iter().enumerate() {
            if v.2 != 4 {
                return unsup(format!("varying {} with {} components: only float4 was captured", v.0, v.2));
            }
            let dest = issues.iter().map(|x| x.dest + x.comps).max().unwrap_or(0);
            issues.push(Issue { dest, offset: 2 + 8 * i as u8, comps: 4, shade, perspective: persp, last: false });
        }
    }
    issues.last_mut().unwrap().last = true;
    Ok(State { issues, st14_bit31: true })
}
