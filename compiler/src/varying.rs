//! Varyings in fragment shaders: the PDS state a varying needs (ISA-FRAG-NOTES 5-6) and the per-pixel USC program
//! that reads the iterated values (pvr/TARGET4-NOTES.md rules I1, I2, D1; captures cap7 and cap2 b24-b29).
//!
//! PDS side [fit b24, b28; held out b25-b27, b31, b32]: the DOUTI (iterator) issues, their PDS block, and the fragment
//! entry of the PDS indirect-state heap (0xed00000000 + 16 x st+0x14 index).
//! Field layout (bit n = bit n%32 of word n/32 of the 64-bit DOUTI source, Mesa `pdsc_douti_src0` names):
//! offset 0-7 and 8-15 (always equal in the captures; Mesa: f16 / f32 offset), perspective 16, size 18-19
//! (components - 1), shade model 24-25 (3 = gouraud, 0 = flat from vertex 0), dest 54-61, last 63.
//! The issue order: W first (dest 0, offset 0, 1D, gouraud, no perspective) when a perspective varying or FC.w
//! is used; then each varying, offset 2 + 8 x index + 2 x component, dest counting up. A no_perspective varying has no
//! W issue: one issue dest 0, perspective 0 (`030c0202 80000000`, rule D1) [fit k20; held out k16, k17, k22, k24, k27].
//!
//! USC side (`select_pixel`), two forms, both one varying of 4 components:
//! - move (`colour = v`, any order: the order is in the issues, b26): `2000188c | p a1000090`, then constant words;
//! - multiply (`colour.k = v.k * u.j`, u a uniform float): start word `a0001a0c | p`, one float ALU group per channel
//!   (A = the uniform's shared register, B = the iterated component, rule I2), then constant words.
//!
//! `p` = bits 16 and 20 of the start word = perspective iteration (rule I1; bit 20 alone = W used, b31, one sample).
//! Bit 7 of the start word = f16 iteration with packed f16 groups (k25, k29, k30): **not emitted** (fields not decoded);
//! half shaders are lowered to f32 (lower.rs) and get the f32 form.
//! Constant words (never vary across the captures that have the form, meaning UNKNOWN) are named `*_TAIL`.

use crate::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage};
use crate::isel::BlockWord;
use crate::Error;

/// Error text for a per-draw fragment program (isel::select_fragment) that reads a varying.
pub const REFUSAL: &str =
    "varying input in the per-draw fragment program: varyings are read by the per-pixel program, \
use varying::select_pixel";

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
        let lo =
            o | o << 8 | (self.perspective as u32) << 16 | (self.comps as u32 - 1) << 18 | sm << 24;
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
        w.push(
            0xf000_0004 | k << 3 | (2 * k) << 10 | ((k + 1 == issues.len() as u32) as u32) << 26,
        );
    }
    Ok(w)
}

/// **Not for programs that sample with a bias or take derivatives:** their word 2 has bit 9 where this has bit 8 (all 220
/// captures of cap23 and learn3-5 whose level comes from derivatives; the 22 with an explicit level have bit 8). Only tests call this.
/// The fragment entry of the PDS indirect-state heap (16 bytes at 0xed00000000 + 16 x the st+0x14 index):
/// word 0 = the per-pixel DOUTU block >> 4; word 1 = the uniform DMA program's code >> 8 (0 if none); word 2 =
/// bits 0 and 1 (the shared registers its DMAs fill, in units of 64 begun: 1 in 2,503 captures up to register 63, 2 up to 127, 3 up to 131; 1 here, so never more than 64; 0 without a DMA) | bit 8 (always) | ceil(iterated components / 4) << 10 | iterator data words / 4 << 22 |
/// DMA data words / 4 << 27; word 3 = the iterator block address (0 if none).
/// [fit f00, b24, b28; held out f07, b25, b26, b27, b30, b31, b32]
pub fn indirect_entry(
    doutu_block: u32,
    dma_code: Option<u32>,
    dma_data_words: u32,
    iter_block: Option<u32>,
    issues: &[Issue],
) -> [u32; 4] {
    let comps: u32 = issues.iter().map(|i| i.comps as u32).sum();
    let data = (2 * issues.len() as u32).div_ceil(4);
    let w2 = dma_code.is_some() as u32
        | 1 << 8
        | comps.div_ceil(4) << 10
        | data << 22
        | dma_data_words.div_ceil(4) << 27;
    [
        doutu_block >> 4,
        dma_code.map_or(0, |c| c >> 8),
        w2,
        iter_block.unwrap_or(0),
    ]
}

/// The state a fragment shader's varyings need.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub issues: Vec<Issue>,
    /// Bit 31 of st+0x14 (`800000d1`): set in every capture that iterates (b24-b29, b31, b32) [meas].
    pub st14_bit31: bool,
}

