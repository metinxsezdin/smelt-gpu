//! Texture-state entries (image 8 words, sampler 4 words) the texture unit reads from the texture-state heap
//! (smelt_kmd::TextureStateHeap). Rules ported from pvr/tools/texstate.py, checked word for word against the
//! cap6/cap9 captures (TEXTURE-NOTES 12.2, 12.3, 13). Formats that were never captured are refused by name.

/// Image formats with a captured hardware code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Rgba8, Bgra8, R8, A8, Rg8, Rgba16f, R32f, Astc4x4,
    /// B8G8R8A8 with the sRGB curve, linear images only.
    Bgra8Srgb,
    /// A2R10G10B10, linear images only.
    Bgr10a2 }

impl Format {
    /// Look a format up by name; uncaptured names are refused with the name in the error.
    pub fn by_name(n: &str) -> Result<Format, String> {
        Ok(match n {
            "rgba8" => Format::Rgba8, "bgra8" => Format::Bgra8, "bgra8srgb" => Format::Bgra8Srgb, "bgr10a2" => Format::Bgr10a2, "r8" => Format::R8, "a8" => Format::A8, "rg8" => Format::Rg8,
            "rgba16f" => Format::Rgba16f, "r32f" => Format::R32f, "astc" | "astc4x4" => Format::Astc4x4,
            _ => return Err(format!("texture format {n} not captured")),
        })
    }
    /// (format field at +0 bits 15-26, channel map, word 4, word 7). Bit 15 was 0 for every format before RG8.
    fn spec(self) -> (u32, [u32; 4], u32, u32) {
        match self {
            Format::Rgba8 => (0x0c, [0, 1, 2, 3], 0, 0),
            Format::Bgra8 => (0x0c, [2, 1, 0, 3], 0x100, 0),
            // capshare1: BGRA8's entry with word 4 bit 4 set, as in the sRGB target's state; as_bgra8 and as_srgb 780x1740_lin differ in
            // that bit alone of the entry (4 sRGB sources, 8 BGRA8 ones).
            Format::Bgra8Srgb => (0x0c, [2, 1, 0, 3], 0x110, 0),
            // capui2 `t10_*`: 780x1740, 195x435 and 116x116 in rows, nearest filter.
            Format::Bgr10a2 => (0x0e, [2, 1, 0, 3], 0x100, 0),
            Format::R8 => (0x00, [0, 5, 5, 4], 0x100, 0),
            // cap6 f03_a8 (4x4 opt), capst a_a8_lin/opt (16x16), capa8 (16x16, 64x32, 333x179 opt x near/lin):
            // hardware format code 0x00 and word 4 0x100 as R8, channel map [0, 0, 0, R] (swizzle 0x5b40 -> bits 3-14).
            Format::A8 => (0x00, [5, 5, 5, 0], 0x100, 0),
            // capst a_rg8_lin / a_rg8_opt (2026-12-18): format field (bits 15+) 7: bit 15 set, so the field starts at bit 15, not 16 (earlier codes all even); R,G,0,1, +0x10 = 0x200 (both entries agree)
            Format::Rg8 => (0x07, [0, 1, 5, 4], 0x200, 0),
            Format::Rgba16f => (0x1c, [0, 1, 2, 3], 0, 0),
            Format::R32f => (0x12, [0, 5, 5, 4], 0x100, 0),
            Format::Astc4x4 => (0x62, [0, 1, 2, 3], 0, 0x10000),
        }
    }
    /// Bytes per texel of the uncompressed formats.
    pub fn bpp(self) -> Option<u32> {
        match self { Format::Rgba8 | Format::Bgra8 | Format::Bgra8Srgb | Format::Bgr10a2 | Format::R32f => Some(4), Format::R8 | Format::A8 => Some(1), Format::Rg8 => Some(2),
                     Format::Rgba16f => Some(8), Format::Astc4x4 => None }
    }
}

