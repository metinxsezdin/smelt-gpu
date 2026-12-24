//! Textures of several levels for a UI pass: each level's rows placed as the vendor's texture unit reads them, and the image entry.
//!
//! No image in rows has levels on this phone (capui1 `q_mips`), so a pass that reads levels needs the vendor's own layout. It is measured in capui1
//! to capui3 (`m_*`, pvr/UICAP-NOTES.md sections 7 and 13), every texel of 20 BGRA8 and 6 RGBA16F images. With the sides rounded up to powers of two,
//! level 0 comes first and each further level is that block halved, without gaps; in a level texels lie in Morton order, x in bit 0, the longer
//! side's rest above. The order is that of the level's own size rounded up, which is smaller than the block where a side is no more than half of it:
//! the last level of 36x128 is 4x16 in a block of 8x16. The entry's fields for levels also hold in every such entry of the recorded grabs.
//!
//! What was not measured is refused by name ([`refusal`]): other formats, longer sides, narrower blocks, compressed images (we never make one: the
//! texels come as rows, copied by Vulkan, whatever iOS's own image is).

use smelt_cmd::texstate::{self, Format};

/// A format measured with levels: `MTLPixelFormat`, bytes a texel, the longest side, the shortest side of a level's block.
struct Known(u32, u32, u32, u32);
/// BGRA8Unorm: 448x960; 36x128 with 6 levels down to a block of 2x4. RGBA16Float: 256x256; 104x32 and 36x128 down to 32x8 and 8x16.
const KNOWN: [Known; 2] = [Known(80, 4, 960, 2), Known(115, 8, 256, 8)];

fn known(format: u32) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.0 == format)
}

/// A level's size: Metal's rule, at least 1.
pub fn extent(n: u32, level: u32) -> u32 {
    (n >> level).max(1)
}

/// A level's block: the image's size rounded up to powers of two, halved.
fn block(w: u32, h: u32, level: u32) -> (u32, u32) {
    (extent(w.next_power_of_two(), level), extent(h.next_power_of_two(), level))
}

/// Why an image of `levels` levels cannot be made: a class's detail, without "refused: ".
pub fn refusal(format: u32, w: u32, h: u32, levels: u32) -> Option<String> {
    let what = || format!("{levels} levels of {w}x{h}, MTLPixelFormat {format}");
    let Some(&Known(.., side, least)) = known(format) else {
        return Some(format!("{}: only BGRA8 and RGBA16F are measured with levels", what()));
    };
    if w == 0 || h == 0 || w > side || h > side {
        return Some(format!("{}: a side over {side}, none measured", what()));
    }
    if levels < 2 || levels > w.max(h).ilog2() + 1 {
        return Some(format!("{}: no such chain", what()));
    }
    let (bw, bh) = block(w, h, levels - 1);
    (bw.min(bh) < least).then(|| format!("{}: the last level's block is {bw}x{bh}, none under {least} measured", what()))
}

/// Bytes of all levels' rows, one level after the other, without gaps: how the hook copies them and [`place`] takes them.
pub fn rows_bytes(w: u32, h: u32, levels: u32, bpp: u32) -> u64 {
    (0..levels).map(|l| extent(w, l) as u64 * extent(h, l) as u64 * bpp as u64).sum()
}

/// Level `level`'s rows in all levels' rows.
pub fn level_rows(rows: &[u8], w: u32, h: u32, level: u32, bpp: u32) -> Option<&[u8]> {
    let at = rows_bytes(w, h, level, bpp) as usize;
    rows.get(at..at + extent(w, level) as usize * extent(h, level) as usize * bpp as usize)
}

/// Where each level begins in the placed image, and its end behind the last.
pub fn offsets(w: u32, h: u32, levels: u32, bpp: u32) -> Vec<u64> {
    let mut at = vec![0];
    for l in 0..levels {
        let (bw, bh) = block(w, h, l);
        at.push(at[l as usize] + bpp as u64 * bw as u64 * bh as u64);
    }
    at
}

/// A texel's index in a block is `x`'s part or `y`'s part: the two tables. `n` the side, `of` the block's side on this axis, `other` across.
fn part(n: u32, of: u32, other: u32, first: u32) -> Vec<u32> {
    let m = of.min(other).ilog2();
    (0..n).map(|v| {
        let low = (0..m).fold(0, |i, k| i | (v >> k & 1) << (2 * k + first));
        // The rest is there on the longer side only.
        low | (v >> m) << (2 * m)
    }).collect()
}

