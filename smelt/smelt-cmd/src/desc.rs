//! What to render: target size, clear colour, the draw, where everything lives, where the caller's programs are.

use crate::Error;

/// One draw: a triangle list of `vertices` vertices, drawn by the vendor's position-from-index vertex shader
/// (`pvr/sh/tri.vert`). Triangle t of N = vertices / 3 takes `corners`, squeezed into horizontal band t of N
/// (y' = ((y + 1) / 2 + t) / N * 2 - 1): the triangles are not independent, the shader places them.
/// Corners are Vulkan NDC x, y (y = -1 is the top row). `colour` is the pixel word, ABGR (R in the low byte).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub vertices: u32,
    pub corners: [[f32; 2]; 3],
    pub colour: u32,
}

impl Draw {
    /// The centred triangle of rawtri/captri pos=0, red.
    pub const BASE_CORNERS: [[f32; 2]; 3] = [[-0.5, 0.5], [0.5, 0.5], [0.0, -0.5]];
    /// captri pos=2: one oversized triangle covering the whole target.
    pub const FULL_CORNERS: [[f32; 2]; 3] = [[-1.0, -1.0], [3.0, -1.0], [-1.0, 3.0]];

    pub fn triangles(n: u32, corners: [[f32; 2]; 3], colour: u32) -> Draw {
        Draw { vertices: 3 * n, corners, colour }
    }
}

/// Memory layout of the colour target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tiling {
    /// Twiddled and FBC-compressed (the vendor's default for a render target).
    Optimal,
    /// Row-major, uncompressed, row pitch W*4 [meas s08, s13: no row alignment seen]. No FBC table entry.
    Linear,
}

/// Pixel format of the colour target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba8,
    /// B8G8R8A8: the pixel back end swaps R and B; the clear word and colour constants stay as for RGBA8 [meas s07].
    Bgra8,
    /// R16G16B16A16 float, 8 bytes a pixel. Linear at the captured sizes (passes::RGBA16F_SIZES: cap30, capshare1), clear value through
    /// passes::build_with_pass; optimal is refused by `check` (32x32 was captured, cap14 w03_h1, but not its readback copy at other sizes).
    Rgba16f,
    /// B8G8R8A8 with the sRGB curve: linear at the captured sizes (passes::SRGB_SIZES), through passes::build_with_pass.
    Bgra8Srgb,
    /// A2B10G10R10 (Metal RGB10A2Unorm 90) and A2R10G10B10 (Metal BGR10A2Unorm 94), 4 bytes a pixel: 32x32 optimal
    /// only (capfmt 2026-12-18; words from `mtlstate::target10_from_metal`). `check` refuses other sizes and tilings.
    A2b10g10r10,
    A2r10g10b10,
}

impl Format {
    /// The 10-bit formats' measured words (capfmt), None for the others.
    pub fn target10(self) -> Option<crate::mtlstate::Tgt10> {
        match self {
            Format::A2b10g10r10 => crate::mtlstate::target10_from_metal(90).ok(),
            Format::A2r10g10b10 => crate::mtlstate::target10_from_metal(94).ok(),
            _ => None,
        }
    }
}

/// The colour target: size, tiling, format (TARGET-NOTES.md section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub width: u32,
    pub height: u32,
    pub tiling: Tiling,
    pub format: Format,
}

fn rup(n: u32, m: u32) -> u32 {
    n.div_ceil(m) * m
}

