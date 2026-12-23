//! Compute (CDM) control stream and shared-data programs, built from named fields (pvr/PDS-NOTES.md sections 2, 7;
//! pvr/COMPUTE-NOTES.md 2026-12-18). Only what the captures measured is built; the rest is refused with a reason.
//!
//! Captures behind each rule (read at run time by the tests, never in git): `$PVRSP/pvrcompute/out/{a1,a2,g2,off,op,
//! pad}.va` (one dispatch each), `$PVRSP/vcomp/compute/cap/out/m2v_chol.va` (two dispatches in one kick)
//! and `$PVRSP/{capcw6,capmix2c,capluma,lumaios,capdma}/out` (13, 37, 5 and 21).
//!
//! Stream: per dispatch a shared-data block then a kernel block, then one tail of three blocks (USC write-back
//! block, two type-3 blocks); a barrier is the first two of the tail between two dispatches. Each block is 8 words:
//! K0, K1 = PDS data offset | low bits, K2 = PDS code offset, words 3-5 = groups x, y, z - 1, word 6 see
//! [`kernel_w6`] and `shared_w6`, word 7 = threads a group x - 1 << 20 | y - 1 << 10 | z - 1.
//!
//! Field evidence (values seen), all of it in every one of the 83 captures (`every_capture_word_for_word`):
//! - DOUTD control (ao 0 to 74, bsize 1 to 40: over 20 values each; last, common store).
//! - shared-data packing (64-bit operand to the first free even pair, then 32-bit words first-fit, per instruction
//!   in program order).
//! - K0 PDS data size = ceil(data words / 4) [1 to 8], for 1 to 9 DMAs with and without a program's start behind them.
//! - groups - 1: x 0, 1, 2, 4 (by run result), 6, 63; y 0, 1, 2, 6; z 0, 1, 2, 4.
//! - threads - 1: x 0 to 1023 (12 values); y 0, 1, 2, 4, 7, 15, 31; z 0, 3, 4, 7.
//! - kernel K0 bit 20: 128 threads or more. Word 6 bits 26-31: threads mod 64 (1, 8, 15, 16, 30, 32, 0).
//! - threadgroup memory: word 6 bits 1-3 in 4 KiB (0, 1, 4).
//! What a compile decides (programs, their PDS data, [`Kernel`]) is input.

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

/// What of the kernel's own block its compile decides, and no field of ours: an input, with the programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kernel {
    /// K0 bits 12-18 (Mesa: the USC unified size): 0, 1 and 2 captured; what of the program it follows is unknown.
    pub unified: u32,
    /// Word 6 has bit 0 and the thread count. True for every kernel but pvrcompute's sub_3_4, which has 0x1000 alone at 32 threads: which property of a
    /// kernel that is, is not decoded.
    pub counted: bool,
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
    pub kernel: Kernel,
    /// It waits for what the dispatches before it wrote (a compute-to-compute barrier). Not on the first.
    pub after_barrier: bool,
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
    pub dispatches: Vec<Dispatch>,
    pub tail: Tail,
}

/// The largest captured of each: groups, and threads a group (capluma, capmix2c, capcw6). The fields are wider.
pub const MAX_GROUPS: [u32; 3] = [64, 7, 5];
pub const MAX_THREADS: [u32; 3] = [1024, 32, 8];
pub const MAX_DISPATCHES: usize = 3;
/// Kernel K0 bit 20: set where a group has 128 threads or more, all axes together (128, 256, 512, 1024; clear at 1, 8, 15, 16, 30, 32, 64).
const K0_MANY: u32 = 1 << 20;
const KERNEL_K0: u32 = 0x85; // Mesa: PDS temps 1, PDS data 2 x 4 words, USC target 1; one value each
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

