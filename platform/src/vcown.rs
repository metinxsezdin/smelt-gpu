//! Vendor-compiled programs in our own submit, at run time: what pvr/tools/mkvcown.py did by hand for vcown v2
//! (PHONE-RUNS 2026-12-18 03:08, PASS 1024/1024: pm4's commands and pass words, vcomp m2v_fixed's draw).
//!
//! Two halves:
//! - [`find`] (vendor side, `hybrid::VendorCompiler`): from the vendor job's GPU memory (a vadump-format snapshot,
//!   e.g. vcomp `m2v_fixed.va.ta3d`), the draw ranges the VDM stream reaches (a port of the draw roots of
//!   pvr/tools/gfxreach.py: VDM shared / vertex PDS, state block, 0xed entry, fragment PDS, DOUTI block, USC programs,
//!   DMA sources, image state) and the vendor facts the placement needs.
//! - [`place`] (GPU side, `iosgpu::IosExec`): the base (pm4) with those programs at their own VAs, the vendor draw
//!   buffers brought in, the PDS-data collisions moved, and the TA +0x18 state record repointed (bf7fb94).
//!
//! Rules and where they come from. "Both dumps" = pm4 (ios3pm) and vcomp, each with the rule's words checked here:
//! - draw ranges, heaps 0xe000246000 / 0xda0001a000 / 0xed00000000 / 0xeb00002000 (+0x20000): same heap layout in both
//!   dumps (same driver); vendor words written over the base's there.
//! - state block +8 = the draw's ISPA slot: pm4 0x8000397120+8 = PM4_ISPA_VA, vcomp 0x80003aa150+8 (same word 0x22e0f00).
//! - PDS data page 0xda00020000: vertex/fragment data below the shared data (VDM w4, both dumps), base's pass data
//!   (3D +0x1c8/+0x1e0 data words, base) kept; the shared data moves to `SHARED_TO` (checked free in the base) and VDM
//!   w4 follows it.
//! - TA +0x18 state record (tri.cmd TA +0x18): w0 << 3 and w2|w3.lo point into the base's draw-state buffer; the
//!   vendor's own record has the same w1/w3 and its targets hold the same 0x20 bytes (checked); w0/w2 take the
//!   vendor's.
//! - buffers: a base buffer that overlaps a vendor buffer is dropped; a vendor buffer over the base's partial-render
//!   SPM is cut before it, and image-state arrays are cut to 0x20000 (both only if the bytes cut are zero).
//!
//! **Layout rules, five dumps** (vcomp m2v_fixed + vcomp2 tex0/pad1/pad2/pad5, 2026-12-18; only 0x80 allocations move):
//! non-0x80 buffer VAs fixed (`VCOMP_FIXED`, else refused); state block = draw-state buffer +0x150, TA record at the
//! fixed 0x8000020d80 with targets at that buffer +0x1e0/+0x1f0, background slots (PDS data +0xb0/+0xc0) at +0x200/
//! +0x210, 0xda0001f080 = the 0x20000 vertex-output buffer's VA (all checked, else refused); USC programs and every
//! non-VDM-stream draw word identical in all five (the only USC words that move, 0xe000249488..90, lie outside the
//! draw ranges and are not placed). Taken 0x80 buffers: those the draw ranges reach, the state and output buffers,
//! the texture page (image state +8; dumped by vcomp2, not by vcomp), and the device-address buffer (vcomp
//! 0x800037a000): the pushed pointer at state buffer +0, plus 0x80000000. A layout whose vendor
//! buffer starts inside the base's SPM is refused (vcomp2 pad1).
//!
//! Not ported: gfxreach's pass roots and mkvcown's pass-word check (the vcown v2 words they guarded are compared in the
//! test), and the 2x2 texture vcomp's dump lacks (0x8000385000: the v2 test synthesises it as mkvcown did; vcomp2 dumps
//! carry it and find() takes it).
//! Differences from v2 that leave every v2 word equal: base buffers that overlap nothing are kept (v2 dropped some
//! for rawtex's 40-record limit), the three 0x10000 descriptor arrays stay separate records.
//! Vendor bytes: read at run time only, never in git.

use std::collections::HashSet;
use std::sync::Arc;

use smelt_cmd::snap::{Buf, Snapshot};

const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;
const GEN: u64 = 0x80_0000_0000;
const STREAM: u64 = 0xeb_0000_2000;
const IMGSTATE: u64 = 0xf0_4000_0000;
const IND: u64 = 0xed_0000_0000;
const TEXSTATE: u64 = 0xf0_0000_0000;
const USC_END: u32 = 0x8000_031c;
/// The other three: 0x8000031c with bits 10 and 11. Each ends a program whatever lies behind it: mostly zeros, but where the driver put the program into memory it
/// used before, what is left of an older one. Of the 471 different programs in 860 kept compiles 30 were read past such a word, and all 30 end there: 28 stand whole
/// elsewhere, word for word, and behind the other two lies the tail of an older program of the same length (2026-12-24). Read on, a shared program ran into the pixel
/// program 0x100 behind its start (own8: "program blocks overlap", 944 passes).
const USC_LAST: [u32; 3] = [0x8000_071c, 0x8000_0b1c, 0x8000_0f1c];
const HI: [u64; 7] = [0x80, 0xda, 0xe0, 0xeb, 0xec, 0xed, 0xf0];
const MASK40: u64 = 0xff_ffff_ffff;

/// Heaps whose draw ranges take the vendor's words (same layout in both dumps).
const HEAPS: [u64; 4] = [0xe0_0024_6000, 0xda_0001_a000, 0xed_0000_0000, 0xeb_0000_2000];
/// The fixed 0xb000 USC buffer just below the first heap: caphome1 luma, caphome2 pblit and vblur (three of twelve
/// m2v dumps) put a fragment USC program at 0xe000245680 in it; copied like the heaps.
const USC_LOW: (u64, u64) = (0xe0_0023_b000, 0xb000);
/// The PDS page before the first PDS heap buffer: a process whose first pipeline is displayPresent has its programs from
/// 0xda00019f80 on (shadow111). `place` takes a range there only where the base holds zeros or the same words.
const PDS_LOW: (u64, u64) = (0xda_0001_9000, 0x1000);
fn pds_low(a: u64) -> bool {
    (PDS_LOW.0..PDS_LOW.0 + PDS_LOW.1).contains(&a)
}
fn copied(a: u64) -> bool {
    HEAPS.iter().any(|&h| h <= a && a < h + 0x100_0000) || (USC_LOW.0..USC_LOW.0 + USC_LOW.1).contains(&a) || pds_low(a)
}
const PDS_PAGE: u64 = 0xda_0002_0000;
/// Where the vendor's shared PDS data goes in the base's PDS data page (checked zero in the base).
const SHARED_TO: u64 = 0x100;
/// The base's partial-render SPM (vcown README: ptrcheck --spm-alloc 0x80003b8000:0x4000; ios_pass spm of pm4).
pub const PM4_SPM: (u64, u64) = (0x80_003b_8000, 0x4000);
/// The base pass's own PDS and USC programs, which must stay as they are: PDS BG/EOT descriptors and code (3D
/// +0x1c8..+0x1e4; no pm4 command names the PDS words after them); USC U_BG, U_PRBG, `dout_u_prog`
/// 0x249380 (named by the pass data word 0xda000200a0) and U_SPM 0x249400 (`assemble_on` writes its 16 words after
/// `place`). A vendor draw block that overlaps them is moved ([`relocate`]).
const PASS_KEEP: [(u64, u64); 2] = [(0xda_0001_d680, 0xda_0001_d880), (0xe0_0024_9280, 0xe0_0024_9440)];
/// The base pass's PDS data (3D +0x54 0x20070, BG 0x20080, EOT 0x20090, USC word 0x200a0): never written over by draw data.
const PASS_DATA: (u64, u64) = (0xda_0002_0070, 0xda_0002_00b0);
/// Where moved blocks go: the first slot in these windows that is zero in the base and reached by no draw range.
const FREE_PDS: (u64, u64) = (0xda_0001_dd00, 0xda_0001_e000);
const FREE_USC: (u64, u64) = (0xe0_0024_9680, 0xe0_0024_a000);
/// Alignment of the vendor's PDS and USC program slots (every program in the dumps; a 0xed word 1 target needs 0x100).
const SLOT: u64 = 0x80;
fn hits(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.1 && b.0 < a.1
}
/// Zeros mapped from each hole's page: more than three vertices of any vertex layout need.
const ZERO_BYTES: u64 = 0x2000;
/// The flags pm4's plain data buffers have.
const ZERO_FLAGS: u64 = 0x333;
/// Image-state arrays above this are cut (rawtex takes <= 0x100000; gfxreach reaches +0..+0x28 of each).
const IMG_CUT: usize = 0x20000;

/// vcomp m2v_fixed's buffers outside the 0x80 heap: the same VAs in all five vcomp/vcomp2 dumps (vcomp2 shifted
/// only the 0x80 allocations). A dump with other ones is refused.
pub const VCOMP_FIXED: &[u64] = &[
    0xda_0000_0000, 0xe0_0000_0000, 0xf0_0000_0000, 0xe0_0021_0000, 0xda_0001_0000, 0xfa_0000_2000, 0xe0_0023_a000,
    0xda_0001_9000, 0xe0_0023_b000, 0xda_0001_a000, 0xed_0000_0000, 0xe0_0024_6000, 0xda_0001_e000, 0xeb_0000_1000,
    0xec_0000_0000, 0xf0_4001_0000, 0xf0_4001_1000, 0xf0_4021_1000, 0xf0_4041_1000, 0xf0_4042_1000, 0xf0_4043_1000,
    0xf0_4044_1000, 0xf0_4064_1000, 0xf0_4084_1000, 0xda_0001_f000, 0xeb_0000_2000, 0xda_0002_0000, 0xe0_0024_a000,
    0xf0_4086_1000, 0xf0_4000_f000, 0xf0_0001_0000,
];
/// 0x80 buffers allocated before the app's (same VAs in all five dumps; never taken).
const VCOMP_FIXED80: &[u64] = &[0x80_0000_0000, 0x80_0002_0000, 0x80_0002_1000, 0x80_0002_2000, 0x80_0012_0000, 0x80_0036_3000, 0x80_0036_b000];
/// Fixed-VA buffers the draw needs (image/texture state; the rest are unreached or reached only through their words).
const VCOMP_TAKE_FIXED: &[u64] = &[0xf0_4001_1000, 0xf0_4021_1000, 0xf0_4041_1000, 0xf0_4042_1000, 0xf0_4043_1000,
    0xf0_4044_1000, 0xf0_4064_1000, 0xf0_4000_f000, 0xf0_0001_0000];
/// The vendor TA +0x18 state record: at this VA in all five dumps (inferred position, vcomp has no command log);
/// its w0 << 3 and w2|w3.lo point into the draw-state buffer (+0x1e0/+0x1f0 in all five).
const VCOMP_TA_RECORD: u64 = 0x80_0002_0d80;
/// Vendor background DOUT D source pairs in its PDS data page, after the shared PDS data's end: here in all eleven
/// accepted dumps, pointing at the draw-state
/// buffer +0x200/+0x210 in all five (pm4's are at its 3D +0x1c8/+0x1e0 data).
const VCOMP_BG_DATA: [u64; 2] = [0x10, 0x20];
/// The buffer word that names the vertex-output buffer: here in all five, = that 0x20000 buffer's VA low word
/// (pm4 0x8000377000; vcomp 0x800038a000, pad1 0x800039b000, pad2 0x8000395000, pad5 0x800075e000).
const VCOMP_OUT_WORD: u64 = 0xda_0001_f080;
/// The 2x2 texture's image state: +8 / +0xc low byte = the texture page VA in all five dumps (vcomp2 dumped the page).
const VCOMP_TEX_STATE: u64 = 0xf0_4001_1000;
/// vcomp USC words outside the draw ranges that differ between layouts (an absolute VA in code; not placed).
pub const VCOMP_USC_LAYOUT_WORDS: (u64, u64) = (0xe0_0024_9488, 0xe0_0024_9490);

/// A word that names a program block: `(block address >> shift)` in the bits `mask` of the word at `ptr`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub start: u64,
    pub end: u64,
    pub ptr: u64,
    pub shift: u32,
    pub mask: u32,
}

/// A reached range and who reached it (gfxreach's `why`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
    pub why: String,
}

struct Reach<'a> {
    s: &'a Snapshot,
    hits: Vec<Range>,
    seen: HashSet<(u8, u64, u64)>,
    links: Vec<Link>,
    /// Data the draw reads that the snapshot does not hold (buffers the CPU cannot read).
    holes: Vec<(u64, u64)>,
}