impl Target {
    pub fn new(width: u32, height: u32) -> Target {
        Target { width, height, tiling: Tiling::Optimal, format: Format::Rgba8 }
    }
    pub fn linear(&self) -> bool {
        self.tiling == Tiling::Linear
    }
    /// FBC compression (and its table entry) is used for optimal targets only [meas s08, s14].
    pub fn fbc(&self) -> bool {
        self.tiling == Tiling::Optimal
    }
    /// Size the render works on: rounded up to 8 (optimal), exact (linear) [meas s05, s13].
    pub fn size8(&self) -> (u32, u32) {
        if self.linear() { (self.width, self.height) } else { (rup(self.width, 8), rup(self.height, 8)) }
    }
    /// Rounded up to 16 (optimal), exact (linear) [meas s05, s13].
    pub fn size16(&self) -> (u32, u32) {
        if self.linear() { (self.width, self.height) } else { (rup(self.width, 16), rup(self.height, 16)) }
    }
    /// Next powers of two: the twiddled image's padded size [meas: 48 -> 64, 100x36 -> 128x64].
    pub fn pow2(&self) -> (u32, u32) {
        (self.width.next_power_of_two(), self.height.next_power_of_two())
    }
    /// 32x32 tiles of the exact size, also for linear [meas s04, s05].
    pub fn tiles(&self) -> (u32, u32) {
        (self.width.div_ceil(32), self.height.div_ceil(32))
    }
    /// Bytes per row of a linear target.
    pub fn row_pitch(&self) -> u64 {
        self.width as u64 * self.bytes_per_pixel()
    }
    /// 4 (RGBA8, BGRA8) or 8 (RGBA16F).
    pub fn bytes_per_pixel(&self) -> u64 {
        if self.format == Format::Rgba16f { 8 } else { 4 }
    }
    /// Bytes per pixel of the on-chip (SPM) buffer: 8 for RGBA16F, for BGRA8 sRGB [meas capshare1] and for the 10-bit targets (capfmt: SPM state
    /// +0x10 0x200 and the constants one page later than RGBA8, 0x8000376000), else 4.
    pub fn spm_bytes_per_pixel(&self) -> u64 {
        if matches!(self.format, Format::Rgba16f | Format::Bgra8Srgb) || self.format.target10().is_some() { 8 } else { 4 }
    }
    /// RGBA16F's measured words (passes::rgba16f_target); None for the 8-bit formats or a size not captured.
    pub fn rgba16f(&self) -> Option<crate::passes::Rgba16fTarget> {
        (self.format == Format::Rgba16f).then(|| crate::passes::rgba16f_target(self.width, self.height, self.linear()).ok()).flatten()
    }
    /// The pixel word the target holds for a colour given as ABGR (R in the low byte).
    pub fn pixel(&self, abgr: u32) -> u32 {
        match self.format {
            Format::Rgba8 => abgr,
            Format::Bgra8 => (abgr & 0xff00_ff00) | (abgr & 0xff) << 16 | (abgr >> 16 & 0xff),
            // Not a 32-bit pixel; no RGBA16F picture is read by this crate (refused in `check`).
            Format::Rgba16f => abgr,
            // The colour goes through the sRGB curve: the expected words are the capture job's own.
            Format::Bgra8Srgb => abgr,
            // Not an 8-bit-per-channel pixel: no 10-bit picture is read by this crate (the expected words are the
            // capture job's own, capfmt jobs.txt).
            Format::A2b10g10r10 | Format::A2r10g10b10 => abgr,
        }
    }
}

