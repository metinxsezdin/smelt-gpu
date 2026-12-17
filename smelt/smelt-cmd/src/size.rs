//! Size rules: everything that changes with the target size, in one place (TARGET-NOTES 7, 8; pvr/tools/mksize.py,
//! whose rules were frozen before the cap16 blind runs). `desc.rs` (single target) uses it; the pass builder
//! (`passes.rs`, end-of-tile words by tile count, cap19) should put its per-size words here too.
//!
//! Measured on linear targets [fit: cap12 9 sizes + cap16 12 sizes + s08 s13; all 18 captures word for word]:
//! - the allocations after the constants (`ta_buf_size`, `extra_size`), which move the TDM stream;
//! - the linear USC words 0xe000249400 +0/+4/+8 (`linear_usc`), by exact size.

fn page(n: u64) -> u64 {
    (n + 0xfff) & !0xfff
}

/// The padded (power-of-two) size.
pub fn padded(w: u32, h: u32) -> (u32, u32) {
    (w.next_power_of_two(), h.next_power_of_two())
}

/// 32x32 tiles of the exact size.
pub fn tiles(w: u32, h: u32) -> u32 {
    w.div_ceil(32) * h.div_ceil(32)
}

/// Bytes of the buffer (flags 0x0500000000000103) the vendor allocates right after the constants: page(8 * n) when
/// 8 * n > 0xf00, n = tiles with each axis rounded up to a multiple of 4; TA +0x10 and 3D +0x90 then point to its
/// start instead of 0x8000122100. 0 = none. [fit cap16; the rounding to 4 was read from the blind runs (exact tile
/// counts were one page short at 1080x1920, 2400x1080, 1440x3120): post-hoc, fits all 24 cap12/cap16 runs.]
pub fn ta_buf_size(w: u32, h: u32) -> u64 {
    let n = (w.div_ceil(32).next_multiple_of(4) * h.div_ceil(32).next_multiple_of(4)) as u64;
    if 8 * n > 0xf00 { page(8 * n) } else { 0 }
}

/// Bytes of the unreferenced 0x80000333 buffer after the ta buffer: page(m * m / 64) for m = max(Wp, Hp) >= 256,
/// else 0 [fit cap16; s06 (256x256 optimal) has it too].
pub fn extra_size(w: u32, h: u32) -> u64 {
    let (wp, hp) = padded(w, h);
    let m = wp.max(hp) as u64;
    if m >= 256 { page(m * m / 64) } else { 0 }
}

/// Linear USC +0 and +8 by exact size [meas: s08, s13, cap12, cap16 fit and blind]. Meaning unknown; no rule:
/// +8 differs between sizes of the same padded size (blind cap16: 6 of 6 wrong when keyed by padded size), so
/// only sizes captured exactly are accepted.
pub const USC_LINEAR_08: [((u32, u32), (u32, u32)); 32] = [
    // capsz blind (frozen d2f4854): right word for word.
    ((780, 1740), (0x0040_019c, 0x4048_019c)), ((512, 224), (0x0008_019c, 0x4528_019c)), ((104, 32), (0x0000_019c, 0x6520_019c)),
    ((32, 32), (0x0000_019c, 0x6520_019c)), ((100, 36), (0x0000_019c, 0x6520_019c)),
    ((64, 64), (0x0000_019c, 0x6520_019c)), ((128, 128), (0x4000_019c, 0x6520_019c)), ((256, 32), (0x0000_019c, 0x6520_019c)),
    ((32, 256), (0x0000_019c, 0x6520_019c)), ((96, 48), (0x0000_019c, 0x6520_019c)), ((64, 32), (0x0000_019c, 0x6520_019c)),
    ((1080, 2410), (0x0800_019c, 0x44e0_019c)), ((200, 120), (0x2000_019c, 0x0128_019c)), ((48, 80), (0x0000_019c, 0x6520_019c)),
    ((1024, 1024), (0x0080_019c, 0x25a0_019c)), ((1024, 512), (0x0100_019c, 0x24a0_019c)), ((160, 32), (0x0000_019c, 0x6520_019c)),
    ((192, 32), (0x0000_019c, 0x6520_019c)), ((2048, 2048), (0x0010_019c, 0x2530_019c)), ((2048, 1024), (0x0040_019c, 0x2560_019c)),
    ((224, 32), (0x0000_019c, 0x6520_019c)), ((256, 256), (0x0400_019c, 0x2128_019c)), ((32, 192), (0x0000_019c, 0x6520_019c)),
    ((512, 512), (0x0020_019c, 0x2480_019c)), ((512, 256), (0x0008_019c, 0x2528_019c)), ((720, 1280), (0x0040_019c, 0x6588_019c)),
    ((1024, 768), (0x0080_019c, 0x2580_019c)), ((1080, 1920), (0x0010_019c, 0x4560_019c)), ((1440, 3120), (0x0800_019c, 0x4098_019c)),
    ((2400, 1080), (0x0800_019c, 0x44e0_019c)), ((300, 300), (0x0020_019c, 0x0528_019c)), ((640, 480), (0x0100_019c, 0x4088_019c)),
];

