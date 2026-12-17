//! smelt-compute: one compute (CDM) dispatch built from our own tables, for the D-Series (DXT-48-1536).
//!
//! A port of `pvr/tools/pds.py` (`build`, `own`): the PDS programs and their data, the buffer descriptor, the
//! constants, the 5-block control stream, the FW command (`RGXFWIF_CMD_COMPUTE`) and the compute context data,
//! each from named fields. What is measured and what is inferred: `pvr/PDS-NOTES.md`. Section 9 there: run 7
//! (our stream, PDS programs, descriptor, constants and code at our own addresses, block-2 USC = one end group)
//! gave 1024 of 1024 words on the phone; only vendor buffer 8 (context-switch programs) was still needed.
//!
//! The library has no driver code and does not depend on smelt-kmd. Input: code bytes, workgroup count, one
//! buffer, constants ([`Spec::new`]). Output: a [`Job`] (page records in va.bin format, FW command words, context
//! data words). `examples/compute.rs` submits it with smelt-kmd.

use std::collections::BTreeMap;
use std::fmt;

pub const PDS_HEAP: u64 = 0xda_0000_0000;
pub const USC_HEAP: u64 = 0xe0_0000_0000;
pub const PAGE: u64 = 0x1000;
/// Record flags of every page we write (GPU and CPU read/write), as the files that ran.
pub const RECORD_FLAGS: u64 = 0x333;
/// Record flag bit marking the control stream (pds.py `STREAM_FLAG`, rawcompute `--submit-own`).
pub const STREAM_FLAG: u64 = 1 << 32;

/// A refused input. Nothing panics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
fn err<T>(s: impl Into<String>) -> Result<T> {
    Err(Error(s.into()))
}

// ------------------------------------------------------------------------------------------------ PDS programs

/// DOUT destinations (Mesa Volcanic DOUT_EXT; D, W, U fit the captures, V is the write-back form of blocks 3-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dst {
    /// DMA from memory into the common store / registers.
    D = 0,
    /// Write a hardware value (ptemp64) into USC registers.
    W = 1,
    /// Start a USC task.
    U = 2,
    /// Write-back to the data master (inferred).
    V = 3,
}

/// 64-bit DOUT source.
#[derive(Clone, Copy, Debug)]
pub enum Src0 {
    /// Data words `2n`, `2n + 1`.
    Data(u32),
    /// Hardware value ptemp64[n] (field 96 + n; n = 0 is probably the workgroup id, inferred).
    Ptemp64(u32),
}

/// One PDS DOUT word. Layout: opcode 0xf bits 28-31, cc 27, end 26, src1 bits 10-17 (= 2 x data word index,
/// measured), src0 bits 3-9, dst bits 0-2.
pub fn dout(dst: Dst, src0: Src0, src1_word: u32, end: bool, cc: bool) -> u32 {
    let s0 = match src0 {
        Src0::Data(n) => n,
        Src0::Ptemp64(n) => 96 + n,
    };
    0xf000_0000 | (cc as u32) << 27 | (end as u32) << 26 | ((2 * src1_word) & 0xff) << 10 | (s0 & 0x7f) << 3 | dst as u32
}
/// Inferred: conditional jump to instruction `n` (condition unknown; Mesa's idiv layout does not fit).
pub fn jump(n: u32) -> u32 {
    0xdcb4_0000 | (n & 3)
}
/// Inferred: halt (last word of programs that do not end with `dout ... end`).
pub const HALT: u32 = 0xd280_0000;

