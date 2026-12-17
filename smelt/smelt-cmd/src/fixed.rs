//! Constant command/context words and fixed placements of the triangle render that `build.rs` does not name yet
//! (OWNBYTES-NOTES.md, OWNGEN-NOTES.md). Each is a named value with what is known of it; no program code.
//! USC programs stay the caller's input (open list in OWNBYTES-NOTES.md): only their addresses are here.

use crate::build::CTX_GEOM_BYTES;
use crate::desc::Layout;
use crate::Kind::{Measured, Unknown};
use crate::{Block, Placed};

// ---------------------------------------------------------------- placements [meas: the vendor's, all captures]

/// PDS heap offsets of the per-render programs (3D +0x1c8.. +0x1e8, +0x54) and of the copy.
pub const P_BG_DESC: u32 = 0x1d680;
pub const P_BG_CODE: u32 = 0x1d700;
pub const P_EOT_DESC: u32 = 0x1d780;
pub const P_EOT_CODE: u32 = 0x1d800;
pub const P_SPM_DESC: u32 = 0x1d980;
pub const P_PIX_DESC: u32 = 0x1db80;
pub const P_FRAG_CODE: u32 = 0x1dc00;
pub const P_TDM_CODE: u32 = 0x3f000;

/// USC programs (caller input: code not generated yet). Background, per-render background, the 249400 store
/// group, vertex, shared, per-pixel, per-draw fragment, end of render, copy (in no mapped buffer).
pub const U_BG: u64 = 0xe0_0024_9280;
pub const U_PRBG: u64 = 0xe0_0024_9300;
pub const U_SPM: u64 = 0xe0_0024_9400;
pub const U_VS: u64 = 0xe0_0024_9480;
pub const U_SH: u64 = 0xe0_0024_9580;
pub const U_PIX: u64 = 0xe0_0024_9600;
pub const U_FRAG: u64 = 0xe0_0024_9680;
pub const U_EOR: u64 = 0xe0_0024_a000;
pub const U_TDM: u64 = 0xe0_0001_73a0;

/// The 8 context store/resume PDS programs (data, code at +0x30), 0x40 apart, and the USC program each starts.
pub const CTX_PDS: u64 = 0xda_0001_2e20;
pub const CTX_USC: [u64; 8] = [0xe0_0021_6300, 0xe0_0021_63e0, 0xe0_0021_6494, 0xe0_0021_6574, 0xe0_0021_6628,
    0xe0_0021_6708, 0xe0_0021_67bc, 0xe0_0021_689c];
/// Context SP programs (4, PDS SP words not decoded: caller input).
pub const CTX_SP: [u64; 4] = [0xda_0001_2d00, 0xda_0001_2d50, 0xda_0001_2d90, 0xda_0001_2de0];
/// GPU-only context buffers, one per pair of programs (store, resume).
pub const CTX_BUF: [u64; 4] = [0x80_000b_c000, 0x80_000d_5000, 0x80_000e_e000, 0x80_0010_7000];
/// Context PDS data words 2-4: written by the two DOUTWs [meas w3, never varied; meaning unknown].
pub const CTX_DATA: [u32; 3] = [0x43, 0x8000_040c, 0x4000];

// ---------------------------------------------------------------- geometry context data (input of build::ctx_geom)

/// Record words of the geometry context data [meas w3; never varied]: task word 0, W1 per record/task, the data
/// size word, the TASK2 word. Meaning unknown.
pub const CTX_TASK0: u32 = 1;
pub const CTX_W1: [[u32; 2]; 4] = [[0x0498_0000, 0x049c_0000], [0x0480_0000, 0x0484_0000], [0x0498_0000, 0x049c_0000],
    [0x0480_0000, 0x0484_0000]];
pub const CTX_DATA_SIZE: u32 = 0x0080_0006;
pub const CTX_TASK2: u32 = 0x5848;

/// The geometry context data the caller used to pass in (`build::ctx_geom`'s input, 62 words): four records
/// (stride 0x38 from +0x18) of two tasks {1, W1, PDS code >> 4, 0x00800006, PDS data} and {0x5848, SP program}.
/// +0x08/+0x10 are left 0: `ctx_geom` writes them.
pub fn geom_ctx_input() -> Vec<u32> {
    let mut w = vec![0u32; CTX_GEOM_BYTES / 4];
    for r in 0..4 {
        let o = (0x18 + 0x38 * r) / 4;
        for t in 0..2 {
            let p = CTX_PDS + 0x40 * (r + 4 * t) as u64 - crate::pds::PDS_HEAP;
            let q = o + 6 * t;
            w[q..q + 5].copy_from_slice(&[CTX_TASK0, CTX_W1[r][t], ((p + 0x30) >> 4) as u32, CTX_DATA_SIZE, p as u32]);
        }
        w[o + 12] = CTX_TASK2;
        w[o + 13] = (CTX_SP[r] - crate::pds::PDS_HEAP) as u32;
    }
    w
}