/// Address bits 16..25 as USC +0/+8 carry them (high half of the word): bit 16 -> 14, 17 -> 13, 18 -> 10, 19 -> 3,
/// 20 -> 5, 21 -> 8, 22 -> 7, 23 -> 6, 24 -> 4, 25 -> 11 [fit: all 29 captured sizes; bit 25 seen in +0 only; bits
/// below 16 and above 25 never seen set, assumed absent].
const SCATTER: [(u32, u32); 10] = [(16, 14), (17, 13), (18, 10), (19, 3), (20, 5), (21, 8), (22, 7), (23, 6), (24, 4), (25, 11)];

fn scatter(x: u64) -> u32 {
    SCATTER.iter().filter(|(a, _)| x >> a & 1 == 1).map(|(_, b)| 1 << b).sum::<u32>() << 16 | 0x019c
}

/// Low byte of +4 / +0xc: address bits 12..15 (12 -> 6, 13 -> 5, 14 -> 4, 15 -> 3).
const SCATTER_LO: [(u32, u32); 4] = [(12, 6), (13, 5), (14, 4), (15, 3)];

fn scatter_lo(x: u64) -> u32 {
    SCATTER_LO.iter().filter(|(a, _)| x >> a & 1 == 1).map(|(_, b)| 1u32 << b).sum()
}

/// Two USC load words holding a buffer address (bits 12..25 scattered as in `usc_spm_words`), proven on hardware
/// for linear end-of-tile store targets (`0x800036f000` -> `0x2520019c, 0x80000478`; `0x80003b6000` ->
/// `0x6128019c, 0x80000430` in `own16_b`, PASS 1024/1024).
pub fn usc_addr_words(va: u64) -> [u32; 2] {
    [scatter(va), 0x8000_0400 | scatter_lo(va)]
}

/// USC 0xe000249400 +0/+4/+8/+0xc for any target: two instructions holding the SPM buffer's size and address
/// (`spm` = the layout's SPM address, `size` = page(Wp * Hp * 4)) [fit: 46 captures, cap2 s01-s16 (optimal, nofbc,
/// linear), cap12, cap16, cap21; frozen d2f4854 before the capsz blind batch].
pub fn usc_spm_words(size: u64, spm: u64) -> [u32; 4] {
    let [s0, s1] = usc_addr_words(size);
    [s0, s1, scatter(spm), 0x8000_4400 | scatter_lo(spm)]
}

/// Optimal sizes captured whole and rebuilt word for word, accepted beyond the tile-count table: 1080x2410
/// (cap21 single_opt_1080x2410; fit, the FBC header rule was read from it).
/// 780x1740, 832x1792, 104x32: right word for word in the capsz blind batch (frozen d2f4854).
/// capsz2 (blind, frozen 27936a7, 18 iOS sizes): 15 fully right, added; 92x20, 72x44, 74x44 refused (FBC entry 0
/// +0x10, not +1, for padded <= 64 KiB).
pub const OPTIMAL_CAPTURED: [(u32, u32); 19] = [(1080, 2410), (780, 1740), (832, 1792), (104, 32),
    (390, 102), (352, 352), (190, 298), (704, 352), (224, 336), (354, 786), (198, 438), (194, 194), (224, 112),
    (192, 224), (416, 160), (192, 192), (478, 243), (524, 28), (512, 512)];