/// 4 x 3-bit selects at bits 3-14 (R 12-14 ... A 3-5); view swizzle "rgba", "1rgb", "000r" ... composed with the
/// format's channel map. Codes 0-3 channel, 4 one, 5 zero.
pub fn swizzle(f: Format, swz: &str) -> Result<u32, String> {
    let base = f.spec().1;
    if swz.len() != 4 { return Err(format!("swizzle {swz}")); }
    let mut v = 0;
    for (i, c) in swz.chars().enumerate() {
        let sel = match c { '0' => 5, '1' => 4,
            'r' => base[0], 'g' => base[1], 'b' => base[2], 'a' => base[3], _ => return Err(format!("swizzle {swz}")) };
        v |= sel << (3 * (3 - i));
    }
    Ok(v)
}

/// Largest linear row length in texels the 18-bit field at +0xc bits 14-31 holds.
pub const MAX_ROW_TEXELS: u32 = 1 << 18;

/// Image entry. `pitch` Some(bytes) = linear image with that row pitch, which may be longer than the width [meas capshare1: BGRA8 and
/// RGBA8 100, 300, 780 wide in rows of 128, 320, 800; RGBA16F in rows of 112, 304, 784]; None = optimal (twiddled). The optimal form
/// for uncompressed images of 8x8 and more is not decoded and refused: its +8/+0xc hold no VA (+8 = 0x10000000 in all
/// 8 capst/cap6 texture entries whatever the allocation; +0xc 0x40002000 or 0x4000a000, 2 values; the 32x32 attachment
/// entries have +8 = 0 / 0x20000000), so where the texels are is not known (DRAWS-NOTES 2026-12-18 capst).
pub fn sampled_image(w: u32, h: u32, va: u64, f: Format, swz: &str, pitch: Option<u32>) -> Result<[u32; 8], String> {
    if w == 0 || h == 0 || w > 8192 || h > 8192 { return Err(format!("image size {w}x{h}")); }
    if va >> 40 != 0 { return Err(format!("image va {va:#x} above 40 bits")); }
    let (code, _, w4, w7) = f.spec();
    let w0 = ((w - 1) & 31) << 27 | code << 15 | swizzle(f, swz)? << 3 | if pitch.is_some() { 4 } else { 1 };
    let w1 = (w - 1) >> 5 | (h - 1) << 10;
    let stride = match pitch {
        None if f != Format::Astc4x4 && w >= 8 && h >= 8 => return Err("optimal image of 8x8 or more: the vendor stores it FBC-compressed (0xec table entry 1, header bytes + compressed 8x8 blocks, capmix3 t_*); descriptors in optimal_fbc_image, but the compression is not decoded so texels cannot be uploaded".into()),
        None if f == Format::Bgr10a2 => return Err("optimal A2R10G10B10 image: only linear ones captured (capui2)".into()),
        None if f == Format::Bgra8Srgb => return Err("optimal BGRA8 sRGB image: only linear ones captured (capshare1)".into()),
        None => 0,
        Some(p) => {
            let bpp = f.bpp().ok_or("linear compressed image not captured")?;
            if p % bpp != 0 || p / bpp < w || p / bpp > MAX_ROW_TEXELS { return Err(format!("row pitch {p:#x}")); }
            (p / bpp - 1) << 14
        }
    };
    Ok([w0, w1, va as u32, 0x4000_0000 | stride | (va >> 32) as u32 & 0xff, w4, 0, 0, w7])
}