/// GPU addresses of everything the commands point to. [`Layout::vendor`] gives the vendor's placement for a target;
/// the caller's 32x32 input (tri_va.bin) is moved to it by `Snapshot::prepare`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Colour target (optimal: compressed, addressed through the FBC table; linear: through its image state).
    pub image: u64,
    /// Bytes of the colour target allocation: page(Wp*Hp*4) + one page (FBC header) optimal, page(pitch*H) linear.
    pub image_size: u64,
    /// The vendor's SPM buffer (not allocated by us; only named in its texture state).
    pub spm: u64,
    /// Vertex buffer page (unused by the index-only shader; allocated like the vendor).
    pub vertex: u64,
    /// Linear target of the 137.4 copy.
    pub readback: u64,
    /// Reservation of the readback buffer: page(W*H*4 + 1) [fit: all 16 runs].
    pub readback_size: u64,
    /// Push constants, draw record and per-render state (0x20000 bytes).
    pub consts: u64,
    /// Transfer (TDM) control stream.
    pub tdm_stream: u64,
    /// Per-render state record (TA +0x18).
    pub state_record: u64,
    /// TA +0x10, 3D +0x90: the GPU-only page 0x8000122100, or the start of `ta_buf` when there is one.
    pub ta_ctrl: u64,
    /// Buffer after the constants when 8 * tiles > 0xf00 (flags 0x0500000000000103; size 0 = none) [fit cap16].
    pub ta_buf: u64,
    pub ta_buf_size: u64,
    /// Unreferenced 0x80000333 buffer after it when max(Wp, Hp) >= 256 (size 0 = none) [fit cap16, s06].
    pub extra: u64,
    pub extra_size: u64,
    /// GPU-only addresses of TA +0x48 / +0x50 (3D +0x98.. too).
    pub geom_a: u64,
    pub geom_b: u64,
    /// FBC state table (heap 0xec), entry 0 = colour target (optimal targets only).
    pub fbc_table: u64,
    /// VDM control stream.
    pub vdm: u64,
    /// The zero page of TDM +0x08.
    pub tdm_scratch: u64,
    /// Fragment context data +0x08 (a 0x2000 buffer).
    pub frag_ctx_buf: u64,
    /// Geometry context data +0x08 (component-control heap base) and +0x10.
    pub geom_ctx_base: u64,
    pub geom_ctx_ptr: u64,
    /// Image states: the copy source, the SPM state (+0x20 of its page) and the colour target's own state
    /// (0xf040011000, index 0x1100 of the end-of-tile word 0x04001100 [inf]).
    pub copy_src_state: u64,
    pub spm_state: u64,
    pub target_state: u64,
}

fn page(n: u64) -> u64 {
    (n + 0xfff) & !0xfff
}

impl Layout {
    /// The vendor's addresses for a target (pvr/tools/mksize.py `layout`) [fit: r02 r07 s01-s16]. Every allocation
    /// after the image moves by the growth of what lies before it.
    pub fn vendor(t: &Target) -> Layout {
        Layout::vendor_rows(t, t.width)
    }

    /// The same for a linear target whose rows are `row` pixels long [meas capshare1: the SPM buffer follows page(row * H * bytes) at
    /// 100x36, 300x300, 780x1740 BGRA8 and 780x1740 RGBA16F].
    pub fn vendor_rows(t: &Target, row: u32) -> Layout {
        let (w, h) = (t.width as u64, t.height as u64);
        let (wp, hp) = t.pow2();
        let padded = page(wp as u64 * hp as u64 * 4);
        let image_size = match t.rgba16f() {
            Some(f) if !t.linear() => f.image_size, // page(W*H*8) + FBC header [meas w03_h1: SPM at 0x8000372000]
            _ if t.linear() => page(row as u64 * t.bytes_per_pixel() * h),
            _ => padded + crate::size::fbc_header(t.width, t.height),
        };
        let image = 0x80_0036_f000;
        let spm = image + image_size;
        // The SPM buffer keeps the padded size with a height of at least 32 [fit capsz 280x12, 74x6, 76x8].
        let vertex = spm + page(wp as u64 * (hp as u64).max(32) * t.spm_bytes_per_pixel()); // the SPM buffer keeps the padded size, even for linear (s13)
        let readback = vertex + 0x1000;
        let readback_size = page(w * h * t.bytes_per_pixel() + 1); // RGBA16F [meas cap30, capshare1: 32x32, 104x32, 780x1740]
        let consts = readback + readback_size;
        // After the constants: the ta buffer, the extra buffer, then the TDM stream (crate::size) [fit cap16].
        let ta_buf_size = crate::size::ta_buf_size(t.width, t.height);
        let extra_size = crate::size::extra_size(t.width, t.height);
        let ta_buf = consts + 0x20000;
        Layout {
            image,
            image_size,
            spm,
            vertex,
            readback,
            readback_size,
            consts,
            tdm_stream: consts + 0x20000 + ta_buf_size + extra_size,
            state_record: 0x80_0002_0d80,
            ta_ctrl: if ta_buf_size != 0 { ta_buf } else { 0x80_0012_2100 },
            ta_buf,
            ta_buf_size,
            extra: ta_buf + ta_buf_size,
            extra_size,
            geom_a: 0x80_0011_f080,
            geom_b: 0x80_0011_f100,
            fbc_table: 0xec_0000_0000,
            vdm: 0xeb_0000_2000,
            tdm_scratch: 0x80_0002_2000,
            frag_ctx_buf: 0x80_0012_0000,
            geom_ctx_base: 0xeb_0000_0000,
            geom_ctx_ptr: 0x80_000b_a080,
            copy_src_state: 0xf0_4003_1000,
            spm_state: 0xf0_4001_0020,
            target_state: 0xf0_4001_1000,
        }
    }

