//! Compute (CDM) control stream and shared-data programs, built from named fields (pvr/PDS-NOTES.md sections 2, 7;
//! pvr/COMPUTE-NOTES.md 2026-12-18). Only what the captures measured is built; the rest is refused with a reason.
//!
//! Captures behind each rule (read at run time by the tests, never in git): `$PVRSP/pvrcompute/out/{a1,a2,g2,off,op,
//! pad}.va` (one dispatch each) and `$PVRSP/vcomp/compute/cap/out/m2v_chol.va` (two dispatches in one kick).
//!
//! Stream: per dispatch a shared-data block then a kernel block, then one tail of three blocks (USC write-back
//! block, two type-3 blocks). Each block is 8 words: K0, K1 = PDS data offset | low bits, K2 = PDS code offset,
//! words 3-5 = group counts - 1 (x measured, y/z only ever 0), word 6 unknown, word 7 = group size x - 1 << 20.
//!
//! Field evidence (values seen):
//! - DOUTD control (ao 0/6/14/34, bsize 3/8/18/24, last, common store) [meas, 7 captures].
//! - shared-data packing (64-bit operand to the first free even pair, then 32-bit words first-fit, per instruction
//!   in program order) [meas: 3 layouts of 6, 9 and 6 words reproduce].
//! - K0 PDS data size = ceil(data words / 4) [meas: 1, 2, 3].
//! - group count x - 1 in word 3 [meas: 0, 1, 2, 6, 63 in dumps (capmix2c d_gs64_x3/x7/x64, 2026-12-18); 4 by g5].
//! - group size x - 1 << 20 in kernel word 7 [meas: 0, 7, 15, 31, 63, 127, 255, 511, 1023 (capcw6, capmix2c)].
//! - kernel K0 bit 20 = group size x >= 128 [meas: clear at 1/8/16/32/64, set at 128/256/512/1024; only that bit
//!   moves]. Threshold bounded to 65..=128 only, so 65..=127 is refused by name. Kernel word 6 for gs != 32 only for
//!   the own-kernel class ([`Shape::own_kernel`]). Group size y/z != 1 refused.
//! - word 6 of shared-data and kernel blocks: 2 values each (0x02000001/0x02000004, 0x1000/0x80001001), meaning
//!   unknown: the caller passes the value of the capture shape it reproduces ([`Shape`]).

use crate::pds::{dout, Dst, Slots, PDS_HEAP};
use crate::Kind::{Input, Measured, Partial, Unknown};
use crate::{Block, Src};

/// One DMA of the shared-data program into the common store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dma {
    pub src: u64,
    /// Destination word offset in the common store.
    pub ao: u32,
    /// Word count.
    pub words: u32,
}

/// DOUTD control word: last 31, store_dest = common store 28, ao 13-25, bsize 0-11 [meas].
pub fn dma_ctrl(ao: u32, words: u32, last: bool) -> u32 {
    (last as u32) << 31 | 1 << 28 | (ao & 0x1fff) << 13 | (words & 0xfff)
}

/// Shared-data program: DMAs (constants, descriptors, push block) and optionally a USC task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    pub data: u64,
    pub code: u64,
    pub dmas: Vec<Dma>,
    /// (USC program address, high word of the DOUTU operand) - Input, as the vendor compiler sets it.
    pub usc: Option<(u64, u32)>,
}

/// Word-6 values and K1 low bits of one captured stream shape. Their meaning is unknown, so they are not computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub shared_w6: u32,
    pub kernel_w6: u32,
}
/// pvrcompute sub_3_4 shape (constants + descriptor, no USC task in the shared-data program).
pub const SHAPE_SUB: Shape = Shape { shared_w6: 0x0200_0001, kernel_w6: 0x0000_1000 };
/// m2v_chol shape (push block DMAs + USC task in the shared-data program).
pub const SHAPE_PUSH: Shape = Shape { shared_w6: 0x0200_0004, kernel_w6: 0x8000_1001 };