/// Descriptors of an optimal (FBC-compressed) image as the vendor builds them: the 8-word image entry and the
/// 4-word FBCDC state-table entry 1 (heap 0xec00000000, 16 bytes per entry; entry +8 = 0x10000000 names entry 1, the
/// only texture slot captured; the target takes entry 0). Table word 0 = VA >> 8 | 1, word 1 0x0a000c00 | bit 31; entry +0xc 0x40002000 | bit 15.
/// Bit 31 / bit 15 = the texture is larger than 8x8, independent of the target size [meas capmix3 t_8in8, t_8in16,
/// t_16in8/16/32, t_32in16/32, t_16in32_dl: textures 8/16/32 into targets 8/16/32; device-local vs host-visible
/// memory gives the same words; +0x1c 0x20000 in all 8, linear BGRA8 has 0]. BGRA8 square 8/16/32 only (measured). The texel memory must hold the vendor's
/// compressed form (a header byte per 8x8 block below VA + 0x100, then the compressed blocks), which is NOT decoded:
/// no upload exists for it (TEXTURE-NOTES 2026-12-18).
pub fn optimal_fbc_image(w: u32, h: u32, va: u64, f: Format, swz: &str) -> Result<([u32; 8], [u32; 4]), String> {
    if f != Format::Bgra8 || w != h || ![8, 16, 32].contains(&w) { return Err(format!("optimal {f:?} {w}x{h}: captured BGRA8 8/16/32 square only")); }
    if va & 0xff != 0 || va >> 40 != 0 { return Err(format!("image va {va:#x}")); }
    let l = sampled_image(w, h, 0, f, swz, Some(w * 4))?;
    let big = (w > 8) as u32;
    Ok(([l[0] & !7 | 1, l[1], 0x1000_0000, 0x4000_2000 | big << 15, l[4], 0, 0, 0x0002_0000],
        [(va >> 8) as u32 | 1, 0x0a00_0c00 | big << 31, 0, 0]))
}

/// Sampler description, Vulkan codes (filter 0 nearest 1 linear; address 0 repeat 1 mirror 2 clamp edge 3 border).
#[derive(Clone, Copy, Debug, Default)]
pub struct Sampler { pub mag: u32, pub min: u32, pub mip: u32, pub u: u32, pub v: u32, pub w: u32,
                     pub bias: f32, pub maxlod: f32, pub aniso: u32, pub unnorm: u32, pub border: u32 }

/// Sampler entry (4 words). Field status (pvr/SOLVER-NOTES.md, 122 records incl. capsamp1):
/// decoded (>= 3 values, every record): U/V address 3-bit code {0,1,2,4} at w1 13/16 (W = U at 19), aniso log2 at
/// w1 5-7 (1..16), maxLod x2 at w1 0-4 (0, 1, 2, 4 seen), lodBias: w0 = 0xfff + bias x 256 (-2.5..2 in 0.5 steps seen),
/// border / 2 in w2. Partial (1 bit, 2 values; the notes have no 1-bit rule): mag w1 8, min w1 10, mip w1 12, unnorm
/// w1 24; kept from the hand fit (held-out captures), each flips exactly its bit in capsamp1. Anything never seen is
/// refused by name.
pub fn sampler(s: &Sampler) -> Result<[u32; 4], String> {
    let a = |m: u32| match m { 0 => Ok(0), 1 => Ok(1), 2 => Ok(2), 3 => Ok(4), _ => Err(format!("address mode {m} not captured")) };
    if s.mag > 1 || s.min > 1 || s.mip > 1 || s.unnorm > 1 { return Err("sampler field out of range".into()); }
    if s.w != s.u { return Err(format!("address mode W {} != U {}: W is only captured equal to U", s.w, s.u)); }
    let lod = match s.maxlod { x if x == 0.0 => 0, x if x == 1.0 => 2, x if x == 2.0 => 4, x if x == 4.0 => 8,
                               x => return Err(format!("maxlod {x} not captured (0, 1, 2, 4 only)")) };
    let an = match s.aniso { 0 | 1 => 0, 2 => 1, 4 => 2, 8 => 3, 16 => 4,
                             x => return Err(format!("aniso {x} not captured (1, 2, 4, 8, 16 only)")) } << 5;
    let b2 = s.bias * 2.0;
    if b2 != b2.round() || !(-5.0..=4.0).contains(&b2) { return Err(format!("lodbias {} not captured (-2.5..2 in 0.5 steps)", s.bias)); }
    let w1 = lod | an | s.mag << 8 | s.min << 10 | s.mip << 12 | a(s.u)? << 13 | a(s.v)? << 16 | a(s.w)? << 19 | s.unnorm << 24;
    Ok([(0xfffi32 + b2 as i32 * 128) as u32, w1, s.border >> 1, 0])
}