/// DOUT D source 0: 40-bit memory address and destination offset.
pub fn doutd_src0(sbase: u64, doffset: u32) -> [u32; 2] {
    let v = sbase & 0xff_ffff_ffff | ((doffset as u64) & 0x1fff) << 40;
    [v as u32, (v >> 32) as u32]
}
/// DOUT source 1 word (Mesa `pdsc_isa_pack.h`): `bsize` in 32-bit words, `ao` common-store word offset.
pub fn dout_src1(last: bool, store_dest: u32, cmode: u32, ao: u32, bsize: u32) -> u32 {
    (last as u32) << 31 | (store_dest & 1) << 28 | (cmode & 3) << 26 | (ao & 0x1fff) << 13 | bsize & 0xfff
}
/// DOUT U source 0: USC address (stored >> 2 from the USC heap), sample rate, temps (in units of 4).
pub fn doutu_src0(usc: u64, sample_rate: u32, temps: u32) -> [u32; 2] {
    let exe = usc_exe(usc);
    [exe, (sample_rate & 3) << 1 | ((temps / 4) & 0x3f) << 3]
}
/// USC address -> 32-bit `exe` value.
pub fn usc_exe(usc: u64) -> u32 {
    ((usc - USC_HEAP) >> 2) as u32
}
/// PDS heap offset as K1/K2 hold it (bits 4-31).
pub fn pds_off(va: u64) -> Result<u32> {
    if va & 0xf != 0 || !(PDS_HEAP..PDS_HEAP + (1 << 32)).contains(&va) {
        return err(format!("{va:#x} is not a 16-byte aligned PDS heap address"));
    }
    Ok((va - PDS_HEAP) as u32)
}

// ------------------------------------------------------------------------------------------------ control stream

/// One 8-word CDM control stream block. Words 0-2 follow Mesa `cdm.xml` KERNEL0-2.
#[derive(Clone, Copy, Debug, Default)]
pub struct CdmBlock {
    /// K0 bits 30-31 (0 = kernel / shared data, 3 = the two trailing blocks; 3 is not in Mesa).
    pub kind: u32,
    /// K0 bits 27-29 (1 and 3 in blocks 3 and 4; meaning unknown).
    pub phase: u32,
    pub usc_unified_size: u32,
    pub pds_temp_size: u32,
    /// PDS data size in units of 4 words.
    pub pds_data_size: u32,
    pub usc_target: u32,
    pub pds_data: u64,
    /// K1 low bits (Mesa sd_type in bits 2-3; bit 1 unknown).
    pub data_flags: u32,
    pub pds_code: u64,
    /// Word 3: workgroups - 1 in the kernel block (measured 1, 2, 5).
    pub word3: u32,
    /// Word 6: unknown (UNKNOWN_W6_*).
    pub word6: u32,
    /// Word 7: workgroup size x - 1 in bits 20-29 for the kernel block (inferred from Mesa KERNEL9).
    pub word7: u32,
}

impl CdmBlock {
    pub fn words(&self) -> Result<[u32; 8]> {
        let k0 = (self.kind & 3) << 30 | (self.phase & 7) << 27 | (self.usc_unified_size & 0x7f) << 12
            | (self.pds_temp_size & 0x1f) << 7 | (self.pds_data_size & 0x3f) << 1 | self.usc_target & 1;
        Ok([k0, pds_off(self.pds_data)? | self.data_flags & 0xf, pds_off(self.pds_code)?, self.word3, 0, 0, self.word6, self.word7])
    }
}

/// Unknown stream words, copied from the captures (named so no word is anonymous).
pub const UNKNOWN_W6_SHARED: u32 = 0x0200_0001;
pub const UNKNOWN_W6_KERNEL: u32 = 0x0000_1000;
pub const UNKNOWN_W6_TAIL: u32 = 0x1000_0000;
/// Workgroup size 32 - 1 in bits 20-29 (inferred).
pub const KERNEL_W7: u32 = 31 << 20;
/// K1 low bits: block 0 (shared data), block 2 (shared data that starts a USC task: sd_type 2), blocks 3, 4.
pub const FLAGS_B0: u32 = 0x2;
pub const FLAGS_B2: u32 = 0xa;
pub const FLAGS_B3: u32 = 0x4;
pub const FLAGS_B4: u32 = 0x6;

// ------------------------------------------------------------------------------------------------ layout