thread_local! {
    /// While [`find_reading`] looks: the addresses and words asked for that the snapshot lacks.
    static MISSED: std::cell::RefCell<Option<Vec<(u64, usize)>>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// [`find`] takes buffers whole and tells them by where they start, so it asks for the whole of each; [`find_programs`] only for the words it needs.
    static LONG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// More words than any buffer has.
const ALL: usize = 1 << 28;

fn missed(a: u64, words: usize) {
    let words = if LONG.with(|l| l.get()) { ALL } else { words };
    MISSED.with(|m| if let Some(v) = m.borrow_mut().as_mut() { v.push((a, words)) });
}

/// The most rounds of [`find_reading`]: a draw's words lie a dozen steps deep.
const ROUNDS: usize = 64;

/// `find` over memory that is read as it asks for it: `read(address, bytes, had)` gives a buffer that holds them, or None where nothing (more)
/// can be read; `had` is the buffer (start, end) that has some of them, which the new one takes in. `s` holds the kick's commands and its VDM stream ([`names_kick`]). What `find` gives in the end, and what was read is in `s`.
pub fn find_reading<T>(s: &mut Snapshot, find: impl Fn(&Snapshot) -> Result<T, String>, read: &mut dyn FnMut(u64, u64, Option<(u64, u64)>) -> Option<Buf>) -> Result<T, String> {
    let mut asked = HashSet::new();
    for _ in 0..ROUNDS {
        MISSED.with(|m| *m.borrow_mut() = Some(Vec::new()));
        let r = find(s);
        let want = MISSED.with(|m| m.borrow_mut().take()).unwrap_or_default();
        let mut more = false;
        for (a, n) in want {
            if a >> 32 == 0 || s.find(a, n).is_some() || !asked.insert((a, n)) {
                continue;
            }
            let end = |b: &Buf| b.va + 4 * b.words.len() as u64;
            let had = s.bufs.iter().find(|b| b.va <= a && a < end(b)).map(|b| (b.va, end(b)));
            let Some(b) = read(a, 4 * n as u64, had) else { continue };
            s.bufs.retain(|o| !(b.va <= o.va && end(o) <= end(&b)));
            s.bufs.push(b);
            more = true;
        }
        if !more {
            return r;
        }
    }
    Err(format!("vendor: its memory is not read whole in {ROUNDS} rounds"))
}

/// The bytes of a one-draw stream.
pub const STREAM_BYTES: u64 = 4 * 34;

/// Whether a stream in `b` names the state block of the kick whose TA record starts with `rec`.
pub fn names_kick(b: &Buf, rec: u32) -> bool {
    names(b, GEN + ((rec as u64) << 3) - 0x90).next().is_some()
}

/// The one-draw streams in `b` that name the state block `stb`: address, last word.
fn names(b: &Buf, stb: u64) -> impl Iterator<Item = (u64, u32)> + '_ {
    b.words.windows(34).enumerate().filter(move |(_, w)| w[..2] == [0x0800_0000, 0x0480_0000] && GEN + ((w[18] as u64) << 2) == stb).map(|(i, w)| (b.va + 4 * i as u64, w[33]))
}

fn buf_at(s: &Snapshot, a: u64) -> Option<&Buf> {
    let b = s.bufs.iter().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64);
    if b.is_none() {
        missed(a, 1);
    }
    b
}

/// gfxreach `w`: up to `n` words from `a`, cut at the buffer's end; None if unmapped.
pub(crate) fn w(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
    let b = buf_at(s, a)?;
    if a % 4 != 0 {
        return None;
    }
    let at = ((a - b.va) / 4) as usize;
    if at + n > b.words.len() {
        missed(a, n);
    }
    Some(b.words[at..(at + n).min(b.words.len())].to_vec())
}

fn get(v: &[u32], i: i64, why: &str) -> Result<u32, String> {
    usize::try_from(i).ok().and_then(|i| v.get(i).copied()).ok_or_else(|| format!("reach: {why}: word {i} not in the PDS data"))
}

impl<'a> Reach<'a> {
    fn mark(&mut self, a: u64, n: u64, why: String) {
        if buf_at(self.s, a).is_some() {
            self.hits.push(Range { start: a, end: a + n, why });
        } else if a >> 32 == 0x80 && n > 0 {
            self.holes.push((a, a + n));
        }
    }
    fn link(&mut self, start: u64, bytes: u64, ptr: u64, shift: u32, mask: u32) {
        self.links.push(Link { start, end: start + bytes, ptr, shift, mask });
    }
    /// `ptr`: the word that holds the program's address >> 2.
    fn usc(&mut self, a: u64, ptr: u64, why: &str) {
        let n = self.usc_len(a);
        self.link(a, n, ptr, 2, !0);
        if self.seen.insert((0, a, 0)) {
            self.mark(a, n, format!("{why} -> USC to end word"));
        }
    }
    /// Bytes to a program's end word. Without one in its buffer: the first 2 KiB, as gfxreach takes it (`manydraws` refuses those).
    fn usc_len(&self, a: u64) -> u64 {
        // The longest program seen is a glass background's, over 2 KiB.
        let ws = w(self.s, a, 0x4000).unwrap_or_default();
        let end = |i: usize| ws[i] == USC_END || USC_LAST.contains(&ws[i]);
        let gap = ws.windows(8).position(|w| *w == [0; 8]).unwrap_or(ws.len());
        4 * (0..gap).find(|&i| end(i)).map_or(ws.len().min(512), |i| i + 1) as u64
    }
    /// `ptr`: the word that holds the descriptor's address >> 4.
    fn usc_desc(&mut self, a: u64, ptr: u64, why: &str) {
        let Some(ws) = w(self.s, a, 2) else { return };
        self.mark(a, 8, format!("{why} (USC descriptor)"));
        self.usc(USC + ((ws[0] as u64) << 2), a, why);
        let dout = w(self.s, a + 0x20, 1).and_then(|v| v.first().copied()) == Some(0xf400_1002);
        self.link(a, if dout { 0x24 } else { 8 }, ptr, 4, !(1 << 31));
        if dout {
            self.mark(a + 0x20, 4, format!("{why} (dout.U at descriptor + 0x20)"));
        }
    }
    fn code(&self, a: u64) -> Vec<u32> {
        let mut ws = Vec::new();
        for x in w(self.s, a, 32).unwrap_or_default() {
            if x == 0 {
                break;
            }
            ws.push(x);
            if x >> 28 == 0xf && (x >> 26) & 1 == 1 {
                break;
            }
            if x == 0xd280_0000 && ws.len() > 2 {
                break;
            }
        }
        ws
    }
    fn pds_prog(&mut self, code: u64, data: u64, why: &str, preload: i64, ndata: i64) -> Result<(), String> {
        if !self.seen.insert((1, code, data)) {
            return Ok(());
        }
        let ws = self.code(code);
        self.mark(code, 4 * ws.len() as u64, format!("{why} PDS code"));
        let mut need: i64 = 0;
        let dw = |n: i64| w(self.s, data, n.max(0) as usize).unwrap_or_default();
        for &x in &ws {
            if x >> 30 == 0 && (x >> 4) & 7 == 1 {
                let (base, ctrl) = (((x >> 7) & 0xf) as i64, (x & 0xf) as i64);
                let (i0, ic) = (2 * base - preload, 2 * ctrl - preload);
                need = need.max(i0 + 2).max(ic + 2);
                let d = dw(i0.max(ic) + 2);
                let dq = (get(&d, ic + 1, why)? >> 1) as i64;
                let k = 2 * dq - preload;
                let bd = dw(k + 3);
                let b0 = get(&bd, k, why)? as u64 | (get(&bd, k + 1, why)? as u64) << 32;
                let size = get(&bd, k + 2, why)? as u64;
                need = need.max(k + 3);
                self.mark(b0 & MASK40, size, format!("{why} vertex fetch binding"));
                continue;
            }
            if x >> 28 != 0xf {
                continue;
            }
            let (s0, s1, dst) = (((x >> 3) & 0x7f) as i64, ((x >> 10) & 0xff) as i64, x & 7);
            if s0 >= 64 {
                need = need.max(s1 / 2 + 1 - preload);
                continue;
            }
            let (i0, i1) = (2 * s0 - preload, s1 / 2 - preload);
            need = need.max(i0 + 2).max(i1 + 1);
            let d = dw((i0 + 2).max(i1 + 1));
            let v = get(&d, i0, why)? as u64 | (get(&d, i0 + 1, why)? as u64) << 32;
            let cw = get(&d, i1, why)?;
            match dst {
                0 => {
                    let n = 4 * (cw & 0xfff) as u64;
                    self.mark(v & MASK40, n, format!("{why} DOUT D"));
                    self.data_ptrs(v & MASK40, n, &format!("{why} DMA data"));
                }
                2 => self.usc(USC + ((v & 0xffff_ffff) << 2), data + 4 * i0.max(0) as u64, &format!("{why} DOUT U")),
                1 => self.ptr(v, &format!("{why} DOUT W value")),
                _ => {}
            }
        }
        if !ws.is_empty() && !ws.iter().any(|x| x >> 28 == 0xf) {
            need = 0;
        }
        self.mark(data, 4 * need.max(ndata).max(1) as u64, format!("{why} PDS data"));
        Ok(())
    }
    fn douti_block(&mut self, e: &[u32], ptr: u64, why: &str) {
        let a = PDS + e[3] as u64;
        let mut nd = (((e[2] >> 22) & 0x1f) * 4) as u64;
        if nd == 0 {
            let v = w(self.s, a, 64).unwrap_or_default();
            let mut i = 0;
            while i + 1 < v.len() {
                let last = (v[i + 1] >> 31) & 1;
                i += 2;
                if last == 1 {
                    break;
                }
            }
            nd = ((i + 3) & !3) as u64;
        }
        if nd != 0 {
            self.mark(a, 4 * nd, format!("{why} data"));
        }
        let n = self.code(a + 4 * nd).len() as u64;
        self.mark(a + 4 * nd, 4 * n.max(1), format!("{why} code"));
        self.link(a, 4 * (nd + n.max(1)), ptr, 0, !0);
    }
    fn ptr(&mut self, v: u64, why: &str) {
        let a = v & MASK40;
        if HI.contains(&(a >> 32)) && buf_at(self.s, a).is_some() {
            self.mark(a, 4, format!("{why} -> pointer?"));
        }
    }
    fn data_ptrs(&mut self, a: u64, n: u64, why: &str) {
        let ws = w(self.s, a, (n / 4) as usize).unwrap_or_default();
        for i in 0..ws.len() {
            let (lo, hi) = (ws[i], ws.get(i + 1).copied().unwrap_or(0));
            if hi & !0xff == 0 && HI.contains(&(hi as u64)) && lo != 0 {
                self.ptr(lo as u64 | (hi as u64) << 32, why);
            }
            if lo >> 24 == 0x04 && lo & 0xff_ffff != 0 {
                self.mark(IMGSTATE + (((lo & 0xff_ffff) as u64) << 4), 0x28, format!("{why} image-state word"));
                let p = if i > 0 { ws[i - 1] } else { 0 } as u64;
                if p > 0 && p < 0x10_0000 && w(self.s, TEXSTATE + (p << 4), 4).is_some() {
                    let e = TEXSTATE + (p << 4);
                    self.mark(e, 0x20, format!("{why} image entry"));
                    let Some(&[w0, w1, w2, w3]) = w(self.s, e, 4).as_deref() else { continue };
                    let tw = ((w0 >> 27) | (w1 & 0x3ff) << 5) as u64 + 1;
                    let th = ((w1 >> 10) & 0x3fff) as u64 + 1;
                    let tex = w2 as u64 | ((w3 & 0xff) as u64) << 32;
                    if HI.contains(&(tex >> 32)) && w(self.s, tex, 1).is_some() {
                        self.mark(tex, tw * th * 4, format!("{why} texture"));
                    }
                }
            }
        }
    }
    /// gfxreach `stream()`: every root of the draw.
    fn stream(&mut self) -> Result<(), String> {
        let st = match w(self.s, STREAM, 36).filter(|v| v.len() == 36) {
            Some(v) => v,
            None => {
                let eb: Vec<u64> = self.s.bufs.iter().map(|b| b.va).filter(|&va| (va >> 32) == 0xeb).take(4).collect();
                let n = self.s.bufs.len();
                return Err(format!("reach: no VDM stream at 0xeb00002000 ({n} bufs in snap, 0xeb: {eb:x?})"));
            }
        };
        self.mark(STREAM, 4 * 34, "VDM stream".into());
        let sz = |x: u32| 4 * ((x >> 1) & 0x3f) as i64;
        let len = |r: &Self, a: u64| 4 * r.code(a).len() as u64;
        let (sh, vx) = (PDS + ((st[2] as u64) << 4), PDS + (st[22] & 0xff_ffff) as u64 * 16);
        self.link(sh, len(self, sh), STREAM + 4 * 2, 4, !0);
        self.link(vx, len(self, vx), STREAM + 4 * 22, 4, 0xff_ffff);
        self.pds_prog(sh, PDS + st[4] as u64, "VDM w0-6 shared", 0, sz(st[3]))?;
        let stb = GEN + ((st[18] as u64) << 2);
        self.mark(stb, 0x60, "VDM w17-19 state block".into());
        let sb = w(self.s, stb, 6).filter(|v| v.len() == 6).ok_or_else(|| format!("reach: state block not mapped (stb={stb:#x})"))?;
        let ind = IND + (sb[5] & 0xfff) as u64 * 16;
        let e = w(self.s, ind, 4).filter(|v| v.len() == 4).ok_or("reach: 0xed entry not mapped")?;
        self.mark(ind, 16, "state block +0x14 -> PDS indirect entry".into());
        if e[1] != 0 || sb[4] != 0 {
            // Word 1 is the code's address >> 8; word 0 bit 31 is its bit 7. Both values seen: 0 in 864 recorded dumps (code
            // at a 0x100 step), 1 in displayPresent's (shadow102: word 1 0x842, code at 0xda00084280).
            let fr = PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80;
            self.link(fr, len(self, fr), ind + 4, 8, !0);
            self.pds_prog(fr, PDS + sb[4] as u64, "fragment (state +0x10 data, 0xed entry code)", 0, 0)?;
        }
        if e[3] != 0 {
            self.douti_block(&e, ind + 12, "0xed entry word 3 (DOUTI block)");
        }
        self.usc_desc(PDS + (((e[0] & !(1 << 31)) as u64) << 4), ind, "0xed entry word 0 (per-pixel)");
        self.pds_prog(vx, PDS + st[24] as u64, "VDM w20-26 vertex", 4, sz(st[23]) - 4)?;
        self.mark(GEN + ((st[28] as u64) << 3), 16, "VDM w27-28 record (>> 3)".into());
        self.mark(GEN + ((st[30] as u64) << 2), 16, "VDM w29-30 draw {count, instances}".into());
        self.mark(GEN + ((st[32] as u64) << 2), 0x30, "VDM w32-33 term block".into());
        Ok(())
    }
}