    /// The 32x32 optimal layout (rawtri's compiled-in addresses) for a target whose image and readback fit its
    /// 0x2000-byte windows (e.g. 32x32 linear); None otherwise. Nothing moves: the GPU needs consistent
    /// addresses, not the vendor's.
    pub fn keep(t: &Target) -> Option<Layout> {
        let base = Layout::vendor(&Target::new(32, 32));
        let own = Layout::vendor(t);
        (own.image_size <= base.image_size && own.readback_size <= base.readback_size).then_some(base)
    }

    /// End of the region that moves with the target size (end of the TDM stream).
    pub fn end(&self) -> u64 {
        self.tdm_stream + 0x20000
    }
}

/// Where the caller's programs are. PDS offsets are relative to the PDS heap 0xda00000000; the PDS data blocks
/// start with the DMA source addresses the builders patch. Values are the caller's (its code layout), so the
/// words that carry them count as input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Programs {
    pub pds_heap: u64,
    /// Vertex shader PDS program (VDM words 20-26).
    pub vtx_code: u32,
    pub vtx_data: u32,
    /// Per-draw "shared" program: DMA of push constants (+0) and shader literals (+0x10) (VDM words 0-4).
    pub shared_code: u32,
    pub shared_data: u32,
    /// Fragment shader PDS data (in the constants' state block): DMA of the colour (+0).
    pub frag_data: u32,
    /// Per-render program of 3D +0x54.
    pub render_data: u32,
    /// Background (clear) program, 3D +0x1c8/+0x1cc/+0x1d0; data +0 = address of the clear word.
    pub bg_code: u32,
    pub bg_code2: u32,
    pub bg_data: u32,
    /// End-of-tile program, 3D +0x1e0/+0x1e4/+0x1e8; data +0 = address of the emit word.
    pub eot_code: u32,
    pub eot_code2: u32,
    pub eot_data: u32,
    /// Transfer programs named in the TDM stream (+0xb4, +0xb8, +0xc0); data +0x80 = TDM stream address.
    pub tdm_a: u32,
    pub tdm_b: u32,
    pub tdm_data: u32,
    /// Four USC words that change with the tile count (0xe000249400 +0..+0xc) [meas, table].
    pub usc_tile_words: u64,
    /// The per-render USC program of 3D +0x54: +0, +4, +0xc change when FBC is off [meas s08 s10-s13].
    pub usc_render_words: u64,
}

impl Programs {
    /// The vendor's program placement in the captured buffers [meas].
    pub fn vendor() -> Programs {
        Programs {
            pds_heap: 0xda_0000_0000,
            vtx_code: 0x1da80,
            vtx_data: 0x1f000,
            shared_code: 0x1db00,
            shared_data: 0x1f040,
            frag_data: 0x1f020,
            render_data: 0x1f070,
            bg_code: 0x1d680,
            bg_code2: 0x1d700,
            bg_data: 0x1f080,
            eot_code: 0x1d780,
            eot_code2: 0x1d800,
            eot_data: 0x1f090,
            tdm_a: 0x3f000,
            tdm_b: 0x3f100,
            tdm_data: 0x3f080,
            usc_tile_words: 0xe0_0024_9400,
            usc_render_words: 0xe0_0024_a000,
        }
    }
}

