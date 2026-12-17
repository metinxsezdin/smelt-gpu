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
