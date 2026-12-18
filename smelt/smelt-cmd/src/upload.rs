//! Texture upload: the vendor's staging -> optimal copy (vkCmdCopyBufferToImage) as a transfer (137.4 / TDM) job,
//! decoded from capfbc (2026-12-18; pvr/TEXTURE-NOTES.md "capfbc decode"). The GPU writes the destination in its own
//! form (FBC-compressed or plain twiddled), so we never have to encode FBC on the CPU.
//!
//! The job is the readback copy of `build::tdm` / `build::tdm_stream` with a linear SOURCE image state (the staging
//! buffer) and a twiddled DESTINATION. Captured: BGRA8 8x8 / 16x16 / 32x32 and RGBA16F 16x16 into an FBC destination,
//! BGRA8 16x16 into a plain (uncompressed) destination; non-square in captw (plain) and capfbc2 (FBC); source row pitch = width (tightly packed). Everything else is
//! refused. The PDS/USC transfer programs stay caller input (vendor code: data +0x80 = stream base, program at +0xb4).

/// Formats with a captured upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpFormat { Bgra8, Rgba16f }

impl UpFormat {
    pub fn bpp(self) -> u32 { match self { UpFormat::Bgra8 => 4, UpFormat::Rgba16f => 8 } }
    /// (source state +0 low 27 bits, source +0x10, stream +0x84 bit 15, stream +0xa0 high bits, FBC table word 1 low)
    /// - per-format constants, each seen in one format only (2 formats captured: not decoded as fields).
    fn spec(self) -> (u32, u32, u32, u32, u32) {
        match self {
            UpFormat::Bgra8 => (0x000c_0b64, 0x100, 1 << 15, 0x0016_8000, 0x0a00_0c00),
            UpFormat::Rgba16f => (0x0011_8364, 0x200, 0, 0x0011_8000, 0x0a04_1c00),
        }
    }
}

/// Where the copy writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    /// FBC-compressed optimal image at this VA (256-byte aligned): named through FBCDC table entry 1 (heap 0xec).
    Fbc(u64),
    /// Uncompressed twiddled image at this VA (image compression control DISABLED / MUTABLE_FORMAT, capfbc u_*).
    Plain(u64),
}

/// The words of one upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    /// Stream +0x00: 0x04000000 | source state index (read by the PDS DMA at data +0x80).
    pub stream0: u32,
    /// Stream +0x80 .. +0xcc (19 words); +0xb4/+0xb8/+0xc0 are the caller's PDS offsets.
    pub stream: [u32; 19],
    /// Source image state (0xf040000000 + 16 * index): 8 image words + the 2 sampler words at +0x20.
    pub src_state: [u32; 10],
    /// FBCDC table entry 1 (0xec00000010) for an FBC destination.
    pub fbc_entry: Option<[u32; 4]>,
}

/// TDM command (137.4, 56 bytes) - identical words to the readback copy [meas capfbc l_* 10 commands]:
/// +8 zero page, +0x10/+0x14 0x20, +0x18 stream + 0x80, +0x20.. three constant words.
pub fn tdm_command(zero_page: u64, stream_va: u64) -> [u32; 14] {
    let s = stream_va + 0x80;
    [0, 0, zero_page as u32, (zero_page >> 32) as u32, 0x20, 0x20, s as u32, (s >> 32) as u32,
     0x080c_0001, 0x0001_0010, 0x0001_0000, 0, 0, 0]
}