/// USC words 0xe000249400 +0/+4/+8/+0xc by number of 32x32 tiles [meas, table only]: +4/+0xc low byte 0x40 >>
/// log2(tiles) up to 8 tiles; 16 and 64 tiles change +0 and +8 too. 16 and 64 come from the held-out runs s03, s06.
pub const USC_TILES: [(u32, [u32; 4]); 6] = [
    (1, [0x0000_019c, 0x8000_0440, 0x6520_019c, 0x8000_4440]),
    (2, [0x0000_019c, 0x8000_0420, 0x6520_019c, 0x8000_4420]),
    (4, [0x0000_019c, 0x8000_0410, 0x6520_019c, 0x8000_4410]),
    (8, [0x0000_019c, 0x8000_0408, 0x6520_019c, 0x8000_4408]),
    (16, [0x4000_019c, 0x8000_0400, 0x0128_019c, 0x8000_4400]),
    (64, [0x0400_019c, 0x8000_0400, 0x6128_019c, 0x8000_4400]),
];
pub const USC_TILES_HELD_OUT: [u32; 2] = [16, 64];
/// Linear targets: USC 0xe000249400 +0xc by size [meas s08 32x32, s13 100x36]; rule unknown. 100x36 is from s13.
/// Measured linear USC +0xc words (the rule in `Desc::usc_linear_c` reproduces each).
pub const USC_LINEAR_C: [((u32, u32), u32); 11] = [((32, 32), 0x8000_4400), ((100, 36), 0x8000_4460), ((64, 64), 0x8000_4460),
    ((128, 128), 0x8000_4478), ((256, 32), 0x8000_4470), ((32, 256), 0x8000_4470), ((96, 48), 0x8000_4410), ((64, 32), 0x8000_4440),
    ((1080, 2410), 0x8000_4458), ((200, 120), 0x8000_4470), ((48, 80), 0x8000_4460)];

/// A whole render: clear + draws into a colour target, then a copy to a linear buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Desc {
    pub target: Target,
    /// Clear pixel word, ABGR (as for RGBA8; the target holds `target.pixel(clear)`).
    pub clear: u32,
    pub draws: Vec<Draw>,
    pub layout: Layout,
    pub programs: Programs,
    /// Allow what no capture measured (tile counts and linear sizes outside the tables, FBC entries past
    /// 256x256): the nearest measured value is used, a guess.
    pub force: bool,
    /// Use only what the fit runs taught (TARGET-NOTES 6.4 `--fitonly`): drop the table entries read from the
    /// held-out runs s03, s06, s13 and use the +0x84 constant fitted without s13. For held-out scores only.
    pub fit_only: bool,
    /// Pixels a row of a linear target is long, when that is more than its width (`Desc::with_rows`); None: the width.
    pub row: Option<u32>,
    /// The target's pixels lie in the texture unit's order and not in rows, uncompressed ([`Desc::in_texture_order`]).
    pub morton: bool,
}

impl Desc {
    pub const CLEAR_WORD: u32 = 0xff40_0000;
    pub const RED: u32 = 0xff00_00ff;

    /// rawtri's render at `size` x `size`: optimal RGBA8, clear 0xff400000, one red centred triangle, vendor layout.
    pub fn baseline(size: u32) -> Desc {
        Desc::new(Target::new(size, size))
    }

    /// The baseline render into any target, vendor layout.
    pub fn new(target: Target) -> Desc {
        Desc {
            target,
            clear: Self::CLEAR_WORD,
            draws: vec![Draw::triangles(1, Draw::BASE_CORNERS, Self::RED)],
            layout: Layout::vendor(&target),
            programs: Programs::vendor(),
            force: false,
            fit_only: false,
            row: None,
            morton: false,
        }
    }