impl Shape {
    /// Kernel word 6 for kernels of the capmix2c class (own kernel built by smelt-compute; m2v_chol's kernel too):
    /// low bits 0x1001, bits 26..31 = group size x mod 64. Measured at gs 1/8/16/32/64/128/256/512/1024 (capcw6,
    /// capmix2c, m2v_chol). The pvrcompute sub_3_4 kernel has 0x1000 at gs 32 (bit 0 and bits 26..31 clear): that
    /// part is kernel-dependent and not decoded, so this is refused for any kernel but the 0x1001 class.
    pub fn own_kernel(group_size_x: u32) -> Result<Shape, String> {
        if group_size_x == 0 || group_size_x > 1024 {
            return Err(format!("group size x {group_size_x}: measured 1..=1024 only"));
        }
        Ok(Shape { shared_w6: SHAPE_SUB.shared_w6, kernel_w6: 0x1001 | (group_size_x & 63) << 26 })
    }
}

/// Group counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Groups {
    Direct([u32; 3]),
    /// Counts read by the GPU from a buffer: never captured.
    Indirect(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dispatch {
    pub shared: Shared,
    /// Kernel PDS data / code (built by the caller, e.g. smelt-compute).
    pub kernel_data: u64,
    pub kernel_code: u64,
    pub groups: Groups,
    pub group_size: [u32; 3],
    /// Threadgroup (local) memory in bytes.
    pub local_bytes: u32,
}

/// Tail addresses (USC write-back block data/code, type-3 block data/code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tail {
    pub wb_data: u64,
    pub wb_code: u64,
    pub t3_data: u64,
    pub t3_code: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kick {
    pub shape: Shape,
    pub dispatches: Vec<Dispatch>,
    /// A compute-to-compute barrier between dispatches: never captured.
    pub barrier: bool,
    pub tail: Tail,
}

/// Largest group count x with evidence (capmix2c d_gs64_x64: word 3 = 63; field width above 6 bits unknown).
pub const MAX_GROUPS_X: u32 = 64;
/// Kernel K0 bit 20: clear at group size x 1/8/16/32/64, set at 128/256/512/1024 (capcw6, capmix2c; nothing else in
/// the block moves with it). Threshold only bounded to 65..=128: the gap 65..=127 is refused.
const K0_GS_BIT: u32 = 1 << 20;
const K0_GS_GAP_LO: u32 = 65;
const K0_GS_GAP_HI: u32 = 127;
const KERNEL_K0_REST: u32 = 0x1081; // usc_target 1, temps 1, unified 1: one value only [unknown as fields]
const WB_K0: u32 = 0x4; // data size 2, the block-2 program shape [meas once]
const T3_K0: [u32; 2] = [0xc800_0002, 0xd800_0002];
const K1_LOW: [u32; 4] = [0x2, 0x0, 0xa, 0x4]; // shared, kernel, write-back, type-3 (2nd type-3: 0x6)
const W6_TAIL: [u32; 2] = [0x0200_0001, 0x1000_0000];

fn pds_off(va: u64) -> Result<u32, String> {
    if va & 0xf != 0 || !(PDS_HEAP..PDS_HEAP + (1 << 32)).contains(&va) {
        return Err(format!("{va:#x} is not a 16-byte aligned PDS heap address"));
    }
    Ok((va - PDS_HEAP) as u32)
}

/// Refuses every part no capture measured.
pub fn check(k: &Kick) -> Result<(), String> {
    if k.dispatches.is_empty() || k.dispatches.len() > 2 {
        return Err(format!("{} dispatches per kick: only 1 and 2 were captured", k.dispatches.len()));
    }
    if k.barrier {
        return Err("barrier between dispatches: never captured (m2v_chol had none between its two dispatches)".into());
    }
    for d in &k.dispatches {
        match d.groups {
            Groups::Indirect(_) => return Err("indirect dispatch: never captured".into()),
            Groups::Direct([x, y, z]) => {
                if x == 0 || x > MAX_GROUPS_X {
                    return Err(format!("group count x {x}: measured 1..={MAX_GROUPS_X} only (field width unknown)"));
                }
                if y != 1 || z != 1 {
                    return Err(format!("group counts y {y}, z {z}: only 1 captured (words 4, 5 always 0)"));
                }
            }
        }
        let [gs, gy, gz] = d.group_size;
        if gy != 1 || gz != 1 {
            return Err(format!("group size {:?}: y/z other than 1 never captured", d.group_size));
        }
        if (K0_GS_GAP_LO..=K0_GS_GAP_HI).contains(&gs) {
            return Err(format!("group size x {gs}: in the unmeasured gap {K0_GS_GAP_LO}..={K0_GS_GAP_HI} where kernel K0 \
                bit 20 flips (clear at 64, set at 128; threshold not bounded further)"));
        }
        if gs == 0 || gs > 1024 {
            return Err(format!("group size x {gs}: measured 1..=1024 only"));
        }
        if gs != 32 && Shape::own_kernel(gs).map(|s| s.kernel_w6) != Ok(k.shape.kernel_w6) {
            return Err(format!("group size x {gs}: kernel word 6 is decoded only for the own-kernel class \
                (Shape::own_kernel), the shape's {:#x} does not match", k.shape.kernel_w6));
        }
        if d.local_bytes != 0 {
            return Err(format!("threadgroup memory {} bytes: never captured, no stream field known", d.local_bytes));
        }
        let s = &d.shared;
        if s.dmas.is_empty() || s.dmas.len() > 2 {
            return Err(format!("{} shared-data DMAs: only 1 (write-back) and 2 captured", s.dmas.len()));
        }
        for m in &s.dmas {
            if m.words == 0 || m.words > 0xfff || m.ao > 0x1fff {
                return Err(format!("DMA ao {} words {}: outside the field widths", m.ao, m.words));
            }
        }
    }
    Ok(())
}

/// Shared-data program code and data words (common-store DMAs, then the USC start if any).
pub fn shared_program(s: &Shared) -> (Vec<u32>, Vec<u32>) {
    let mut sl = Slots::new(0);
    let mut code = Vec::new();
    for (i, m) in s.dmas.iter().enumerate() {
        let last = i + 1 == s.dmas.len();
        let q = sl.put(&[m.src as u32, (m.src >> 32) as u32]);
        let w = sl.put(&[dma_ctrl(m.ao, m.words, last)]);
        code.push(dout(Dst::D, (q / 2) as u8, w as u8, last && s.usc.is_none()));
    }
    if let Some((usc, hi)) = s.usc {
        let q = sl.put(&[crate::pds::usc_exe(usc), hi]);
        let w = sl.put(&[0]);
        code.push(dout(Dst::U, (q / 2) as u8, w as u8, true));
    }
    (code, sl.words())
}

fn block(out: &mut Block, ws: [u32; 8], names: [&'static str; 8], kinds: [crate::Kind; 8]) {
    for i in 0..8 {
        out.words.push(ws[i]);
        out.src.push((ws[i] != 0).then_some(Src { kind: kinds[i], name: names[i] }));
    }
}

/// The control stream of one kick, after [`check`].
pub fn stream(k: &Kick) -> Result<Block, String> {
    check(k)?;
    let mut b = Block { name: "cdm stream", words: vec![], src: vec![] };
    let k0 = |n: usize| (n as u32).div_ceil(4) << 1;
    for d in &k.dispatches {
        let (_, data) = shared_program(&d.shared);
        let s = &d.shared;
        block(&mut b, [k0(data.len()), pds_off(s.data)? | K1_LOW[0], pds_off(s.code)?, 0, 0, 0, k.shape.shared_w6, 0],
            ["SD_K0_DATA_SIZE", "SD_K1_DATA", "SD_K2_CODE", "", "", "", "UNKNOWN_SD_W6", ""],
            [Measured, Partial, Input, Measured, Measured, Measured, Unknown, Measured]);
        let Groups::Direct([x, _, _]) = d.groups else { unreachable!() };
        let k0_gs = if d.group_size[0] >= 128 { K0_GS_BIT } else { 0 };
        block(&mut b, [KERNEL_K0_REST | 2 << 1 | k0_gs, pds_off(d.kernel_data)? | K1_LOW[1], pds_off(d.kernel_code)?, x - 1, 0, 0,
            k.shape.kernel_w6, (d.group_size[0] - 1) << 20],
            ["UNKNOWN_KERNEL_K0", "KERNEL_K1_DATA", "KERNEL_K2_CODE", "GROUPS_X_MINUS_1", "", "", "UNKNOWN_KERNEL_W6",
             "GROUP_SIZE_X_MINUS_1"],
            [Unknown, Input, Input, Measured, Measured, Measured, Unknown, Partial]);
    }
    let t = &k.tail;
    block(&mut b, [WB_K0, pds_off(t.wb_data)? | K1_LOW[2], pds_off(t.wb_code)?, 0, 0, 0, W6_TAIL[0], 0],
        ["UNKNOWN_WB_K0", "WB_K1_DATA", "WB_K2_CODE", "", "", "", "UNKNOWN_WB_W6", ""],
        [Unknown, Partial, Input, Measured, Measured, Measured, Unknown, Measured]);
    for (i, k0) in T3_K0.iter().enumerate() {
        block(&mut b, [*k0, pds_off(t.t3_data)? | K1_LOW[3] | (i as u32) << 1, pds_off(t.t3_code)?, 0, 0, 0, W6_TAIL[1], 0],
            ["UNKNOWN_T3_K0", "T3_K1_DATA", "T3_K2_CODE", "", "", "", "UNKNOWN_T3_W6", ""],
            [Unknown, Partial, Input, Measured, Measured, Measured, Unknown, Measured]);
    }
    Ok(b)
}

/// What one vendor capture batch would need to lift the refusals (not prepared).
pub const NEEDED: &str = "group count x 3/7/64 and y 2/3/5, z 2/4 (one axis at a time); group size x 16/64/128 and \
non-1 y/z; threadgroup memory 512/2048/8192 bytes; push block 4/16/128 bytes; 3 and 4 dispatches per kick, each with \
and without a compute-to-compute barrier; indirect dispatch; whichever of these moves word 6 of shared/kernel blocks";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snap::Snapshot;
    use std::path::PathBuf;

    fn cap(rel: &str) -> Option<Snapshot> {
        let p = PathBuf::from(std::env::var("PVRSP").ok()?).join(rel);
        if !p.exists() {
            eprintln!("skip: {} absent", p.display());
            return None;
        }
        Some(Snapshot::load_va(&p).unwrap())
    }
    fn rd(s: &Snapshot, va: u64, n: usize) -> Vec<u32> {
        let b = s.bufs.iter().find(|b| b.va <= va && va + 4 * n as u64 <= b.va + 4 * b.words.len() as u64).unwrap();
        let i = ((va - b.va) / 4) as usize;
        b.words[i..i + n].to_vec()
    }
    const P: u64 = PDS_HEAP;
    const TAIL: Tail = Tail { wb_data: P + 0x1ee80, wb_code: P + 0x1ef00, t3_data: P + 0x19a80, t3_code: P + 0x19b00 };

    fn disp(data: u64, dmas: Vec<Dma>, usc: Option<(u64, u32)>, x: u32) -> Dispatch {
        Dispatch { shared: Shared { data, code: P + 0x1d680, dmas, usc }, kernel_data: P + 0x1d780,
            kernel_code: P + 0x1d700, groups: Groups::Direct([x, 1, 1]), group_size: [32, 1, 1], local_bytes: 0 }
    }
    fn compare(s: &Snapshot, k: &Kick) {
        let b = stream(k).unwrap();
        assert_eq!(b.words, rd(s, 0x80_0037_1000, b.words.len()), "stream");
        assert!(b.words.iter().zip(&b.src).all(|(w, s)| *w == 0 || s.is_some()), "untagged word");
        assert_eq!(rd(s, 0x80_0037_1000 + 4 * b.words.len() as u64, 8), vec![0; 8], "stream end");
        for d in &k.dispatches {
            let (code, data) = shared_program(&d.shared);
            assert_eq!(data, rd(s, d.shared.data, data.len()), "shared data");
            assert_eq!(code, rd(s, d.shared.code, code.len()), "shared code");
        }
        let wb = Shared { data: TAIL.wb_data, code: TAIL.wb_code,
            dmas: vec![Dma { src: 0x80_0002_0700, ao: 0, words: 8 }], usc: Some((0xe0_0023_aa80, 0)) };
        let (code, data) = shared_program(&wb);
        assert_eq!((code.clone(), data.clone()), (rd(s, wb.code, code.len()), rd(s, wb.data, data.len())), "write-back");
    }

    #[test]
    fn sub_captures_word_for_word() {
        for (n, x) in [("a1", 1), ("a2", 1), ("g2", 2), ("off", 1), ("op", 1), ("pad", 1)] {
            let Some(s) = cap(&format!("pvrcompute/out/{n}.va")) else { return };
            let dmas = vec![Dma { src: 0x80_0039_1000, ao: 6, words: 8 }, Dma { src: 0x80_0002_0c00, ao: 0, words: 3 }];
            let k = Kick { shape: SHAPE_SUB, dispatches: vec![disp(P + 0x1f000, dmas, None, x)], barrier: false, tail: TAIL };
            compare(&s, &k);
        }
    }

    #[test]
    fn two_dispatch_capture_word_for_word() {
        let Some(s) = cap("vcomp/compute/cap/out/m2v_chol.va") else { return };
        let d = |data: u64, src: u64| disp(data, vec![Dma { src, ao: 14, words: 18 }, Dma { src: src + 0x100, ao: 34, words: 24 }],
            Some((0xe0_0024_9700, 2)), 1);
        let k = Kick { shape: SHAPE_PUSH, dispatches: vec![d(P + 0x1f000, 0x80_0039_1000), d(P + 0x1f030, 0x80_0039_1160)],
            barrier: false, tail: TAIL };
        compare(&s, &k);
    }

    /// capmix2c (own kernel, va): kernel block at 0x8000378020, word 3 = groups x - 1, word 7 = group size x - 1 << 20.
    #[test]
    fn capmix2c_group_fields() {
        let mut seen = 0;
        for (n, gs, x) in [("d_gs16_x7", 16, 7), ("d_gs64_x7", 64, 7), ("d_gs128_x7", 128, 7), ("d_gs64_x3", 64, 3), ("d_gs64_x64", 64, 64)] {
            let Some(s) = cap(&format!("capmix2c/out/{n}.va")) else { continue };
            let k = rd(&s, 0x80_0037_8020, 8);
            assert_eq!((k[3], k[7]), (x - 1, (gs - 1) << 20), "{n}");
            assert_eq!(rd(&s, 0x80_0037_8000, 8)[6], SHAPE_SUB.shared_w6, "{n} shared word 6");
            seen += 1;
        }
        if seen == 0 { eprintln!("skipped: no capmix2c captures"); }
        let k = Kick { shape: SHAPE_SUB, barrier: false, tail: TAIL,
            dispatches: vec![disp(P + 0x1f000, vec![Dma { src: 0x80_0000_0000, ao: 0, words: 3 }], None, 64)] };
        assert_eq!(stream(&k).unwrap().words[8 + 3], 63);
    }

    /// capcw6 + capmix2c (same kernel) and m2v_chol: kernel word 6 = 0x1001 | (gs mod 64) << 26; full kernel block at gs 32.
    #[test]
    fn capcw6_kernel_word6() {
        let mut seen = 0;
        let runs = [("capcw6/out/w_gs1_x7", 1, 7), ("capcw6/out/w_gs8_x7", 8, 7), ("capcw6/out/w_gs16_x7", 16, 7),
            ("capcw6/out/w_gs32_x7", 32, 7), ("capcw6/out/w_gs32_x1", 32, 1), ("capcw6/out/w_gs256_x7", 256, 7),
            ("capcw6/out/w_gs512_x7", 512, 7), ("capcw6/out/w_gs1024_x7", 1024, 7), ("capmix2c/out/d_gs16_x7", 16, 7),
            ("capmix2c/out/d_gs64_x7", 64, 7), ("capmix2c/out/d_gs128_x7", 128, 7), ("capmix2c/out/d_gs64_x3", 64, 3),
            ("capmix2c/out/d_gs64_x64", 64, 64)];
        for (n, gs, x) in runs {
            let Some(s) = cap(&format!("{n}.va")) else { continue };
            let k = rd(&s, 0x80_0037_8020, 8);
            let sh = Shape::own_kernel(gs).unwrap();
            assert_eq!((k[3], k[6], k[7]), (x - 1, sh.kernel_w6, (gs - 1) << 20), "{n}");
            assert_eq!(rd(&s, 0x80_0037_8000, 8)[6], sh.shared_w6, "{n} shared word 6");
            // Constants DMA size is a compiler output (Input): 4 words in the gs 512 build, 3 in the others.
            let dmas = vec![Dma { src: 0x80_0039_8000, ao: 6, words: if gs == 512 { 4 } else { 3 } }, Dma { src: 0x80_0002_0c00, ao: 0, words: 3 }];
            let mut d = disp(P + 0x1f000, dmas, None, x);
            let (code, data) = shared_program(&d.shared);
            assert_eq!((code.clone(), data.clone()), (rd(&s, P + 0x1d680, code.len()), rd(&s, P + 0x1f000, data.len())), "{n} shared");
            (d.kernel_data, d.kernel_code, d.group_size) = (P + k[1] as u64, P + k[2] as u64, [gs, 1, 1]);
            let kk = Kick { shape: sh, barrier: false, tail: TAIL, dispatches: vec![d] };
            let b = stream(&kk).unwrap();
            assert_eq!(b.words[..], rd(&s, 0x80_0037_8000, 48)[..40], "{n} whole stream");
            assert_eq!(rd(&s, 0x80_0037_8000 + 160, 8), vec![0; 8], "{n} stream end");
            seen += 1;
        }
        if seen == 0 { eprintln!("skipped: no capcw6/capmix2c captures"); }
        assert_eq!(Shape::own_kernel(32).unwrap().kernel_w6, SHAPE_PUSH.kernel_w6, "m2v_chol kernel at gs 32");
        assert_ne!(Shape::own_kernel(32).unwrap().kernel_w6, SHAPE_SUB.kernel_w6, "pvrcompute kernel: not this class");
        assert!(Shape::own_kernel(0).is_err() && Shape::own_kernel(2048).is_err());
    }

    #[test]
    fn refusals() {
        let base = || Kick { shape: SHAPE_SUB, barrier: false, tail: TAIL,
            dispatches: vec![disp(P + 0x1f000, vec![Dma { src: 0x80_0000_0000, ao: 0, words: 3 }], None, 1)] };
        let mut k = base();
        k.barrier = true;
        assert!(check(&k).unwrap_err().contains("barrier"));
        let mut k = base();
        k.dispatches[0].groups = Groups::Indirect(0x80_0000_0000);
        assert!(check(&k).unwrap_err().contains("indirect"));
        let mut k = base();
        k.dispatches[0].local_bytes = 512;
        assert!(check(&k).unwrap_err().contains("threadgroup"));
        let mut k = base();
        k.dispatches[0].group_size = [64, 1, 1];
        assert!(check(&k).unwrap_err().contains("word 6"), "SHAPE_SUB kernel at gs 64");
        for gs in [65, 100, 127] {
            k.shape = Shape { shared_w6: SHAPE_SUB.shared_w6, kernel_w6: 0x1001 | (gs & 63) << 26 };
            k.dispatches[0].group_size = [gs, 1, 1];
            assert!(check(&k).unwrap_err().contains("gap"), "gs {gs}");
        }
        for gs in [1, 64, 128, 1024] {
            k.shape = Shape::own_kernel(gs).unwrap();
            k.dispatches[0].group_size = [gs, 1, 1];
            assert!(check(&k).is_ok(), "gs {gs}");
            assert_eq!(stream(&k).unwrap().words[8] & K0_GS_BIT != 0, gs >= 128);
        }
        k.dispatches[0].group_size = [32, 2, 1];
        assert!(check(&k).is_err());
        let mut k = base();
        k.dispatches[0].groups = Groups::Direct([1, 2, 1]);
        assert!(check(&k).is_err());
        let mut k = base();
        k.dispatches = vec![k.dispatches[0].clone(); 3];
        assert!(check(&k).unwrap_err().contains("dispatches"));
        assert!(check(&base()).is_ok());
    }
}