// ---------------------------------------------------------------- small fixed blocks

/// Index of our entry in the 0xed table (constants +0x124 = pds_state_ptr2) and its third word.
pub const ED_INDEX: u32 = 0xd1;
pub const ED_TABLE: u64 = 0xed_0000_0000;
pub const ED_WORD2: u32 = 0x1000_0101;
/// Buffer 20: the terminate-only control stream and the term block it names.
pub const TERM_ONLY_STREAM: u64 = 0xeb_0000_1000;
pub const TERM_ONLY: u64 = 0x80_0002_0980;
pub const STREAM_TERMINATE: u32 = 0x0100_c020;
pub const TERM_HEADER: u32 = 0x0200_0000;
/// Word 1 of that term block [meas: 107 of 108 inputs; meaning unknown, maybe TERMINATE0 of another size].
pub const TERM_ONLY_W1: u32 = 0x0004_0003;
/// Image state page 0xf040010000 +0/+4, before the SPM state at +0x20 [meas, never varied; meaning unknown].
pub const SPM_PAGE_HEAD: [u32; 2] = [0xffff_efff, 0x0112_401f];
/// Image state words +0x20/+0x24 that build.rs's target_state and copy_src_state leave out, and copy +0x10
/// [meas, never varied in 108 / 73 inputs; meaning unknown].
pub const TARGET_STATE_20: [u32; 2] = [0xfff, 0x0102_4000];
pub const COPY_STATE_10: u32 = 0x100;
pub const COPY_STATE_20: [u32; 2] = [0xfff, 0x0002_4000];

/// The fixed blocks outside the PDS heap (0xed entry, terminate-only stream). `pds::render_blocks` has the rest.
pub fn render_blocks(l: &Layout) -> Vec<Placed> {
    let mut e = Block::new("0xed entry", 12);
    e.set(0, P_PIX_DESC >> 4, Measured, "per-pixel USC-start descriptor >> 4");
    e.set(4, P_FRAG_CODE >> 8, Measured, "fragment PDS code >> 8");
    e.set(8, ED_WORD2, Unknown, "0xed entry word 2 (SIZEINFO-like [guess])");
    let mut s = Block::new("terminate-only stream", 8);
    s.set(0, ((TERM_ONLY - 0x80_0000_0000) >> 2) as u32, Measured, "term block >> 2");
    s.set(4, STREAM_TERMINATE, Unknown, "terminate-only stream word 1 (same as VDM +0x84)");
    let mut t = Block::new("terminate-only term block", 8);
    t.set(0, TERM_HEADER, Measured, "pres_terminate [fit]");
    t.set(4, TERM_ONLY_W1, Unknown, "term block word 1");
    let mut h = Block::new("image state page head", 8);
    h.set(0, SPM_PAGE_HEAD[0], Unknown, "image state page 0xf040010000 +0");
    h.set(4, SPM_PAGE_HEAD[1], Unknown, "image state page 0xf040010000 +4");
    let mut ts = Block::new("target state +0x20", 8);
    ts.set(0, TARGET_STATE_20[0], Unknown, "target state +0x20");
    ts.set(4, TARGET_STATE_20[1], Unknown, "target state +0x24");
    let mut cs = Block::new("copy source state +0x10..", 0x18);
    cs.set(0, COPY_STATE_10, Unknown, "copy source state +0x10");
    cs.set(0x10, COPY_STATE_20[0], Unknown, "copy source state +0x20");
    cs.set(0x14, COPY_STATE_20[1], Unknown, "copy source state +0x24");
    vec![
        Placed { va: ED_TABLE + 16 * ED_INDEX as u64, block: e },
        Placed { va: TERM_ONLY_STREAM, block: s },
        Placed { va: TERM_ONLY, block: t },
        Placed { va: l.spm_state - 0x20, block: h },
        Placed { va: l.target_state + 0x20, block: ts },
        Placed { va: l.copy_src_state + 0x10, block: cs },
    ]
}

/// Every generated block of pds.rs and this module, for one layout.
pub fn all_blocks(l: &Layout) -> Vec<Placed> {
    let mut v = crate::pds::render_blocks(l);
    v.extend(render_blocks(l));
    v
}

/// Writes `blocks` over the caller's buffers (as `Snapshot::apply` does for `Built::mem`). Returns words changed.
pub fn apply(s: &mut crate::snap::Snapshot, blocks: &[Placed]) -> Result<usize, String> {
    let mut changed = 0;
    for p in blocks {
        let n = p.block.words.len();
        let (i, at) = s.find(p.va, n).ok_or(format!("{}: no buffer at {:#x}", p.block.name, p.va))?;
        for (k, (w, src)) in p.block.words.iter().zip(&p.block.src).enumerate() {
            if src.is_some() {
                changed += (s.bufs[i].words[at + k] != *w) as usize;
                s.bufs[i].words[at + k] = *w;
            }
        }
    }
    Ok(changed)
}