    /// As [`Desc::new`] for a linear target whose rows are `row` pixels long (an AHardwareBuffer's stride). What follows the row and not
    /// the width: 3D +0x10c, the stride in the image states that name the target, and the size of its memory; everything else, the
    /// viewport and tile counts included, follows the width [meas capshare1 at_bgra8_*: rows of 128, 320, 800 for 100, 300, 780;
    /// capshare2 at_rgba8_*, at_rgba16f_*, and ap3_* with iOS's 3 attachments].
    pub fn with_rows(target: Target, row: u32) -> Desc {
        Desc { layout: Layout::vendor_rows(&target, row), row: Some(row), ..Desc::new(target) }
    }

    /// A cleared BGRA8 target that the texture unit reads as it is: the bits of x and y in turn, x first, the longer side's rest above, for the sides rounded up to powers of two (UICAP-NOTES 7), uncompressed. It is the job of a target in rows but for two
    /// words: 3D +0xf8 and +0xfc name the logarithm of both sides, and bit 22. +0x10c is the rounded width less one, which is a row's where the width is a power of two, and no other width is taken here
    /// [meas capui1 g_*, a level of an image as colour 0: 256x112, 128x56, 16x7, 52x16, 112x168, held word for word against the same job in rows: `tests/capshare.rs`].
    pub fn in_texture_order(width: u32, height: u32) -> Desc {
        let mut d = Desc { morton: true, ..Desc::new(Target { width, height, tiling: Tiling::Linear, format: Format::Bgra8 }) };
        // A height between two powers of two leaves holes, but its last pixel lies behind those of a target in rows.
        let (x, y) = (width as u64 - 1, height as u64 - 1);
        let m = width.next_power_of_two().min(height.next_power_of_two()).trailing_zeros();
        let last = (0..m).fold(0, |i, k| i | (x >> k & 1) << (2 * k) | (y >> k & 1) << (2 * k + 1)) + ((x >> m | y >> m) << (2 * m));
        d.layout.image_size = page(4 * (last + 1));
        d
    }

    /// Pixels from one row of a linear target to the next.
    pub fn row_pixels(&self) -> u32 {
        self.row.unwrap_or(self.target.width)
    }

    pub fn width(&self) -> u32 {
        self.target.width
    }
    pub fn height(&self) -> u32 {
        self.target.height
    }

    /// The four USC tile words for this target, and whether they were measured for its tile count.
    pub fn usc_tile_words(&self) -> ([u32; 4], bool) {
        let (tx, ty) = self.target.tiles();
        let t = tx * ty;
        let tab: Vec<_> = USC_TILES.iter().filter(|(n, _)| !(self.fit_only && USC_TILES_HELD_OUT.contains(n))).collect();
        match tab.iter().find(|(n, _)| *n == t) {
            Some((_, w)) => (*w, true),
            None => (tab.iter().rev().find(|(n, _)| *n <= t).unwrap_or(&tab[0]).1, false),
        }
    }

    /// USC +0xc for a linear target, and whether this size is covered. Rule [fit: cap12 (9 linear sizes, 64x64 to
    /// 1080x2410) + s08 + s13, all 11 right]: 0x80004400 | rev4(k & 15) << 3, k = pages of the image - 1. Meaning
    /// unknown. Covered: the exact sizes of `size::USC_LINEAR_08` (cap12 + cap16).
    pub fn usc_linear_c(&self) -> (u32, bool) {
        let (w, h) = (self.width() as u64, self.height() as u64);
        let k = (page(w * 4 * h) / 0x1000 - 1) as u32;
        let c = 0x8000_4400 | ((k & 15).reverse_bits() >> 28) << 3;
        (c, crate::size::linear_usc(w as u32, h as u32).is_some())
    }

    /// Linear USC +0/+4/+8 (crate::size), None for a size never captured.
    pub fn usc_linear_words(&self) -> Option<[u32; 3]> {
        crate::size::linear_usc(self.width(), self.height())
    }

    /// USC 0xe000249400 +0..+0xc by the SPM rule (crate::size::usc_spm_words), for any size and tiling.
    pub fn usc_words_rule(&self) -> [u32; 4] {
        let (wp, hp) = self.target.pow2();
        // The SPM address of this layout: the same as the SPM state (build.rs spm_state) and the allocated buffer.
        crate::size::usc_spm_words(page(wp as u64 * hp as u64 * self.target.spm_bytes_per_pixel()), self.layout.spm)
    }