/// The levels' rows ([`rows_bytes`] of them) placed. What no texel covers stays zero; the vendor does not even map those pages.
pub fn place(rows: &[u8], w: u32, h: u32, levels: u32, bpp: u32) -> Result<Vec<u8>, String> {
    if rows.len() as u64 != rows_bytes(w, h, levels, bpp) {
        return Err(format!("refused: ui-mipmaps: {} bytes of {levels} levels of {w}x{h}", rows.len()));
    }
    match bpp {
        4 => Ok(placed::<4>(rows, w, h, levels)),
        8 => Ok(placed::<8>(rows, w, h, levels)),
        _ => Err(format!("refused: ui-mipmaps: {bpp} bytes a texel")),
    }
}

fn placed<const N: usize>(rows: &[u8], w: u32, h: u32, levels: u32) -> Vec<u8> {
    let at = offsets(w, h, levels, N as u32);
    let mut out = vec![0; at[levels as usize] as usize];
    let mut from = rows;
    for l in 0..levels {
        let (lw, lh) = (extent(w, l), extent(h, l));
        // The order of its own size, not of its block.
        let (bw, bh) = (lw.next_power_of_two(), lh.next_power_of_two());
        let (xs, ys) = (part(lw, bw, bh, 0), part(lh, bh, bw, 1));
        let to = out[at[l as usize] as usize..at[l as usize + 1] as usize].as_chunks_mut::<N>().0;
        let (level, rest) = from.split_at(N * lw as usize * lh as usize);
        for (row, y) in level.chunks_exact(N * lw as usize).zip(&ys) {
            for (texel, x) in row.as_chunks::<N>().0.iter().zip(&xs) {
                to[(x | y) as usize] = *texel;
            }
        }
        from = rest;
    }
    out
}

/// The blocks of an ASTC 4x4 texture of `w` by `h` texels, a row of blocks behind the other, placed: 16 bytes each, in the order of the texels of an image of one
/// level with as many texels as it has blocks (capui2 `a_*`: 780x1740, 162x162, 342x162, every block).
pub fn place_blocks(rows: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    if rows.len() as u64 != 16 * bw as u64 * bh as u64 {
        return Err(format!("refused: ui-texture: {} bytes of a {w}x{h} ASTC texture", rows.len()));
    }
    Ok(placed::<16>(rows, bw, bh, 1))
}