/// Threads of a group: 1 to 64, and multiples of 64 from 128 on. Between 65 and 127 K0 bit 20 flips somewhere, and word 6 was never seen for a count
/// above 64 that is no multiple of it.
fn threads(size: [u32; 3]) -> Result<u32, String> {
    for i in 0..3 {
        if size[i] == 0 || size[i] > MAX_THREADS[i] {
            return Err(format!("group size {size:?}: measured up to {MAX_THREADS:?}"));
        }
    }
    let t = size[0] * size[1] * size[2];
    if t > 1024 || t > 64 && (t < 128 || t % 64 != 0) {
        return Err(format!("group size {size:?}: {t} threads; taken are 1 to 64 and multiples of 64 from 128 on (in the unmeasured gap 65 to 127 K0 bit 20 flips)"));
    }
    Ok(t)
}

/// The kernel block's word 6: bit 0 and 12; bits 1-3 the threadgroup memory in 4 KiB (0 up to 1 KiB, 1, 4); bits 26-31 the group's threads mod 64.
/// With 64 bytes a thread or more the count is another one (32 for 64 threads at 4 and at 16 KiB): one value, so not decoded and refused. All other
/// captures have 16 bytes a thread at most.
pub fn kernel_w6(k: Kernel, size: [u32; 3], local_bytes: u32) -> Result<u32, String> {
    let t = threads(size)?;
    if !k.counted {
        return if (t, local_bytes) == (32, 0) { Ok(0x1000) } else { Err(format!("{t} threads and {local_bytes} bytes for a kernel without the count in word 6: captured with 32 and 0 only")) };
    }
    let pages = match local_bytes {
        0..=1024 => 0,
        n if n % 4096 == 0 && n <= 16384 => n / 4096,
        n => return Err(format!("threadgroup memory {n} bytes: measured up to 1024, and 4096 and 16384 (its field counts 4 KiB)")),
    };
    if local_bytes > 16 * t {
        return Err(format!("threadgroup memory {local_bytes} bytes for {t} threads: above 16 bytes a thread word 6 holds another count, seen for 64 threads alone"));
    }
    Ok(0x1001 | pages << 1 | (t & 63) << 26)
}

/// The most DMAs of a shared-data program in the captures, which have every number from 1 on (capdma; 1 is the write-back's).
pub const MAX_DMAS: usize = 9;

/// A shared-data block's word 6: the common store its DMAs fill, in 16 words (1, 2, 3, 4, 5 and 8 captured, the last word anywhere from 9 to 114).
fn shared_w6(s: &Shared) -> u32 {
    0x0200_0000 | s.dmas.iter().map(|d| d.ao + d.words).max().unwrap_or(0).div_ceil(16)
}