/// The iterator issues for a fragment shader's varyings. Each varying (by key, in key order, 1 to 4 floats) gets
/// one issue of its width (float2: size 1, k03L/s_tex), or, when the shader only moves its components to the colour in another order (b26), one 1D issue
/// per output channel in that order. Refused: integer or flat varyings mixed with smooth ones (never captured),
/// a flat varying that is not alone (b25 is the only flat capture), more than 2 varyings, perspective and
/// no_perspective varyings together, a swizzled no_perspective varying.
pub fn describe(f: &Func) -> Result<State, Error> {
    let unsup = |s: String| Err(Error::Unsupported(s));
    let vars = varyings(f);
    if vars.is_empty() {
        return unsup("no varying".into());
    }
    if vars.len() > 2 {
        return unsup(format!(
            "{} varyings: at most 2 were captured (b28)",
            vars.len()
        ));
    }
    let flat = vars.iter().filter(|v| v.flat).count();
    if flat > 0 && vars.len() > 1 {
        return unsup("a flat varying next to another: never captured".into());
    }
    let np = vars.iter().filter(|v| !v.flat && !v.persp).count();
    if np > 0 && np < vars.len() {
        return unsup("perspective and no_perspective varyings together: never captured".into());
    }
    if np > 1 {
        return unsup("two no_perspective varyings: never captured".into());
    }
    // a pure swizzle of one varying to the colour (b24, b26)
    let mut sw = [None; 4];
    for inst in &f.insts {
        if let Op::Output {
            output: Output::Color { target: 0 },
            comp,
            val,
        } = &inst.op
        {
            if let Op::Input {
                input: Input::Varying { .. },
                comp: c,
            } = &f.insts[*val as usize].op
            {
                if (*comp as usize) < 4 {
                    sw[*comp as usize] = Some(*c);
                }
            }
        }
    }
    let mut issues = vec![];
    let persp = flat == 0 && np == 0;
    if persp {
        issues.push(Issue {
            dest: 0,
            offset: 0,
            comps: 1,
            shade: Shade::Gouraud,
            perspective: false,
            last: false,
        });
    }
    let shade = if flat == 0 {
        Shade::Gouraud
    } else {
        Shade::FlatVertex0
    };
    let swizzled = vars.len() == 1
        && sw.iter().all(|s| s.is_some())
        && sw != [Some(0), Some(1), Some(2), Some(3)];
    if swizzled {
        if !persp {
            return unsup("swizzled flat or no_perspective varying: never captured".into());
        }
        for (k, s) in sw.iter().enumerate() {
            issues.push(Issue {
                dest: 1 + k as u8,
                offset: 2 + 2 * s.unwrap(),
                comps: 1,
                shade,
                perspective: true,
                last: false,
            });
        }
    } else {
        for v in &vars {
            if !(1..=4).contains(&v.comps) {
                return unsup(format!("varying {} with {} components", v.key, v.comps));
            }
        }
        let list: Vec<(u8, bool)> = vars.iter().map(|v| (v.comps, persp)).collect();
        issues.extend(packed_issues(&list, shade, issues.len() as u8));
    }
    issues.last_mut().unwrap().last = true;
    Ok(State {
        issues,
        st14_bit31: true,
    })
}

/// One issue per varying, in order, `(components, perspective)` each, the first at `dest0` (1 after a W issue):
/// offset = 2 + 2 x (components of the varyings before it, packed), size = its components, dest counting up
/// [fit k03L, s_tex, s_full, b_u_mv; held out lod13 blind B_n13r, B_t3_sh, B_b_k_mv, B_l_v_mv, B_b_v_mu, c23vs s_mt,
/// fit l_k_mv, b_v]. Float4s give the old 2 + 8 x index; a float2 or float3 before another varying moves it by 4 or 6.
/// The packing follows the components the fragment reads, which equals the declared width in every capture [guess for
/// a wider declaration read in part]. `last` is left clear.
pub fn packed_issues(vars: &[(u8, bool)], shade: Shade, dest0: u8) -> Vec<Issue> {
    let (mut dest, mut packed) = (dest0, 0u8);
    vars.iter()
        .map(|&(comps, perspective)| {
            let i = Issue {
                dest,
                offset: 2 + 2 * packed,
                comps,
                shade,
                perspective,
                last: false,
            };
            dest += comps;
            packed += comps;
            i
        })
        .collect()
}

struct Var {
    key: String,
    flat: bool,
    persp: bool,
    /// components used (max comp + 1)
    comps: u8,
}