/// FBC header of an optimal target: page(padded / 256) [fit: one page up to 1024x1024 padded, 0x20000 at
/// 2048x4096 (cap21 single_opt_1080x2410)].
pub fn fbc_header(w: u32, h: u32) -> u64 {
    let (wp, hp) = padded(w, h);
    page(wp as u64 * hp as u64 * 4 / 256)
}

/// What FBC entry 0 adds to (image VA >> 8) [fit]: 1 up to 64 KiB padded (s01-s05, capsz 104x32, 280x12); exact
/// powers of two: padded >> 16 (s06 256x256 only); otherwise the FBC header in 256-byte units, page(padded / 256)
/// >> 8 (capsz 164x164, 174x174, 512x224, 200x440, 202x442, 780x1740, 832x1792; cap21 1080x2410).
pub fn fbc_units(w: u32, h: u32) -> u32 {
    let (wp, hp) = padded(w, h);
    let p = wp as u64 * hp as u64 * 4;
    if p <= 0x10000 {
        1
    } else if (w, h) == (wp, hp) {
        (p >> 16) as u32
    } else {
        (page(p / 256) >> 8) as u32
    }
}

/// Rule for linear USC +0 and +8 (the USC store to the SPM buffer): +0 = scatter(SPM size page(Wp * Hp * 4)),
/// +8 = scatter(SPM address = image 0x800036f000 + page(W * H * 4)). Found offline from the 29 sizes (leave-one-out
/// 29/29 for +8 as a GF(2) map of the SPM page; +0 then by the same map of the size); not yet tested blind.
pub fn linear_usc_rule(w: u32, h: u32) -> [u32; 2] {
    let (wp, hp) = padded(w, h);
    let spm = 0x80_0036_f000 + page(w as u64 * h as u64 * 4);
    [scatter(page(wp as u64 * hp as u64 * 4)), scatter(spm)]
}

/// Linear USC +0, +4, +8, or None when this exact size was never captured (acceptance stays with the captured
/// list; the words come from `linear_usc_rule`, equal to the table for every entry). +4 = 0x80000400 | 0x40 >> L
/// for L = log2(Wp * Hp / 1024) <= 3, else 0x80000400 [fit: all 24, blind 6/6].
pub fn linear_usc(w: u32, h: u32) -> Option<[u32; 3]> {
    USC_LINEAR_08.iter().find(|(k, _)| *k == (w, h))?;
    let p = padded(w, h);
    let l = (p.0 as u64 * p.1 as u64 / 1024).ilog2();
    let [a, c] = linear_usc_rule(w, h);
    Some([a, 0x8000_0400 | if l <= 3 { 0x40 >> l } else { 0 }, c])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usc_rule_reproduces_every_captured_size() {
        for &((w, h), (a, c)) in &USC_LINEAR_08 {
            assert_eq!(linear_usc_rule(w, h), [a, c], "{w}x{h}");
        }
    }

    #[test]
    fn buffers_and_words_of_known_sizes() {
        assert_eq!((ta_buf_size(1080, 2410), extra_size(1080, 2410)), (0x6000, 0x40000));
        assert_eq!((ta_buf_size(1024, 512), extra_size(512, 256)), (0x1000, 0x1000));
        assert_eq!(ta_buf_size(512, 256), 0);
        assert_eq!((ta_buf_size(256, 256), extra_size(256, 256)), (0, 0x1000));
        assert_eq!((ta_buf_size(128, 128), extra_size(128, 128)), (0, 0));
        assert_eq!(linear_usc(96, 48), Some([0x0000_019c, 0x8000_0408, 0x6520_019c]));
        assert_eq!(linear_usc(64, 64), Some([0x0000_019c, 0x8000_0410, 0x6520_019c]));
        assert_eq!(linear_usc(1080, 2410), Some([0x0800_019c, 0x8000_0400, 0x44e0_019c]));
        assert_eq!(linear_usc(4096, 4096), None);
        assert_eq!(linear_usc(1000, 2410), None); // same padded size as 1080x2410, not captured
        assert_eq!(ta_buf_size(1080, 1920), 0x5000);
        assert_eq!(usc_addr_words(0x80_0036_f000), [0x2520_019c, 0x8000_0478]);
        assert_eq!(usc_addr_words(0x80_003b_6000), [0x6128_019c, 0x8000_0430]);
    }
}
