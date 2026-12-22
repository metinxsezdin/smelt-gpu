//! Textures of several levels for a UI pass: each level's rows placed as the vendor's texture unit reads them, and the image entry.
//!
//! No image in rows has levels on this phone (capui1 `q_mips`), so a pass that reads levels needs the vendor's own layout. It is measured in capui1
//! (`m_*`, pvr/UICAP-NOTES.md section 7): five BGRA8 images, sides up to 512, every texel. With the sides rounded up to powers of two,
//! level 0 comes first and each further level is that block halved, without gaps; in a level texels lie in Morton order, x in bit 0, the longer
//! side's rest above. The entry's fields for levels also hold in every such entry of the recorded grabs.
//!
//! What was not measured is refused by name ([`refusal`]): other formats, sides over 512, blocks with a side under 8, compressed images (we never
//! make one: the texels come as rows, copied by Vulkan, whatever iOS's own image is).

use smelt_cmd::texstate::{self, Format};

/// `MTLPixelFormatBGRA8Unorm`, the only format measured with levels.
const BGRA8: u32 = 80;
/// The longest side measured.
const SIDE_MOST: u32 = 512;
/// The shortest side of a level's block measured (the 16x8 one of 512x224's last level).
const BLOCK_LEAST: u32 = 8;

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
    if format != BGRA8 {
        return Some(format!("{}: only BGRA8 is measured with levels", what()));
    }
    if w == 0 || h == 0 || w > SIDE_MOST || h > SIDE_MOST {
        return Some(format!("{}: a side over {SIDE_MOST}, none measured", what()));
    }
    if levels < 2 || levels > w.max(h).ilog2() + 1 {
        return Some(format!("{}: no such chain", what()));
    }
    let (bw, bh) = block(w, h, levels - 1);
    (bw.min(bh) < BLOCK_LEAST).then(|| format!("{}: the last level's block is {bw}x{bh}, none under {BLOCK_LEAST} measured", what()))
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
pub fn offsets(w: u32, h: u32, levels: u32) -> Vec<u64> {
    let mut at = vec![0];
    for l in 0..levels {
        let (bw, bh) = block(w, h, l);
        at.push(at[l as usize] + 4 * bw as u64 * bh as u64);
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
pub fn place(rows: &[u8], w: u32, h: u32, levels: u32) -> Result<Vec<u8>, String> {
    if rows.len() as u64 != rows_bytes(w, h, levels, 4) {
        return Err(format!("refused: ui-mipmaps: {} bytes of {levels} levels of {w}x{h}", rows.len()));
    }
    let at = offsets(w, h, levels);
    let mut out = vec![0; at[levels as usize] as usize];
    let mut from = rows;
    for l in 0..levels {
        let (lw, lh, (bw, bh)) = (extent(w, l), extent(h, l), block(w, h, l));
        let (xs, ys) = (part(lw, bw, bh, 0), part(lh, bh, bw, 1));
        let to = out[at[l as usize] as usize..at[l as usize + 1] as usize].as_chunks_mut::<4>().0;
        let (level, rest) = from.split_at(4 * lw as usize * lh as usize);
        for (row, y) in level.chunks_exact(4 * lw as usize).zip(&ys) {
            for (texel, x) in row.as_chunks::<4>().0.iter().zip(&xs) {
                to[(x | y) as usize] = *texel;
            }
        }
        from = rest;
    }
    Ok(out)
}

/// The image entry of a placed image at `va`, for a view of `count` of its levels from `first` on. Width and height are the image's in every case.
pub fn entry(va: u64, w: u32, h: u32, swizzle: &str, levels: u32, first: u32, count: u32) -> Result<[u32; 8], String> {
    if va & 0xfff != 0 || va >> 40 != 0 || count == 0 || first + count > levels {
        return Err(format!("refused: ui-mipmaps: levels {first} to {} of {levels} at {va:#x}", first + count));
    }
    let s = texstate::swizzle(Format::Bgra8, swizzle).map_err(|e| format!("refused: ui-texture: {e}"))?;
    Ok([((w - 1) & 31) << 27 | 0x0c << 15 | s << 3 | 1, (w - 1) >> 5 | (h - 1) << 10, va as u32, 0x6000_0000 | (va >> 32) as u32, 0x100 | (count - 1) << 10 | first, 0, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use smelt_cmd::snap::Snapshot;
    use std::path::PathBuf;

    /// captri20's pattern `lvl` as BGRA8 bytes: every texel names its place and its level.
    fn texel(x: u32, y: u32, l: u32) -> [u8; 4] {
        [((x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4) as u8, y as u8, x as u8, 0xff]
    }

    fn rows(w: u32, h: u32, levels: u32) -> Vec<u8> {
        (0..levels).flat_map(|l| (0..extent(h, l)).flat_map(move |y| (0..extent(w, l)).flat_map(move |x| texel(x, y, l)))).collect()
    }

    /// The seven images of capui1 from their pattern: every mapped byte of the vendor's memory is ours, and every texel lies in a mapped page. The entry word for word.
    #[test]
    fn the_captured_images_byte_for_byte() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut n = 0;
        for (name, w, h, levels, first, count) in [("m_512x224_6", 512, 224, 6, 0, 6), ("m_104x32_3", 104, 32, 3, 0, 3), ("m_224x336_4", 224, 336, 4, 0, 4), ("m_256x256_5", 256, 256, 5, 0, 5),
            ("m_124x128_4", 124, 128, 4, 0, 4), ("m_512x224_6_from1", 512, 224, 6, 1, 4), ("m_512x224_6_exp", 512, 224, 6, 0, 6)] {
            let Ok(s) = Snapshot::load_va(&PathBuf::from(&sp).join(format!("capui1/out/{name}.va.ta3d"))) else { return println!("SKIP: no capui1") };
            let (i, k) = s.find(0xf0_0001_0020, 8).unwrap();
            let e: [u32; 8] = s.bufs[i].words[k..k + 8].try_into().unwrap();
            let va = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
            assert_eq!(entry(va, w, h, "rgba", levels, first, count).unwrap(), e, "{name}");
            assert_eq!(refusal(80, w, h, levels), None);
            let ours = place(&rows(w, h, levels), w, h, levels).unwrap();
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
        assert_eq!(n, 7);
    }

    /// Entries of iOS's own textures with levels in the recorded grabs, as the fields say them.
    #[test]
    fn the_entries_of_the_grabs() {
        // (width, height, levels) by the recording: 224x112 has 4.
        assert_eq!(entry(0x80_0000_0000, 224, 112, "rgba", 4, 0, 4).unwrap()[3..5], [0x6000_0080, 0xd00]);
        assert_eq!(entry(0x80_0000_0000, 152, 148, "rgba", 5, 0, 5).unwrap()[3..5], [0x6000_0080, 0x1100]);
    }

    #[test]
    fn what_was_not_measured_is_refused_by_name() {
        for (f, w, h, l, why) in [(115, 224, 112, 4, "only BGRA8"), (80, 448, 960, 5, "a side over 512"), (80, 513, 64, 2, "a side over 512"), (80, 0, 8, 2, "a side over 512"),
            (80, 32, 88, 4, "block is 4x16"), (80, 64, 64, 8, "no such chain"), (80, 64, 64, 1, "no such chain")] {
            assert!(refusal(f, w, h, l).is_some_and(|x| x.contains(why)), "{f} {w}x{h} {l}: {:?}", refusal(f, w, h, l));
        }
        assert_eq!(refusal(80, 32, 88, 3), None);
        assert!(place(&[0; 16], 64, 64, 2).unwrap_err().starts_with("refused: ui-mipmaps: "));
        assert!(entry(0x80_0000_0800, 64, 64, "rgba", 2, 0, 2).is_err() && entry(0x80_0000_0000, 64, 64, "rgba", 2, 1, 2).is_err());
    }

    /// What placing costs on this machine, for the sizes iOS uses most: `cargo test --release ... -- --ignored --nocapture cost`.
    #[test]
    #[ignore = "a measurement"]
    fn cost() {
        for (w, h, l) in [(512, 224, 6), (104, 32, 3), (224, 336, 4), (256, 256, 5), (224, 112, 4), (124, 128, 4), (192, 224, 4), (416, 160, 5)] {
            let r = rows(w, h, l);
            let mut t: Vec<f64> = (0..200).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(place(std::hint::black_box(&r), w, h, l).unwrap()); t.elapsed().as_secs_f64() * 1e6 }).collect();
            t.sort_by(f64::total_cmp);
            println!("{w}x{h} {l} levels: {} bytes of rows, median {:.0} us, {:.2} GB/s", r.len(), t[100], r.len() as f64 / t[100] / 1e3);
        }
    }
}