/// The varyings a function reads, in key order.
fn varyings(f: &Func) -> Vec<Var> {
    let mut vars: Vec<Var> = vec![];
    for inst in &f.insts {
        if let Op::Input {
            input: Input::Varying { key, flat, persp },
            comp,
        } = &inst.op
        {
            let n = comp + inst.ty.lanes.max(1);
            match vars.iter_mut().find(|v| &v.key == key) {
                Some(v) => v.comps = v.comps.max(n),
                None => vars.push(Var {
                    key: key.clone(),
                    flat: *flat,
                    persp: *persp,
                    comps: n,
                }),
            }
        }
    }
    vars.sort_by(|a, b| a.key.cmp(&b.key));
    vars
}

// ---------------------------------------------------------------- the per-pixel USC program

/// Move form, after the start word: `a1000090` and the tail [meas constant: b24, b26, k14-k18, k20-k22].
pub const MOVE_TAIL: [u32; 6] = [
    0xa100_0090,
    0x8001_01dc,
    0x0000_029c,
    0x8004_0000,
    0x8012_686a,
    0x8000_031c,
];
/// Multiply form, after the groups [meas constant: b27, b29, k24, k26-k28].
pub const ALU_TAIL: [u32; 3] = [0x8001_01dc, 0x8012_6c6a, 0x8000_031c];
/// Start words without the perspective bits [fit, rule I1].
pub const MOVE_START: u32 = 0x2000_188c;
pub const ALU_START: u32 = 0xa000_1a0c;
/// The multiply group of each output channel with A = B = 0 [fit k24; the words of b27 differ only in A]. Channel 0 is
/// a one-word group (bit 31 = end of group); channels 1 and 3 carry a third word with bit 72 (as the per-draw slot rule
/// of ISA-FRAG 1); channels 2 and 3 have bit 4, channel 3 bit 23 (the byte-3 slot bit of the per-draw groups). Everything but A and B: constant, meaning UNKNOWN.
pub const MUL_GROUP: [&[u32]; 4] = [
    &[0x8400_0685],
    &[0x0400_0685, 0x0040_0808, 0x8000_0500],
    &[0x0400_0695, 0x8040_0808],
    &[0x0480_0695, 0x0040_0808, 0x8000_0500],
];
/// A field (first source: the uniform's shared register) and B field (second source: iterated component) [ISA-FRAG 3.3,
/// rule I2].
pub const A_BITS: [usize; 3] = [6, 12, 20];
pub const B_BITS: [usize; 3] = [22, 32, 38];
/// DOUTU data word 1 of the per-pixel program: 2 for the move form, 4 for the f32 multiply form [meas: every capture].
pub const DOUTU_HI_MOVE: u32 = 2;
pub const DOUTU_HI_MUL: u32 = 4;

/// The uniform words the PDS copies to shared registers 0.. before the per-pixel program (DOUT D from the fragment
/// DMA program: code `f4001000`, data {address lo, hi, `dma_ctrl(words)`}) [fit k24, b27; held out k26, k27].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UniformDma {
    pub binding: u32,
    /// Byte offset in the buffer of the first word copied.
    pub offset: u32,
    pub words: u32,
}

/// The fragment DMA program's code: one DOUT D (data[0:1] address, data[2] control), end [meas k24-k31, b27, b32;
/// = pvr/tools/vtx.py `dout(0, 0, 4, end=1)`].
pub const DMA_CODE: u32 = 0xf400_1000;

/// DMA control word: last (bit 31) | bit 28 [meas constant] | ao 0 << 13 | words (vtx.py `ctrl`).
pub fn dma_ctrl(words: u32) -> u32 {
    0x9000_0000 | words
}

/// A per-pixel program and the state it needs.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelProgram {
    pub words: Vec<u32>,
    pub doutu_hi: u32,
    pub state: State,
    pub uniform: Option<UniformDma>,
    /// Per-draw constant block the command side builds at commit (smelt-cmd draws::ConstBlock), in place of `uniform`;
    /// empty for programs without one: the single-sample programs (isel::single_sample_program) and the multiply
    /// form whose factors are not one plain run of float uniforms.
    pub block: Vec<crate::isel::BlockWord>,
    /// Shared register the program reads block word 0 from: `isel::FIN_BLOCK_REG` for the single-sample programs, 0 for
    /// the multiply form (where the vendor's one uniform DMA lands). Meaningless with an empty block.
    pub block_reg: u32,
}