/// The image entry of a placed image at `va`, for a view of `count` of its levels from `first` on. Width and height are the image's in every case.
pub fn entry(format: u32, va: u64, w: u32, h: u32, swizzle: &str, levels: u32, first: u32, count: u32) -> Result<[u32; 8], String> {
    if va & 0xfff != 0 || va >> 40 != 0 || count == 0 || first + count > levels {
        return Err(format!("refused: ui-mipmaps: levels {first} to {} of {levels} at {va:#x}", first + count));
    }
    // The format's code and the bits of word 4, as for an image without levels (`texstate`).
    let (f, code, four) = match format {
        80 => (Format::Bgra8, 0x0c, 0x100),
        115 => (Format::Rgba16f, 0x1c, 0),
        _ => return Err(format!("refused: ui-mipmaps: MTLPixelFormat {format}")),
    };
    let s = texstate::swizzle(f, swizzle).map_err(|e| format!("refused: ui-texture: {e}"))?;
    Ok([((w - 1) & 31) << 27 | code << 15 | s << 3 | 1, (w - 1) >> 5 | (h - 1) << 10, va as u32, 0x6000_0000 | (va >> 32) as u32, four | (count - 1) << 10 | first, 0, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use smelt_cmd::snap::Snapshot;
    use std::path::PathBuf;

    /// A block lies where a texel of its place would, four times as far.
    #[test]
    fn blocks_are_placed_like_texels() {
        for (w, h) in [(162u32, 162u32), (342, 162), (780, 1740), (13, 5), (4, 4)] {
            let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
            let texels: Vec<u8> = (0..bw * bh).flat_map(|i| (i + 1).to_le_bytes()).collect();
            let blocks: Vec<u8> = (0..bw * bh).flat_map(|i| [i + 1, 7, 7, i + 1]).flat_map(u32::to_le_bytes).collect();
            let (t, b) = (place(&texels, bw, bh, 1, 4).unwrap(), place_blocks(&blocks, w, h).unwrap());
            assert_eq!((b.len(), b.len()), (4 * t.len(), 16 * (bw.next_power_of_two() * bh.next_power_of_two()) as usize));
            for (t, b) in t.chunks_exact(4).zip(b.chunks_exact(16)) {
                assert!(b[..4] == *t && b[12..] == *t, "{w}x{h}");
            }
            assert!(place_blocks(&blocks[16..], w, h).is_err());
        }
    }

    /// captri20's pattern `lvl` as BGRA8 bytes: every texel names its place and its level.
    fn texel(x: u32, y: u32, l: u32) -> [u8; 4] {
        [((x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4) as u8, y as u8, x as u8, 0xff]
    }

    fn rows(w: u32, h: u32, levels: u32) -> Vec<u8> {
        (0..levels).flat_map(|l| (0..extent(h, l)).flat_map(move |y| (0..extent(w, l)).flat_map(move |x| texel(x, y, l)))).collect()
    }

    /// capcover's pattern in RGBA16F: x, y, level and 1 as halves (whole numbers up to 2048).
    fn rows16(w: u32, h: u32, levels: u32) -> Vec<u8> {
        let half = |n: u32| if n == 0 { 0 } else { let e = n.ilog2(); ((e + 15) << 10 | (n << (10 - e) & 0x3ff)) as u16 };
        (0..levels).flat_map(|l| (0..extent(h, l)).flat_map(move |y| (0..extent(w, l)).flat_map(move |x| [x, y, l, 1].map(half).map(u16::to_le_bytes).concat()))).collect()
    }

    /// The images of capui1 (7), capui2 (11) and capui3 (10) from their pattern: every mapped byte of the vendor's memory is ours, and every texel lies in a mapped page. The entry word for word.
    #[test]
    fn the_captured_images_byte_for_byte() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut n = 0;
        let one = |name, w, h, levels, first, count| ("capui1", 0xf0_0001_0020, 80, name, w, h, levels, first, count);
        let two = |format, name, w, h, levels| ("capui2", 0xf0_4001_00a0, format, name, w, h, levels, 0, levels);
        let three = |format, name, w, h, levels| ("capui3", 0xf0_4001_00a0, format, name, w, h, levels, 0, levels);
        for (cap, at, format, name, w, h, levels, first, count) in [one("m_512x224_6", 512, 224, 6, 0, 6), one("m_104x32_3", 104, 32, 3, 0, 3), one("m_224x336_4", 224, 336, 4, 0, 4),
            one("m_256x256_5", 256, 256, 5, 0, 5), one("m_124x128_4", 124, 128, 4, 0, 4), one("m_512x224_6_from1", 512, 224, 6, 1, 4), one("m_512x224_6_exp", 512, 224, 6, 0, 6),
            two(80, "m_32x88_4", 32, 88, 4), two(80, "m_28x128_4", 28, 128, 4), two(80, "m_32x400_4", 32, 400, 4), two(80, "m_100x12_3", 100, 12, 3), two(80, "m_448x960_5", 448, 960, 5),
            two(80, "m_448x768_5", 448, 768, 5), two(80, "m_384x576_5", 384, 576, 5), two(115, "m_224x112_4_16f", 224, 112, 4), two(115, "m_64x48_3_16f", 64, 48, 3),
            two(115, "m_256x256_5_16f", 256, 256, 5), two(80, "m_20x40_4", 20, 40, 4), three(80, "m_36x124_4", 36, 124, 4), three(80, "m_36x128_4", 36, 128, 4), three(80, "m_68x128_4", 68, 128, 4),
            three(80, "m_36x128_6", 36, 128, 6), three(80, "m_128x36_5", 128, 36, 5), three(80, "m_36x36_5", 36, 36, 5), three(80, "m_130x256_4", 130, 256, 4), three(115, "m_104x32_3_16f", 104, 32, 3),
            three(115, "m_36x128_4_16f", 36, 128, 4), three(115, "m_68x32_3_16f", 68, 32, 3)] {
            let Ok(s) = Snapshot::load_va(&PathBuf::from(&sp).join(format!("{cap}/out/{name}.va.ta3d"))) else { return println!("SKIP: no {cap}") };
            let (i, k) = s.find(at, 8).unwrap();
            let e: [u32; 8] = s.bufs[i].words[k..k + 8].try_into().unwrap();
            let va = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
            assert_eq!(entry(format, va, w, h, "rgba", levels, first, count).unwrap(), e, "{name}");
            assert_eq!(refusal(format, w, h, levels), None);
            let ours = if format == 80 { place(&rows(w, h, levels), w, h, levels, 4) } else { place(&rows16(w, h, levels), w, h, levels, 8) }.unwrap();
            let mut mapped = vec![false; ours.len().div_ceil(0x1000)];
            for b in s.bufs.iter().filter(|b| (va..va + ours.len() as u64).contains(&b.va)) {
                let at = (b.va - va) as usize;
                let theirs: Vec<u8> = b.words.iter().flat_map(|w| w.to_le_bytes()).take(ours.len() - at).collect();
                // The last page's rest behind the image is not the image's.
                assert!(theirs[..] == ours[at..at + theirs.len()], "{name}: {at:#x}");
                (at / 0x1000..(at + theirs.len()).div_ceil(0x1000)).for_each(|p| mapped[p] = true);
            }
            assert!(ours.chunks(0x1000).zip(&mapped).all(|(p, m)| *m || p.iter().all(|&b| b == 0)), "{name}: a texel in a page the vendor has not mapped");
            println!("{name}: {} of {} pages mapped, all bytes ours", mapped.iter().filter(|m| **m).count(), mapped.len());
            n += 1;
        }
        assert_eq!(n, 28);
    }

    /// Entries of iOS's own textures with levels in the recorded grabs, as the fields say them.
    #[test]
    fn the_entries_of_the_grabs() {
        // (width, height, levels) by the recording: 224x112 has 4.
        assert_eq!(entry(80, 0x80_0000_0000, 224, 112, "rgba", 4, 0, 4).unwrap()[3..5], [0x6000_0080, 0xd00]);
        assert_eq!(entry(80, 0x80_0000_0000, 152, 148, "rgba", 5, 0, 5).unwrap()[3..5], [0x6000_0080, 0x1100]);
    }

    #[test]
    fn what_was_not_measured_is_refused_by_name() {
        for (f, w, h, l, why) in [(70, 224, 112, 4, "only BGRA8"), (80, 448, 961, 5, "a side over 960"), (115, 257, 64, 2, "a side over 256"), (80, 0, 8, 2, "a side over 960"),
            (80, 32, 88, 6, "block is 1x4"), (115, 224, 112, 6, "block is 8x4"), (80, 64, 64, 8, "no such chain"), (80, 64, 64, 1, "no such chain")] {
            assert!(refusal(f, w, h, l).is_some_and(|x| x.contains(why)), "{f} {w}x{h} {l}: {:?}", refusal(f, w, h, l));
        }
        assert_eq!(refusal(80, 32, 88, 3), None);
        // What iOS's recorded passes sample besides.
        for (w, h, l) in [(28, 124, 4), (32, 124, 4), (32, 128, 4), (39, 120, 4), (110, 18, 3), (448, 928, 5), (448, 528, 5), (448, 560, 5)] { assert_eq!(refusal(80, w, h, l), None) }
        assert!(place(&[0; 16], 64, 64, 2, 4).unwrap_err().starts_with("refused: ui-mipmaps: "));
        assert!(entry(80, 0x80_0000_0800, 64, 64, "rgba", 2, 0, 2).is_err() && entry(80, 0x80_0000_0000, 64, 64, "rgba", 2, 1, 2).is_err());
    }

    /// What placing costs on this machine, for the sizes iOS uses most: `cargo test --release ... -- --ignored --nocapture cost`.
    #[test]
    #[ignore = "a measurement"]
    fn cost() {
        for (w, h, l) in [(512, 224, 6), (104, 32, 3), (224, 336, 4), (256, 256, 5), (224, 112, 4), (124, 128, 4), (192, 224, 4), (416, 160, 5)] {
            let r = rows(w, h, l);
            let mut t: Vec<f64> = (0..200).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(place(std::hint::black_box(&r), w, h, l, 4).unwrap()); t.elapsed().as_secs_f64() * 1e6 }).collect();
            t.sort_by(f64::total_cmp);
            println!("{w}x{h} {l} levels: {} bytes of rows, median {:.0} us, {:.2} GB/s", r.len(), t[100], r.len() as f64 / t[100] / 1e3);
        }
    }
}