    /// FBC entry 0 low nibble: 1 up to 128x128, 4 at 256x256 [meas s06 only], and whether it was measured.
    pub fn fbc_nibble(&self) -> (u32, bool) {
        let (w, h) = (self.width(), self.height());
        if w.max(h) < 256 {
            (1, true)
        } else if self.fit_only {
            (1, false)
        } else {
            (4, (w, h) == (256, 256))
        }
    }

    /// Whether the USC words of this size are proven: an accepted optimal size (blind-right or measured), a measured
    /// tile count, or a captured linear size. The words themselves always come from `usc_words_rule`.
    pub fn size_accepted(&self) -> bool {
        let (w, h) = (self.width(), self.height());
        if self.target.linear() {
            self.usc_linear_words().is_some() && self.usc_linear_c().1
        } else {
            crate::size::OPTIMAL_CAPTURED.contains(&(w, h)) || self.usc_tile_words().1
        }
    }

    pub fn check(&self) -> Result<(), Error> {
        let (w, h) = (self.width(), self.height());
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return Err(Error::Size { width: w, height: h });
        }
        if self.morton && !(self.target.linear() && self.target.format == Format::Bgra8 && self.row.is_none() && w.is_power_of_two()) {
            return Err(Error::Unmeasured(format!("{:?} {w}x{h} in the texture unit's order: captured uncompressed for BGRA8 alone, and taken in widths that are powers of two", self.target.format)));
        }
        if self.target.format == Format::Rgba16f {
            let lin = self.target.linear();
            let rule = crate::passes::rgba16f_target(w, h, lin);
            let rows = lin && self.row_pixels() > w && crate::passes::RGBA16F_SIZES_ROWS.contains(&(w, h));
            if let (Err(e), false) = (rule, rows || lin && self.force) {
                // kept wording: "not in passes::RGBA16F_SIZES" (tests/rgba16f_sizes.rs); the rule is now a size range
                return Err(Error::Unmeasured(format!("RGBA16F {w}x{h} {:?}: not in passes::RGBA16F_SIZES rule ({e:?})", self.target.tiling)));
            }
            if !lin && !self.target.fbc() {
                return Err(Error::Unmeasured(format!("RGBA16F {w}x{h}: optimal without FBC not captured")));
            }
            if !lin && (w, h) != (32, 32) {
                return Err(Error::Unmeasured(format!("RGBA16F {w}x{h}: SPM state +0x20 whole word measured at 32x32 optimal only (w03_h1), and linear")));
            }
            // Linear: the readback copy, the SPM state and the clear are captured (cap30 t2_lin, capshare1 t_rgba16f_*).
            if !lin && !self.force {
                return Err(Error::Unmeasured("RGBA16F optimal run: the TDM readback command for 8-byte pixels is only checked for \
                    linear targets (cap30 t2_lin, capshare1)".into()));
            }
        }
        if self.target.format == Format::Bgra8Srgb && !(self.target.linear() && (self.force || crate::passes::SRGB_SIZES.contains(&(w, h)))) {
            return Err(Error::Unmeasured(format!("BGRA8 sRGB target {w}x{h} {:?}: not in passes::SRGB_SIZES (linear)", self.target.tiling)));
        }
        if let Some(r) = self.row.filter(|r| *r != w) {
            if !self.target.linear() || r < w || r > 4096 {
                return Err(Error::Unmeasured(format!("rows of {r} pixels for a {w}x{h} {:?} target", self.target.tiling)));
            }
            // 3 row lengths each: BGRA8 128, 320, 800 (capshare1), RGBA8 128, 224, 320 and RGBA16F 112, 304, 784 (capshare2).
            if !matches!(self.target.format, Format::Bgra8 | Format::Rgba8 | Format::Rgba16f) && !self.force {
                return Err(Error::Unmeasured(format!("{:?} target with rows longer than its width ({r} for {w}): no capture", self.target.format)));
            }
        }
        if self.target.format.target10().is_some() && ((w, h) != (32, 32) || !self.target.fbc()) {
            return Err(Error::Unmeasured(format!("10-bit target {w}x{h} {:?}: captured at 32x32 optimal only (capfmt)", self.target.tiling)));
        }
        if !self.force {
            let (tx, ty) = self.target.tiles();
            let captured = !self.target.linear() && crate::size::OPTIMAL_CAPTURED.contains(&(w, h));
            if !self.target.linear() && !captured && !self.usc_tile_words().1 {
                return Err(Error::Unmeasured(format!("USC words for {} tiles of 32x32 ({w}x{h})", tx * ty)));
            }
            if self.target.linear() && self.usc_linear_words().is_none() {
                return Err(Error::Unmeasured(format!("USC words of a linear {w}x{h} target (size not captured)")));
            }
            if self.target.fbc() && !captured && !self.fbc_nibble().1 {
                return Err(Error::Unmeasured(format!("FBC entry of a {w}x{h} target")));
            }
        }
        if self.draws.len() != 1 {
            return Err(Error::Draws(self.draws.len()));
        }
        let v = self.draws[0].vertices;
        if v == 0 || v % 3 != 0 {
            return Err(Error::Vertices(v));
        }
        Ok(())
    }
}