/// Refuses every part no capture measured.
pub fn check(k: &Kick) -> Result<(), String> {
    if k.dispatches.is_empty() || k.dispatches.len() > MAX_DISPATCHES {
        return Err(format!("{} dispatches per kick: 1 to {MAX_DISPATCHES} were captured", k.dispatches.len()));
    }
    if k.dispatches[0].after_barrier {
        return Err("a barrier before the first dispatch: never captured".into());
    }
    for d in &k.dispatches {
        match d.groups {
            Groups::Indirect(_) => return Err("indirect dispatch: never captured".into()),
            Groups::Direct(g) => {
                if (0..3).any(|i| g[i] == 0 || g[i] > MAX_GROUPS[i]) {
                    return Err(format!("group counts {g:?}: measured up to {MAX_GROUPS:?}"));
                }
            }
        }
        if d.kernel.unified > 2 {
            return Err(format!("kernel K0 unified size {}: 0, 1 and 2 captured", d.kernel.unified));
        }
        kernel_w6(d.kernel, d.group_size, d.local_bytes)?;
        let s = &d.shared;
        if s.dmas.is_empty() || s.dmas.len() > MAX_DMAS {
            return Err(format!("{} shared-data DMAs: 1 to {MAX_DMAS} were captured", s.dmas.len()));
        }
        for m in &s.dmas {
            if m.words == 0 || m.words > 0xfff || m.ao > 0x1fff {
                return Err(format!("DMA ao {} words {}: outside the field widths", m.ao, m.words));
            }
        }
        if shared_w6(s) & 0xff > 8 {
            return Err(format!("{} words of common store: up to 128 captured", (shared_w6(s) & 0xff) * 16));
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

/// The control stream of one kick, after [`check`]: two blocks a dispatch, and after the last one three more. A barrier is the first two of those three,
/// between the dispatches (one, two, and none captured).
pub fn stream(k: &Kick) -> Result<Block, String> {
    check(k)?;
    let mut b = Block { name: "cdm stream", words: vec![], src: vec![] };
    let k0 = |n: usize| (n as u32).div_ceil(4) << 1;
    let t = &k.tail;
    let write_back = |b: &mut Block| -> Result<(), String> {
        block(b, [WB_K0, pds_off(t.wb_data)? | K1_LOW[2], pds_off(t.wb_code)?, 0, 0, 0, W6_TAIL[0], 0],
            ["UNKNOWN_WB_K0", "WB_K1_DATA", "WB_K2_CODE", "", "", "", "SD_W6_COMMON_STORE", ""],
            [Unknown, Partial, Input, Measured, Measured, Measured, Measured, Measured]);
        Ok(())
    };
    let type3 = |b: &mut Block, i: usize| -> Result<(), String> {
        block(b, [T3_K0[i], pds_off(t.t3_data)? | K1_LOW[3] | (i as u32) << 1, pds_off(t.t3_code)?, 0, 0, 0, W6_TAIL[1], 0],
            ["UNKNOWN_T3_K0", "T3_K1_DATA", "T3_K2_CODE", "", "", "", "UNKNOWN_T3_W6", ""],
            [Unknown, Partial, Input, Measured, Measured, Measured, Unknown, Measured]);
        Ok(())
    };
    for d in &k.dispatches {
        if d.after_barrier {
            write_back(&mut b)?;
            type3(&mut b, 0)?;
        }
        let (_, data) = shared_program(&d.shared);
        let s = &d.shared;
        block(&mut b, [k0(data.len()), pds_off(s.data)? | K1_LOW[0], pds_off(s.code)?, 0, 0, 0, shared_w6(s), 0],
            ["SD_K0_DATA_SIZE", "SD_K1_DATA", "SD_K2_CODE", "", "", "", "SD_W6_COMMON_STORE", ""],
            [Measured, Partial, Input, Measured, Measured, Measured, Measured, Measured]);
        let Groups::Direct(g) = d.groups else { unreachable!() };
        let many = if threads(d.group_size)? >= 128 { K0_MANY } else { 0 };
        let [x, y, z] = d.group_size;
        block(&mut b, [KERNEL_K0 | d.kernel.unified << 12 | many, pds_off(d.kernel_data)? | K1_LOW[1], pds_off(d.kernel_code)?, g[0] - 1, g[1] - 1, g[2] - 1,
            kernel_w6(d.kernel, d.group_size, d.local_bytes)?, (x - 1) << 20 | (y - 1) << 10 | (z - 1)],
            ["KERNEL_K0", "KERNEL_K1_DATA", "KERNEL_K2_CODE", "GROUPS_X_MINUS_1", "GROUPS_Y_MINUS_1", "GROUPS_Z_MINUS_1", "KERNEL_W6_THREADS_MEMORY", "GROUP_SIZE_MINUS_1"],
            [Partial, Input, Input, Measured, Measured, Measured, Partial, Measured]);
    }
    write_back(&mut b)?;
    type3(&mut b, 0)?;
    type3(&mut b, 1)?;
    Ok(b)
}

/// What one vendor capture batch would need to lift the refusals (not prepared).
pub const NEEDED: &str = "threads a group from 65 to 127, and no multiple of 64 above; threadgroup memory of 2048, 8192 and 12288 bytes at 1024 threads, and 32 and 64 bytes \
a thread at 16, 32, 256 and 1024 threads (word 6's count); 4 and more dispatches per kick; indirect dispatch";

/// What a dispatch of a captured kick was asked for, and its kernel's class: all that [`read`] does not take from the capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub size: [u32; 3],
    pub groups: [u32; 3],
    pub local_bytes: u32,
    pub after_barrier: bool,
    pub kernel: Kernel,
}

/// The vendor's own programs behind every kick (all 57 captures): the write-back and the end.
pub const VENDOR_TAIL: Tail = Tail { wb_data: PDS_HEAP + 0x1ee80, wb_code: PDS_HEAP + 0x1ef00, t3_data: PDS_HEAP + 0x19a80, t3_code: PDS_HEAP + 0x19b00 };

/// The kick of a capture made for `asked`: its stream's address, and the kick with the programs, their data and the DMAs' sources as the capture has them.
/// Whether [`stream`] gives the capture's words again is the caller's to look at.
pub fn read(s: &crate::snap::Snapshot, asked: &[Asked]) -> Result<(u64, Kick), String> {
    let rd = |va: u64, n: usize| s.find(va, n).map(|(b, i)| s.bufs[b].words[i..i + n].to_vec()).ok_or_else(|| format!("{va:#x}: {n} words are not in the capture"));
    // The first shared-data block in the general heap; a buffer of the application's own may hold anything, so the stream must also end as one.
    let ends = |va: u64| (0..4 * MAX_DISPATCHES as u64 + 3).map(|i| rd(va + 32 * i, 8)).take_while(|w| w.as_ref().is_ok_and(|w| w[0] != 0)).flatten().any(|w| w[0] == T3_K0[1]);
    let starts = s.bufs.iter().filter(|b| b.va >> 32 == 0x80)
        .flat_map(|b| b.words.chunks_exact(8).enumerate().filter(|(_, w)| w[0] != 0 && w[6] >> 8 == 0x02_0000).map(move |(i, _)| b.va + 32 * i as u64));
    let at = starts.filter(|&va| ends(va)).min().ok_or("no compute stream in the capture")?;
    let (mut i, mut dispatches) = (at, vec![]);
    for a in asked {
        if a.after_barrier { i += 64 }
        let (sd, k) = (rd(i, 8)?, rd(i + 32, 8)?);
        i += 64;
        let (data, code) = (PDS_HEAP + (sd[1] & !0xf) as u64, PDS_HEAP + sd[2] as u64);
        let (dmas, usc) = crate::multi::dout(&rd(code, 16)?, &rd(data, 32)?)?;
        dispatches.push(Dispatch { shared: Shared { data, code, dmas: dmas.iter().map(|&(src, c)| Dma { src, ao: c >> 13 & 0x1fff, words: c & 0xfff }).collect(),
                usc: usc.map(|u| (0xe0_0000_0000 + ((u[0] as u64) << 2), u[1])) },
            kernel_data: PDS_HEAP + k[1] as u64, kernel_code: PDS_HEAP + k[2] as u64, kernel: a.kernel, after_barrier: a.after_barrier,
            groups: Groups::Direct(a.groups), group_size: a.size, local_bytes: a.local_bytes });
    }
    Ok((at, Kick { dispatches, tail: VENDOR_TAIL }))
}

/// The words of the firmware's command that differ between the vendor's kicks and are not decoded, copied from its kick of the same shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FwWords {
    /// Word 10: 0x01402083 in 12 logs, 0x01404083 in lumaios' three.
    pub w10: u32,
    /// Word 16: 2 in capluma's `ios` and lumaios' three (two kernels, one of them with 16 KiB of threadgroup memory), 0 in the 11 others.
    pub w16: u32,
}
impl FwWords {
    /// Of a vendor's command. Another word that is not as in all logs is refused.
    pub fn of(cmd: &[u32; 30]) -> Result<FwWords, String> {
        let f = FwWords { w10: cmd[10], w16: cmd[16] };
        if ![0x0140_2083, 0x0140_4083].contains(&f.w10) || ![0, 2].contains(&f.w16) || *cmd != fw_command(cmd[6] as u64 | (cmd[7] as u64) << 32, f) {
            return Err(format!("the firmware's command is not of the known form: {cmd:x?}"));
        }
        Ok(f)
    }
}

/// The firmware's command for a compute kick (129.8, 0x78 bytes): the same in all 15 logs but for the stream's address and [`FwWords`].
pub fn fw_command(stream: u64, f: FwWords) -> [u32; 30] {
    let mut w = [0u32; 30];
    (w[2], w[20]) = (0x000d_8c00, 1);
    w[3..6].fill(0x20);
    (w[10], w[16]) = (f.w10, f.w16);
    for (i, a) in [(6, stream), (8, FW_BUFFERS[0]), (12, FW_BUFFERS[1])] {
        (w[i], w[i + 1]) = (a as u32, (a >> 32) as u32);
    }
    w
}
/// The two GPU-only pages the command names.
pub const FW_BUFFERS: [u64; 2] = [0x80_0005_6000, 0x80_0002_3000];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snap::Snapshot;
    use std::path::PathBuf;

    fn dir() -> Option<PathBuf> {
        std::env::var("PVRSP").ok().map(PathBuf::from)
    }
    fn rd(s: &Snapshot, va: u64, n: usize) -> Option<Vec<u32>> {
        s.find(va, n).map(|(b, i)| s.bufs[b].words[i..i + n].to_vec())
    }
    const P: u64 = PDS_HEAP;
    const TAIL: Tail = VENDOR_TAIL;
    const OURS: Kernel = Kernel { unified: 1, counted: true };

    /// Every capture by what was asked for. (name, dispatches)
    fn captures() -> Vec<(String, Vec<Asked>)> {
        let one = |size: [u32; 3], groups: [u32; 3], kernel: Kernel| Asked { size, groups, local_bytes: 0, after_barrier: false, kernel };
        let mut v: Vec<(String, Vec<Asked>)> = Vec::new();
        for (n, x) in [("a1", 1), ("a2", 1), ("g2", 2), ("off", 1), ("op", 1), ("pad", 1)] {
            v.push((format!("pvrcompute/out/{n}"), vec![one([32, 1, 1], [x, 1, 1], Kernel { unified: 1, counted: false })]));
        }
        v.push(("vcomp/compute/cap/out/m2v_chol".into(), vec![one([32, 1, 1], [1, 1, 1], OURS); 2]));
        for (gs, x) in [(1, 7), (8, 7), (16, 7), (32, 7), (32, 1), (256, 7), (512, 7), (1024, 7)] {
            v.push((format!("capcw6/out/w_gs{gs}_x{x}"), vec![one([gs, 1, 1], [x, 1, 1], OURS)]));
        }
        for (gs, x) in [(16, 7), (64, 7), (128, 7), (64, 3), (64, 64)] {
            v.push((format!("capmix2c/out/d_gs{gs}_x{x}"), vec![one([gs, 1, 1], [x, 1, 1], OURS)]));
        }
        // capluma's jobs say themselves what they ask for (pvr/capluma.c).
        let jobs = dir().and_then(|d| std::fs::read_to_string(d.join("capluma/jobs.txt")).ok()).unwrap_or_default();
        for l in jobs.lines().filter(|l| l.split(' ').nth(1) == Some("va")) {
            let of = |k: &str| l.split(' ').find_map(|a| a.strip_prefix(k)?.strip_prefix('='));
            let three = |k: &str| -> [u32; 3] { of(k).unwrap().split(',').map(|x| x.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap() };
            let n = |k: &str| of(k).map_or(0, |x| x.parse::<u32>().unwrap());
            let a = Asked { local_bytes: 4 * n("sh"), ..one(three("l"), three("g"), Kernel { unified: 2, counted: true }) };
            let mut d = vec![a];
            for _ in 1..n("n") { d.push(Asked { after_barrier: n("bar") == 1, ..a }) }
            if n("two") == 1 { d.push(Asked { local_bytes: 16, after_barrier: true, ..one([1, 1, 1], [1, 1, 1], Kernel { unified: 0, counted: true }) }) }
            v.push((format!("capluma/out/{}", l.split(' ').next().unwrap()), d));
        }
        // capdma: one group of 64 threads each.
        for n in ["n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "u_4", "u_124", "u_421", "u_333", "u_12345", "u_8", "p_1", "p_4", "p_32", "p_4_n2", "p_16_n3", "p_4_n4", "p_32_n7"] {
            v.push((format!("capdma/out/{n}"), vec![one([64, 1, 1], [1, 1, 1], OURS)]));
        }
        // lumaios: iOS's own two kernels.
        for (n, x) in [("l_16f", 2), ("l_8", 2), ("l_16f_box", 2), ("l_16f_one", 1), ("l_16f_big", 2)] {
            v.push((format!("lumaios/out/{n}"), vec![Asked { local_bytes: 16384, ..one([32, 32, 1], [x, 1, 1], Kernel { unified: 2, counted: true }) },
                Asked { local_bytes: 16, after_barrier: true, ..one([1, 1, 1], [1, 1, 1], Kernel { unified: 0, counted: true }) }]));
        }
        v
    }

    /// The stream and the shared-data programs of every compute capture, and the end of each stream. The two refused by name are those whose thread
    /// count no rule explains.
    #[test]
    fn every_capture_word_for_word() {
        let Some(d) = dir() else { return println!("skip: PVRSP") };
        let (mut same, mut refused, mut packages, mut most) = (0, vec![], std::collections::BTreeMap::new(), 0);
        for (n, asked) in captures() {
            // A package is on this disk whole or not at all.
            let f = d.join(format!("{n}.va"));
            if !f.parent().unwrap().is_dir() { continue }
            let s = Snapshot::load_va(&f).unwrap();
            *packages.entry(n.split('/').next().unwrap().to_owned()).or_insert(0) += 1;
            most = most.max(read(&s, &asked).unwrap().1.dispatches.iter().map(|d| d.shared.dmas.len()).max().unwrap());
            let (at, k) = read(&s, &asked).unwrap();
            let b = match stream(&k) {
                Ok(b) => b,
                Err(e) => { refused.push((n, e)); continue }
            };
            assert_eq!(b.words, rd(&s, at, b.words.len()).unwrap(), "{n}");
            assert_eq!(rd(&s, at + 4 * b.words.len() as u64, 8).unwrap(), [0; 8], "{n}: the stream's end");
            assert!(b.words.iter().zip(&b.src).all(|(w, s)| *w == 0 || s.is_some()), "{n}: a word without a name");
            let wb = Shared { data: TAIL.wb_data, code: TAIL.wb_code, dmas: vec![Dma { src: 0x80_0002_0700, ao: 0, words: 8 }], usc: Some((0xe0_0023_aa80, 0)) };
            for x in k.dispatches.iter().map(|d| &d.shared).chain([&wb]) {
                let (code, data) = shared_program(x);
                assert_eq!((rd(&s, x.code, code.len()).unwrap(), rd(&s, x.data, data.len()).unwrap()), (code, data), "{n}: shared data");
            }
            same += 1;
        }
        println!("COMPUTE {same} captures word for word, refused {refused:?}");
        assert!(refused.iter().all(|(n, e)| ["capluma/out/m_4096", "capluma/out/m_16384"].contains(&n.as_str()) && e.contains("above 16 bytes a thread")), "{refused:?}");
        println!("COMPUTE by package {packages:?}, at most {most} DMAs");
        assert_eq!(same + refused.len(), packages.values().sum::<usize>());
        assert_eq!(refused.len(), if packages.contains_key("capluma") { 2 } else { 0 });
        assert!(!packages.contains_key("capdma") || most == MAX_DMAS, "{most}");
    }

    /// The firmware's command against the logs' (`PTR 129.8 +40`), all but the stream's address and word 16.
    #[test]
    fn the_firmware_command_is_the_vendors() {
        let Some(d) = dir() else { return println!("skip: PVRSP") };
        let mut n = 0;
        for f in ["pvrcompute/out", "capluma/out", "lumaios/out"].iter().flat_map(|p| std::fs::read_dir(d.join(p)).into_iter().flatten().flatten()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")) {
            let t = std::fs::read(&f).unwrap();
            let t = String::from_utf8_lossy(&t);
            for l in t.lines().filter_map(|l| l.strip_prefix("PTR 129.8 +40 ")) {
                let hex = l.split(' ').nth(1).unwrap().as_bytes();
                let w: Vec<u32> = hex[..240].chunks(8).map(|c| u32::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap().swap_bytes()).collect();
                let g = FwWords::of(&w.try_into().unwrap()).unwrap();
                let two = f.ends_with("ios_log.log") || f.parent().unwrap().ends_with("lumaios/out");
                assert_eq!((g.w16 == 2, g.w10 == 0x0140_4083), (two, two && !f.ends_with("ios_log.log")), "{}", f.display());
                n += 1;
            }
        }
        println!("COMPUTE {n} logged commands");
    }

    #[test]
    fn refusals() {
        let base = || Kick { tail: TAIL, dispatches: vec![Dispatch { shared: Shared { data: P + 0x1f000, code: P + 0x1d680, dmas: vec![Dma { src: 0x80_0000_0000, ao: 0, words: 3 }], usc: None },
            kernel_data: P + 0x1d780, kernel_code: P + 0x1d700, kernel: OURS, after_barrier: false, groups: Groups::Direct([1, 1, 1]), group_size: [32, 1, 1], local_bytes: 0 }] };
        let no = |f: &dyn Fn(&mut Kick)| { let mut k = base(); f(&mut k); check(&k).unwrap_err() };
        assert!(check(&base()).is_ok());
        assert!(no(&|k| k.dispatches[0].after_barrier = true).contains("before the first"));
        assert!(no(&|k| k.dispatches[0].groups = Groups::Indirect(0x80_0000_0000)).contains("indirect"));
        assert!(no(&|k| k.dispatches[0].groups = Groups::Direct([1, 8, 1])).contains("group counts"));
        assert!(no(&|k| k.dispatches = vec![k.dispatches[0].clone(); 4]).contains("4 dispatches"));
        assert!(no(&|k| k.dispatches[0].shared.dmas = vec![Dma { src: 0x80_0000_0000, ao: 0, words: 3 }; MAX_DMAS + 1]).contains("10 shared-data DMAs"));
        assert!(no(&|k| k.dispatches[0].kernel.unified = 3).contains("unified"));
        assert!(no(&|k| k.dispatches[0].shared.dmas[0].ao = 126).contains("common store"));
        for size in [[65, 1, 1], [100, 1, 1], [3, 32, 1], [32, 3, 1], [130, 1, 1], [96, 3, 1]] {
            assert!(no(&|k| k.dispatches[0].group_size = size).contains("threads"), "{size:?}");
        }
        for size in [[0, 1, 1], [1, 33, 1], [1, 1, 9], [2048, 1, 1]] {
            assert!(no(&|k| k.dispatches[0].group_size = size).contains("measured up to"), "{size:?}");
        }
        for (t, n, why) in [(1024, 2048, "4 KiB"), (1024, 32768, "4 KiB"), (32, 1024, "16 bytes a thread"), (64, 4096, "16 bytes a thread")] {
            assert!(no(&|k| { k.dispatches[0].group_size = [t, 1, 1]; k.dispatches[0].local_bytes = n }).contains(why), "{t} {n}");
        }
        let other = |k: &mut Kick| k.dispatches[0].kernel.counted = false;
        assert!(no(&|k| { other(k); k.dispatches[0].group_size = [64, 1, 1] }).contains("without the count"));
        // iOS's compute_average_luma and compute_sum_luma.
        let ios = |size, groups, local, unified| kernel_w6(Kernel { unified, counted: true }, size, local).map(|w| (w, groups)).unwrap();
        assert_eq!((ios([32, 32, 1], [2, 1, 1], 16384, 2).0, ios([1, 1, 1], [1, 1, 1], 16, 0).0), (0x1009, 0x0400_1001));
    }
}