/// GPU addresses of everything we write.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub stream: u64,
    pub desc: u64,
    pub consts: u64,
    pub b2words: u64,
    pub sd_code: u64,
    pub sd_data: u64,
    pub k_code: u64,
    pub k_data: u64,
    pub b2_code: u64,
    pub b2_data: u64,
    pub b34_code: u64,
    pub b34_data: u64,
    /// Kernel USC code.
    pub usc: u64,
    /// Block-2 USC program (one end group).
    pub b2usc: u64,
}

pub const OWN_STREAM: u64 = 0x80_0040_0000;
pub const OWN_DMA: u64 = 0x80_0040_1000;
pub const OWN_PDS: u64 = 0xda_0010_0000;
pub const OWN_USC: u64 = 0xe0_0040_0000;

/// pds.py `own_layout`: one page each, past every vendor buffer of the captures (PDS-NOTES section 6).
pub const OWN_LAYOUT: Layout = Layout {
    stream: OWN_STREAM, desc: OWN_DMA, consts: OWN_DMA + 0x100, b2words: OWN_DMA + 0x200,
    sd_code: OWN_PDS, sd_data: OWN_PDS + 0x80, k_code: OWN_PDS + 0x100, k_data: OWN_PDS + 0x180,
    b2_code: OWN_PDS + 0x200, b2_data: OWN_PDS + 0x280, b34_code: OWN_PDS + 0x300, b34_data: OWN_PDS + 0x380,
    usc: OWN_USC, b2usc: OWN_USC + 0x1000,
};

/// Where the vendor put these (7 of 7 captures). Used to check the builder against the captures, and for the
/// vendor tail (blocks 2-4 pointing at the vendor's programs, run 3).
pub const VENDOR_LAYOUT: Layout = Layout {
    stream: 0x80_0037_1000, desc: 0x80_0002_0c00, consts: 0x80_0039_1000, b2words: 0x80_0002_0700,
    sd_code: 0xda_0001_d680, sd_data: 0xda_0001_f000, k_code: 0xda_0001_d700, k_data: 0xda_0001_d780,
    b2_code: 0xda_0001_ef00, b2_data: 0xda_0001_ee80, b34_code: 0xda_0001_9b00, b34_data: 0xda_0001_9a80,
    usc: 0xe0_0024_9280, b2usc: 0xe0_0023_aa80,
};

/// The vendor sub_3_4 shader (va.bin 16) and its length: runs 3-5.
pub const VENDOR_SHADER: u64 = 0xe0_0024_9280;
pub const VENDOR_SHADER_LEN: u32 = 168;
/// The constants the vendor DMA'd (measured, 7 of 7; 7 multipliers and 0x400).
pub const VENDOR_CONSTS: [u32; 8] = [0x1023, 0x1045, 0x1067, 0x1089, 0x10ab, 0x10cd, 0x10ef, 0x400];
/// Block 2 DMAs these 8 words into common-store words 0-7 (measured 6 of 6; meaning unknown).
pub const BLOCK2_WORDS: [u32; 8] = [1, 0, 0, 0, 0, 0, 0, 0x8000];
/// Last group of every USC program (bytes 1c 03 00 80); alone, it is the block-2 program of run 7.
pub const END_GROUP: u32 = 0x8000_031c;

// ------------------------------------------------------------------------------------------------ the job

/// The kernel code.
#[derive(Clone, Copy, Debug)]
pub enum Code<'a> {
    /// Our bytes, written at the layout's USC address. Length = up to the last non-zero word, which must end a
    /// group (bit 31).
    Own(&'a [u8]),
    /// Code already in GPU memory (the vendor's: runs 3-5).
    At { va: u64, len: u32 },
}

/// Blocks 2-4 of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tail {
    /// Our PDS programs and data (runs 4-7).
    Ours,
    /// Point at the vendor programs in va.bin 17, 12 (run 3).
    Vendor,
}