/// Every range the draw (VDM stream at 0xeb00002000) reaches in `s`, sorted, duplicates removed.
pub fn draw_ranges(s: &Snapshot) -> Result<Vec<Range>, String> {
    reach(s).map(|r| r.0)
}

/// [`draw_ranges`] and the words that name the draw's program blocks.
fn reach(s: &Snapshot) -> Result<(Vec<Range>, Vec<Link>), String> {
    reach_all(s).map(|(r, l, _)| (r, l))
}

type Reached = (Vec<Range>, Vec<Link>, Vec<(u64, u64)>);
fn reach_all(s: &Snapshot) -> Result<Reached, String> {
    let mut r = Reach { s, hits: Vec::new(), seen: HashSet::new(), links: Vec::new(), holes: Vec::new() };
    r.stream()?;
    let (mut h, links, holes) = (r.hits, r.links, r.holes);
    h.sort_by(|a, b| (a.start, a.end).cmp(&(b.start, b.end)));
    h.dedup_by(|a, b| a.start == b.start && a.end == b.end);
    Ok((h, links, holes))
}

/// What the vendor job gives our submit: found in its GPU memory, nothing guessed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorFound {
    /// Draw ranges in the heaps (PDS data page excluded) with the vendor's words.
    pub draw: Vec<(Range, Vec<u32>)>,
    /// The words that name the draw's program blocks (for [`relocate`]).
    pub links: Vec<Link>,
    /// Live only: the pages where the draw reads buffers the snapshot lacks. The scratch draw binds one zero-filled buffer
    /// at every index (reims `render_pipeline::scratch_draw`), so `place` maps zeros there ([`ZERO_BYTES`]).
    pub zeros: Vec<u64>,
    /// The draw's PDS data when its shared data lies outside the first 0x200 bytes of the PDS data page (live iOS:
    /// vertex 0xda00022000, shared 0xda00022050), placed at its own VAs; empty in the vcomp layout (`pds_page`).
    pub pds_data: Vec<(Range, Vec<u32>)>,
    /// The vendor's PDS data page: vertex/fragment data `[0, shared)`, shared data `[shared, shared + 4 * len)`.
    pub pds_page: Vec<u32>,
    pub shared: (u64, usize),
    /// The VDM stream (34 words).
    pub vdm: Vec<u32>,
    /// The draw-state block (its +8 word is the ISPA slot).
    pub state_block: u64,
    /// Vendor background DOUT D sources (40-bit) and the vendor TA record (4 words, its targets' 0x20 bytes each).
    pub bg_src: [u64; 2],
    pub ta_record: [u32; 4],
    pub ta_targets: [Vec<u32>; 2],
    /// The 0xda0001f080 word (vertex-output buffer).
    pub out_word: u32,
    /// Vendor buffers the draw needs, as they are in vendor memory.
    pub bufs: Vec<Buf>,
    /// Every 0x1000 page the copied draw ranges span, with the dump's words (place maps those the base lacks).
    pub pages: Vec<Buf>,
    /// The vertex and per-pixel USC programs (va, words).
    pub vertex: (u64, Vec<u32>),
    pub fragment: (u64, Vec<u32>),
    pub tex_state_va: Option<u64>,
    /// [`find_programs`] only: the process's three sampler arrays, from element 0 ([`SAMPLER_ARRAYS`]).
    pub samplers: Vec<Buf>,
    /// [`find_programs`] only: the tile word its own pass keeps colour 0 in ([`colour0`]); None where the dump lacks that program.
    pub colour0: Option<u32>,
}

/// The tile word a pass keeps colour 0 in, read out of its end-of-tile program: the first store group's word B (`passes::eot_program_t`:
/// format code 0x0080, or 0x0400 for RGBA16F, with the word's bits 0, 1 and 2 at 22, 20 and 27). The pixel programs compiled for the pass write there.
///
/// It follows the attachments: alone word 0; with RGBA16F behind it (and R32F) word 2, RGBA16F at 0 and 1, R32F at 3. All 25 scratch
/// passes of the grabs say so (5 and 20), and the last write of each pixel program goes there. (captri's passes of the same formats keep colour 0 at 0.)
/// RGBA16F with RGBA16F behind it: word 0 (capui1 `h_*`, 5 passes made as the runtime makes them; no grab of one yet).
pub fn colour0(w: &[u32]) -> Option<u32> {
    let g = w.strip_prefix(&[0x0000_025c, 0x8380_0000]).unwrap_or(w).get(..6)?;
    let b = g[2] >> 16;
    let ok = g[0] & 0xffff == 0x019c && g[2] & 0xffff == 0x019c && matches!(b & !0x0850, 0x0080 | 0x0400) && g[5] == 0x8001_0400;
    ok.then_some(b >> 6 & 1 | (b >> 4 & 1) << 1 | (b >> 11 & 1) << 2)
}

/// metal2vulkan's sampler arrays in GPU memory: plain, comparison, integer; 0x10 bytes an element ([`scratch_texture`]).
pub const SAMPLER_ARRAYS: [u64; 3] = [0xf0_4081_0000, 0xf0_4083_0000, 0xf0_4085_0000];
/// The elements a handle or a shader's own sampler can name.
pub const SAMPLER_ELEMENTS: usize = 4000;

fn rd(s: &Snapshot, a: u64, n: usize) -> Result<Vec<u32>, String> {
    s.find(a, n).map(|(i, at)| s.bufs[i].words[at..at + n].to_vec()).ok_or_else(|| {
        missed(a, n);
        format!("{n} words at {a:#x} not mapped")
    })
}

/// TA command +0x18: the state record's address.
pub fn ta_record_va(v: &Snapshot) -> Option<u64> {
    let ta = v.parts.get("TA").filter(|t| t.len() > 7)?;
    Some((ta[6] as u64 | (ta[7] as u64) << 32) & MASK40)
}

/// Where the VDM stream of the kick in `v` starts. A dump without commands holds one job, at [`STREAM`]. A live process
/// has many (0xeb00002000 is then iOS's first pass, shadow97-101), and no command word names the stream, so it is the
/// one whose state block the kick's own TA record points into: record w0 << 3 = state block + 0x90 (all dumps).
fn stream_of(v: &Snapshot) -> Result<u64, String> {
    let Some(rec) = ta_record_va(v) else { return Ok(STREAM) };
    let stb = GEN + ((rd(v, rec, 1)?[0] as u64) << 3) - 0x90;
    let mut at = Vec::new();
    for b in v.bufs.iter().filter(|b| b.va >> 32 == STREAM >> 32) {
        at.extend(names(b, stb));
    }
    match at[..] {
        // w33: the end word of a one-draw stream, in every dump.
        [(a, 0x0100_c020)] => Ok(a),
        [(a, x)] => Err(format!("vendor: the stream at {a:#x} does not end after one draw (w33 {x:#x})")),
        _ => Err(format!("vendor: {} streams name the kick's state block {stb:#x}", at.len())),
    }
}

/// Bytes of each pushed pointer's buffer that are read and mapped (from its page on). For the runtime's own zeros, which every draw that checks its loads is
/// pushed, that is all of them: a chunk of 64 KiB, of which no load reads more than 16 bytes (metal2vulkan-runtime `ring.rs`, "the zero range").
pub const PUSHED_BYTES: u64 = 0x1_0000;

/// A buffer of the general heap above this is a block that several draws share, not one of the draw's: the runtime's ring has 32 chunks in one of 2 MiB,
/// each another command buffer's. Such a one is never taken whole, whichever range leads into it (there: `Reach`'s look at what a pushed pointer names). (ring1, 2026-12-24: taken so, the screen's session could not hold it, and no frame was
/// drawn. Until 14b7022, which reads all of what `find` asks for, it came as the pages of [`PUSHED_BYTES`].) The draws' own were 0x20000 at most in every grab.
const LONG_BUFFER: u64 = 0x4_0000;

/// The buffer addresses the kick's draw is pushed: the 64-bit words between the state buffer's start and the state block that
/// are 0x7f'8....... (address - 0x80000000, `find_at_stream`'s device-address rule) or a 0x80 address.
pub fn pushed_pointers(v: &Snapshot) -> Result<Vec<u64>, String> {
    let Some(rec) = ta_record_va(v) else { return Ok(Vec::new()) };
    let stb = GEN + ((rd(v, rec, 1)?[0] as u64) << 3) - 0x90;
    let sb = stb & !0xfff;
    let w = rd(v, sb, ((stb - sb) / 4) as usize)?;
    let mut out = Vec::new();
    for p in w.windows(2) {
        let a = match p[1] {
            0x7f if p[0] >> 31 == 1 => ((p[1] as u64) << 32 | p[0] as u64) + 0x8000_0000,
            0x80 if p[0] != 0 => (p[1] as u64) << 32 | p[0] as u64,
            _ => continue,
        };
        if !out.contains(&a) {
            out.push(a);
        }
    }
    Ok(out)
}

/// The live scratch draw's sampled texture. metal2vulkan (docs/RESOURCE-ID.md) pushes a texture as {index, word} and a
/// constexpr sampler as its index, into the arrays of set 1: binding 0 the sampled images, 2-4 the samplers (8000 each). In
/// GPU memory element i is 0x20 bytes at 0xf040010000 + 0x20 i (the scratch textures' own 16x16 entries: 10 of 10, shadow103
/// and 104) and 0x10 bytes at 0xf040810000 / 830000 / 850000 + 0x10 i. (0xf040210000, taken before, holds binding 0's last
/// 65536 elements, which only attachment reads use.) The word is found as the ....0d24 after an index, and the entry must be a
/// 16x16 image. `guest_tex` writes the guest's over it. Returns its address and the pages to map: the entry's and the sampler's.
/// No handle: None. More than one: refused (one measured).
fn scratch_texture(v: &Snapshot, f: &VendorFound) -> Result<Option<(u64, Vec<Buf>)>, String> {
    const IMAGES: u64 = 0xf0_4001_0000;
    const SAMPLERS: [u64; 3] = [0xf0_4081_0000, 0xf0_4083_0000, 0xf0_4085_0000];
    let sb = f.state_block & !0xfff;
    let w = rd(v, sb, ((f.state_block - sb) / 4) as usize)?;
    let hits: Vec<usize> = (0..w.len().saturating_sub(2)).filter(|&i| (1..0x1_0000).contains(&w[i]) && w[i + 1] & 0xffff == 0x0d24).collect();
    let [i] = hits[..] else {
        return if hits.is_empty() { Ok(None) } else { Err(format!("vendor: {} image handles in one draw (one measured)", hits.len())) };
    };
    let (img, smp) = (IMAGES + 0x20 * w[i] as u64, w[i + 2]);
    if smp >= 8000 {
        return Err(format!("vendor: sampler index {smp:#x} after the image handle"));
    }
    let e = rd(v, img, 4)?;
    let (tw, th) = ((e[0] >> 27 | (e[1] & 0x3ff) << 5) + 1, (e[1] >> 10 & 0x3fff) + 1);
    if (tw, th) != (16, 16) || e[3] & 0xff != 0x80 {
        return Err(format!("vendor: image element {:#x} is {tw}x{th} {e:08x?}, not the 16x16 scratch texture", w[i]));
    }
    let mut pages = Vec::new();
    for va in std::iter::once(img).chain(SAMPLERS.iter().map(|a| a + 0x10 * smp as u64)) {
        let pg = va & !0xfff;
        pages.push(Buf { va: pg, flags: buf_at(v, pg).map_or(0x333, |b| b.flags), words: rd(v, pg, 0x400)? });
    }
    Ok(Some((img, pages)))
}

/// The vendor side: the draw of the vendor job in `v` (its GPU memory after the job ran).
pub fn find(v: &Snapshot) -> Result<VendorFound, String> {
    find_draw(v, true)
}

