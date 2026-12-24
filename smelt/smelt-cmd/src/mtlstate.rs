//! Metal draw/pass state -> our state, from measured rules only (DRAWS-NOTES 2026-12-18). The home screen (M0 run1,
//! render server queue 33) uses: no depth/stencil state at all, integer viewports with znear 0 / zfar 1, scissor
//! rectangles, three samplers (nearest/linear clamp-to-edge, nearest clamp-to-zero, never mipmapped), and per colour
//! attachment: no blending, premultiplied over, write mask 0, or a few unmeasured modes (refused here by name).
use crate::draws::Rect;
use crate::texstate::Sampler;

/// MTLSamplerDescriptor fields the trace records (Metal enum values).
#[derive(Clone, Copy, Debug)]
pub struct MtlSampler {
    pub min_filter: u32, pub mag_filter: u32, pub mip_filter: u32,
    pub s: u32, pub t: u32, pub r: u32,
    pub max_anisotropy: u32, pub normalized: bool, pub compare: u32, pub lod_average: bool, pub reduction: u32,
    pub lod_min: f32, pub lod_max: f32, pub lod_bias: f32, pub border: u32,
}

/// Metal address mode -> the Vulkan code texstate::sampler takes. Repeat, mirrored repeat, clamp to edge and clamp
/// to border are captured (TEXTURE-NOTES 12.3, 4 codes); clamp-to-zero is clamp to border with transparent black
/// (border code 0, captured). Mirror-clamp-to-edge was never captured.
fn address(m: u32) -> Result<(u32, bool), String> {
    Ok(match m { 0 => (2, false), 2 => (0, false), 3 => (1, false), 4 => (3, true), 5 => (3, false),
                 _ => return Err(format!("sampler address mode {m} (Metal) not captured")) })
}

/// Sampler entry state for a Metal sampler. Not mipmapped (mipFilter 0) samples level 0 only: maxlod 0, mip nearest,
/// the form of the 63 captured non-mipmapped samplers, whatever lodMaxClamp says. Mipmapped, anisotropic, compare,
/// lodAverage, min/max reduction, lodMinClamp != 0 and unnormalised + mipmaps are refused (one or no capture each).
pub fn sampler_from_metal(m: &MtlSampler) -> Result<Sampler, String> {
    if m.mip_filter != 0 { return Err("mipmapped sampler: maxLod/mip fields have 1 capture point".into()); }
    if m.max_anisotropy > 1 { return Err("anisotropic sampler: 1 capture point".into()); }
    if m.compare != 0 || m.reduction != 0 || m.lod_average { return Err("compare/reduction/lodAverage sampler not captured".into()); }
    if m.lod_min != 0.0 { return Err("lodMinClamp != 0 not captured".into()); }
    if m.min_filter > 1 || m.mag_filter > 1 { return Err("sampler filter out of range".into()); }
    let (u, zu) = address(m.s)?; let (v, zv) = address(m.t)?; let (w, zw) = address(m.r)?;
    let border = if zu || zv || zw { 0 } else {
        // Metal borderColor 0 transparent black, 1 opaque black, 2 opaque white -> Vulkan float codes 0, 2, 4
        match m.border { 0 => 0, 1 => 2, 2 => 4, b => return Err(format!("border colour {b}")) }
    };
    if (zu || zv || zw) && [m.s, m.t, m.r].iter().any(|&x| x == 5) {
        return Err("clamp-to-zero mixed with clamp-to-border colour".into());
    }
    Ok(Sampler { mag: m.mag_filter, min: m.min_filter, mip: 0, u, v, w, bias: m.lod_bias, maxlod: 0.0, aniso: 0,
                 unnorm: !m.normalized as u32, border })
}

/// Colour attachment blend state of a pipeline (Metal enum values; write mask R 8, G 4, B 2, A 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MtlBlend {
    pub enabled: bool, pub src_rgb: u32, pub dst_rgb: u32, pub src_a: u32, pub dst_a: u32,
    pub op_rgb: u32, pub op_a: u32, pub write_mask: u32,
}

/// What the draw side does for one colour attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    /// Plain write: ISPA bit 25 clear.
    Off,
    /// Blending on (ISPA bit 25 set, colour DOUTD to ao 2, draws.rs Pipe::blend). The equation itself is in the
    /// vendor-compiled tile-write group (premultiplied over `f4b234aa`, TEXTURE-NOTES 12.4).
    PremulOver,
    /// Write mask 0: the output is dead (passes::live_outputs; the compiler is handed the mask).
    NoWrite,
}