/// The USC program block 2 starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block2 {
    /// One end group at the layout's `b2usc` (run 7).
    End,
    /// The vendor program 0xe00023aa80 in va.bin 11 (runs 4-6).
    Vendor,
}

/// One storage buffer for the descriptor.
#[derive(Clone, Copy, Debug)]
pub struct Buf {
    pub va: u64,
    pub size: u32,
}

/// What to build.
#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    pub code: Code<'a>,
    pub workgroups: u32,
    pub buffers: &'a [Buf],
    pub constants: &'a [u32],
    pub tail: Tail,
    pub block2: Block2,
    pub layout: Layout,
}

impl<'a> Spec<'a> {
    /// Run 7's choices: our own code, tail and block-2 program, our layout.
    pub fn new(code: &'a [u8], workgroups: u32, buffers: &'a [Buf], constants: &'a [u32]) -> Self {
        Spec { code: Code::Own(code), workgroups, buffers, constants, tail: Tail::Ours, block2: Block2::End, layout: OWN_LAYOUT }
    }
}

/// One page record of a va.bin-format file (u64 va, u64 size, u64 flags, data).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub va: u64,
    pub flags: u64,
    pub data: Vec<u8>,
}

/// A built dispatch.
#[derive(Clone, Debug)]
pub struct Job {
    /// Every structure by GPU address (words), as pds.py `build_own` returns them. Code bytes are in `records`.
    pub words: BTreeMap<u64, Vec<u32>>,
    /// Pages in address order; the stream page has [`STREAM_FLAG`].
    pub records: Vec<Record>,
    pub stream: u64,
    pub fw_cmd: [u32; 30],
}

/// Code length in bytes: up to the last non-zero word; it must end a group (bit 31).
pub fn code_len(code: &[u8]) -> Result<u32> {
    if code.is_empty() || code.len() % 4 != 0 || code.len() as u64 > PAGE {
        return err(format!("code: {} bytes, need a multiple of 4, at most 4096", code.len()));
    }
    let w: Vec<u32> = code.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    let n = w.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
    if n < 2 || w[n - 1] >> 31 == 0 {
        return err("code does not end with a group end (bit 31 of the last non-zero word)");
    }
    Ok(4 * n as u32)
}