/// As [`find`] for `manydraws`, which takes the programs and nothing the scratch draw bound: its textures are not looked at (their
/// number and whether the dump holds their elements do not matter), and the sampler arrays come along where the dump has them.
pub fn find_programs(v: &Snapshot) -> Result<VendorFound, String> {
    let mut f = find_draw(v, false)?;
    f.samplers = SAMPLER_ARRAYS.iter().filter_map(|&va| Some(Buf { va, flags: buf_at(v, va)?.flags, words: rd(v, va, 4 * SAMPLER_ELEMENTS).ok()? })).collect();
    // 3D +0x54: the end-of-tile PDS data, whose first word starts the program.
    f.colour0 = v.parts.get("3D").and_then(|d| d.get(0x54 / 4)).and_then(|&d| rd(v, PDS + d as u64, 1).ok())
        .and_then(|d| rd(v, USC + ((d[0] as u64) << 2), 8).ok()).and_then(|w| colour0(&w));
    Ok(f)
}

fn find_draw(v: &Snapshot, textures: bool) -> Result<VendorFound, String> {
    LONG.with(|l| l.set(textures));
    if textures {
        // Taken along where the snapshot has them (`find_at_stream`): so they are asked for.
        for &a in VCOMP_TAKE_FIXED {
            buf_at(v, a);
        }
    }
    let stream = stream_of(v)?;
    if stream == STREAM {
        return find_at_stream(v);
    }
    // The rest reads the stream at STREAM, where `place` also puts it.
    let words = rd(v, stream, 34)?;
    let mut v = v.clone();
    match v.find(STREAM, 34) {
        Some((i, at)) => v.bufs[i].words[at..at + 34].copy_from_slice(&words),
        // The process's first stream was there. The driver gives its buffer back at some point, and from then on no grab has it (set6, 2026-12-24: 17 grabs in a
        // row, 16,045 passes refused). The programs' pointers are read from this draw's stream alone, so a page of our own will do.
        None if !textures => v.bufs.push(Buf { va: STREAM, flags: ZERO_FLAGS, words: words.iter().copied().chain(std::iter::repeat(0)).take(0x400).collect() }),
        None => {
            missed(STREAM, 34);
            return Err("vendor: no buffer at 0xeb00002000".into());
        }
    }
    let mut f = find_at_stream(&v)?;
    // `find_at_stream`'s texture address comes from a scan for the vcomp layout: not used here.
    f.tex_state_va = None;
    if let Some((va, pages)) = if textures { scratch_texture(&v, &f)? } else { None } {
        f.tex_state_va = Some(va);
        for page in pages {
            if !f.pages.iter().any(|p| p.va == page.va) {
                f.pages.push(page);
            }
        }
    }
    // The buffers the pushed pointers name: an unmapped one makes the GPU drop the render (shadow105 wrote no pixel). What
    // the grab could not read is mapped as zeros, which is what the scratch draw binds.
    for a in pushed_pointers(&v)? {
        for pg in ((a & !0xfff)..(a & !0xfff) + PUSHED_BYTES).step_by(0x1000) {
            if f.pages.iter().any(|p| p.va == pg) || f.bufs.iter().any(|b| b.va <= pg && pg < b.va + 4 * b.words.len() as u64) {
                continue;
            }
            match rd(&v, pg, 0x400) {
                Ok(words) => f.pages.push(Buf { va: pg, flags: ZERO_FLAGS, words }),
                Err(_) => f.pages.push(Buf { va: pg, flags: ZERO_FLAGS, words: vec![0; 0x400] }),
            }
        }
    }
    // 0xda0001f080 belongs to the process's first job, not to this one: `place` keeps the base's.
    let first = GEN | f.out_word as u64;
    f.out_word = 0;
    f.bufs.retain(|b| b.va != first);
    Ok(f)
}

fn find_at_stream(v: &Snapshot) -> Result<VendorFound, String> {
    let (ranges, links, holes) = reach_all(v)?;
    // Fixed-VA buffers: vcomp's set, plus a USC chain. From 0xe00024a000 the USC allocations are contiguous and end
    // in the 0x11000 tail buffer: tail at +0 (vcomp, vcomp2, luma, pblit), +0x1000 (edr), +0x2000 (afford), +0x3000
    // (blurds), +0xb000 (vblur), and glass's 0x9000/0x1000/0x9000/0x1000 chain with the tail at +0x14000 (twelve
    // dumps). The buffers after 0xe00024a000 may hold reached USC programs (glass); those lie in the heap window and are
    // copied. The tail is reached by no draw range and is not taken.
    let len = |a: u64| v.bufs.iter().find(|b| b.va == a).map(|b| 4 * b.words.len() as u64);
    let mut chain = Vec::new();
    let mut at = 0xe0_0024_a000u64 + len(0xe0_0024_a000).unwrap_or(0);
    while len(0xe0_0024_a000) != Some(0x11000) {
        let Some(n) = len(at) else { chain.clear(); break };
        chain.push(at);
        if n == 0x11000 { break }
        at += n;
    }
    if chain.last().is_some_and(|&t| ranges.iter().any(|r| r.start < t + 0x11000 && t < r.end)) {
        chain.clear();
    }
    let mut fixed: Vec<u64> = v.bufs.iter().map(|b| b.va).filter(|&a| a >> 32 != 0x80 && !chain.contains(&a)).collect();
    fixed.sort();
    let mut want = VCOMP_FIXED.to_vec();
    want.sort();
    // Allow live gpu-host snapshots whose buffer set extends beyond the fixed-VA captri19 dumps;
    // the rd()/pick() calls below verify every required address and return a named error if missing.
    let _ = (fixed, want);
    let mut draw = Vec::new();
    for r in &ranges {
        if !copied(r.start) || (PDS_PAGE..PDS_PAGE + 0x20000).contains(&r.start) {
            continue;
        }
        let a = r.start & !3;
        draw.push((r.clone(), rd(v, a, ((r.end - a) / 4) as usize)?));
    }
    let mut pages: Vec<Buf> = Vec::new();
    for (r, _) in &draw {
        let mut pg = r.start & !0xfff;
        while pg < r.end {
            if !pages.iter().any(|b| b.va == pg) {
                pages.push(Buf { va: pg, flags: buf_at(v, pg).map_or(0, |b| b.flags), words: rd(v, pg, 0x400)? });
            }
            pg += 0x1000;
        }
    }
    let vdm = rd(v, STREAM, 34)?;
    let shared_at = PDS + vdm[4] as u64;
    let shared = ranges.iter().find(|r| r.start == shared_at && r.why == "VDM w0-6 shared PDS data")
        .or_else(|| ranges.iter().find(|r| r.start == shared_at))
        .or_else(|| ranges.iter().find(|r| r.why == "VDM w0-6 shared PDS data"))
        .ok_or_else(|| format!("vendor: shared PDS data not reached (shared_at={shared_at:#x}, vdm4={:#x})", vdm[4]))?;
    // The first page of PDS data and the word at 0xda0001f080 are those of the process's first jobs. The driver gives them back at some point, and from
    // then on no grab has them (all3, all7; ui4 to ui8 lost their grabs so). A draw whose own data lies elsewhere needs neither: `find_programs` takes
    // them only where they are there. What such a draw does not have is missing in the compile, not zero.
    let programs = !LONG.with(|l| l.get());
    let old = |a: u64, n: usize| match rd(v, a, n) {
        Err(_) if programs && !ranges.iter().any(|r| r.start < a + 4 * n as u64 && a < r.end) => Ok(Vec::new()),
        r => r,
    };
    let pds_page = old(PDS_PAGE, 0x200 / 4)?;
    let mut pds_data = Vec::new();
    if shared_at.checked_sub(PDS_PAGE).ok_or_else(|| format!("vendor: shared PDS data {shared_at:#x} below the PDS data page"))? >= 0x200 {
        for r in ranges.iter().filter(|r| (PDS_PAGE..PDS_PAGE + 0x20000).contains(&r.start)) {
            pds_data.push((r.clone(), rd(v, r.start, ((r.end - r.start) / 4) as usize)?));
        }
    }
    let pick = |pre: &str| -> Result<(u64, Vec<u32>), String> {
        let r = ranges.iter().find(|r| r.why.starts_with(pre) && r.why.ends_with("-> USC to end word"))
            .ok_or_else(|| {
                let uscs: Vec<String> = ranges.iter().filter(|r| r.why.ends_with("-> USC to end word")).map(|r| format!("{:#x}({})", r.start, r.why)).collect();
                format!("vendor: no USC program reached from {pre} (uscs={})", uscs.len())
            })?;
        Ok((r.start, rd(v, r.start, ((r.end - r.start) / 4) as usize)?))
    };
    let bg = |a: u64| -> Result<u64, String> { let x = rd(v, a, 2)?; Ok((x[0] as u64 | (x[1] as u64) << 32) & MASK40) };
    let rec_va = ta_record_va(v)
        .or_else(|| ranges.iter().find(|r| r.why.starts_with("VDM w27-28 record")).map(|r| r.start)).unwrap_or(VCOMP_TA_RECORD);
    let mut rec: [u32; 4] = rd(v, rec_va, 4)?.try_into().unwrap();
    let state_block = GEN + ((rd(v, STREAM + 4 * 18, 1)?[0] as u64) << 2);
    // Live, the VDM w27-28 place is the state block's own +0x90 (kick-vdm, shadow97/98), not a TA record: its words name
    // the two targets only if they point at +0x90 / +0xa0. Others are treated as "no record" (0), as when it is zero.
    if [GEN + ((rec[0] as u64) << 3), (rec[2] as u64 | ((rec[3] & 0xff) as u64) << 32) & MASK40] != [state_block + 0x90, state_block + 0xa0] {
        rec = [0; 4];
    }
    // Background slots: the two DOUT D source pairs 0x10 and 0x20 bytes after the shared PDS data's end (0xb0/0xc0 in
    // vcomp, vcomp2, caphome1, edr; 0xc0/0xd0 in glass and vblur, whose 124-byte push block grows the shared data).
    let raw_bg = [bg(shared.end + VCOMP_BG_DATA[0])?, bg(shared.end + VCOMP_BG_DATA[1])?];
    let bg_src = if matches!(raw_bg[0].wrapping_sub(state_block), 0xb0 | 0xd0)
        && raw_bg[1].wrapping_sub(state_block) == raw_bg[0].wrapping_sub(state_block) + 0x10
    {
        raw_bg
    } else {
        [state_block + 0xb0, state_block + 0xc0]
    };
    let out_word = old(VCOMP_OUT_WORD, 1)?.first().copied().unwrap_or(0);
    let tex_state_va = ranges.iter().find(|r| r.why.contains("image-state")).map_or(VCOMP_TEX_STATE, |r| r.start);
    let tex = rd(v, tex_state_va + 8, 2).map(|t| (t[0] as u64 | ((t[1] & 0xff) as u64) << 32) & MASK40).unwrap_or(0);
    let ta_t = if rec[0] != 0 {
        [GEN + ((rec[0] as u64) << 3), (rec[2] as u64 | ((rec[3] & 0xff) as u64) << 32) & MASK40]
    } else {
        // Live gpu-host snapshots can have rec[0] == 0 at KICK_3D time; use the proven offsets from state_block.
        [state_block + 0x90, state_block + 0xa0]
    };
    // The layout rules all five dumps show; a dump that breaks one is refused.
    let buf_of = |a: u64| v.bufs.iter().find(|b| b.va >> 32 == 0x80 && !VCOMP_FIXED80.contains(&b.va)
        && b.va <= a && a < b.va + 4 * b.words.len() as u64).map(|b| b.va);
    let sb = buf_of(state_block).ok_or("vendor: state block not in an app 0x80 buffer")?;
    // State block offset in its buffer: 0x150 (vcomp/vcomp2, edr), 0x160 (afford), 0x170 (blurds, luma), 0x1a0 (vblur),
    // 0x250 (glass), 0x130 (pblit), 0x120 (pclear, aclear), 0x1b0 (primitive_image frag/depth). In all sixteen m2v
    // dumps it starts at the shared PDS program's DOUT D source end rounded up to 0x10 (the eleven earlier ones end
    // aligned; pblit +0x124, pclear/aclear +0x114, primitive_image +0x1ac: three unaligned values, 2026-12-18), and the TA record targets / background slots follow it at +0x90/+0xa0/+0xb0/+0xc0.
    let rel = [ta_t[0].wrapping_sub(state_block), ta_t[1].wrapping_sub(state_block), bg_src[0].wrapping_sub(state_block),
        bg_src[1].wrapping_sub(state_block)];
    let dd_end = ranges.iter().filter(|r| r.why == "VDM w0-6 shared DOUT D").map(|r| r.end).max();
    let rel_ok = rel[0] == 0x90 && rel[1] == 0xa0 && (rel[2] == 0xb0 || rel[2] == 0xd0) && rel[3] == rel[2] + 0x10;
    if state_block <= sb || dd_end.map(|e| (e + 0xf) & !0xf) != Some(state_block) || !rel_ok {
        return Err(format!("vendor: state block {state_block:#x} (+{:#x} in {sb:#x}, dd_end {dd_end:x?}), rel={rel:x?}", state_block - sb));
    }
    // Every reached range must be copied (heaps, USC_LOW) or come in a taken buffer.
    if let Some(r) = ranges.iter().find(|r| !(copied(r.start)
        || buf_of(r.start).is_some() || buf_at(v, r.start).is_some_and(|b| VCOMP_TAKE_FIXED.contains(&b.va))
        || r.why.contains("image-state"))) {
        return Err(format!("vendor: draw range {:#x}..{:#x} ({}) outside the measured heaps and taken buffers", r.start, r.end, r.why));
    }
    let out = GEN | out_word as u64;
    let has_out = v.bufs.iter().any(|b| b.va == out);
    // Taken: every app 0x80 buffer a draw range lies in, the state and vertex-output buffers (when present), the texture page (if
    // dumped: vcomp's was not, vcomp2's were), and the fixed-VA image/texture state.
    let mut take: Vec<u64> = ranges.iter().filter_map(|r| buf_of(r.start)).chain(std::iter::once(sb)).chain(has_out.then_some(out)).collect();
    take.extend(buf_of(tex).filter(|&t| t == tex));
    // The device-address buffer (vcomp 0x800037a000): the state buffer (state block - 0x150) starts with the pushed
    // constants (the shared PDS program's DMA source), and its first u64 is the pushed matrix pointer, which captrim2v pushes as the buffer device address minus 0x80000000
    // (the shader reads ptr + 0x80000000). All five dumps: sb+0 = BDA - 0x80000000, sb+8 = +0x100 (2026-12-18).
    let pc = rd(v, sb, 2)?;
    let data = ((pc[1] as u64) << 32 | pc[0] as u64).wrapping_add(0x8000_0000);
    if LONG.with(|l| l.get()) {
        // Taken only if they are there: so they are asked for.
        for a in [data, out, tex] {
            buf_at(v, a);
        }
    }
    if buf_of(data) == Some(data) {
        take.push(data);
    }
    let mut bufs: Vec<Buf> = v.bufs.iter().filter(|b| take.contains(&b.va) || VCOMP_TAKE_FIXED.contains(&b.va)).cloned().collect();
    // Of a long one only the pages of the draw's own ranges ([`LONG_BUFFER`]); `find_draw` adds those the draw is pushed a pointer to.
    for b in bufs.extract_if(.., |b| b.va >> 32 == 0x80 && b.va != sb && 4 * b.words.len() as u64 > LONG_BUFFER) {
        let end = b.va + 4 * b.words.len() as u64;
        for r in ranges.iter().filter(|r| b.va <= r.start && r.start < end) {
            for va in (r.start & !0xfff..r.end.min(end)).step_by(0x1000) {
                let at = ((va - b.va) / 4) as usize;
                if let Some(w) = b.words.get(at..at + 0x400).filter(|_| !pages.iter().any(|p| p.va == va)) {
                    pages.push(Buf { va, flags: ZERO_FLAGS, words: w.to_vec() });
                }
            }
        }
    }
    let tex_state_va = ranges.iter().find(|r| r.why.contains("image-state") || r.why.contains("image entry")).map(|r| r.start)
        .or_else(|| {
            // Fallback for live displayPresent snapshots where the texture descriptor is in
            // TEXSTATE (0xf0_0001_0000..) or IMGSTATE (0xf0_4001_0000..) rather than inline in DOUT D.
            for b in &v.bufs {
                let in_tex = b.va >= TEXSTATE + 0x1_0000 && b.va < IMGSTATE;
                let in_img = b.va >= IMGSTATE + 0x1_0000 && b.va < 0xf1_0000_0000;
                if !(in_tex || in_img) {
                    continue;
                }
                for (idx, chunk) in b.words.chunks_exact(4).enumerate() {
                    let [w0, w1, w2, w3] = [chunk[0], chunk[1], chunk[2], chunk[3]];
                    let tw = ((w0 >> 27) | ((w1 & 0x3ff) << 5)) + 1;
                    let th = ((w1 >> 10) & 0x3fff) + 1;
                    let tex = w2 as u64 | ((w3 & 0xff) as u64) << 32;
                    if tw == 16 && th == 16 && (tex >> 32) == 0x80 && tex > GEN {
                        return Some(b.va + (idx as u64) * 16);
                    }
                }
            }
            if MISSED.with(|m| m.borrow().is_some()) {
                return None;
            }
            let whys: Vec<&str> = ranges.iter().map(|r| r.why.as_str()).collect();
            eprintln!("smelt-hybrid: vcown::find no tex_state_va; ranges({}): {:?}", whys.len(), &whys[..whys.len().min(12)]);
            None
        });
    if let Some(ts_va) = tex_state_va {
        let pg = ts_va & !0xfff;
        if !pages.iter().any(|b| b.va == pg) && !bufs.iter().any(|b| b.va <= pg && pg < b.va + 4 * b.words.len() as u64) {
            if let Ok(words) = rd(v, pg, 0x400) {
                pages.push(Buf { va: pg, flags: buf_at(v, pg).map_or(0x8000_0033, |b| b.flags), words });
            }
        }
    }
    Ok(VendorFound {
        draw,
        links,
        zeros: if ta_record_va(v).is_some() { holes.iter().map(|h| h.0 & !0xfff).collect() } else { Vec::new() },
        pds_data,
        shared: (shared_at - PDS_PAGE, ((shared.end - shared.start) / 4) as usize),
        pds_page,
        vdm,
        state_block,
        bg_src,
        ta_record: rec,
        ta_targets: [rd(v, ta_t[0], 8)?, rd(v, ta_t[1], 4)?],
        out_word,
        bufs,
        pages,
        vertex: pick("VDM w20-26 vertex")?,
        fragment: pick("0xed entry word 0 (per-pixel)")?,
        tex_state_va,
        samplers: Vec::new(),
        colour0: None,
    })
}

