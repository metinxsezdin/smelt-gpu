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

/// GPU addresses of everything the commands point to. [`Layout::vendor`] gives the vendor's placement, which the
/// caller's prepared buffers (tri_va.bin, or pvr/tools/mksize.py output for 64x64) assume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Colour target (compressed; addressed through the FBC table only).
    pub image: u64,
    /// Bytes of the colour target allocation: page(W*H*4) + one page (FBC header?) [meas: 32, 64].
    pub image_size: u64,
    /// The vendor's SPM buffer (not allocated by us; only named in its texture state).
    pub spm: u64,
    /// Vertex buffer page (unused by the index-only shader; allocated like the vendor).
    pub vertex: u64,
    /// Linear target of the 137.4 copy.
    pub readback: u64,
    /// Reservation of the readback buffer: page(W*H*4) + one free page [meas: 32, 64].
    pub readback_size: u64,
    /// Push constants, draw record and per-render state (0x20000 bytes).
    pub consts: u64,
    /// Transfer (TDM) control stream.
    pub tdm_stream: u64,
    /// Per-render state record (TA +0x18).
    pub state_record: u64,
    /// GPU-only page (TA +0x10, 3D +0x90).
    pub ta_ctrl: u64,
    /// GPU-only addresses of TA +0x48 / +0x50 (3D +0x98.. too).
    pub geom_a: u64,
    pub geom_b: u64,
    /// FBC state table (heap 0xec), entry 0 = colour target.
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
    /// Texture states: the copy source, and the two SPM states (+0x20 of the first page, +0 of the second).
    pub copy_src_state: u64,
    pub spm_state_a: u64,
    pub spm_state_b: u64,
}

fn page(n: u64) -> u64 {
    (n + 0xfff) & !0xfff
}

impl Layout {
    /// The vendor's addresses for a W x H target [meas: 32, 64 (r02, r07); three growth tiers as in mksize.py].
    /// Every allocation after the image moves by the growth of what lies before it.
    pub fn vendor(width: u32, height: u32) -> Layout {
        let data = page(width as u64 * height as u64 * 4);
        let grow = data - 0x1000;
        Layout {
            image: 0x80_0036_f000,
            image_size: data + 0x1000,
            spm: 0x80_0037_1000 + grow,
            vertex: 0x80_0037_2000 + 2 * grow,
            readback: 0x80_0037_3000 + 2 * grow,
            readback_size: data + 0x1000,
            consts: 0x80_0037_5000 + 3 * grow,
            tdm_stream: 0x80_0039_5000 + 3 * grow,
            state_record: 0x80_0002_0d80,
            ta_ctrl: 0x80_0012_2100,
            geom_a: 0x80_0011_f080,
            geom_b: 0x80_0011_f100,
            fbc_table: 0xec_0000_0000,
            vdm: 0xeb_0000_2000,
            tdm_scratch: 0x80_0002_2000,
            frag_ctx_buf: 0x80_0012_0000,
            geom_ctx_base: 0xeb_0000_0000,
            geom_ctx_ptr: 0x80_000b_a080,
            copy_src_state: 0xf0_4003_1000,
            spm_state_a: 0xf0_4001_0000,
            spm_state_b: 0xf0_4001_1000,
        }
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
    /// Two USC words (in the program at 0xe000249400) with a size field in bits 4-7 [fit: 4 at 32, 1 at 64].
    pub usc_size_words: [u64; 2],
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
            usc_size_words: [0xe0_0024_9404, 0xe0_0024_940c],
        }
    }
}

/// A whole render: clear + draws into a W x H RGBA8 target, then a copy to a linear buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Desc {
    pub width: u32,
    pub height: u32,
    /// Clear pixel word, ABGR.
    pub clear: u32,
    pub draws: Vec<Draw>,
    pub layout: Layout,
    pub programs: Programs,
    /// Allow sizes other than 32x32 and 64x64 (formulas extrapolated, nothing measured).
    pub force: bool,
}

impl Desc {
    pub const CLEAR_WORD: u32 = 0xff40_0000;
    pub const RED: u32 = 0xff00_00ff;

    /// rawtri's render at `size` x `size`: clear 0xff400000, one red centred triangle, vendor layout.
    pub fn baseline(size: u32) -> Desc {
        Desc {
            width: size,
            height: size,
            clear: Self::CLEAR_WORD,
            draws: vec![Draw::triangles(1, Draw::BASE_CORNERS, Self::RED)],
            layout: Layout::vendor(size, size),
            programs: Programs::vendor(),
            force: false,
        }
    }

    pub fn check(&self) -> Result<(), Error> {
        let measured = self.width == self.height && (self.width == 32 || self.width == 64);
        if !measured && (!self.force || self.width == 0 || self.height == 0 || self.width > 4096 || self.height > 4096) {
            return Err(Error::Size { width: self.width, height: self.height });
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