/// pds.py `build` (blocks 0-1, the descriptor and the shared-data program) plus `build_own` (blocks 2-4,
/// padding, constants), for any [`Spec`].
pub fn build_words(s: &Spec) -> Result<BTreeMap<u64, Vec<u32>>> {
    let l = &s.layout;
    let (shader, len) = match s.code {
        Code::Own(c) => (l.usc, code_len(c)?),
        Code::At { va, len } => (va, len),
    };
    if shader & 0xf != 0 || len % 4 != 0 || len < 8 || !(USC_HEAP..USC_HEAP + (1 << 34)).contains(&shader) {
        return err(format!("shader {shader:#x} length {len}: need 16-byte aligned USC heap address, length a multiple of 4"));
    }
    if s.workgroups == 0 {
        return err("workgroups must be at least 1");
    }
    let [b] = s.buffers else {
        return err(format!("{} buffers: only one buffer (a 3-word descriptor) is measured", s.buffers.len()));
    };
    if s.constants.is_empty() || s.constants.len() > 64 {
        return err(format!("{} constants: need 1..=64 (they must end before the block-2 words at +0x100)", s.constants.len()));
    }
    let mut out = BTreeMap::new();
    // Kernel program: jump? 2 / dout.U end word, end / dout.W ptemp64[0] / dout.U shader, if-cc / halt?
    out.insert(l.k_code, vec![jump(2), dout(Dst::U, Src0::Data(0), 2, true, false), dout(Dst::W, Src0::Ptemp64(0), 3, false, false),
        dout(Dst::U, Src0::Data(2), 6, false, true), HALT]);
    let end_word = usc_exe(shader + len as u64 - 4); // measured: address of the last code word >> 2
    let [st0, st1] = doutu_src0(shader, 2, 4); // sample rate 2, temps 4: copied, meaning from Mesa
    // [0..2] end word (dout.U data[0:1], src1 data[2] = 0); [3] dout.W src1: last, bsize 1; [4..5] the shader.
    out.insert(l.k_data, vec![end_word, 0, 0, dout_src1(true, 0, 0, 0, 1), st0, st1, 0, 0]);
    // Shared-data program: DMA the constants (common store, ao 6), then the descriptor (ao 0, last).
    out.insert(l.sd_code, vec![dout(Dst::D, Src0::Data(0), 2, false, false), dout(Dst::D, Src0::Data(2), 3, true, false)]);
    let [c0, c1] = doutd_src0(l.consts, 0);
    let [d0, d1] = doutd_src0(l.desc, 0);
    out.insert(l.sd_data, vec![c0, c1, dout_src1(false, 1, 0, 6, s.constants.len() as u32), dout_src1(true, 1, 0, 0, 3), d0, d1, 0, 0]);
    out.insert(l.desc, vec![b.va as u32, (b.va >> 32) as u32, b.size]);
    out.insert(l.consts, s.constants.to_vec());
    let b0 = CdmBlock { pds_data_size: 2, pds_data: l.sd_data, data_flags: FLAGS_B0, pds_code: l.sd_code, word6: UNKNOWN_W6_SHARED,
        ..Default::default() };
    let b1 = CdmBlock { usc_unified_size: 1, pds_temp_size: 1, pds_data_size: 2, usc_target: 1, pds_data: l.k_data, pds_code: l.k_code,
        word3: s.workgroups - 1, word6: UNKNOWN_W6_KERNEL, word7: KERNEL_W7, ..Default::default() };
    let tail_l = match s.tail {
        Tail::Ours => l,
        Tail::Vendor => &VENDOR_LAYOUT,
    };
    let b2 = CdmBlock { pds_data_size: 2, pds_data: tail_l.b2_data, data_flags: FLAGS_B2, pds_code: tail_l.b2_code,
        word6: UNKNOWN_W6_SHARED, ..Default::default() };
    let b3 = CdmBlock { kind: 3, phase: 1, pds_data_size: 1, pds_data: tail_l.b34_data, data_flags: FLAGS_B3, pds_code: tail_l.b34_code,
        word6: UNKNOWN_W6_TAIL, ..Default::default() };
    let b4 = CdmBlock { phase: 3, data_flags: FLAGS_B4, ..b3 };
    let mut stream = Vec::with_capacity(40);
    for blk in [b0, b1, b2, b3, b4] {
        stream.extend(blk.words()?);
    }
    out.insert(l.stream, stream);
    if s.tail == Tail::Ours {
        // Block 2: DMA 8 words (common store, ao 0, last), then start the block-2 USC program with 0 temps.
        out.insert(l.b2_code, vec![dout(Dst::D, Src0::Data(0), 2, false, false), dout(Dst::U, Src0::Data(2), 3, true, false)]);
        let b2usc = match s.block2 {
            Block2::End => {
                out.insert(l.b2usc, vec![END_GROUP]);
                l.b2usc
            }
            Block2::Vendor => VENDOR_LAYOUT.b2usc,
        };
        let [w0, w1] = doutd_src0(l.b2words, 0);
        let [u0, u1] = doutu_src0(b2usc, 0, 0);
        out.insert(l.b2_data, vec![w0, w1, dout_src1(true, 1, 0, 0, 8), 0, u0, u1, 0, 0]);
        out.insert(l.b2words, BLOCK2_WORDS.to_vec());
        // Blocks 3, 4: jump? 2 / halt? / dout.V data[0:1] = {1, 0}, end / halt?
        out.insert(l.b34_code, vec![jump(2), HALT, dout(Dst::V, Src0::Data(0), 2, true, false), HALT]);
        out.insert(l.b34_data, vec![1, 0, 0, 0]);
    }
    Ok(out)
}