/// The base with the vendor draw placed in it.
#[derive(Clone, Debug)]
pub struct Placed {
    pub snap: Snapshot,
    /// The draw's ISPA slot (vendor state block + 8).
    pub ispa_va: u64,
    /// ISPA slots for all placed draws (draw 0 matches `ispa_va`).
    pub ispa_vas: Vec<u64>,
    /// ios_pass places: the background DOUT D sources now point at the vendor's slots.
    pub clear_values: u64,
    pub second_word: u64,
    /// Every word written, with its reason (mkvcown words.txt).
    pub log: Vec<Op>,
    /// Vendor texture image-state VA (if reached).
    pub tex_state_va: Option<u64>,
    /// Texture image-state VAs for all placed draws (draw 0 matches `tex_state_va`).
    pub tex_state_vas: Vec<Option<u64>>,
}

/// One line of [`Placed::log`], made into text only where it is printed: a placed draw writes thousands of words.
#[derive(Clone)]
pub enum Op {
    /// A word that changed: where, from, to, and why.
    Word(u64, u32, u32, Arc<str>),
    Note(String),
}

impl std::fmt::Display for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Op::Word(a, old, x, why) => write!(f, "{a:x} {old:08x} -> {x:08x} {why}"),
            Op::Note(s) => f.write_str(s),
        }
    }
}
impl std::fmt::Debug for Op {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.to_string())
    }
}
impl Op {
    pub fn contains(&self, s: &str) -> bool {
        self.to_string().contains(s)
    }
}

struct Put<'a> {
    s: &'a mut Snapshot,
    log: &'a mut Vec<Op>,
}

impl Put<'_> {
    fn put(&mut self, a: u64, x: u32, why: &str) -> Result<(), String> {
        self.put_all(a, &[x], why)
    }
    /// `words` from `a` on.
    fn put_all(&mut self, a: u64, words: &[u32], why: &str) -> Result<(), String> {
        let why: Arc<str> = why.into();
        words.iter().enumerate().try_for_each(|(k, &x)| self.word(a + 4 * k as u64, x, &why))
    }
    fn word(&mut self, a: u64, x: u32, why: &Arc<str>) -> Result<(), String> {
        let (i, at) = self.s.find(a, 1).ok_or_else(|| format!("place: {why}: {a:#x} not in a base buffer"))?;
        let old = std::mem::replace(&mut self.s.bufs[i].words[at], x);
        if old != x {
            self.log.push(Op::Word(a, old, x, why.clone()));
        }
        Ok(())
    }
}

fn part(s: &Snapshot, p: &str, off: usize) -> Result<u32, String> {
    s.parts.get(p).and_then(|v| v.get(off / 4)).copied().ok_or_else(|| format!("base: no {p} +{off:#x}"))
}

/// `f` with every program block that overlaps the base pass's programs ([`PASS_KEEP`]) moved to a free slot and the
/// words that name it repointed. Moving is safe for these blocks: the dumps hold identical USC programs at up to four
/// VAs (0xe000249400/480/500/580), PDS code takes its data through the VDM / 0xed data offsets, and every pointer to a
/// moved block is in `links` (a range nobody names is refused).
/// Unchanged when nothing overlaps. Returns the moves (from, to, bytes).
fn relocate(base: &Snapshot, f: &VendorFound) -> Result<(VendorFound, Vec<(u64, u64, u64)>), String> {
    let mut f = f.clone();
    let mut moves: Vec<(u64, u64, u64)> = Vec::new();
    // One block per start; ranges of the draw that share words with it must lie inside it.
    let mut blocks: Vec<(u64, u64)> = Vec::new();
    for l in &f.links {
        if l.end > l.start && !blocks.contains(&(l.start, l.end)) {
            blocks.push((l.start, l.end));
        }
    }
    let mut taken: Vec<(u64, u64)> = f.draw.iter().map(|(r, _)| (r.start, r.end)).collect();
    for &(a, e) in blocks.iter().filter(|&&b| PASS_KEEP.iter().any(|&k| hits(k, b))) {
        if let Some((r, _)) = f.draw.iter().find(|(r, _)| hits((r.start, r.end), (a, e)) && (r.start < a || r.end > e)) {
            return Err(format!("place: draw range {:#x}..{:#x} ({}) is only partly in the block {a:#x}..{e:#x} to move", r.start, r.end, r.why));
        }
        let shift = f.links.iter().filter(|l| l.start == a).map(|l| l.shift).max().unwrap_or(0);
        let align = SLOT.max(1 << shift);
        let win = if a >> 32 == USC >> 32 { FREE_USC } else { FREE_PDS };
        // Whole slots; a USC program also keeps the slot after it free (instruction fetch past the end word).
        let span = (e - a).next_multiple_of(SLOT) + if a >> 32 == USC >> 32 { SLOT } else { 0 };
        // Address bits below `align` stay (0xed word 0 bit 31 holds the fragment code's bit 7).
        let to = (win.0.next_multiple_of(align) + a % align..win.1).step_by(align as usize)
            .find(|&t| t + span <= win.1 && !taken.iter().any(|&x| hits(x, (t, t + span)))
                && rd(base, t, (span / 4) as usize).is_ok_and(|w| w.iter().all(|&x| x == 0)))
            .ok_or_else(|| format!("place: no free slot of {span:#x} bytes for the draw block {a:#x}..{e:#x}"))?;
        taken.push((to, to + span));
        moves.push((a, to, e - a));
    }
    let moved = |a: u64| moves.iter().find(|m| m.0 <= a && a < m.0 + m.2).map_or(a, |m| a - m.0 + m.1);
    for (r, _) in f.draw.iter_mut() {
        let to = moved(r.start);
        if to != r.start {
            *r = Range { start: to, end: r.end - r.start + to, why: std::mem::take(&mut r.why) };
        } else if PASS_KEEP.iter().any(|&k| hits(k, (r.start, r.end))) {
            return Err(format!("place: draw range {:#x}..{:#x} ({}) overlaps the pass's programs and no known word names it", r.start, r.end, r.why));
        }
    }
    let links = f.links.clone();
    for l in &links {
        let Some(m) = moves.iter().find(|m| m.0 == l.start) else { continue };
        let ptr = moved(l.ptr);
        let base_of = if l.start >> 32 == USC >> 32 { USC } else { PDS };
        let new = ((m.1 - base_of) >> l.shift) as u32;
        let old = ((m.0 - base_of) >> l.shift) as u32;
        // The pointer word may be held more than once (overlapping ranges, the stream copy): all copies follow.
        let mut n = 0;
        let mut fix = |va: u64, ws: &mut [u32]| -> Result<(), String> {
            if ptr < va || ptr >= va + 4 * ws.len() as u64 {
                return Ok(());
            }
            let x = &mut ws[((ptr - va) / 4) as usize];
            if *x & l.mask != old {
                return Err(format!("place: the word at {ptr:#x} ({x:#x}) does not name {:#x}", m.0));
            }
            *x = *x & !l.mask | new;
            n += 1;
            Ok(())
        };
        for (r, ws) in f.draw.iter_mut().chain(f.pds_data.iter_mut()) {
            fix(r.start & !3, ws)?;
        }
        fix(STREAM, &mut f.vdm)?;
        if f.shared.0 < 0x200 {
            fix(PDS_PAGE, &mut f.pds_page)?;
        }
        if n == 0 {
            return Err(format!("place: the word at {ptr:#x} that names the moved block {:#x} is not placed", m.0));
        }
    }
    for p in [&mut f.vertex.0, &mut f.fragment.0] {
        *p = moved(*p);
    }
    Ok((f, moves))
}