/// Measured: blending off with write mask 15; premultiplied over (One, OneMinusSourceAlpha, add, both channels,
/// mask 15) on RGBA8/BGRA8 targets (cap6 b-runs, cap19, ATTACH-NOTES); write mask 0. Everything else is refused:
/// other factors (the tile-write factor fields are not decoded, 2-3 points per field), partial write masks with or
/// without blending (one capture each), and any blending on a non-8-bit target (R32F/RGBA16F never captured).
pub fn blend_from_metal(b: &MtlBlend, target_8bit: bool) -> Result<Blend, String> {
    if b.write_mask == 0 { return Ok(Blend::NoWrite); }
    if b.write_mask != 15 { return Err(format!("write mask {:#x}: one capture (b08), form not decoded", b.write_mask)); }
    if !b.enabled { return Ok(Blend::Off); }
    if !target_8bit { return Err("blending on a non-8-bit target not captured".into()); }
    if (b.src_rgb, b.dst_rgb, b.src_a, b.dst_a, b.op_rgb, b.op_a) == (1, 5, 1, 5, 0, 0) { return Ok(Blend::PremulOver); }
    Err(format!("blend factors {}/{} {}/{} ops {}/{}: factor fields not decoded",
                b.src_rgb, b.dst_rgb, b.src_a, b.dst_a, b.op_rgb, b.op_a))
}

/// Metal viewport -> draws::Rect for viewport_item. Measured form: integer origin and size, znear 0, zfar 1
/// (cap11 v1-v6; every home-screen viewport has this form). Inside a w x h target.
pub fn viewport_from_metal(x: f64, y: f64, w: f64, h: f64, znear: f64, zfar: f64, tw: u32, th: u32) -> Result<Rect, String> {
    if znear != 0.0 || zfar != 1.0 { return Err(format!("depth range {znear}..{zfar} not captured")); }
    if [x, y, w, h].iter().any(|v| v.fract() != 0.0 || *v < 0.0) { return Err("fractional or negative viewport not captured".into()); }
    rect_in(x as u32, y as u32, w as u32, h as u32, tw, th, "viewport")
}

/// Metal scissor rect (MTLScissorRect) -> draws::Rect (rect_words, exclusive maxima; cap4 sc*, cap11, cap24).
pub fn scissor_from_metal(x: u32, y: u32, w: u32, h: u32, tw: u32, th: u32) -> Result<Rect, String> {
    rect_in(x, y, w, h, tw, th, "scissor")
}

fn rect_in(x: u32, y: u32, w: u32, h: u32, tw: u32, th: u32, what: &str) -> Result<Rect, String> {
    if w == 0 || h == 0 || x + w > tw || y + h > th || x + w > 0xffff || y + h > 0xffff {
        return Err(format!("{what} {x},{y} {w}x{h} outside the {tw}x{th} target"));
    }
    Ok(Rect { x, y, w, h })
}

/// What a blended (or partially masked) attachment needs from the draw side once the vendor compiler has built the
/// fragment program: ISPA bit 25 and nothing else in the state (capst 2026-12-18, DRAWS-NOTES): the blend equation
/// and the write mask live in the compiled program (the factor and mask captures differ only in USC code words).
/// `Blend::PremulOver` is the 8-bit form of this; `Blend::Programmed` names the other captured cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttBlend {
    /// As `blend_from_metal` (off, premultiplied over, write mask 0).
    Plain(Blend),
    /// ISPA bit 25 set; fragment PDS words as the compiled program asks (8-bit targets: the colour DMA to ao 2 and
    /// DOUTU hi 0, as `Blend::PremulOver`; R32F: unchanged from the unblended form, 90000001 in all four e_* runs).
    Programmed,
    /// Erase (Zero, 1-SA) on c0 BGRA8: ISPA bit 25 and the compiled program's alpha-only colour DMA, one word from
    /// colour + 0xc to ao 1 (`draws::erase_prog`) [meas capst f_bgra8_b7, capmix2 b_erase_40/80/c0: 4/4 identical
    /// DMA and DOUTU words, alpha word = the Metal alpha as float].
    ProgrammedAlphaOnly,
}

/// Metal blend factors (MTLBlendFactor): Zero 0, One 1, SourceColor 2, OneMinusSourceColor 3, SourceAlpha 4,
/// OneMinusSourceAlpha 5, DestinationAlpha 8.
const CAPTURED_8BIT: [(u32, u32, u32, u32); 4] = [
    (1, 5, 1, 5), // premultiplied over (cap6/cap19, capst d_b3_first)
    (4, 5, 1, 5), // straight over (capst d_b1_first)
    (2, 3, 1, 0), // SrcColor / 1-SrcColor, alpha One / Zero (capst f_bgra8_b4)
    (8, 0, 1, 0), // DstAlpha / Zero, alpha One / Zero (capst f_bgra8_b5)
];