/// Groups the words (and our code bytes) into zero-filled pages, in address order. Refuses overlaps.
pub fn pages(words: &BTreeMap<u64, Vec<u32>>, code: Option<(u64, &[u8])>, stream: u64) -> Result<Vec<Record>> {
    let mut pg: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut put = |a: u64, bytes: &[u8]| -> Result<()> {
        let base = a & !(PAGE - 1);
        let o = (a - base) as usize;
        let b = pg.entry(base).or_insert_with(|| vec![0; PAGE as usize]);
        if o + bytes.len() > PAGE as usize {
            return err(format!("{a:#x}: {} bytes cross a page", bytes.len()));
        }
        if b[o..o + bytes.len()].iter().any(|&x| x != 0) {
            return err(format!("overlap at {a:#x}"));
        }
        b[o..o + bytes.len()].copy_from_slice(bytes);
        Ok(())
    };
    for (&a, ws) in words {
        let bytes: Vec<u8> = ws.iter().flat_map(|w| w.to_le_bytes()).collect();
        put(a, &bytes)?;
    }
    if let Some((a, c)) = code {
        put(a, c)?;
    }
    if !pg.contains_key(&stream) {
        return err("no stream page");
    }
    Ok(pg.into_iter().map(|(va, data)| Record { va, flags: RECORD_FLAGS | if va == stream { STREAM_FLAG } else { 0 }, data }).collect())
}

/// Builds the whole dispatch.
pub fn build(s: &Spec) -> Result<Job> {
    let words = build_words(s)?;
    let code = match s.code {
        Code::Own(c) => Some((s.layout.usc, c)),
        Code::At { .. } => None,
    };
    let records = pages(&words, code, s.layout.stream)?;
    Ok(Job { words, records, stream: s.layout.stream, fw_cmd: FwCmd::new(s.layout.stream).words() })
}

impl Job {
    /// The records as a va.bin-format file (pds.py `write_records`; rawcompute `--submit-own` reads it).
    pub fn to_va_bin(&self) -> Vec<u8> {
        write_records(&self.records)
    }
    pub fn fw_cmd_bytes(&self) -> Vec<u8> {
        words_to_bytes(&self.fw_cmd)
    }
}

pub fn words_to_bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn write_records(recs: &[Record]) -> Vec<u8> {
    let mut v = Vec::new();
    for r in recs {
        for x in [r.va, r.data.len() as u64, r.flags] {
            v.extend(x.to_le_bytes());
        }
        v.extend(&r.data);
    }
    v
}

/// Reads a va.bin-format file. Refuses a truncated one.
pub fn read_records(b: &[u8]) -> Result<Vec<Record>> {
    let mut r = Vec::new();
    let mut at = 0usize;
    let u = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap_or([0; 8]));
    while at < b.len() {
        if at + 24 > b.len() {
            return err(format!("record header at {at:#x} is truncated"));
        }
        let (va, size, flags) = (u(at), u(at + 8), u(at + 16));
        at += 24;
        let end = usize::try_from(size).ok().and_then(|s| at.checked_add(s)).filter(|&e| e <= b.len());
        let Some(end) = end else { return err(format!("record {} ({va:#x}) is truncated", r.len())) };
        r.push(Record { va, flags, data: b[at..end].to_vec() });
        at = end;
    }
    Ok(r)
}

// ------------------------------------------------------------------------------------------------ FW command

/// rawcompute's two GPU-only 4 KiB buffers the FW command names (zeroed, CPU-visible in rawcompute).
pub const FW_BUF1: u64 = 0x80_0005_6000;
pub const FW_BUF2: u64 = 0x80_0002_3000;