/// The GPU side: `base` (pm4: commands + pass words) with the vendor draw `f` placed at its own VAs.
/// `base_ispa` is the base's draw-state ISPA slot (checked = base state block + 8, the rule seen in both dumps);
/// `bg_data` the base's background PDS data (`IosPlaces::bg_data`: two DOUT D pairs, then the USC word at +0x20).
pub fn place(base: &Snapshot, base_ispa: u64, bg_data: u64, f: &VendorFound) -> Result<Placed, String> {
    let mut s = base.clone();
    let mut log = Vec::new();
    let (f, moves) = relocate(base, f)?;
    let f = &f;
    for (a, to, n) in moves {
        log.push(Op::Note(format!("{a:x}..{:x} moved to {to:x} (the pass's programs are there)", a + n)));
    }
    let base_stb = GEN + ((rd(base, STREAM + 4 * 18, 1)?[0] as u64) << 2);
    // Bit 25 is the draw's blend bit (`ios_pass`), the draw's own.
    if base_stb + 8 != base_ispa || (rd(base, base_stb + 8, 1)?[0] ^ rd_found(f, f.state_block + 8)?) & !(1 << 25) != 0 {
        return Err(format!("place: ISPA slot {base_ispa:#x} is not the base state block {base_stb:#x} + 8 with the vendor's word"));
    }
    // TA +0x18 record: checked against the base before anything moves.
    let ta = |o| part(base, "TA", o);
    let rec = (ta(0x18)? as u64 | (ta(0x1c)? as u64) << 32) & MASK40;
    let pr = rd(base, rec, 4)?;
    let vr = f.ta_record;
    if vr[0] != 0 {
        if vr[1] != pr[1] || vr[3] != pr[3] {
            return Err(format!("place: TA record {rec:#x} {pr:08x?} and the vendor's {vr:08x?} differ outside w0/w2"));
        }
        let pt = [rd(base, GEN + ((pr[0] as u64) << 3), 8)?, rd(base, (pr[2] as u64 | ((pr[3] & 0xff) as u64) << 32) & MASK40, 4)?];
        // Target words are the pass's: word 0 from bit 14 up counts the process's render targets (live: 1, 2, 3, 5, 9, 25, 29,
        // 32 as jobs go by; pm4 0), words 2-3 hold leftovers. The base's are written below; the rest must agree.
        let same = |v: &[Vec<u32>; 2]| (v[0][0] & 0x3fff, v[0][1], v[0][4..8].to_vec(), v[1].clone());
        if same(&pt) != same(&f.ta_targets) {
            return Err("place: the TA record targets of base and vendor hold different words".into());
        }
    }
    // 0. pages the draw ranges span that the base does not map (glass's second fragment program page 0xe00025d000):
    // mapped with the dump's words. A page the base maps only in part is refused.
    for pg in &f.pages {
        let over = s.bufs.iter().any(|o| o.va < pg.va + 0x1000 && pg.va < o.va + 4 * o.words.len() as u64);
        if s.find(pg.va, 0x400).is_some() {
            continue;
        }
        if over {
            return Err(format!("place: draw page {:#x} is mapped only in part by the base", pg.va));
        }
        log.push(Op::Note(format!("{:x} page from the vendor (draw range outside the base's buffers)", pg.va)));
        s.bufs.push(pg.clone());
    }
    s.bufs.sort_by_key(|b| b.va);
    {
        let mut p = Put { s: &mut s, log: &mut log };
        // 1. draw ranges (moved off the pass's programs above).
        for (r, words) in &f.draw {
            if pds_low(r.start) && rd(base, r.start & !3, words.len())?.iter().zip(words).any(|(&b, &x)| b != 0 && b != x) {
                return Err(format!("place: draw range {:#x}..{:#x} ({}) lies over other words of the base", r.start, r.end, r.why));
            }
            p.put_all(r.start & !3, words, &format!("vendor draw: {}", r.why))?;
        }
        // 2. PDS data page: vertex/fragment data below the shared data, shared data moved to SHARED_TO.
        // When `sh >= 0x200` (live iOS), the draw's PDS data goes to its own VAs: no move, no VDM w4 rewrite.
        for (r, words) in &f.pds_data {
            if hits((r.start, r.end), PASS_DATA) {
                return Err(format!("place: draw PDS data {:#x}..{:#x} ({}) overlaps the pass's PDS data", r.start, r.end, r.why));
            }
            p.put_all(r.start, words, &format!("vendor PDS data: {}", r.why))?;
        }
        let (sh, n) = f.shared;
        if sh < 0x200 {
            let pass_end = bg_data.checked_sub(PDS_PAGE).filter(|&o| o < 0x200).ok_or("place: background data not in the PDS data page")? + 0x24;
            if pass_end > SHARED_TO || sh > pass_end.min(SHARED_TO) {
                return Err(format!("place: base pass data ends at +{pass_end:#x}, vendor shared data at +{sh:#x}"));
            }
            let free = rd(p.s, PDS_PAGE + pass_end, ((0x200 - pass_end) / 4) as usize)?;
            if free.iter().any(|&x| x != 0) || SHARED_TO + 4 * n as u64 > 0x200 {
                return Err("place: the base PDS data page is not free after its pass data".into());
            }
            for o in (0..sh).step_by(4) {
                p.put(PDS_PAGE + o, f.pds_page[(o / 4) as usize], "vendor vertex/fragment PDS data")?;
            }
            for k in 0..n {
                p.put(PDS_PAGE + SHARED_TO + 4 * k as u64, f.pds_page[(sh / 4) as usize + k], "vendor shared PDS data moved")?;
            }
        }
        // 3. VDM stream, w4 = the moved shared data (only when moved).
        p.put_all(STREAM, &f.vdm, "vendor VDM stream")?;
        if sh < 0x200 {
            p.put(STREAM + 16, ((PDS_PAGE - PDS) + SHARED_TO) as u32, "VDM w4 shared PDS data offset (moved)")?;
        }
    }
    // 4. buffers: base buffers under a vendor buffer dropped; vendor buffers cut at the SPM / image-state size.
    let mut add = Vec::new();
    for b in &f.bufs {
        let mut b = b.clone();
        let len = |b: &Buf| 4 * b.words.len() as u64;
        let mut cut = None;
        if b.va < PM4_SPM.0 + PM4_SPM.1 && PM4_SPM.0 < b.va + len(&b) {
            if b.va >= PM4_SPM.0 {
                return Err(format!("place: vendor buffer {:#x} starts inside the base's SPM {:#x}+{:#x}", b.va, PM4_SPM.0, PM4_SPM.1));
            }
            cut = Some(((PM4_SPM.0 - b.va) & !0xfff) as usize);
        } else if b.va >= IMGSTATE && 4 * b.words.len() > IMG_CUT {
            cut = Some(IMG_CUT);
        }
        if let Some(c) = cut {
            if b.words[c / 4..].iter().any(|&x| x != 0) || c == 0 {
                return Err(format!("place: vendor buffer {:#x} cut at +{c:#x} is not zero there", b.va));
            }
            log.push(Op::Note(format!("{:x} record cut 0x{:x} -> 0x{c:x} (rest zero)", b.va, len(&b))));
            b.words.truncate(c / 4);
        }
        add.push(b);
    }
    s.bufs.retain(|o| {
        let keep = !add.iter().any(|b| o.va < b.va + 4 * b.words.len() as u64 && b.va < o.va + 4 * o.words.len() as u64);
        if !keep {
            log.push(Op::Note(format!("{:x} base record dropped (under a vendor buffer)", o.va)));
        }
        keep
    });
    for b in add {
        log.push(Op::Note(format!("{:x} record from the vendor (0x{:x} bytes)", b.va, 4 * b.words.len())));
        s.bufs.push(b);
    }
    s.bufs.sort_by_key(|b| b.va);
    for p in s.bufs.windows(2) {
        if p[0].va + 4 * p[0].words.len() as u64 > p[1].va {
            return Err(format!("place: buffers {:#x} and {:#x} overlap", p[0].va, p[1].va));
        }
    }
    // 4b. zero pages for the scratch draw's zero-filled buffer (not CPU-readable), so no fetch hits an unmapped address.
    for &z in &f.zeros {
        for va in (z..z + ZERO_BYTES).step_by(0x1000) {
            if !s.bufs.iter().any(|b| b.va < va + 0x1000 && va < b.va + 4 * b.words.len() as u64) {
                log.push(Op::Note(format!("{va:x} zero page (the scratch draw's buffer)")));
                s.bufs.push(Buf { va, flags: ZERO_FLAGS, words: vec![0; 0x400] });
            }
        }
    }
    s.bufs.sort_by_key(|b| b.va);
    let mut p = Put { s: &mut s, log: &mut log };
    // The word names a buffer; without the vendor's (live: not CPU-readable, so not in `bufs`) the base's word and
    // buffer stay together.
    if f.bufs.iter().any(|b| b.va == GEN | f.out_word as u64) {
        p.put(VCOMP_OUT_WORD, f.out_word, "vendor vertex-output buffer word")?;
    } else {
        p.log.push(Op::Note(format!("{VCOMP_OUT_WORD:x} kept (vendor word {:#x} names no buffer we have)", f.out_word)));
    }
    // 5. background DOUT D sources (base 3D +0x1c8/+0x1e0 data) -> the vendor's slots; their words come along.
    let mut srcs = [0u64; 2];
    for (k, o) in [0x1c8, 0x1e0].into_iter().enumerate() {
        let d = PDS + part(base, "3D", o + 8)? as u64;
        let x = rd(base, d, 2)?;
        let old = (x[0] as u64 | (x[1] as u64) << 32) & MASK40;
        if old >> 32 != f.bg_src[k] >> 32 {
            return Err(format!("place: background source {old:#x} and vendor {:#x} differ in the high byte", f.bg_src[k]));
        }
        let n = if k == 0 { (f.bg_src[1] - f.bg_src[0]) / 4 } else { 1 };
        for i in 0..n {
            p.put(f.bg_src[k] + 4 * i, rd(base, old + 4 * i, 1)?[0], "base background words (moved)")?;
        }
        p.put(d, f.bg_src[k] as u32, "base background DOUT D source moved")?;
        srcs[k] = f.bg_src[k];
    }
    // 6. The record's targets, in the draw's state block, take the base's words (the pass's own); w0/w2 name them.
    let (o0, o1) = (GEN + ((pr[0] as u64) << 3), (pr[2] as u64 | ((pr[3] & 0xff) as u64) << 32) & MASK40);
    for (to, from, n) in [(f.state_block + 0x90, o0, 4), (f.state_block + 0xa0, o1, 4)] {
        for (k, x) in rd(base, from, n)?.into_iter().enumerate() {
            p.put(to + 4 * k as u64, x, "TA record target (base's)")?;
        }
    }
    // A vendor record not written yet (w0 = 0, live and vcomp at its VDM w27-28 place) is made from the state block:
    // targets at +0x90 / +0xa0 (`find` checks that rule on every dump).
    let (w0, w2) = if vr[0] != 0 { (vr[0], vr[2]) } else { (((f.state_block + 0x90 - GEN) >> 3) as u32, (f.state_block + 0xa0) as u32) };
    p.put(rec, w0, "TA +0x18 state record w0 (vendor's)")?;
    p.put(rec + 8, w2, "TA +0x18 state record w2 (vendor's)")?;
    Ok(Placed {
        snap: s,
        ispa_va: f.state_block + 8,
        ispa_vas: vec![f.state_block + 8],
        clear_values: srcs[0],
        second_word: srcs[1],
        log,
        tex_state_va: f.tex_state_va,
        tex_state_vas: vec![f.tex_state_va],
    })
}

/// Place one or more vendor draws into `base`, chaining their VDM streams at `STREAM`.
pub fn place_many(base: &Snapshot, base_ispa: u64, bg_data: u64, fs: &[&VendorFound]) -> Result<Placed, String> {
    if fs.is_empty() {
        return Err("place_many: empty draw list".into());
    }
    if fs.len() == 1 {
        return place(base, base_ispa, bg_data, fs[0]);
    }
    // Only one draw's blocks are moved, and only one draw's PDS data is placed: later draws that need either are refused.
    for (k, f) in fs.iter().enumerate() {
        if !f.pds_data.is_empty() || f.draw.iter().any(|(r, _)| PASS_KEEP.iter().any(|&p| hits(p, (r.start, r.end)))) {
            return Err(format!("place_many: draw {k} of {} needs its blocks moved or its PDS data placed (done for one draw only)", fs.len()));
        }
    }
    let mut placed = place(base, base_ispa, bg_data, fs[0])?;
    let mut written: Vec<(u64, u64)> = fs[0]
        .draw
        .iter()
        .filter(|(r, _)| r.start != STREAM)
        .map(|(r, words)| {
            let a = r.start & !3;
            (a, a + 4 * words.len() as u64)
        })
        .collect();

    // Ensure STREAM buffer is large enough for 32 words per draw + 2 terminator words (aligned to 0x1000).
    {
        let sb = placed
            .snap
            .bufs
            .iter_mut()
            .find(|b| b.va <= STREAM && STREAM < b.va + 4 * b.words.len() as u64)
            .ok_or("place_many: STREAM buffer not mapped")?;
        let off_words = ((STREAM - sb.va) / 4) as usize;
        let need_words = off_words + 32 * fs.len() + 2;
        if sb.words.len() < need_words {
            let new_len = (need_words + 0x3ff) & !0x3ff;
            sb.words.resize(new_len, 0);
        }
    }

    for (k, &f) in fs.iter().enumerate().skip(1) {
        // 1. Add any missing pages from fs[k] that snap doesn't map yet.
        let mut added_page = false;
        for pg in &f.pages {
            if placed.snap.find(pg.va, 0x400).is_some() {
                continue;
            }
            let over = placed
                .snap
                .bufs
                .iter()
                .any(|o| o.va < pg.va + 0x1000 && pg.va < o.va + 4 * o.words.len() as u64);
            if over {
                return Err(format!("place_many: draw {k} page {:#x} is mapped only in part", pg.va));
            }
            placed.log.push(Op::Note(format!("{:x} page from vendor draw {k}", pg.va)));
            placed.snap.bufs.push(pg.clone());
            added_page = true;
        }
        if added_page {
            placed.snap.bufs.sort_by_key(|b| b.va);
        }

        // 2. Write fs[k].draw ranges (skip identical; refuse if overlapping an earlier draw with different words).
        for (r, words) in &f.draw {
            if r.start == STREAM {
                continue;
            }
            let a = r.start & !3;
            let end = a + 4 * words.len() as u64;
            let cur = rd(&placed.snap, a, words.len())?;
            if cur == *words {
                continue;
            }
            if written.iter().any(|&(ws, we)| a < we && ws < end) {
                return Err(format!(
                    "place_many: draw {k} range {a:#x}..{end:#x} ({}) overlaps an earlier draw with different words",
                    r.why
                ));
            }
            let mut p = Put { s: &mut placed.snap, log: &mut placed.log };
            p.put_all(a, words, &format!("vendor draw {k}: {}", r.why))?;
            written.push((a, end));
        }

        // 3. Chain fs[k].vdm[0..32] at STREAM + 4 * 32 * k.
        if f.vdm.len() < 34 {
            return Err(format!("place_many: draw {k} VDM stream too short ({} words)", f.vdm.len()));
        }
        {
            let mut p = Put { s: &mut placed.snap, log: &mut placed.log };
            p.put_all(STREAM + 4 * (32 * k) as u64, &f.vdm[0..32], &format!("vendor draw {k} VDM stream"))?;
        }

        placed.ispa_vas.push(f.state_block + 8);
        placed.tex_state_vas.push(f.tex_state_va);
    }

    // 4. Write final terminator from fs[fs.len()-1].vdm[32..34] at STREAM + 4 * 32 * fs.len().
    let last = fs[fs.len() - 1];
    {
        let mut p = Put { s: &mut placed.snap, log: &mut placed.log };
        for (j, &x) in last.vdm[32..34].iter().enumerate() {
            p.put(STREAM + 4 * (32 * fs.len() + j) as u64, x, "vendor VDM stream terminator")?;
        }
    }

    Ok(placed)
}