/// Entry addresses: entry = heap base 0xf000000000 + 16 * index. Images ascend from 0x1002 (0x1000/0x1001 are the
/// driver's own), samplers descend from 0x04000ffe (0x04000fff the driver's) — the indices the vendor driver uses.
pub struct Allocator { next_image: u32, next_sampler: u32 }

pub const STATE_BASE: u64 = 0xf0_0000_0000;
const IMAGE_FIRST: u32 = 0x1002;
const IMAGE_END: u32 = 0x1000 + 0x1000 / 16; // first page (image page 0 of the reservation)
const SAMPLER_FIRST: u32 = 0x0400_0ffe;
const SAMPLER_END: u32 = 0x0400_0f00; // sampler page 0x3ffff

impl Default for Allocator { fn default() -> Self { Allocator { next_image: IMAGE_FIRST, next_sampler: SAMPLER_FIRST } } }

impl Allocator {
    /// Index of a free image entry (8 words = 2 slots) and its VA.
    pub fn image(&mut self) -> Result<(u32, u64), String> {
        if self.next_image + 2 > IMAGE_END { return Err("image page full".into()); }
        let i = self.next_image; self.next_image += 2; Ok((i, STATE_BASE + 16 * i as u64))
    }
    pub fn sampler(&mut self) -> Result<(u32, u64), String> {
        if self.next_sampler < SAMPLER_END { return Err("sampler page full".into()); }
        let i = self.next_sampler; self.next_sampler -= 1; Ok((i, STATE_BASE + 16 * i as u64))
    }
}

/// A linear sampled image whose texels are guest memory: a MAP_SHARED memfd range wrapped with 22.0
/// (`smelt_kmd::MemContext::wrap_host`, flags 0x1833) and mapped at `buf_va` (`buf_size` bytes). Only linear
/// single-level uncompressed images can be wrapped: the guest writes rows of `pitch` bytes and the texture unit
/// reads them as they are. Limits: the wrap is whole 4 KiB pages at a page-aligned host address (wrap_host);
/// pitch a multiple of the texel size, at least one row, at most MAX_ROW_TEXELS texels; the image (offset +
/// pitch * (h - 1) + w * bpp) must lie inside the wrapped range. Mipmapped images (several levels) and ASTC are
/// refused: the linear form holds one level, compressed linear was never captured. After every CPU write the caller
/// cleans the range (13.1 op 1, `Buffer::cache_op`), as the GPU is not IO-coherent here (MEMSHARE-NOTES 6).
pub fn guest_linear_image(buf_va: u64, buf_size: u64, offset: u64, w: u32, h: u32, f: Format, swz: &str, pitch: u32,
                          levels: u32) -> Result<[u32; 8], String> {
    if levels != 1 { return Err(format!("{levels} mip levels: a wrapped linear image holds one")); }
    let bpp = f.bpp().ok_or("compressed (ASTC) images cannot be wrapped linear")? as u64;
    if buf_va & 0xfff != 0 || buf_size & 0xfff != 0 { return Err("wrapped range not whole pages".into()); }
    let end = offset + pitch as u64 * (h as u64 - 1) + w as u64 * bpp;
    if end > buf_size { return Err(format!("image ends at {end:#x}, wrapped range is {buf_size:#x}")); }
    sampled_image(w, h, buf_va + offset, f, swz, Some(pitch))
}