/// `RGXFWIF_CMD_COMPUTE`, 0x78 bytes (identical in all 7 captures; PDS-NOTES section 3, rawcompute `fw_cmd`).
#[derive(Clone, Copy, Debug)]
pub struct FwCmd {
    /// +0x08: unknown.
    pub unknown_08: u32,
    /// +0x0c, +0x10, +0x14: unknown.
    pub unknown_0c: [u32; 3],
    /// +0x18: control stream base (measured).
    pub stream: u64,
    /// +0x20: GPU-only buffer; inferred: context state base.
    pub ctx_state: u64,
    /// +0x28: decodes as a PDS1 register (inferred: CDM_RESUME_PDS1).
    pub resume_pds1: u32,
    /// +0x30: GPU-only buffer, unknown.
    pub buf_30: u64,
    /// +0x54: unknown. PDS-NOTES writes +0x50; rawcompute (which ran) has word 21 = +0x54: this follows rawcompute.
    pub unknown_54: u32,
}
pub const UNKNOWN_FW_08: u32 = 0x000d_8c00;
pub const UNKNOWN_FW_0C: [u32; 3] = [0x20; 3];
pub const FW_RESUME_PDS1: u32 = 0x0140_2083;
pub const UNKNOWN_FW_54: u32 = 1;

impl FwCmd {
    pub fn new(stream: u64) -> Self {
        FwCmd { unknown_08: UNKNOWN_FW_08, unknown_0c: UNKNOWN_FW_0C, stream, ctx_state: FW_BUF1, resume_pds1: FW_RESUME_PDS1,
            buf_30: FW_BUF2, unknown_54: UNKNOWN_FW_54 }
    }
    pub fn words(&self) -> [u32; 30] {
        let mut w = [0u32; 30];
        w[2] = self.unknown_08;
        w[3..6].copy_from_slice(&self.unknown_0c);
        (w[6], w[7]) = (self.stream as u32, (self.stream >> 32) as u32);
        (w[8], w[9]) = (self.ctx_state as u32, (self.ctx_state >> 32) as u32);
        w[10] = self.resume_pds1;
        (w[12], w[13]) = (self.buf_30 as u32, (self.buf_30 >> 32) as u32);
        w[21] = self.unknown_54;
        w
    }
}

// ------------------------------------------------------------------------------------------------ context data

/// `RGXFWIF_CDM_REGISTERS_CSWITCH` (RGXCreateComputeContext data, 0x78 bytes). Every PDS0 register is a pair of
/// PDS heap offsets (code bits 4-31, data bits 36-63) into **vendor buffer 8** (0xda00010000, from va.bin): the
/// context store / resume programs. Values identical in all 7 captures; low data bit 1 in three registers is
/// outside the register mask (copied).
#[derive(Clone, Copy, Debug)]
pub struct ContextData {
    pub context_pds0: (u32, u32),
    pub context_pds1: u32,
    pub terminate_pds: (u32, u32),
    pub terminate_pds1: u32,
    pub resume_pds0: (u32, u32),
    pub context_pds0_b: (u32, u32),
    pub resume_pds0_b: (u32, u32),
}

/// The vendor context data (programs in vendor buffer 8).
pub const VENDOR_CONTEXT: ContextData = ContextData {
    context_pds0: (0x10330, 0x10301), context_pds1: 0x8100_0083, terminate_pds: (0x103b0, 0x103a1), terminate_pds1: 0x8040_0081,
    resume_pds0: (0x103f0, 0x103c0), context_pds0_b: (0x10380, 0x10351), resume_pds0_b: (0x10430, 0x10400),
};
/// The vendor buffer the context data points into (va.bin index 8).
pub const CONTEXT_BUF: u64 = 0xda_0001_0000;
pub const CONTEXT_BUF_SIZE: u64 = 0x9000;
pub const CONTEXT_BUF_INDEX: usize = 8;