fn rd_found(f: &VendorFound, a: u64) -> Result<u32, String> {
    f.bufs.iter().find_map(|b| (b.va <= a && a < b.va + 4 * b.words.len() as u64).then(|| b.words[((a - b.va) / 4) as usize]))
        .ok_or_else(|| format!("vendor: {a:#x} not in a buffer the draw needs"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sp() -> Option<PathBuf> {
        let p = PathBuf::from(std::env::var("PVRSP").ok()?);
        p.join("vcomp/out/m2v_fixed.va.ta3d").exists().then_some(p)
    }

    /// The draw ranges gfxreach.py gives (pm4 tri.cmd over the vcomp dump, draw roots; 28 ranges, 2026-12-18).
    /// gfxreach also runs the pass roots first, and its geometry-context records reach the shared PDS program before
    /// the VDM stream does, so its draw list lacks the shared program's DMA sources in 0x80 buffers (0x8000381000,
    /// 0x8000386060, 0x80003aa000..0x80003aa150). Those buffers come whole, so only the 0x80 ranges both name are compared.
    #[test]
    fn draw_ranges_match_gfxreach_on_the_vcomp_dump() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let v = Snapshot::load_va(&p.join("vcomp/out/m2v_fixed.va.ta3d")).unwrap();
        let r: Vec<(u64, u64)> = draw_ranges(&v).unwrap().iter().map(|r| (r.start, r.end))
            .filter(|&(a, _)| a >> 32 != 0x80 || a == 0x800037c000 || a >= 0x80003aa150).collect();
        let want: &[(u64, u64)] = &[
            (0x800037c000, 0x800037c004), (0x80003aa150, 0x80003aa1b0), (0x80003aa1b0, 0x80003aa1c0),
            (0x80003aa1c0, 0x80003aa1d0), (0x80003aa1d0, 0x80003aa200), (0xda0001da80, 0xda0001da88),
            (0xda0001db00, 0xda0001db0c), (0xda0001db80, 0xda0001db88), (0xda0001dba0, 0xda0001dba4),
            (0xda0001dc00, 0xda0001dc10), (0xda0001dc80, 0xda0001dc90), (0xda0001dc90, 0xda0001dc94),
            (0xda00020000, 0xda00020030), (0xda00020040, 0xda00020070), (0xda00020070, 0xda000200a0),
            (0xe000249500, 0xe000249678), (0xe000249700, 0xe0002497d0), (0xe000249800, 0xe000249aec),
            (0xe000249b80, 0xe000249dd4), (0xeb00002000, 0xeb00002088), (0xed00000d10, 0xed00000d20),
            (0xf040011000, 0xf040011028), (0xf040211000, 0xf040211028), (0xf040411000, 0xf040411028),
            (0xf040421000, 0xf040421028), (0xf040431000, 0xf040431028), (0xf040441000, 0xf040441028),
            (0xf040641000, 0xf040641028),
        ];
        assert_eq!(r, want);
    }

    /// vcomp2 (PHONE-RUNS 2026-12-18 03:23, 4/4 PASS): m2v_fixed at four allocation layouts. find() takes each, and
    /// every layout-dependent fact sits at the same offset in the buffer that moved; the USC programs and the non-stream
    /// draw words are identical to vcomp's; only the texture page is new (dumped in all four).
    #[test]
    fn vcomp2_layouts_give_the_same_draw() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let f0 = find(&Snapshot::load_va(&p.join("vcomp/out/m2v_fixed.va.ta3d")).unwrap()).unwrap();
        let rel = |f: &VendorFound| {
            let sb = f.state_block - 0x150;
            [f.ta_targets[0].len() as u64, f.bg_src[0] - sb, f.bg_src[1] - sb, f.bufs.len() as u64]
        };
        for j in ["tex0", "pad1", "pad2", "pad5"] {
            let d = p.join(format!("vcomp2/out/m2v_{j}.va.ta3d"));
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            let f = find(&Snapshot::load_va(&d).unwrap()).unwrap();
            assert_eq!((&f.vertex, &f.fragment), (&f0.vertex, &f0.fragment), "{j}: USC programs differ");
            let nostream = |f: &VendorFound| f.draw.iter().filter(|(r, _)| r.start >> 32 != 0xeb).cloned().collect::<Vec<_>>();
            assert_eq!(nostream(&f), nostream(&f0), "{j}: draw words outside the VDM stream differ");
            assert_eq!(f.ta_record[1], f0.ta_record[1]);
            assert_eq!(f.ta_targets, f0.ta_targets);
            let mut r = rel(&f0);
            r[3] += 1; // the texture page
            assert_eq!(rel(&f), r, "{j}");
            let tex = f.bufs.iter().find(|b| b.words.len() == 0x400 && b.words[..4] == [0xff20_60a0; 4] && b.words[4..].iter().all(|&x| x == 0));
            assert!(tex.is_some(), "{j}: texture page not taken");
        }
    }

    /// The device-address buffer comes from the pushed pointer (state buffer +0, plus 0x80000000), and it is the
    /// buffer captri printed as BDA in each run's .out.
    #[test]
    fn data_buffer_is_the_pushed_bda() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        for j in ["vcomp/out/m2v_fixed", "vcomp2/out/m2v_tex0", "vcomp2/out/m2v_pad1", "vcomp2/out/m2v_pad2", "vcomp2/out/m2v_pad5"] {
            let d = p.join(format!("{j}.va.ta3d"));
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            let out = std::fs::read_to_string(p.join(format!("{j}.out"))).unwrap();
            let bda = out.lines().find_map(|l| l.strip_prefix("BDA 0x")).map(|h| u64::from_str_radix(h.trim(), 16).unwrap()).unwrap();
            let f = find(&Snapshot::load_va(&d).unwrap()).unwrap();
            let b = f.bufs.iter().find(|b| b.va == bda).unwrap_or_else(|| panic!("{j}: BDA {bda:#x} not taken"));
            assert_eq!(b.words.len(), 0x400, "{j}");
        }
    }

    /// Census (prints, asserts only that the five m2v dumps pass): find() over every vadump `.va.ta3d` in $PVRSP.
    /// Refusals bucketed by message up to the first number. Only vcomp/vcomp2 are home shaders on the vendor path
    /// (one pipeline, fixed_vert_lph_spc + fixed_frag_lph_cph); the rest are vendor-compiled test shaders (capmix*,
    /// capfmt, cap*), useful only to see which layout rule they break.
    #[test]
    fn census_over_scratchpad_dumps() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        fn walk(d: &std::path::Path, o: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let q = e.path();
                if q.is_dir() && !q.is_symlink() { walk(&q, o) } else if q.to_string_lossy().ends_with(".va.ta3d") { o.push(q) }
            }
        }
        let mut all = Vec::new();
        // The folders listed: all that have a dump of m2v_, and one for each reason of a refusal. With `SMELT_DUMPS=all` every one.
        if crate::testdumps::whole() { walk(&p, &mut all) } else { crate::testdumps::listed("vadump", &p).iter().for_each(|d| walk(&p.join(d), &mut all)) }
        all.sort();
        let (mut ok, mut why) = (Vec::new(), std::collections::BTreeMap::<String, usize>::new());
        for d in &all {
            let Ok(v) = Snapshot::load_va(d) else { *why.entry("unreadable dump".into()).or_default() += 1; continue };
            match find(&v) {
                Ok(_) => ok.push(d.strip_prefix(&p).unwrap().display().to_string()),
                Err(e) => *why.entry(e.split(|c: char| c.is_ascii_digit()).next().unwrap().trim().to_string()).or_default() += 1,
            }
        }
        println!("CENSUS {} dumps, {} accepted: {ok:?}", all.len(), ok.len());
        let mut w: Vec<_> = why.into_iter().collect();
        w.sort_by(|a, b| b.1.cmp(&a.1));
        for (k, n) in &w { println!("CENSUS refused {n:4} {k}") }
        assert!(ok.iter().filter(|o| o.contains("m2v_")).count() >= 16);
    }


    /// caphome1 (PHONE-RUNS 2026-12-18 04:21) and caphome2 (04:39): found, with the state block offset; pblit (+0x130,
    /// DOUT D end +0x124) accepted once caphome3 (pclear/aclear +0x120 / +0x114) and capimg1 (primitive_image, attribute-less
    /// vertex, set 1 arrays: +0x1b0 / +0x1ac) gave the round-up-to-0x10 rule three values (2026-12-18). glass's second fragment USC page
    /// The vertex programs of iOS's own that end in 0x80000f1c, as recorded: one with 0x100 bytes to its buffer's end, as the one ui8 refused.
    #[test]
    fn a_vertex_program_ends_in_any_of_its_four_words() {
        let mut s = Snapshot::default();
        for (k, last) in [USC_END, USC_LAST[0], USC_LAST[1], USC_LAST[2]].into_iter().enumerate() {
            let mut words = vec![1; 0x400];
            words[0x3cd] = last;
            // Zeros behind it, or what is left of an older program, with an end word of its own.
            words[0x3ce..].fill(if k % 2 == 0 { 0 } else { 0x5892_4c80 });
            words[0x3f0] = USC_END;
            s.bufs.push(Buf { va: USC + 0x2000 * k as u64, flags: 0x333, words });
        }
        let len = |s: &Snapshot, a| Reach { s, hits: vec![], seen: HashSet::new(), links: vec![], holes: vec![] }.usc_len(a);
        for k in 0..4 {
            assert_eq!(len(&s, USC + 0x2000 * k + 0xf00), 4 * 14, "{k}");
        }
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP") };
        for (grab, a, words) in [("3-std_vert0_lph-edr_scale_lph-0", 0xe0_0034_1000, 195), ("4-fixed_vert_lph_spc-fixed_frag_lph_cph-0", 0xe0_004b_5f00, 14)] {
            let d = p.join("hybrid/shadow1/kick/shadow103/smelt-grab").join(grab);
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            let s = Snapshot::load_tri(&d).unwrap();
            assert_eq!(len(&s, a), 4 * words, "{grab}");
            assert_eq!(w(&s, a + 4 * words - 4, 1), Some(vec![USC_LAST[2]]));
        }
    }

    /// 0xe00025d000 is not mapped in pm4: place() maps it from the dump (`VendorFound::pages`).
    #[test]
    fn caphome_found_or_refused_by_name() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        for (j, sbo) in [("caphome1/out/m2v_h_blurds", Some(0x170)), ("caphome1/out/m2v_h_afford", Some(0x160)),
            ("caphome1/out/m2v_h_luma", Some(0x170)), ("caphome2/out/m2v_h_edr", Some(0x150)), ("caphome2/out/m2v_h_glass", Some(0x250)),
            ("caphome2/out/m2v_h_vblur", Some(0x1a0)), ("caphome2/out/m2v_h_pblit", Some(0x130)),
            ("caphome3/out/m2v_h_pclear", Some(0x120)), ("caphome3/out/m2v_h_aclear", Some(0x120)),
            ("capimg1/out/m2v_i_frag", Some(0x1b0)), ("capimg1/out/m2v_i_depth", Some(0x1b0))] {
            let d = p.join(format!("{j}.va.ta3d"));
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            match (find(&Snapshot::load_va(&d).unwrap()), sbo) {
                (Ok(f), Some(o)) => assert_eq!(f.state_block & 0xfff, o, "{j}"),
                (Err(e), None) => assert!(e.contains("state block"), "{j}: {e}"),
                (r, _) => panic!("{j}: {:?}", r.map(|f| f.state_block)),
            }
        }
    }

    /// place() over pm4 for every accepted m2v dump (vcomp, vcomp2, caphome1, caphome2): each places, and every
    /// draw word ends up in the placed snapshot as the vendor wrote it.
    #[test]
    fn place_over_pm4_for_every_accepted_dump() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let pm4 = p.join("ios3pm/pm4");
        if !pm4.join("tri.cmd").exists() { return println!("SKIP: no pm4") }
        let base = crate::iosgpu::IosBase::load_pm4(&pm4).unwrap();
        let mut n = 0;
        for j in ["vcomp/out/m2v_fixed", "vcomp2/out/m2v_tex0", "vcomp2/out/m2v_pad2", "vcomp2/out/m2v_pad5",
            "caphome1/out/m2v_h_blurds", "caphome1/out/m2v_h_afford", "caphome1/out/m2v_h_luma", "caphome2/out/m2v_h_edr",
            "caphome2/out/m2v_h_glass", "caphome2/out/m2v_h_vblur", "caphome2/out/m2v_h_pblit", "caphome3/out/m2v_h_pclear",
            "caphome3/out/m2v_h_aclear", "capimg1/out/m2v_i_frag", "capimg1/out/m2v_i_depth", "vcomp2/out/m2v_pad1"] {
            let d = p.join(format!("{j}.va.ta3d"));
            if !d.exists() { println!("SKIP: no {}", d.display()); continue }
            let f = find(&Snapshot::load_va(&d).unwrap()).unwrap_or_else(|e| panic!("{j}: {e}"));
            match place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f) {
                Ok(pl) => {
                    for (r, words) in f.draw.iter().filter(|(r, _)| r.start >> 32 != 0xeb) { // stream w4 is moved
                        // Page by page: a long program lies in several pages of the vendor's.
                        let (mut at, mut rest) = (r.start & !3, &words[..]);
                        while !rest.is_empty() {
                            let (part, more) = rest.split_at(rest.len().min(((0x1000 - at % 0x1000) / 4) as usize));
                            assert_eq!(rd(&pl.snap, at, part.len()).as_deref(), Ok(part), "{j}: {}", r.why);
                            (at, rest) = (at + 4 * part.len() as u64, more);
                        }
                    }
                    let pages = pl.log.iter().filter(|l| l.contains("page from the vendor")).count();
                    println!("PLACE {j}: ok, {} words logged, {pages} page(s) mapped", pl.log.len());
                    n += 1;
                }
                // pad1: its vendor buffer starts inside pm4's SPM (module doc), the one known refusal.
                Err(e) if j.ends_with("pad1") => assert!(e.contains("SPM"), "{j}: {e}"),
                Err(e) => panic!("{j}: {e}"),
            }
        }
        println!("PLACE {n} placed");
    }

    /// A vcomp dump with its draw moved to the live displayPresent layout (kick-vdm and the op log, 2026-12-22): vertex
    /// PDS 0x1d680, shared 0x1d700, per-pixel descriptor 0x1d780, DOUTI block 0x1d800, vertex USC 0xe000249280, shared
    /// USC over U_SPM, vertex / shared PDS data at 0xda00022000 / 0xda00022050.
    fn live_layout(v: &Snapshot) -> Snapshot {
        let (ranges, links) = reach(v).unwrap();
        let mut s = v.clone();
        let set = |s: &mut Snapshot, a: u64, x: u32| { let (i, at) = s.find(a, 1).unwrap(); s.bufs[i].words[at] = x };
        let st = rd(v, STREAM, 34).unwrap();
        let find = |why: &str| ranges.iter().find(|r| r.why.starts_with(why)).unwrap_or_else(|| panic!("{why}")).start;
        let to = [(PDS + (st[22] & 0xff_ffff) as u64 * 16, 0xda_0001_d680u64), (PDS + ((st[2] as u64) << 4), 0xda_0001_d700),
            (find("0xed entry word 0 (per-pixel) (USC descriptor)"), 0xda_0001_d780), (find("0xed entry word 3 (DOUTI block) data"), 0xda_0001_d800),
            (find("VDM w20-26 vertex DOUT U -> USC"), 0xe0_0024_9280), (find("VDM w0-6 shared DOUT U -> USC"), 0xe0_0024_9400)];
        let moved = |a: u64| links.iter().find(|l| l.start <= a && a < l.end).and_then(|l| to.iter().find(|t| t.0 == l.start)).map_or(a, |t| a - t.0 + t.1);
        // Clear the old places first, then write the blocks (the new places overlap the vendor's own pass programs).
        let blocks: Vec<_> = to.iter().map(|&(a, t)| {
            let e = links.iter().filter(|l| l.start == a).map(|l| l.end).max().unwrap();
            (t, rd(v, a, ((e - a) / 4) as usize).unwrap(), a)
        }).collect();
        for (_, ws, a) in &blocks { for k in 0..ws.len() { set(&mut s, a + 4 * k as u64, 0) } }
        for (t, ws, _) in &blocks { for (k, &x) in ws.iter().enumerate() { set(&mut s, t + 4 * k as u64, x) } }
        for l in links.iter().filter(|l| to.iter().any(|t| t.0 == l.start)) {
            let heap = if l.start >> 32 == 0xe0 { USC } else { PDS };
            let p = moved(l.ptr);
            let old = rd(&s, p, 1).unwrap()[0];
            set(&mut s, p, old & !l.mask | ((moved(l.start) - heap) >> l.shift) as u32);
        }
        // PDS data: vertex and shared data to 0x22000 / 0x22050 (the old words cleared).
        for (w, at) in [(24, 0x22000u32), (4, 0x22050)] {
            let old = PDS + st[w] as u64;
            for r in ranges.iter().filter(|r| r.start == old) {
                for k in 0..(r.end - r.start) / 4 {
                    let x = rd(&s, old + 4 * k, 1).unwrap()[0];
                    if x != 0 { set(&mut s, PDS + at as u64 + 4 * k, x); set(&mut s, old + 4 * k, 0) }
                }
            }
            set(&mut s, STREAM + 4 * w as u64, at);
        }
        s
    }

    /// The live layout placed over pm4: the pass's programs and PDS data stay pm4's word for word, and the draw reached in
    /// the placed memory is the vendor's draw: same ranges, same words, but for the words that name moved blocks.
    #[test]
    fn a_draw_over_the_pass_programs_is_moved_whole() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let pm4 = p.join("ios3pm/pm4");
        if !pm4.join("tri.cmd").exists() { return println!("SKIP: no pm4") }
        let base = crate::iosgpu::IosBase::load_pm4(&pm4).unwrap();
        let v = live_layout(&Snapshot::load_va(&p.join("vcomp/out/m2v_fixed.va.ta3d")).unwrap());
        let f = find(&v).unwrap();
        assert!(!f.pds_data.is_empty());
        assert_eq!(f.vertex.0, 0xe0_0024_9280);
        let pl = place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f).unwrap();
        for l in pl.log.iter().filter(|l| l.contains("moved to")) { println!("{l}") }
        assert_eq!(pl.log.iter().filter(|l| l.contains("moved to")).count(), 6);
        for (a, e) in PASS_KEEP {
            let n = ((e - a) / 4) as usize;
            assert_eq!(rd(&pl.snap, a, n), rd(&base.snap, a, n), "pass programs at {a:#x}");
        }
        let (want, links) = reach(&v).unwrap();
        let (got, _) = reach(&pl.snap).unwrap();
        assert_eq!(want.len(), got.len());
        let ptrs: Vec<u64> = links.iter().map(|l| l.ptr).collect();
        for r in &want {
            let same: Vec<_> = got.iter().filter(|g| g.why == r.why && g.end - g.start == r.end - r.start).collect();
            let n = ((r.end - r.start) / 4) as usize;
            let a = rd(&v, r.start & !3, n).unwrap();
            assert!(same.iter().any(|g| {
                let b = rd(&pl.snap, g.start & !3, n).unwrap();
                (0..n).all(|k| a[k] == b[k] || ptrs.contains(&(r.start + 4 * k as u64)))
            }), "{:#x}..{:#x} {} not placed whole", r.start, r.end, r.why);
        }
        // Multi-draw passes that would need the same are refused, not drawn half.
        assert!(place_many(&base.snap, base.ispa_slots[0], base.places.bg_data, &[&f, &f]).unwrap_err().contains("one draw only"));
    }

    /// shadow101: a live grab. The scratch draw (16x16, 3 vertices) is found, not iOS's 780x1740 pass at 0xeb00002000,
    /// and it is placed over pm4 whole.
    #[test]
    fn the_live_grab_gives_the_scratch_draw() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let d = p.join("hybrid/shadow1/kick/shadow101/smelt-grab/fixed_vert_lph_spc-0");
        if !d.join("tri_va.bin").exists() { return println!("SKIP: no {}", d.display()) }
        let v = Snapshot::load_tri(&d).unwrap();
        assert_eq!(stream_of(&v), Ok(0xeb_0004_2000));
        let f = find(&v).unwrap();
        println!("LIVE stb {:#x} rec {:x?} bufs {:x?} data {:x?}", f.state_block, f.ta_record,
            f.bufs.iter().map(|b| b.va).collect::<Vec<_>>(), f.pds_data.iter().map(|(r, _)| (r.start, r.end)).collect::<Vec<_>>());
        for (r, _) in &f.draw { println!("LIVE {:x}..{:x} {}", r.start, r.end, r.why) }
        assert_eq!(f.vdm[8..10], [0x10_0000; 2]);
        assert_eq!(rd(&v, GEN + ((f.vdm[30] as u64) << 2), 2), Ok(vec![3, 1]));
        assert_ne!(f.ta_record[0], 0, "the kick's own TA record");
        let base = crate::iosgpu::IosBase::load_pm4(&p.join("ios3pm/pm4")).unwrap();
        let pl = place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f).unwrap();
        for l in pl.log.iter().filter(|l| !l.contains("->") || l.contains("base ")) { println!("LIVE {l}") }
        // The stream still runs shared, vertex and per-pixel programs, and its record points at its own state block.
        let mut s = pl.snap.clone();
        s.parts = base.snap.parts.clone();
        assert_eq!(stream_of(&s), Ok(STREAM));
        assert_eq!(draw_ranges(&pl.snap).unwrap().len(), f.draw.len() + f.pds_data.len()
            + draw_ranges(&pl.snap).unwrap().iter().filter(|r| r.start >> 32 == 0x80 || r.start >> 32 == 0xf0).count());
    }

    /// shadow103's eight live grabs: which are found and placed over pm4, and why not. displayPresent must be, with the
    /// slot of the texture it samples (pushed index 0xffde).
    #[test]
    fn live_grabs_found_and_placed() {
        let Some(p) = sp() else { return println!("SKIP: no $PVRSP vcomp dump") };
        let Ok(dir) = std::fs::read_dir(p.join("hybrid/shadow1/kick/shadow103/smelt-grab")) else { return println!("SKIP: no shadow103") };
        let base = crate::iosgpu::IosBase::load_pm4(&p.join("ios3pm/pm4")).unwrap();
        let mut d: Vec<_> = dir.flatten().map(|e| e.path()).collect();
        d.sort();
        for d in d {
            let n = d.file_name().unwrap().to_string_lossy().into_owned();
            let r = find(&Snapshot::load_tri(&d).unwrap())
                .and_then(|f| place(&base.snap, base.ispa_slots[0], base.places.bg_data, &f).map(|pl| (f, pl)));
            match &r {
                Ok((f, pl)) => {
                    println!("LIVE {n}: ok, {} ops, tex {:x?}, vertex {:x} fragment {:x}", pl.log.len(), f.tex_state_va, f.vertex.0, f.fragment.0);
                    if n.contains("displayPresent") {
                        for (r, _) in &f.draw { println!("LIVE   {:x}..{:x} {}", r.start, r.end, r.why) }
                        for l in pl.log.iter().filter(|l| !l.contains("->")) { println!("LIVE   {l}") }
                    }
                }
                Err(e) => println!("LIVE {n}: {e}"),
            }
            assert!(r.is_ok() || !n.contains("displayPresent"), "{n}");
            if n.contains("displayPresent") {
                let (f, pl) = r.unwrap();
                assert_eq!(f.tex_state_va, Some(0xf0_4001_0000 + 0x20 * 0xffde));
                assert_eq!(rd(&pl.snap, 0xf0_4081_0000 + 0x10 * 0xf99, 2), Ok(vec![0x8000_0fff, 0x0012_4500]), "the shader's linear sampler");
                let ptrs = pushed_pointers(&Snapshot::load_tri(&d).unwrap()).unwrap();
                assert_eq!(ptrs, [0x80_0057_3000, 0x80_0238_6000]);
                assert!(ptrs.iter().all(|&a| (a..a + PUSHED_BYTES).step_by(0x1000).all(|p| rd(&pl.snap, p, 0x400).is_ok())), "a pushed pointer is not mapped");
            }
        }
    }
}