pub(crate) fn put(w: &mut [u32], bits: &[usize], v: u32, what: &str) -> Result<(), Error> {
    for (i, &b) in bits.iter().enumerate() {
        if v >> i & 1 == 1 {
            let x = w.get_mut(b / 32).ok_or_else(|| {
                Error::Encode(format!(
                    "{what} = {v} needs bit {b}: not in this group form"
                ))
            })?;
            *x |= 1 << (b % 32);
        }
    }
    if v >> bits.len() != 0 {
        return Err(Error::Encode(format!("{what} = {v} wider than its field")));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Chan {
    Move(u8),
    /// varying component, factor
    Mul(u8, BlockWord),
}

/// The per-pixel program for an optimised scalar fragment function whose colour is one varying (moved), or one
/// varying times uniform floats, channel by channel. Refused by name: everything else (see the errors).
/// Refusal of a program with texture samples until their registers are decoded.
pub const SAMPLE_REFUSAL: &str = "texture sample (Op::Sample): the sample destination and result registers are not decoded yet (SAMPLE-NOTES 6); selection refuses it";

/// The per-pixel program for a colour target 0 in state `c` (format, blending, write mask). Use this one for a pipeline.
pub fn select_pixel_for(f: &Func, c: &crate::isel::ColourState) -> Result<PixelProgram, Error> {
    if let Some(r) = rounded_product(f, c) {
        return r;
    }
    // before anything else, so that its name is said: what our arithmetic would get wrong
    if f.insts.iter().any(|i| matches!(i.op, Op::Soft(crate::ir::Soft::RoundHalf, _))) {
        return Err(Error::Unsupported(crate::ir::Soft::RoundHalf.refusal().into()));
    }
    if let Some(r) = crate::isel::premul_flag_program(f, c) {
        let p = r?;
        let words = crate::isel::at_tile_word(p.words, c.tile_word)?;
        return Ok(PixelProgram { words, doutu_hi: p.doutu_hi, state: describe(f)?, uniform: None, block: p.block, block_reg: p.block_reg });
    }
    crate::passes::soft(f)?;
    let mut p = at_word_0(f, c)?;
    // h * s.rgb, h * s.a and h * s.r, not blended: at word 0 their write word is the one that ran on the GPU (80126c6a); every capture of them, at word 0
    // and at word 2 (learn7), has another (8013686a), so at word 2 it is that one.
    if c.tile_word == 2 && f.insts.iter().any(|i| matches!(i.op, crate::ir::Op::Sample { .. })) {
        let n = p.words.len();
        if p.words[n - 2] == 0x8012_6c6a {
            p.words[n - 2] = 0x8013_686a;
        }
    }
    p.words = crate::isel::at_tile_word(p.words, c.tile_word)?;
    Ok(p)
}

/// The program of a function whose roundings to half are left out ([`crate::passes::unrounded`]): **off by up to one step**, for measuring alone.
pub fn select_pixel_near(f: &Func, c: &crate::isel::ColourState) -> Result<PixelProgram, Error> {
    select_pixel_for(&crate::passes::unrounded(f)?, c)
}

/// [`select_pixel_for`] with the colour at tile word 0, whatever `c` says of it.
fn at_word_0(f: &Func, c: &crate::isel::ColourState) -> Result<PixelProgram, Error> {
    let blend = c.check()?;
    let unsup = |s: &str| Error::Unsupported(s.to_string());
    if let Some(r) = colour_sample(f) {
        if c.format != "BGRA8Unorm" {
            return Err(unsup("colour * sample * factors: captured on BGRA8 only"));
        }
        let (alpha_only, persp, state, block) = r?;
        let (words, doutu_hi) = crate::isel::colour_sample_program(alpha_only, persp, blend)?;
        return Ok(PixelProgram { words, doutu_hi, state, uniform: None, block, block_reg: crate::isel::COLOUR_SAMPLE_BLOCK_REG });
    }
    pixel(f, c, blend)
}

/// `factor * half(half(colour) * half(s))` for r, g, b and `half(colour) * half(s)` for a, every rounding where iOS's shader has it. The vendor
/// makes of iOS's module the product rounded and the texel not (live1), and so does the captured program. None: another shape; its roundings are refused as ever.
fn rounded_product(f: &Func, c: &crate::isel::ColourState) -> Option<Result<PixelProgram, Error>> {
    let op = |v: u32| &f.insts[v as usize].op;
    let half = |v: u32| match op(v) {
        Op::Soft(crate::ir::Soft::RoundHalf, a) => Some(a[0]),
        _ => None,
    };
    let product = |v: u32| match op(v) {
        Op::Bin(BinOp::FMul, a, b) => Some((*a, *b)),
        _ => None,
    };
    // colour and texel, each rounded, in either order
    let inner = |v: u32| {
        let (a, b) = product(v)?;
        let (a, b) = (half(a)?, half(b)?);
        let varying = |v: u32| matches!(op(v), Op::Input { .. });
        let sample = |v: u32| matches!(op(v), Op::Sample { .. });
        (varying(a) && sample(b) || varying(b) && sample(a)).then_some(())
    };
    let mut out = [None; 4];
    for i in &f.insts {
        if let Op::Output { output: Output::Color { target: 0 }, comp, val } = &i.op {
            *out.get_mut(*comp as usize)? = Some(*val);
        }
    }
    let mut factors = 0;
    for (k, v) in out.into_iter().enumerate() {
        let v = v?;
        if inner(v).is_some() {
            continue;
        }
        let (a, b) = product(v)?;
        let load = |v: u32| matches!(op(v), Op::LoadHalf { .. });
        let p = if load(a) { b } else if load(b) { a } else { return None };
        inner(half(p)?)?;
        factors |= 1 << k;
    }
    // one factor for r, g and b; which one, and all else, is what the shape without roundings says. Without a factor it is another program of iOS's (0148e7),
    // whose words ours already are: not captured in this form
    if factors != 0b0111 {
        return None;
    }
    let g = crate::passes::unrounded(f).ok()?;
    let (alpha_only, persp, state, block) = match colour_sample(&g)? {
        Ok(x) => x,
        Err(e) => return Some(Err(e)),
    };
    if alpha_only || persp || block[0] != block[1] || block[0] != block[2] || block[3] != BlockWord::Bits(1f32.to_bits()) {
        return None;
    }
    let unsup = |s: &str| Some(Err(Error::Unsupported(s.into())));
    let blend = match c.check() {
        Ok(b) => b,
        Err(e) => return Some(Err(e)),
    };
    if c.format != "BGRA8Unorm" || c.tile_word != 2 {
        return unsup("half-rounding: colour x sample rounded, then the factor: captured on BGRA8 at tile word 2 only");
    }
    let (words, doutu_hi) = match crate::isel::rounded_product_program(blend) {
        Ok(x) => x,
        Err(e) => return Some(Err(e)),
    };
    let bits = BlockWord::Bits;
    let mut b = vec![block[0], bits(0), bits(0), bits(0), bits(1f32.to_bits()), bits(0), bits(0), block[4], bits(0), bits(0), bits(0)];
    b.extend(crate::isel::ROUNDED_PRODUCT_LITERALS.map(bits));
    Some(Ok(PixelProgram { words, doutu_hi, state, uniform: None, block: b, block_reg: crate::isel::ROUNDED_PRODUCT_BLOCK_REG }))
}

/// `out.k = factor.k * (colour.k * s.k)`, or with s.a for every k: colour one varying of four components, s one biased sample at
/// another varying, factor a uniform, a half uniform or absent (1.0). -> (s.a only, perspective, iterator state, block: the four
/// factors and the bias). None: another shape.
#[allow(clippy::type_complexity)]
fn colour_sample(f: &Func) -> Option<Result<(bool, bool, State, Vec<BlockWord>), Error>> {
    let op = |v: u32| &f.insts[v as usize].op;
    let konst = |v: u32| match op(v) {
        Op::Const(c) if c.len() == 1 => c[0],
        _ => None,
    };
    let word = |v: u32| match op(v) {
        Op::LoadBuf { binding, offset } => Some(BlockWord::F32 { binding: *binding, byte: konst(*offset)? }),
        Op::LoadHalf { binding, offset } => Some(BlockWord::HalfToF32 { binding: *binding, byte: konst(*offset)? }),
        _ => None,
    };
    let var = |v: u32| match op(v) {
        Op::Input { input: Input::Varying { key, flat: false, .. }, comp } => Some((key, *comp)),
        _ => None,
    };
    let mut key = None; // texture, sampler, coordinate, bias: the same for every sampled channel
    let mut sampled = |v: u32| match op(v) {
        Op::Sample { texture, sampler, coord, lod: None, bias: Some(b), offset: None, comp } => {
            let k = (*texture, *sampler, *coord, *b);
            (*key.get_or_insert(k) == k).then_some(*comp as u8)
        }
        _ => None,
    };
    let vars = varyings(f);
    if vars.len() != 2 || vars.iter().any(|v| v.flat) || vars[0].persp != vars[1].persp {
        return None;
    }
    let mut out = [None; 4];
    for i in &f.insts {
        match &i.op {
            Op::Output { output: Output::Color { target: 0 }, comp, val } if *comp < 4 => out[*comp as usize] = Some(*val),
            Op::Output { .. } | Op::StoreBuf { .. } => return None,
            _ => {}
        }
    }
    let (mut name, mut chans, mut block) = (None, [0u8; 4], vec![]);
    for (k, v) in out.into_iter().enumerate() {
        let Op::Bin(BinOp::FMul, a, b) = *op(v?) else { return None };
        // factor * (colour * sample) in either order, or the product alone
        let (factor, a, b) = match (word(a), word(b)) {
            (Some(w), None) => (w, b, None),
            (None, Some(w)) => (w, a, None),
            _ => (BlockWord::Bits(1f32.to_bits()), a, Some(b)),
        };
        let (a, b) = match b {
            Some(b) => (a, b),
            None => match *op(a) {
                Op::Bin(BinOp::FMul, x, y) => (x, y),
                _ => return None,
            },
        };
        let (c, s) = match (var(a), var(b)) {
            (Some(c), None) => (c, b),
            (None, Some(c)) => (c, a),
            _ => return None,
        };
        if c.1 as usize != k || *name.get_or_insert(c.0) != c.0 {
            return None;
        }
        chans[k] = sampled(s)?;
        block.push(factor);
    }
    let alpha_only = chans == [3; 4];
    let (_, _, coord, bias) = key?;
    let (u, v) = (var(coord[0])?, var(coord[1])?);
    if !(alpha_only || chans == [0, 1, 2, 3]) || (u.1, v.1) != (0, 1) || u.0 != v.0 || u.0 == name? {
        return None;
    }
    block.push(word(bias).filter(|w| matches!(w, BlockWord::F32 { .. }))?);
    // The captured program reads the coordinate from the first two registers and the colour from the four behind them. The two lie side by side among the
    // vertex outputs, coordinate first, and the row of six is iterated in fours: u v r g, then b a [86 captures; 21 more use three colour
    // components only and still begin with four, so those are not the colour].
    let persp = vars[0].persp;
    if vars.iter().any(|v| v.comps != if v.key == *u.0 { 2 } else { 4 }) {
        return None;
    }
    if vars[0].key != *u.0 {
        return Some(Err(Error::Unsupported("colour x sample with the colour before the coordinate among the vertex outputs: captured the other way round".into())));
    }
    let mut issues = vec![];
    if persp {
        issues.push(Issue { dest: 0, offset: 0, comps: 1, shade: Shade::Gouraud, perspective: false, last: false });
    }
    issues.extend(packed_issues(&[(4, persp), (2, persp)], Shade::Gouraud, persp as u8));
    issues.last_mut().unwrap().last = true;
    Some(Ok((alpha_only, persp, State { issues, st14_bit31: true }, block)))
}

/// The program for an 8-bit colour target with **blending off** and all channels written. It is wrong for any other state:
/// [`select_pixel_for`] takes the state and refuses what is not proven.
pub fn select_pixel(f: &Func) -> Result<PixelProgram, Error> {
    select_pixel_for(f, &crate::isel::ColourState { format: "BGRA8Unorm", blend: None, write_mask: 0xf, tile_word: 0 })
}

fn pixel(f: &Func, c: &crate::isel::ColourState, blend: bool) -> Result<PixelProgram, Error> {
    let unsup = |s: &str| Error::Unsupported(s.to_string());
    if f.stage != Stage::Fragment || !f.is_scalar() {
        return Err(Error::Invalid(
            "select_pixel needs an optimised scalar fragment function".into(),
        ));
    }
    if f.insts
        .iter()
        .any(|i| matches!(i.op, crate::ir::Op::Sample { .. }))
    {
        // the captured single-sample shapes (isel::single_sample) with their constant block; every other sample stays refused
        return match crate::isel::single_sample_program(f, c) {
            Some(r) => {
                let p = r?;
                Ok(PixelProgram {
                    words: p.words,
                    // per program, as the vendor set it in the same capture [meas fin, captex2]
                    doutu_hi: p.doutu_hi,
                    state: describe(f)?,
                    uniform: None,
                    block: p.block,
                    block_reg: p.block_reg,
                })
            }
            None => Err(unsup(SAMPLE_REFUSAL)),
        };
    }
    let mut out = [None; 4];
    for inst in &f.insts {
        match &inst.op {
            Op::Output {
                output: Output::Color { target: 0 },
                comp,
                val,
            } if *comp < 4 => out[*comp as usize] = Some(*val),
            Op::Output { output, .. } => return Err(unsup(&format!("output {output:?}"))),
            Op::StoreBuf { .. } => return Err(unsup("buffer store in a fragment shader")),
            Op::Input {
                input: Input::Builtin(b),
                ..
            } if b == "position" => {
                return Err(unsup(
                    "gl_FragCoord: start words 4301e1e0 d091a13a (b30, b33) not decoded",
                ))
            }
            Op::Input {
                input: Input::Varying { .. },
                ..
            } => {}
            Op::Input { input, .. } => return Err(unsup(&format!("input {input:?}"))),
            _ => {}
        }
    }
    let vars = varyings(f);
    if vars.len() != 1 {
        return Err(unsup(&format!("{} varyings: only one varying per program is decoded (b28's two-varying start word a091120c is not)", vars.len())));
    }
    if vars[0].flat {
        return Err(unsup("flat varying: the per-pixel family `40..ca 00000800 80400034` (b25, k23) is not decoded"));
    }
    let state = describe(f)?;
    let p = if vars[0].persp { 1 << 16 | 1 << 20 } else { 0 };
    let is_var = |v: u32| match &f.insts[v as usize].op {
        Op::Input {
            input: Input::Varying { .. },
            comp,
        } => Some(*comp),
        _ => None,
    };
    // a factor of the multiply form. A half uniform is widened to f32 by the command side when it builds the constant
    // block (exact), so the program only sees a float register; no f16 register form is needed
    let uni = |v: u32| -> Result<Option<BlockWord>, Error> {
        let i = &f.insts[v as usize];
        let (binding, offset, size) = match &i.op {
            Op::LoadBuf { binding, offset } => (*binding, *offset, 4),
            Op::LoadHalf { binding, offset } => (*binding, *offset, 2),
            _ => return Ok(None),
        };
        if i.ty.s != Scalar::F32 {
            return Err(unsup("uniform load that is not f32"));
        }
        match &f.insts[offset as usize].op {
            Op::Const(o) => match o[0] {
                Some(byte) if byte % size == 0 => Ok(Some(if size == 4 {
                    BlockWord::F32 { binding, byte }
                } else {
                    BlockWord::HalfToF32 { binding, byte }
                })),
                _ => Err(unsup("uniform at an unaligned or undefined offset")),
            },
            _ => Err(unsup("uniform load at a computed offset")),
        }
    };
    let mut ch = vec![];
    for (k, v) in out.iter().enumerate() {
        let v = v.ok_or_else(|| unsup(&format!("colour channel {k} not written")))?;
        if let Some(c) = is_var(v) {
            ch.push(Chan::Move(c));
            continue;
        }
        let c = match &f.insts[v as usize].op {
            Op::Bin(BinOp::FMul, x, y) => match (is_var(*x), is_var(*y), uni(*x)?, uni(*y)?) {
                (Some(c), _, _, Some(w)) | (_, Some(c), Some(w), _) => Chan::Mul(c, w),
                (Some(_), _, _, _) | (_, Some(_), _, _) => {
                    let other = if is_var(*x).is_some() { *y } else { *x };
                    return Err(unsup(match f.insts[other as usize].op {
                        Op::Const(_) => "varying times a constant: the constant-in-A form (b29 table 0.5, k28 materialised 0.375) is not decoded",
                        _ => "varying times a computed value: needs a temporary, not captured",
                    }));
                }
                _ => return Err(unsup(&format!("colour channel {k}: a multiply without a varying"))),
            },
            Op::FNeg(_) => return Err(unsup("negated varying: never captured")),
            other => return Err(unsup(&format!("colour channel {k}: {other:?} of a varying; only moves and varying * uniform are decoded"))),
        };
        ch.push(c);
    }
    let words;
    let doutu_hi;
    let (mut uniform, mut block) = (None, vec![]);
    if ch.iter().all(|c| matches!(c, Chan::Move(_))) {
        // the component order is in the iterator issues (describe); the program is the same for any order
        let w = [vec![MOVE_START | p], MOVE_TAIL.to_vec()].concat();
        if blend && c.format != "BGRA8Unorm" {
            return Err(crate::isel::no_blended_capture(&format!("a moved varying on {}", c.format)));
        }
        words = if blend { crate::isel::premul_over_move(&w)? } else { w };
        doutu_hi = DOUTU_HI_MOVE;
    } else {
        // Moves next to multiplies: a move is a multiply by 1.0 (exact in f32; the result is rounded once to f16 at the
        // output in both forms, ISA-FRAG-NOTES 3.1), so every channel takes the captured multiply form.
        let m: Vec<(u8, BlockWord)> = ch
            .iter()
            .map(|c| match *c {
                Chan::Move(a) => (a, BlockWord::Bits(1f32.to_bits())),
                Chan::Mul(a, w) => (a, w),
            })
            .collect();
        if m.iter().enumerate().any(|(k, x)| x.0 as usize != k) {
            return Err(unsup("varying components in another order in the multiply form: never captured (B = channel in every capture)"));
        }
        let run = |k: usize| match (m[0].1, m[k].1) {
            (BlockWord::F32 { binding: b0, byte: o0 }, BlockWord::F32 { binding, byte }) if b0 == binding => {
                Some((b0, o0, byte))
            }
            _ => None,
        };
        let at: Vec<_> = (0..4).map(run).collect();
        // one float for all channels: a one-word DMA to sh0, A = 0 (k24, k27); a vec4 of floats in order: four words,
        // A = k (b27). Anything else: the same four-word program over a constant block built at commit
        let a: Vec<u32> = if at.iter().all(|x| matches!(x, Some((_, o0, o)) if o == o0)) {
            let (binding, offset, _) = at[0].unwrap();
            uniform = Some(UniformDma { binding, offset, words: 1 });
            vec![0; 4]
        } else {
            if at.iter().enumerate().all(|(k, x)| matches!(x, Some((_, o0, o)) if *o == o0 + 4 * k as u32)) {
                let (binding, offset, _) = at[0].unwrap();
                uniform = Some(UniformDma { binding, offset, words: 4 });
            } else {
                block = m.iter().map(|x| x.1).collect();
            }
            (0..4).collect()
        };
        if blend && vars[0].persp {
            return Err(crate::isel::no_blended_capture("colour * factors with perspective"));
        }
        let mut w = vec![ALU_START | p];
        for k in 0..4 {
            let mut g = MUL_GROUP[k].to_vec();
            put(&mut g, &A_BITS, a[k], "A")?;
            put(&mut g, &B_BITS, k as u32, "B")?;
            // blended: all four saturate [cb_vbl of learn4; the same, predicted, with three targets and on RGBA8 in learn5]
            w.extend(if blend { crate::isel::saturate(&g) } else { g });
        }
        w.extend(ALU_TAIL);
        if blend {
            let n = w.len();
            w[n - 2] = 0xf4b2_2c6a;
        }
        words = w;
        doutu_hi = DOUTU_HI_MUL;
    }
    Ok(PixelProgram {
        words,
        doutu_hi,
        state,
        uniform,
        block,
        block_reg: 0,
    })
}

/// Float2/float3 varyings against vendor captures (read from the scratchpad at test time; no vendor bytes in the repo).
/// Fit: the rule was read from these. Held out: checked after the rule was written.
#[cfg(test)]
mod packed_tests {
    use super::*;
    const SP: &str = "/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17";

    /// The DOUTI issue words of a tri_va.bin-format dump: the first PDS block whose DOUT run ends the issues.
    fn captured(path: &str) -> Option<Vec<[u32; 2]>> {
        let d = std::fs::read(path).ok()?;
        let mut at = 0;
        while at + 24 <= d.len() {
            let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
            let (va, len) = (q(at), q(at + 8) as usize);
            at += 24;
            let w: Vec<u32> = d[at..at + len]
                .chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            at += len;
            if va >> 32 != 0xda {
                continue;
            }
            for i in 4..w.len() {
                if w[i] != 0xf000_0004 {
                    continue;
                }
                let mut n = 1;
                while (w[i + n - 1] >> 26) & 1 == 0
                    && i + n < w.len()
                    && w[i + n] & 0xf000_0004 == 0xf000_0004
                {
                    n += 1;
                }
                let start = i - (2 * n).div_ceil(4) * 4;
                let iss: Vec<[u32; 2]> = (0..n)
                    .map(|k| [w[start + 2 * k], w[start + 2 * k + 1]])
                    .collect();
                if iss.iter().all(|x| x[0] & 0xff == (x[0] >> 8) & 0xff) {
                    return Some(iss);
                }
            }
        }
        None
    }

    fn ours(vars: &[(u8, bool)]) -> Vec<[u32; 2]> {
        let mut v = vec![Issue {
            dest: 0,
            offset: 0,
            comps: 1,
            shade: Shade::Gouraud,
            perspective: false,
            last: false,
        }];
        v.extend(packed_issues(vars, Shade::Gouraud, 1));
        v.last_mut().unwrap().last = true;
        v.iter().map(|i| i.words().unwrap()).collect()
    }

    fn check(set: &[(&str, &[(u8, bool)])]) -> (usize, usize) {
        let (mut ok, mut seen) = (0, 0);
        for (cap, vars) in set {
            let Some(got) = captured(&format!("{SP}/{cap}")) else {
                eprintln!("{cap}: capture not here, skipped");
                continue;
            };
            seen += 1;
            if got == ours(vars) {
                ok += 1;
            } else {
                eprintln!("{cap}: captured {got:08x?}, ours {:08x?}", ours(vars));
            }
        }
        (ok, seen)
    }

    #[test]
    fn fit_float2_float3() {
        let (ok, seen) = check(&[
            ("rawtex/k03rep/tri_va.bin", &[(2, true)]),
            ("c23vs/out/s_tex.va", &[(2, true), (4, false)]),
            ("c23vs/out/s_full.va", &[(2, true), (3, false)]),
            ("cap23/fit/out/b_u_mv.va", &[(4, true), (2, true)]),
        ]);
        assert_eq!(ok, seen, "fit {ok}/{seen}");
    }

    #[test]
    fn held_out_float2_float3() {
        let (ok, seen) = check(&[
            ("lod13/blind/out/B_n13r.va", &[(2, true)]),
            ("cap23/blind/out/B_t3_sh.va", &[(2, true)]),
            ("c23vs/out/s_mt.va", &[(2, true)]),
            ("cap23/blind/out/B_b_k_mv.va", &[(4, true), (2, true)]),
            ("cap23/blind/out/B_l_v_mv.va", &[(4, true), (2, true)]),
            ("cap23/fit/out/l_k_mv.va", &[(4, true), (2, true)]),
            ("cap23/fit/out/b_v.va", &[(3, true)]),
            ("cap23/blind/out/B_b_v_mu.va", &[(3, true)]),
        ]);
        assert_eq!(ok, seen, "held out {ok}/{seen}");
    }
}