impl ContextData {
    pub fn words(&self) -> [u32; 30] {
        let mut w = [0u32; 30];
        let regs = [self.context_pds0, (self.context_pds1, 0), self.terminate_pds, (self.terminate_pds1, 0), self.resume_pds0,
            self.context_pds0_b, self.resume_pds0_b];
        for (i, (lo, hi)) in regs.iter().enumerate() {
            (w[2 * i], w[2 * i + 1]) = (*lo, *hi);
        }
        w
    }
    /// Every PDS address it names lies inside the context buffer (checked before use).
    pub fn inside(&self, base: u64, size: u64) -> bool {
        [self.context_pds0, self.terminate_pds, self.resume_pds0, self.context_pds0_b, self.resume_pds0_b].iter().all(|&(c, d)| {
            [c, d].iter().all(|&o| (base..base + size).contains(&(PDS_HEAP + (o & !0xf) as u64)))
        })
    }
}

// ------------------------------------------------------------------------------------------------ expected words

/// rawcompute's input pattern for the 1024 words of the storage buffer.
pub fn seed(i: u32) -> u32 {
    let mut i = (i.wrapping_add(1)).wrapping_mul(0x9E37_79B1);
    i ^= i >> 15;
    i = i.wrapping_mul(0x85EB_CA77);
    i ^ i >> 13
}

/// Parses an expected-words file (whitespace-separated hex words, exactly `n`).
pub fn parse_words(text: &str, n: usize) -> Result<Vec<u32>> {
    let w: Vec<u32> = text.split_whitespace().map(|t| u32::from_str_radix(t, 16)).collect::<std::result::Result<_, _>>()
        .map_err(|e| Error(format!("expected words: {e}")))?;
    if w.len() != n {
        return err(format!("expected words: need {n}, file has {}", w.len()));
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pds_words_from_fields() {
        // Every code word of the captured programs, made from fields (pvr/PDS-NOTES.md section 1).
        assert_eq!(dout(Dst::D, Src0::Data(0), 2, false, false), 0xf000_1000);
        assert_eq!(dout(Dst::D, Src0::Data(2), 3, true, false), 0xf400_1810);
        assert_eq!(dout(Dst::U, Src0::Data(0), 2, true, false), 0xf400_1002);
        assert_eq!(dout(Dst::W, Src0::Ptemp64(0), 3, false, false), 0xf000_1b01);
        assert_eq!(dout(Dst::U, Src0::Data(2), 6, false, true), 0xf800_3012);
        assert_eq!(dout(Dst::U, Src0::Data(2), 3, true, false), 0xf400_1812);
        assert_eq!(dout(Dst::V, Src0::Data(0), 2, true, false), 0xf400_1003);
        assert_eq!(dout_src1(false, 1, 0, 6, 8), 0x1000_c008);
        assert_eq!(dout_src1(true, 1, 0, 0, 3), 0x9000_0003);
        assert_eq!(doutu_src0(0xe0_0024_9280, 2, 4), [0x0009_24a0, 0xc]);
    }

    #[test]
    fn refuses() {
        let code = [0x1c, 3, 0, 0x80, 0x1c, 3, 0, 0x80];
        let b = [Buf { va: 0x80_0036_f000, size: 0x1000 }];
        assert!(build(&Spec::new(&code, 1, &b, &VENDOR_CONSTS)).is_ok());
        assert!(build(&Spec::new(&code, 0, &b, &VENDOR_CONSTS)).is_err());
        assert!(build(&Spec::new(&code, 1, &[b[0], b[0]], &VENDOR_CONSTS)).is_err());
        assert!(build(&Spec::new(&code, 1, &b, &[0; 65])).is_err());
        assert!(build(&Spec::new(&[0, 0, 0, 0, 1, 0, 0, 0], 1, &b, &VENDOR_CONSTS)).is_err());
        assert!(build(&Spec::new(&[0; 4100], 1, &b, &VENDOR_CONSTS)).is_err());
    }

    #[test]
    fn context_inside_buffer_8() {
        assert!(VENDOR_CONTEXT.inside(CONTEXT_BUF, CONTEXT_BUF_SIZE));
        assert!(!VENDOR_CONTEXT.inside(CONTEXT_BUF, 0x300));
    }
}