#[cfg(test)]
mod linear_c_tests {
    use super::*;

    #[test]
    fn linear_usc_c_rule_reproduces_every_capture() {
        for &((w, h), want) in &USC_LINEAR_C {
            let t = Target { width: w, height: h, tiling: Tiling::Linear, format: Format::Rgba8 };
            assert_eq!(Desc::new(t).usc_linear_c().0, want, "{w}x{h}");
        }
        let ok = |w, h| Desc::new(Target { width: w, height: h, tiling: Tiling::Linear, format: Format::Rgba8 }).usc_linear_c().1;
        assert!(ok(32, 32) && ok(64, 64) && ok(64, 32) && ok(100, 36));
        assert!(ok(96, 48) && ok(128, 128) && ok(256, 32) && ok(1080, 2410) && !ok(4096, 4096) && !ok(4096, 64));
    }
}

#[cfg(test)]
mod accepted_tests {
    use super::*;

    #[test]
    fn accepted_optimal_sizes_pass_check_with_rule_words() {
        for &(w, h) in &crate::size::OPTIMAL_CAPTURED {
            let t = Target { width: w, height: h, tiling: Tiling::Optimal, format: Format::Rgba8 };
            let d = Desc::new(t);
            assert!(d.size_accepted(), "{w}x{h}");
            d.check().unwrap_or_else(|e| panic!("{w}x{h}: {e:?}"));
        }
    }
}

#[cfg(test)]
mod spm_tests {
    use super::*;

    /// A layout moved off the vendor's (rawtri's kept 32x32 addresses, and a vendor layout shifted by a texture
    /// page): the USC SPM words and the SPM state name the same address, inside [spm, vertex) that hidden() allocates.
    #[test]
    fn spm_words_and_state_follow_the_layout() {
        let t = Target { tiling: Tiling::Linear, ..Target::new(32, 32) };
        let mut moved = Layout::vendor(&t);
        moved.spm += 0x1000;
        moved.vertex += 0x1000;
        for l in [Layout::keep(&t).expect("fits"), moved] {
            let d = Desc { layout: l.clone(), ..Desc::new(t) };
            let (wp, hp) = d.target.pow2();
            let size = page(wp as u64 * hp as u64 * 4);
            assert_eq!(d.usc_words_rule(), crate::size::usc_spm_words(size, l.spm));
            let st = crate::build::spm_state_for_test(&d);
            assert_eq!(st, l.spm, "SPM state and USC words name one address");
            assert!(l.vertex >= l.spm + size, "the SPM buffer [spm, vertex) holds {size:#x} bytes");
        }
    }
}