/// Blend state of colour attachment `slot` (0 = c0) with its format, from the capst captures. Accepted: everything
/// `blend_from_metal` accepts; on c0 of a one-target pass: the four captured factor tuples above on RGBA8/BGRA8 (add,
/// mask 15), premultiplied over on RGBA16F (g_f16_pm50/pm25), R32F with write mask R (Metal 8) without blending or
/// with additive One/One rgb (e_r32f_m1, m1add, m1add2, capfmt r32f_add with mask 15; R32F has no alpha, so with mask R the alpha factors write
/// nothing). Refused with the reason: other factor tuples (not captured), erase (Zero, 1-SA) on RGBA8 (BGRA8
/// erase = `ProgrammedAlphaOnly`, capst f_bgra8_b7 + capmix2 b_erase_*);
/// any of these on c1/c2, except c1 RGBA16F premul over and c2 R32F One/One mask R (capmix2 a_c1_*, a_c2_*).
pub fn blend_for_attachment(b: &MtlBlend, fmt: crate::passes::AttFormat, slot: usize) -> Result<AttBlend, String> {
    use crate::passes::AttFormat::*;
    let eight = matches!(fmt, Rgba8 | Bgra8);
    if let Ok(p) = blend_from_metal(b, eight) { return Ok(AttBlend::Plain(p)); }
    let factors = (b.src_rgb, b.dst_rgb, b.src_a, b.dst_a);
    let what = format!("c{slot} {fmt:?} blend {} factors {}/{} {}/{} ops {}/{} mask {:#x}", b.enabled as u32,
                       b.src_rgb, b.dst_rgb, b.src_a, b.dst_a, b.op_rgb, b.op_a, b.write_mask);
    // c1 RGBA16F premul over and c2 R32F One/One mask R in the 3-target pass [meas capmix2 a_c1_pm0-2, a_c2_add0-2,
    // 2026-12-18: 6/6 PASS on the phone, draw ISPA bit 25 set in all six]; anything else on c1/c2 stays refused.
    let home = (slot == 1 && fmt == Rgba16f) || (slot == 2 && fmt == R32f);
    if slot != 0 && !home {
        return Err(format!("{what}: blending/partial masks captured on c0 of a one-target pass and c1 RGBA16F / c2 R32F of the 3-target pass only (capst, capmix2)"));
    }
    if slot != 0 && fmt == R32f && !(b.enabled && b.write_mask == 8 && (b.src_rgb, b.dst_rgb, b.op_rgb) == (1, 1, 0)) {
        return Err(format!("{what}: c2 R32F captured with One/One mask R only (capmix2 a_c2_*)"));
    }
    match fmt {
        Rgba8 | Bgra8 if b.enabled && b.write_mask == 15 && (b.op_rgb, b.op_a) == (0, 0) => {
            if factors == (0, 5, 0, 5) {
                if fmt == Bgra8 { return Ok(AttBlend::ProgrammedAlphaOnly); }
                return Err(format!("{what}: erase captured on BGRA8 only (f_bgra8_b7, b_erase_*); RGBA8 needs a capture"));
            }
            if CAPTURED_8BIT.contains(&factors) { return Ok(AttBlend::Programmed); }
        }
        Rgba16f if b.enabled && b.write_mask == 15 && factors == (1, 5, 1, 5) && (b.op_rgb, b.op_a) == (0, 0) => {
            return Ok(AttBlend::Programmed);
        }
        // mask R (capst e_r32f_m1/m1add/m1add2) or 15 (capfmt r32f_add: One/One both, blended draw 2 ISPA 022e0f00):
        // R32F has one channel, so the two masks write the same
        R32f if (b.write_mask == 8 || b.write_mask == 15) && (!b.enabled || (b.src_rgb, b.dst_rgb, b.op_rgb) == (1, 1, 0)) => {
            return Ok(AttBlend::Programmed);
        }
        _ => {}
    }
    Err(format!("{what}: not captured"))
}