/// Build the upload words. `src_va` = staging buffer (tightly packed rows), `src_index` = its image-state index
/// (heap 0xf040000000), `pds` = (+0xb4, +0xb8, +0xc0) PDS offsets from the caller.
pub fn upload(w: u32, h: u32, f: UpFormat, src_va: u64, src_index: u32, dest: Dest, pds: (u32, u32, u32)) -> Result<Upload, String> {
    // BGRA8 power-of-two sides 8..=64, any aspect, plain [captw 8x8 16x8 8x16 32x16 64x16 32x32 64x64 + capfbc 16x16]
    // and FBC [capfbc 8/16/32 square, capfbc2 16x8 8x16 32x16 16x32 64x16 16x64 64x64]; RGBA16F 16x16 (plain, FBC) and
    // 32x16 (FBC) only. FBCDC entry 1 word 1 bit 31: clear 8x8 16x8 8x16, set 16x16 and up - not W, not H alone;
    // min(W,H) > 8 and W*H > 128 both fit all 10 shapes, so shapes where they differ (one side 8, other >= 32) are refused.
    let p2 = |n: u32| n.is_power_of_two() && (8..=64).contains(&n);
    let ok = match (f, dest) {
        (UpFormat::Bgra8, Dest::Fbc(_)) => p2(w) && p2(h) && !(w.min(h) == 8 && w.max(h) >= 32),
        (UpFormat::Rgba16f, Dest::Fbc(_)) => (w, h) == (16, 16) || (w, h) == (32, 16),
        (UpFormat::Rgba16f, Dest::Plain(_)) => (w, h) == (16, 16),
        (UpFormat::Bgra8, Dest::Plain(_)) => p2(w) && p2(h),
    };
    if !ok { return Err(format!("upload {f:?} {w}x{h} {dest:?}: captured BGRA8 power-of-two 8..=64 (FBC: not one side 8 with the other >= 32, FBCDC entry 1 bit 31 min-side vs area undecided), RGBA16F 16x16 and 32x16 FBC, 16x16 plain only")); }
    if src_va >> 40 != 0 || src_va & 0xf != 0 { return Err(format!("staging va {src_va:#x}")); }
    if src_index > 0xffff { return Err(format!("source state index {src_index:#x}")); }
    let (s0, s10, b15, a0, t1) = f.spec();
    let (lw, lh) = (w.trailing_zeros(), h.trailing_zeros());
    let (fbc, dlo, dhi, entry) = match dest {
        Dest::Fbc(va) => {
            if va & 0xff != 0 || va >> 40 != 0 { return Err(format!("FBC destination va {va:#x}")); }
            (8, 0x1000_0000, a0 | 0x2000, Some([(va >> 8) as u32 | 1, t1 | ((w.min(h) > 8) as u32) << 31, 0, 0]))
        }
        Dest::Plain(va) => {
            if va & 0xfff != 0 || va >> 40 != 0 { return Err(format!("destination va {va:#x}")); }
            (0, va as u32, a0 | (va >> 32) as u32, None)
        }
    };
    let (wm, hm) = (w - 1, h - 1);
    // +0x84 bits 24-28 log2 W, 29-31 log2 H; +0x8c H-1, +0x90 W-1 [meas captw 16x8 8x16 32x16 64x16]
    let stream = [0x2000_0005, lh << 29 | lw << 24 | 0x006d_2100 | b15 | fbc, 0, hm, wm, 0, wm, dlo, dhi, 2, 0x5400_0000,
                  wm, hm, pds.0, pds.1, 0, pds.2, 0x0800_0001, 8];
    let src_state = [wm << 27 | s0, wm >> 5 | hm << 10, src_va as u32, 0x4000_0000 | wm << 14 | (src_va >> 32) as u32,
                     s10, 0, 0, 0, 0xfff, 0x0002_4000];
    Ok(Upload { stream0: 0x0400_0000 | src_index, stream, src_state, fbc_entry: entry })
}

/// Texel order of a plain (uncompressed) optimal image: Morton / Z order with x in bit 0, y in bit 1, interleaved for
/// the low min(log2 w, log2 h) bits; the extra bits of the longer side follow above, in order (no padding: w*h texels)
/// [meas capfbc u_nocomp 16x16, captw 8x8 16x8 8x16 32x16 64x16 32x32 64x64, RGBA16F 16x16]. Power-of-two sides 8..=64.
pub fn twiddle_index(x: u32, y: u32, w: u32, h: u32) -> Result<u32, String> {
    let ok = |n: u32| n.is_power_of_two() && (8..=64).contains(&n);
    if !ok(w) || !ok(h) { return Err(format!("twiddle order of {w}x{h}: only power-of-two sides 8..=64 captured")); }
    if x >= w || y >= h { return Err(format!("texel ({x},{y}) outside {w}x{h}")); }
    let (lw, lh) = (w.trailing_zeros(), h.trailing_zeros());
    let m = lw.min(lh);
    let low = (0..m).fold(0, |i, k| i | (x >> k & 1) << (2 * k) | (y >> k & 1) << (2 * k + 1));
    Ok(low | if lw > lh { x >> m << (2 * m) } else { y >> m << (2 * m) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upload_words() {
        let u = upload(16, 16, UpFormat::Bgra8, 0x80_0037_1000, 0x1100, Dest::Fbc(0x80_0037_0000), (0x1f000, 0x1f100, 0x1f080)).unwrap();
        assert_eq!(u.stream[1], 0x846d_a108);
        assert_eq!(u.src_state[..4], [0x780c_0b64, 0x3c00, 0x0037_1000, 0x4003_c080]);
        assert_eq!(u.fbc_entry, Some([0x8000_3701, 0x8a00_0c00, 0, 0]));
        assert!(upload(32, 8, UpFormat::Bgra8, 0, 0, Dest::Fbc(0), (0, 0, 0)).is_err());
        assert_eq!(twiddle_index(1, 0, 16, 16), Ok(1));
        assert_eq!(twiddle_index(0, 1, 16, 16), Ok(2));
        assert_eq!(twiddle_index(4, 0, 16, 16), Ok(16));
        assert_eq!(twiddle_index(32, 0, 64, 16), Ok(512));
        assert_eq!(twiddle_index(0, 8, 8, 16), Ok(64));
    }
}