/// Metal texture pixel format (MTLPixelFormat) and view swizzle -> texstate format and the swizzle to build with.
/// A8Unorm (1) is R8 with the view swizzle composed onto 0,0,0,r (capst a_a8_lin rebuilt word for word); RG8Unorm
/// (30) has its own code (a_rg8_lin). Others by their captured name; everything else refused.
pub fn texture_from_metal(pixel_format: u32, swizzle: &str) -> Result<(crate::texstate::Format, String), String> {
    use crate::texstate::Format;
    if swizzle.len() != 4 || !swizzle.chars().all(|c| "rgba01".contains(c)) { return Err(format!("swizzle {swizzle}")); }
    let f = match pixel_format {
        1 => return Ok((Format::R8, swizzle.chars().map(|c| match c { 'a' => 'r', 'r' | 'g' | 'b' => '0', x => x }).collect())),
        // BGR10_XR: metal2vulkan holds it as the UNORM codes of its bits, with an alpha of one; the shader makes Metal's values of them.
        554 => return Ok((Format::Bgr10a2, swizzle.replace('a', "1"))),
        10 => Format::R8, 30 => Format::Rg8, 55 => Format::R32f, 70 => Format::Rgba8, 80 => Format::Bgra8,
        81 => Format::Bgra8Srgb, 115 => Format::Rgba16f,
        p => return Err(format!("Metal pixel format {p} not captured")),
    };
    Ok((f, swizzle.to_string()))
}

/// 10-bit colour targets (capfmt 2026-12-18, 4 runs each: clear, 2 opaque draws, premul over onto clear and onto a
/// draw; all PASS). Measured words, next to the 8-bit ones they extend:
/// - target image state +0 format field 0x07 (RGBA8/BGRA8 0x06, R32F 0x09), channel selects as RGBA8 (A2B10G10R10)
///   or swapped as BGRA8 (A2R10G10B10), +0x10 0x100 for the swapped one as for BGRA8;
/// - 0xec00000004 word 0x8a040e00 / 0x8a000e00 (RGBA8 0x8a040c00, BGRA8 0x8a000c00, R32F 0x8a001200: bits 9-12 take
///   0xc00/0xe00/0x1200, bit 18 = R first).
/// build.rs builds them as desc::Format::A2b10g10r10 / A2r10g10b10 (32x32 optimal; tests/capst.rs capfmt_targets_built).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tgt10 { pub image_state0_low: u32, pub image_state_10: u32, pub ec_word: u32 }

/// Metal RGB10A2Unorm (90) = Vulkan A2B10G10R10, BGR10A2Unorm (94) = A2R10G10B10. Others refused.
pub fn target10_from_metal(pixel_format: u32) -> Result<Tgt10, String> {
    match pixel_format {
        90 => Ok(Tgt10 { image_state0_low: 0x0007_0299, image_state_10: 0, ec_word: 0x8a04_0e00 }),
        94 => Ok(Tgt10 { image_state0_low: 0x0007_2219, image_state_10: 0x100, ec_word: 0x8a00_0e00 }),
        p => Err(format!("Metal pixel format {p}: not a captured 10-bit target")),
    }
}

/// Blend on a 10-bit c0 target: off, write mask 0, or premultiplied over (One, 1-SA, add, mask 15: capfmt pmclr and
/// pmdraw, ISPA bit 25 on the blended draw). The fragment PDS of the blended draw differs from the 8-bit form
/// (pmclr: colour DMA 9000a004, 8-bit 90004004), so it must come from the compiled program (`Programmed`).
/// Other factors, partial masks and c1/c2 are refused (not captured).
pub fn blend_for_target10(b: &MtlBlend, slot: usize) -> Result<AttBlend, String> {
    if b.write_mask == 0 { return Ok(AttBlend::Plain(Blend::NoWrite)); }
    if slot != 0 { return Err(format!("10-bit target on c{slot}: captured as c0 of a one-target pass only (capfmt)")); }
    if b.write_mask != 15 { return Err(format!("10-bit target write mask {:#x}: not captured", b.write_mask)); }
    if !b.enabled { return Ok(AttBlend::Plain(Blend::Off)); }
    if (b.src_rgb, b.dst_rgb, b.src_a, b.dst_a, b.op_rgb, b.op_a) == (1, 5, 1, 5, 0, 0) { return Ok(AttBlend::Programmed); }
    Err(format!("10-bit target blend {}/{} {}/{}: not captured", b.src_rgb, b.dst_rgb, b.src_a, b.dst_a))
}

/// MTLLoadAction (0 DontCare, 1 Load, 2 Clear) -> pass load op. DontCare is not measured: refused.
pub fn load_op_from_metal(action: u32) -> Result<crate::passes::LoadOp, String> {
    match action {
        1 => Ok(crate::passes::LoadOp::Load),
        2 => Ok(crate::passes::LoadOp::Clear),
        0 => Err("MTLLoadActionDontCare: not measured".into()),
        n => Err(format!("MTLLoadAction {n}: unknown")),
    }
}
