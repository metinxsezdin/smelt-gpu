//! Our compiler's vertex program in place of the vendor's, in iOS's own UI passes (`SMELT_UI_VERT`; shadow mode only, because `uilive` is).
//! The fragment side stays what it is, the vendor's or ours (`uiown`), so the picture against Vulkan's judges our program.
//!
//! - `SMELT_UI_VERT=1` to `7`: on. Anything else: this file does nothing.
//!   `1`: position times the matrix, and a colour moved (the program HM1 ran on the GPU as ours). `2`: also one scaled coordinate alone.
//!   `3`: every form a capture holds whole (`vertex::VertexProgram::doutu_hi`): the matrix alone, two coordinates, coordinates and colour, and
//!   coordinates the fragment reads with perspective. `4`: also what our compiler makes group by group (`vgen::select`): path blit, path rect, sdf filter. `5`: also path cubic,
//!   without the instance number (`passes::path_steps`). `6`: also a colour of which the fragments read the alpha alone, and `displayPresentVertex`, whose two loads by the vertex number are a fetch of two buffers.
//!   `7`: also `plane__vertex` and its kin, and `mask__vertex`: a table by the vertex number, and an instance's integers as floats (`passes::attributes`), both made by the CPU for the draw.
//!   Every multiply and add is rounded by itself where the shader states them so (`vgen::apart_of`), as iOS's shaders do through Vulkan: the same bits.
//! - `SMELT_UI_AIR=dir`: iOS's metallibs, as for `uiown`.
//!
//! The vendor's program for these pipelines is another one (it follows metal2vulkan's buffer addresses with loads and a per-draw program, and writes a point
//! size), so nothing offline can say "equal" of the live ones. Ours are the vendor's compile, word for word, of own shaders that do the same work on
//! constants the DMAs bring.
//!
//! **What changes in a pipeline**: the start in the vertex PDS data, the shared program (one DMA and no USC program), and, because our program writes no
//! point size, the output count in the stream's vertex header and in state item 17. The point size is the last output, so no varying moves. The vertex
//! PDS code, its fetch and the varyings' words stay the vendor's: ours must agree with them, or the pipeline is refused.
//!
//! **Path shapes** have no vertex descriptor: the vendor's program loads from the instance buffer by address. Ours has a fetch of its own (learn9 `v9_in_*`): a corner mask per vertex
//! (`lower::vertex_mask`, a page of ours) and the instance's record per instance. Path cubic's 8 instances share a record: a fetch that steps every 8, and the instance's two parameters from
//! that page (capvin `ft_8`, `pc_two_*`).
//!
//! **Which varyings** the pipeline has is read off the vendor's compile, not off the fragment function (many do not lower): of the sets of varyings
//! the function can leave, one alone may fetch the same words to the same registers and count the same outputs.
//!
//! The matrix and the coordinates' factors lie near the end of the draw's push block ([`LAST`]), behind the described bytes and behind what `uiown` puts there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use reims_vgpu_vulkan::offload::RecPipeline;
use smelt_cmd::draws::vertex_header;
use smelt_cmd::multi::{self, Dma, Src};
use smelt_cmd::pds::{Dst, Op as Pds};
use smelt_shaderc::ir::{Input, Op, Output};
use smelt_shaderc::isel::BlockWord;
use smelt_shaderc::vertex::{self, AttrFetch};
use smelt_shaderc::{lower, passes, vgen};

use crate::manydraws::Programs;
use crate::pushbind::{Kind, Stage, WINDOW};
use crate::uiown::Own;
use crate::uipass::{Draw, Pipe, Pipes, Ui};

macro_rules! say {
    ($($a:tt)*) => { eprintln!("smelt-hybrid: ui: vert: {}", format_args!($($a)*)) };
}

const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;
const END: u32 = 0x8000_031c;
/// PDS code of a shared program with one DMA and no USC program (cap23 `s_push`, `p_h4`, `p_pair` and every capture with one block), and its size word: four
/// words of data.
const ONE_DMA: [u32; 4] = [0xf400_1000, 0, 0, 0];
const ONE_DMA_SIZE: u32 = 0x0001_0002;
/// Word 1 of the vertex block in every program with up to 13 outputs, iOS's and the captures' (16 and 20 outputs have others).
const BLOCK: u32 = 0x0402_7e00;
/// State item 17: outputs in the top byte, bit 16 always, bit 18 a point size (pvr/VERTEX-NOTES 7.3; captures with and without).
const OUTPUTS: u32 = 1 << 16;
const POINT_SIZE: u32 = 1 << 18;
/// A fetch of the vertex PDS code: its stride, its {address, size} and its control lie in the data at word `stride` and at pairs `base` and `control`; a step per vertex or, `inst`, per instance.
fn fetch(stride: u8, base: u8, ctrl: u8, inst: bool) -> u32 {
    Pds::Fetch { stride_word: stride, base, ctrl, inst }.encode()
}
/// The end of a vertex PDS code: the start of the program, whose address lies at pair `at` and its control at `word`.
fn starts(at: u8, word: u8) -> u32 {
    Pds::Dout { dst: Dst::U, src0: at, word, end: true, cc: true }.encode()
}
/// Two fetches and the start, the second one step per instance or per vertex (learn9 `v9_in_c_*`, `v9_in_n`; cap4 `v12_bind2`, cap5 `o14_v4b2`, `o15_v4b2dir`, `o16_v3b2`): the data are the two
/// strides, {address, size}, control, {address, size}, control, start.
fn two_fetches(inst: bool) -> Vec<u32> {
    vec![fetch(4, 3, 5, false), fetch(5, 6, 8, inst), starts(9, 20), 0]
}
/// One fetch by vertices (every capture with one buffer and one attribute).
fn one_fetch() -> Vec<u32> {
    vec![fetch(4, 3, 5, false), starts(6, 5), 0, 0]
}
/// The instance number divided by a data word, three instructions [capvin `ft_2` to `ft_16`: seen in this form alone], and the two fetches of the record that gives.
const DIVIDED: [u32; 3] = [0xc160_8042, 0xd3b0_8242, 0xc061_0042];
const OF_RECORD: [u32; 2] = [0x0131_051c, 0x0131_069e];
/// As [`two_fetches`] with a third: the second by instances, then the divided number, and two fetches of the record it gives (capvin, `pc_two_*`: 40-byte records, ten words).
fn stepped_fetches() -> Vec<u32> {
    let mut v = two_fetches(true)[..2].to_vec();
    v.extend(DIVIDED.into_iter().chain(OF_RECORD));
    v.push(starts(15, 32));
    v
}
/// Bytes of an instance's parameters.
const PARAM_STRIDE: u32 = 8;
/// Vertices a page of masks has.
const MASKS: u64 = 256;
const MASK_STRIDE: u32 = 16;
const WORDS: usize = WINDOW as usize / 4;
/// Where the constants end. Not at the block's end: a DMA source that ends where the draw's state starts is a literal block to `multi::read`, whose rule finds the
/// push block's start by it, and the job would not read back.
const LAST: usize = WORDS - 4;
const STACK: usize = 64 << 20;

/// `SMELT_UI_VERT`, and the libraries.
pub struct Vert {
    level: u32,
    libraries: Own,
}

/// A vertex program of ours in the job, with everything that names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub program: (u64, Vec<u32>),
    pub shared: (u64, Vec<u32>),
    /// High word of the start.
    hi: u32,
    /// The stream's vertex header and state item 17.
    header: u32,
    outputs: u32,
    fetch: Fetch,
    /// Registers of bank V the program uses.
    registers: u32,
    pub data: Data,
    /// The vertex PDS code, where the fetch is our own.
    pub code: Option<(u64, Vec<u32>)>,
    /// Where the vendor's blocks are: nothing of the pipeline's vertex side may name them.
    pub vendors: Vec<u64>,
    /// The vendor's vertex side as it was, for passes with a draw that ours does not fit ([`settle`]).
    theirs: Theirs,
}

/// What of a compiled pipeline is its vertex program's: the block that names it, its data and fetch, the outputs, and the shared program with its loads and all literal blocks as those number them.
/// The programs stay where they were placed.
#[derive(Clone, Debug, PartialEq)]
struct Theirs {
    vertex: [u32; 4],
    vertex_data: Vec<u32>,
    fetch: smelt_cmd::vfetch::Layout,
    outputs: u32,
    shared: [u32; 2],
    dmas: Vec<Dma>,
    usc: Option<[u32; 2]>,
    lits: Vec<Vec<u32>>,
}

impl Placed {
    /// Its blocks' addresses, for `Programs::release`.
    pub(crate) fn places(&self) -> Vec<u64> {
        [self.program.0, self.shared.0].into_iter().chain(self.code.as_ref().map(|c| c.0)).collect()
    }
}

/// How the attributes come.
#[derive(Clone, Debug, PartialEq)]
enum Fetch {
    /// By the vendor's fetch: {first register, words, byte offset in a vertex} of each.
    Vendors(Vec<(u32, u32, u32)>),
    /// Four words of mask per vertex to registers 0 to 3; `words` from byte `offset` of each record of the instance buffer behind them.
    Instances(Instances),
    /// Two buffers by vertices, the first's words from register 0 on, the second's behind them.
    Vertices([Run; 2]),
    /// Four words of the program's own table per vertex to registers 0 to 3; behind them, if there are fields, an instance's integers as floats.
    Table { table: Arc<Vec<[f32; 4]>>, record: Vec<passes::Field> },
}

/// `words` from byte `offset` of each vertex's record in a buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// Metal vertex buffer index.
    slot: u32,
    stride: u32,
    offset: u32,
    words: u32,
}

/// A fetch of our own: PDS code, the top byte of the block's word that names it, and the PDS data but for the buffers and the start's address.
struct OwnFetch {
    code: Vec<u32>,
    length: u32,
    data: Vec<u32>,
}

impl Fetch {
    /// None: the vendor's.
    fn own(&self, hi: u32) -> Option<OwnFetch> {
        match self {
            Fetch::Vendors(_) => None,
            Fetch::Instances(i) => i.own(hi),
            Fetch::Table { record, .. } if record.is_empty() => Some(OwnFetch { code: one_fetch(), length: 0x1000_0000, data: vec![MASK_STRIDE, 0, 0, 0, 0, 0, 1 << 31 | 4, 7, 0, hi] }),
            Fetch::Table { record, .. } => Instances { slot: 0, stride: 4 * record.len() as u32, offset: 0, words: record.len() as u32, stepped: false }.own(hi),
            Fetch::Vertices([a, b]) => Some(OwnFetch { code: two_fetches(false), length: 0x1000_0000, data: vec![a.stride, b.stride, 0, 0, 0, 0, a.words, 7, 0, 0, 0, 0, 1 << 31 | a.words << 13 | b.words, 0xd, 0, hi] }),
        }
    }

    /// Metal vertex buffers it reads.
    fn slots(&self) -> Vec<u32> {
        match self { Fetch::Vendors(_) => vec![], Fetch::Instances(i) => vec![i.slot], Fetch::Vertices(r) => r.iter().map(|r| r.slot).collect(), Fetch::Table { record, .. } => record.first().map(|f| f.binding).into_iter().collect() }
    }
}

impl Run {
    /// Two buffers read by the vertex number, if that is all the program fetches and captures show it: 2 to 4 words of a record of as many, then 2 of 8 bytes.
    fn two(fetch: &[AttrFetch]) -> Option<Result<[Run; 2], String>> {
        let mut v: Vec<Run> = Vec::new();
        let mut reg = 0;
        for a in fetch {
            let i = passes::vertex_attr(a.location)?;
            if a.ao as u32 != reg { return None }
            reg += a.words as u32;
            match v.last_mut() {
                Some(r) if (r.slot, r.stride, r.offset + 4 * r.words) == (i.binding, i.stride, i.offset) => r.words += a.words as u32,
                _ => v.push(Run { slot: i.binding, stride: i.stride, offset: i.offset, words: a.words as u32 }),
            }
        }
        let r: [Run; 2] = v.try_into().ok()?;
        let seen = r.iter().all(|r| r.offset == 0 && r.stride == 4 * r.words) && (2..=4).contains(&r[0].words) && r[1].words == 2 && r[0].slot != r[1].slot;
        Some(if seen { Ok(r) } else { Err(format!("vert-fetch: {r:?}: captures show 2 to 4 words and 2, each a whole record")) })
    }

    fn buffer(&self, d: &Draw, ui: &Ui, last: u64) -> Result<(usize, u64, u64), String> {
        let b = d.buffers.get(&(Stage::Vertex, self.slot)).ok_or_else(|| format!("refused: vert-fetch: vertex buffer {} is not bound", self.slot))?;
        let at = b.offset + self.offset as u64;
        let size = (ui.buffers.get(b.buffer).ok_or("refused: vert-fetch: no such buffer")?.len() as u64).checked_sub(at).filter(|s| *s >= last * self.stride as u64 + 4 * self.words as u64 && *s <= u32::MAX as u64)
            .ok_or_else(|| format!("refused: vert-fetch: vertex {last} of {} bytes from byte {at} on does not lie in vertex buffer {}", self.stride, self.slot))?;
        Ok((b.buffer, at, size))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Instances {
    /// Metal vertex buffer index.
    slot: u32,
    stride: u32,
    offset: u32,
    words: u32,
    /// `passes::STEP` instances share a record, and two parameters per instance come in front of it.
    stepped: bool,
}

impl Instances {
    /// The one record all instance attributes lie in, next to each other as the registers are.
    fn of(fetch: &[AttrFetch]) -> Option<Instances> {
        let (mask, rest) = fetch.split_first()?;
        if (mask.location, mask.ao, mask.words) != (lower::MASK_LOCATION, 0, 4) { return None }
        let params = rest.first().filter(|a| a.location == passes::PARAM_LOCATION);
        if params.is_some_and(|a| (a.ao, a.words) != (4, 2)) { return None }
        let (rest, reg) = if params.is_some() { (&rest[1..], 6) } else { (rest, 4) };
        let of = |a: &AttrFetch| if params.is_some() { passes::step_attr(a.location) } else { passes::instance_attr(a.location) };
        let first = of(rest.first()?)?;
        let mut words = 0;
        for a in rest {
            let i = of(a)?;
            if (i.binding, i.stride) != (first.binding, first.stride) || i.offset != first.offset + 4 * words || a.ao as u32 != reg + words { return None }
            words += a.words as u32;
        }
        (first.offset % 4 == 0 && first.stride % 4 == 0 && first.offset + 4 * words <= first.stride).then_some(Instances { slot: first.binding, stride: first.stride, offset: first.offset, words, stepped: params.is_some() })
    }

    /// Whether captures show such a fetch: records of whole words to 64 bytes, 1 to 8 words of each (capvin: 32 fetches, all as predicted; learn9 `v9_in_*`).
    fn captured(&self) -> Result<(), String> {
        if self.stepped {
            if (self.stride, self.offset, self.words) == (40, 0, 10) { return Ok(()) }
            return Err(format!("vert-instances: {} words from byte {} of a {}-byte record every {} instances: captures show 10 of 40", self.words, self.offset, self.stride, passes::STEP));
        }
        if self.stride % 4 == 0 && (4..=64).contains(&self.stride) && (1..=8).contains(&self.words) { return Ok(()) }
        Err(format!("vert-instances: {} words of each {}-byte record: captures show 1 to 8, of at most 64 bytes", self.words, self.stride))
    }

    /// The vertex PDS data but for the buffers and the start's address.
    fn data(&self, hi: u32) -> Vec<u32> {
        if self.stepped {
            return vec![MASK_STRIDE, PARAM_STRIDE, 0, 0, 0, 0, 4, 7, 0, 0, 0, 0, 4 << 13 | 2, 0xd, passes::STEP, self.stride, 0, 0, 0, 0, 6 << 13 | 8, 0x15, 0x20, 0, 1 << 31 | 14 << 13 | self.words.saturating_sub(8), 0x15, 0, hi];
        }
        vec![MASK_STRIDE, self.stride, 0, 0, 0, 0, 4, 7, 0, 0, 0, 0, 1 << 31 | 4 << 13 | self.words, 0xd, 0, hi]
    }

    /// The vertex PDS code, and the top byte of the block's word that names it: 1 up to 5 words, 2 from 6 to 8, in every capture.
    fn code(&self) -> (Vec<u32>, u32) {
        if self.stepped { (stepped_fetches(), 0x2000_0000) } else { (two_fetches(true), 0x1000_0000) }
    }

    fn own(&self, hi: u32) -> Option<OwnFetch> {
        let (code, length) = self.code();
        Some(OwnFetch { code, length, data: self.data(hi) })
    }

    /// Records that `instances` read.
    fn records(&self, instances: u32) -> u64 {
        if self.stepped { instances.div_ceil(passes::STEP) as u64 } else { instances as u64 }
    }

    fn buffer(&self, d: &Draw, ui: &Ui) -> Result<(usize, u64, u64), String> {
        let b = d.buffers.get(&(Stage::Vertex, self.slot)).ok_or_else(|| format!("refused: vert-instances: vertex buffer {} is not bound", self.slot))?;
        let at = b.offset + self.offset as u64;
        let size = (ui.buffers.get(b.buffer).ok_or("refused: vert-instances: no such buffer")?.len() as u64).checked_sub(at).filter(|s| *s >= self.records(d.instances) * self.stride as u64 - self.offset as u64 && *s <= u32::MAX as u64)
            .ok_or_else(|| format!("refused: vert-instances: {} records of {} bytes from byte {at} on do not lie in vertex buffer {}", self.records(d.instances), self.stride, self.slot))?;
        Ok((b.buffer, at, size))
    }
}

/// The masks of the first vertices.
fn masks() -> Vec<u8> {
    (0..MASKS as u32).flat_map(lower::vertex_mask).flat_map(f32::to_le_bytes).collect()
}

fn instances(p: &Pipe) -> Option<&Instances> {
    match &p.vert.as_ref()?.fetch { Fetch::Instances(i) => Some(i), _ => None }
}

/// Bytes of masks, with which the page begins.
const MASK_BYTES: u64 = MASKS * MASK_STRIDE as u64;
/// Path cubic takes the low 16 bits of the instance number.
const INSTANCES_MOST: u32 = 0x1_0000;

/// The parameters the page has room for: those of the draw with the most instances, in steps of 1024 so that most passes have a page of one size.
fn parameters(ui: &Ui) -> u32 {
    let n = ui.draws.iter().filter(|d| instances(&ui.pipes[d.pipe]).is_some_and(|i| i.stepped)).map(|d| d.instances).max().unwrap_or(0);
    n.min(INSTANCES_MOST).next_multiple_of(1024)
}

/// What the CPU makes for a pass's vertex programs, and where in it each draw finds its own: what comes by vertices, and what comes by instances behind it.
pub struct Page {
    pub bytes: Vec<u8>,
    pub at: Vec<(u64, u64)>,
}

/// The page of masks, and the instances' parameters behind them, if a pipeline of the pass needs it; then the tables, one for each pipeline that has one, and the draws' records.
pub fn page(ui: &Ui) -> Result<Option<Page>, String> {
    let mut bytes = Vec::new();
    if ui.pipes.iter().any(|p| instances(p).is_some()) {
        bytes = masks();
        bytes.extend((0..parameters(ui)).flat_map(passes::path_params).flat_map(f32::to_le_bytes));
    }
    let mut tables = BTreeMap::new();
    let mut at = Vec::with_capacity(ui.draws.len());
    for (k, d) in ui.draws.iter().enumerate() {
        let Some(Fetch::Table { table, record }) = ui.pipes[d.pipe].vert.as_ref().map(|v| &v.fetch) else { at.push((0, MASK_BYTES)); continue };
        let t = *tables.entry(d.pipe).or_insert_with(|| { let t = bytes.len() as u64; bytes.extend(table.iter().flatten().flat_map(|x| x.to_le_bytes())); t });
        let r = bytes.len() as u64;
        bytes.extend(records(record, d, ui).map_err(|e| format!("{e} (draw {k})"))?.iter().flat_map(|x| x.to_le_bytes()));
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        at.push((t, r));
    }
    Ok((!bytes.is_empty()).then_some(Page { bytes, at }))
}

/// The integers of draw `d`'s instances as floats, one behind the other. One of 32 bits must be a float exactly: how the GPU rounds it was not measured.
fn records(record: &[passes::Field], d: &Draw, ui: &Ui) -> Result<Vec<f32>, String> {
    let Some(first) = record.first() else { return Ok(vec![]) };
    if d.instances > INSTANCES_MOST { return Err(format!("refused: vert-instances: {} instances (at most {INSTANCES_MOST})", d.instances)) }
    let b = d.buffers.get(&(Stage::Vertex, first.binding)).ok_or_else(|| format!("refused: vert-instances: vertex buffer {} is not bound", first.binding))?;
    let from = ui.buffers.get(b.buffer).and_then(|x| x.get(b.offset as usize..)).ok_or("refused: vert-instances: no such buffer")?;
    let mut v = Vec::with_capacity(record.len() * d.instances as usize);
    for i in 0..d.instances as usize {
        for f in record {
            let at = i * f.stride as usize + f.offset as usize;
            let w = from.get(at..at + if f.short { 2 } else { 4 }).ok_or_else(|| format!("refused: vert-instances: instance {i} lies past vertex buffer {}", f.binding))?;
            let x = if f.short { i16::from_le_bytes([w[0], w[1]]) as i32 } else { i32::from_le_bytes(w.try_into().unwrap()) };
            if x.unsigned_abs() > 1 << 24 { return Err(format!("refused: vert-domain: {x} is more than a float holds")) }
            v.push(x as f32);
        }
    }
    Ok(v)
}

/// The buffers of draw `d` where the fetch is our own; None: those the pipeline describes. `at`: each buffer's address, `page`: the page's address and the draw's places in it ([`Page`]), `last`: the highest vertex.
pub fn buffers(p: &Pipe, d: &Draw, ui: &Ui, at: &[u64], page: Option<(u64, (u64, u64))>, last: u64) -> Result<Option<Vec<smelt_cmd::vfetch::Buffer>>, String> {
    if let Some(Fetch::Vertices(r)) = p.vert.as_ref().map(|v| &v.fetch) {
        return r.iter().map(|r| { let (b, from, size) = r.buffer(d, ui, last)?; Ok(smelt_cmd::vfetch::Buffer { stride: r.stride, va: at[b] + from, size: size as u32 }) }).collect::<Result<Vec<_>, String>>().map(Some);
    }
    if let Some(Fetch::Table { record, .. }) = p.vert.as_ref().map(|v| &v.fetch) {
        if last >= passes::TABLE as u64 { return Err(format!("refused: vert-table: vertex {last}, a table for {}", passes::TABLE)) }
        let (va, (table, own)) = page.ok_or("refused: vert-table: no table")?;
        let mut v = vec![smelt_cmd::vfetch::Buffer { stride: MASK_STRIDE, va: va + table, size: MASK_STRIDE * passes::TABLE }];
        let stride = 4 * record.len() as u32;
        if stride > 0 { v.push(smelt_cmd::vfetch::Buffer { stride, va: va + own, size: stride * d.instances }) }
        return Ok(Some(v));
    }
    let Some(Fetch::Instances(i)) = p.vert.as_ref().map(|v| &v.fetch) else { return Ok(None) };
    let masks = page.map(|p| p.0);
    if last >= MASKS { return Err(format!("refused: vert-instances: vertex {last}, masks for {MASKS}")) }
    let (b, from, size) = i.buffer(d, ui)?;
    let mask = masks.ok_or("refused: vert-instances: no masks")?;
    let mut v = vec![smelt_cmd::vfetch::Buffer { stride: MASK_STRIDE, va: mask, size: MASK_BYTES as u32 }];
    if i.stepped {
        if d.instances > INSTANCES_MOST { return Err(format!("refused: vert-instances: {} instances (at most {INSTANCES_MOST})", d.instances)) }
        v.push(smelt_cmd::vfetch::Buffer { stride: PARAM_STRIDE, va: mask + MASK_BYTES, size: PARAM_STRIDE * parameters(ui) });
    }
    v.push(smelt_cmd::vfetch::Buffer { stride: i.stride, va: at[b] + from, size: size as u32 });
    Ok(Some(v))
}

/// The constants, one behind the other, to shared registers from `reg` on.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub block: Vec<BlockWord>,
    pub reg: u32,
    /// Uniforms {buffer, byte} that must be 1.0 or more for the program to be the shader (`passes::path_steps`).
    pub least: Vec<(u32, u32)>,
}

impl Data {
    /// The first word in the push block.
    pub fn at(&self) -> usize {
        LAST - self.block.len()
    }
    fn dma(&self) -> Dma {
        Dma { src: Src::Push(4 * self.at() as u32), reg: self.reg, words: self.block.len() as u32 }
    }
    /// The words for draw `d`, out of its buffers.
    fn words(&self, d: &Draw, ui: &Ui) -> Result<Vec<u32>, String> {
        let uniform = |binding: u32, byte: u32| -> Result<u32, String> {
                let b = d.buffers.get(&(Stage::Vertex, binding)).ok_or_else(|| format!("refused: vert-block: vertex buffer {binding} is not bound"))?;
                let from = b.offset as usize + byte as usize;
                let x = ui.buffers.get(b.buffer).and_then(|x| x.get(from..from + 4)).ok_or_else(|| format!("refused: vert-block: vertex buffer {binding} ends before byte {}", from + 4))?;
                Ok(u32::from_le_bytes(x.try_into().unwrap()))
        };
        for &(binding, byte) in &self.least {
            let x = f32::from_bits(uniform(binding, byte)?);
            if !(x >= 1.0 && x.is_finite()) { return Err(format!("refused: vert-domain: byte {byte} of vertex buffer {binding} is {x}, not 1 or more")) }
        }
        self.block.iter().map(|w| match *w {
            BlockWord::Bits(x) => Ok(x),
            BlockWord::F32 { binding, byte } => uniform(binding, byte),
            w => Err(format!("refused: vert-block: {w:?}")),
        }).collect()
    }
}

/// `SMELT_UI_VERT` and `SMELT_UI_AIR`. Called by `uilive::install` alone, which shadow mode alone reaches.
pub fn from_env() -> Option<Vert> {
    match read(std::env::var("SMELT_UI_VERT").ok().as_deref(), std::env::var("SMELT_UI_AIR").ok().as_deref()) {
        Ok(None) => None,
        Ok(Some(v)) => {
            say!("on: level {}", v.level);
            Some(v)
        }
        Err(e) => {
            say!("off: {e}");
            None
        }
    }
}

pub(crate) fn read(level: Option<&str>, air: Option<&str>) -> Result<Option<Vert>, String> {
    let level = match level {
        None | Some("" | "0") => return Ok(None),
        Some(x) => x.parse().ok().filter(|l| (1..=7).contains(l)).ok_or_else(|| format!("SMELT_UI_VERT={x} is not known (1 to 7)"))?,
    };
    Ok(crate::uiown::read(Some("1"), air)?.map(|libraries| Vert { level, libraries }))
}

/// A vertex function's program for one set of varyings, with its attributes' places in a vertex.
struct Candidate {
    words: Vec<u32>,
    /// High word of the start.
    hi: u32,
    outputs: u32,
    /// Components of each varying.
    varyings: Vec<u8>,
    registers: u32,
    data: Data,
    live: Vec<String>,
    fetch: Fetch,
    /// A capture holds the whole program; else it is made group by group.
    captured: bool,
    /// It has the last component alone of a colour: the register its word is fetched to, and the output. The vendor's program must do the same.
    alpha: Option<(u8, u8)>,
}

impl Vert {
    /// The program of `p`'s vertex function for each set of its varyings that compiles; if none does, why the last did not.
    fn compile(&mut self, p: &RecPipeline) -> Result<Vec<Candidate>, String> {
        let f = &p.vertex;
        let none = Vec::new();
        let attributes = p.vertex_layout.as_ref().map_or(&none, |l| &l.1);
        let general = self.level >= 4;
        let b = self.libraries.library(&f.library_hash.ok_or("own-library: made before the hook was on")?)?;
        let formats: Vec<(u32, u32)> = attributes.iter().map(|a| (a.0 as u32, a.1 as u32)).collect();
        let job = || -> Result<Vec<Candidate>, String> {
            // Without the piece of iOS's shader some refusals quote.
            let plain = |e: smelt_shaderc::Error| format!("vert-compile: {}", e.to_string().split('`').next().unwrap_or_default().trim_end_matches([':', ' ']));
            let (all, layout) = vertex::air_func(&b, &f.name, &f.constants, &formats, None).map_err(plain)?;
            // What is drawn is held to triangles and lines (`fill`).
            let all = if self.level >= 6 { vertex::without_point_size(&all) } else { all };
            let mut keys: Vec<String> = Vec::new();
            for i in &all.insts {
                if let Op::Output { output: Output::Varying { key }, .. } = &i.op { if !keys.contains(key) { keys.push(key.clone()) } }
            }
            if keys.len() > 6 {
                return Err(format!("vert-varyings: {} of them", keys.len()));
            }
            let (mut found, mut why) = (Vec::new(), String::from("vert-form: no capture holds a program of this form"));
            for set in 0..1u32 << keys.len() {
                let live: Vec<String> = keys.iter().enumerate().filter(|(i, _)| set >> i & 1 == 1).map(|(_, k)| k.clone()).collect();
                let g = vertex::drop_dead_varyings(&all, &live);
                let used: BTreeSet<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
                let mut l = layout.clone();
                l.attr_words.retain(|a| used.contains(&a.0));
                let vendors = |f: &[AttrFetch]| f.iter().map(|a| attributes.iter().find(|x| x.0 == a.location as u64).map(|x| (a.ao as u32, a.words as u32, x.2 as u32))).collect::<Option<Vec<_>>>().map(Fetch::Vendors);
                match vertex::select_vertex(&g, &l) {
                    Ok(q) if q.doutu_hi.is_some() && q.literals.is_empty() => {
                        let Some(fetch) = vendors(&q.fetch) else { continue };
                        let (words, hi, reg, block) = match vgen::apart_of(&g, &q).map_err(plain)? {
                            Some(x) => x,
                            // A shader that states its multiply-adds as fused. One DMA for blocks that follow one another in the registers, as the compiler places them.
                            None => {
                                let first = q.shared_dmas.first().ok_or("vert-form: no matrix")?.dst;
                                if q.shared_dmas.iter().scan(first, |at, d| { let ok = *at == d.dst; *at += d.words; Some(ok) }).any(|ok| !ok) { return Err("vert-form: its blocks have a gap".into()) }
                                (q.words.clone(), q.doutu_hi.unwrap(), first as u8, q.shared_dmas.iter().flat_map(|d| (0..d.words).map(|i| BlockWord::F32 { binding: d.binding, byte: d.offset + 4 * i })).collect())
                            }
                        };
                        found.push(Candidate { words, hi, outputs: q.outputs as u32, varyings: q.varyings.iter().map(|v| v.comps).collect(), registers: q.input_words, data: Data { block, reg: reg as u32, least: vec![] }, live, fetch, captured: true, alpha: None });
                    }
                    other => {
                        if let Err(e) = other { why = plain(e) }
                        if !general { continue }
                        let passes::Attributes { f: h, least, table, record } = passes::attributes(&g).map_err(plain)?;
                        match vgen::select(&h, &l) {
                            Ok(q) => {
                                q.check().map_err(|e| format!("vert-compile: {e}"))?;
                                let two = match Run::two(&q.fetch) { Some(Err(e)) => { why = e; continue } Some(Ok(r)) => Some(Fetch::Vertices(r)), None => None };
                                let made = match table {
                                    Some(t) if whole_table(&q.fetch, record.len()) => Some(Fetch::Table { table: Arc::new(t), record }),
                                    None if record.is_empty() => None,
                                    _ => { why = "vert-fetch: a table or a record beside other attributes".into(); continue }
                                };
                                let Some(fetch) = made.or(two).or_else(|| vendors(&q.fetch)).or_else(|| Instances::of(&q.fetch).map(Fetch::Instances)) else { why = "vert-fetch: attributes of another kind".into(); continue };
                                if let Fetch::Instances(i) = &fetch { if let Err(e) = i.captured() { why = e; continue } }
                                // The shared program brings at least one word, as in every capture with a DMA; a program without constants does not read it.
                                let mut block = q.block;
                                if block.is_empty() { block.push(BlockWord::Bits(0)) }
                                found.push(Candidate { words: q.words, hi: q.doutu_hi, outputs: q.outputs as u32, varyings: q.varyings.iter().map(|v| v.comps).collect(), registers: q.registers as u32,
                                    data: Data { block, reg: vgen::BLOCK_REG as u32, least }, live, fetch, captured: false, alpha: None });
                            }
                            Err(e) => why = plain(e),
                        }
                    }
                }
            }
            // A colour of which the fragments read the alpha alone: the driver hands on no more.
            if self.level >= 6 {
                for set in 1..1u32 << keys.len() {
                    let live: Vec<String> = keys.iter().enumerate().filter(|(i, _)| set >> i & 1 == 1).map(|(_, k)| k.clone()).collect();
                    let g = vertex::drop_dead_varyings(&all, &live);
                    let used: BTreeSet<u32> = g.insts.iter().filter_map(|i| match &i.op { Op::Input { input: Input::VertexAttr { location }, .. } => Some(*location), _ => None }).collect();
                    let mut l = layout.clone();
                    l.attr_words.retain(|a| used.contains(&a.0));
                    let Some((g, l, colour)) = vertex::alpha_alone(&g, &l) else { continue };
                    let Ok(q) = vgen::select(&g, &l) else { continue };
                    q.check().map_err(|e| format!("vert-compile: {e}"))?;
                    // Its second word, four bytes on.
                    let places = |a: &AttrFetch| attributes.iter().find(|x| x.0 == a.location as u64).map(|x| (a.ao as u32, a.words as u32, x.2 as u32 + if a.location == colour { 4 } else { 0 }));
                    let Some(fetch) = q.fetch.iter().map(places).collect::<Option<Vec<_>>>() else { continue };
                    let Some(reg) = q.fetch.iter().find(|a| a.location == colour).map(|a| a.ao as u8) else { continue };
                    let Some(slot) = q.varyings.iter().find(|v| v.comps == 1).map(|v| v.first_slot) else { continue };
                    if q.varyings.iter().filter(|v| v.comps == 1).count() != 1 { continue }
                    found.push(Candidate { words: q.words, hi: q.doutu_hi, outputs: q.outputs as u32, varyings: q.varyings.iter().map(|v| v.comps).collect(), registers: q.registers as u32,
                        data: Data { block: q.block, reg: vgen::BLOCK_REG as u32, least: vec![] }, live, fetch: Fetch::Vendors(fetch), captured: false, alpha: Some((reg, slot)) });
                }
            }
            if found.is_empty() { Err(why) } else { Ok(found) }
        };
        // As `uiown`: a fault of the compiler must not end the thread that owns the GPU's work.
        std::thread::scope(|s| std::thread::Builder::new().name("smelt-vert".into()).stack_size(STACK).spawn_scoped(s, job).map(|t| t.join()))
            .map_err(|e| format!("vert-compile: no thread: {e}"))?.map_err(|_| "vert-compile: the compiler failed".to_string())?
    }
}

/// Whether a program fetches four words of a table to registers 0 to 3 and `n` floats of a record behind them, and nothing else: with a record that is learn9's `v9_in_c_*` and capvin's fetches.
fn whole_table(fetch: &[AttrFetch], n: usize) -> bool {
    let mut reg = 0;
    for (i, a) in fetch.iter().enumerate() {
        let (location, words) = if i == 0 { (passes::TABLE_LOCATION, 4) } else { (passes::RECORD_LOCATION + i as u32 - 1, (n + 4).saturating_sub(4 * i).min(4) as u16) };
        if (a.location, a.ao, a.words as u16) != (location, reg, words) { return false }
        reg += words;
    }
    reg as usize == 4 + n && n <= 8
}

/// The components of the varyings a pipeline iterates, by how: with perspective, flat, without (state item 18: ten bits each, VERTEX-NOTES 7.3).
fn components(varyings: u32) -> [u32; 3] {
    [varyings & 0x3ff, varyings >> 10 & 0x3f, varyings >> 16 & 0x3ff]
}

/// How many components the pipeline iterates, if its state word was seen with a program of that many: smooth ones by their count, or one flat vec4 alone (`00000400`: capvert `v23`, learn8 `f_pbf_1`
/// to `3`, `f_pbp_3`, and iOS's path blit with its colour). Flat ones of another size, more of them, or beside smooth ones were never captured.
fn iterated(varyings: u32) -> Option<u32> {
    let [persp, flat, plain] = components(varyings);
    match flat {
        0 if varyings == persp | plain << 16 => Some(persp + plain),
        1 if varyings == 1 << 10 => Some(4),
        _ => None,
    }
}

/// Whether the vertex program's fetches bring each of `want` ({register, words, byte offset}) and not a word more.
fn fetches(l: &smelt_cmd::vfetch::Layout, want: &[(u32, u32, u32)]) -> bool {
    let of = |&(reg, words, offset): &(u32, u32, u32)| l.fetches.iter().any(|f| f.offset <= offset && offset + 4 * words <= f.offset + 4 * f.words && f.reg + (offset - f.offset) / 4 == reg);
    l.bindings.len() == 1 && l.fetches.iter().all(|f| !f.instance) && want.iter().all(of) && l.fetches.iter().map(|f| f.words).sum::<u32>() == want.iter().map(|w| w.1).sum::<u32>()
}

/// The block `made` starts at, and the words that name it: the last pair of its vertex PDS data.
fn start(p: &multi::Pipeline) -> Result<[u32; 2], String> {
    p.vertex_data.last_chunk::<2>().copied().ok_or_else(|| "vert-vendor: no start in its vertex data".into())
}

/// The least `SMELT_UI_VERT` that takes the program.
fn level(q: &Candidate, varyings: u32) -> u32 {
    if q.alpha.is_some() { return 6 }
    if !q.captured { return match q.fetch { Fetch::Table { .. } => 7, Fetch::Vertices(_) => 6, Fetch::Instances(Instances { stepped: true, .. }) => 5, _ => 4 } }
    match (&q.varyings[..], components(varyings)[0]) {
        ([4], 0) => 1,
        ([2], 0) => 2,
        _ => 3,
    }
}

/// Puts our vertex program for `p` into `made` in place of the vendor's, if it can (`pipes.vert` is None: nothing). After `uiown::replace`.
pub fn replace(pipes: &mut Pipes, made: &mut Pipe, p: &RecPipeline) {
    let Some(mut vert) = pipes.vert.take() else { return };
    let began = std::time::Instant::now();
    match vert.compile(p).and_then(|c| put(&mut pipes.programs, made, &c, vert.level)) {
        Ok((o, live)) => {
            say!("{}: OUR vertex program, {} words at {:#x}, varyings {:?}, {} constants to register {}, in {} ms", p.vertex.name, o.program.1.len(), o.program.0, live, o.data.block.len(), o.data.reg, began.elapsed().as_millis());
            made.vert = Some(Arc::new(o));
        }
        Err(e) => say!("{}: the vendor's vertex program stays: {e}", p.vertex.name),
    }
    pipes.vert = Some(vert);
}

fn put(programs: &mut Programs, made: &mut Pipe, found: &[Candidate], most: u32) -> Result<(Placed, Vec<String>), String> {
    let pl = &made.compiled.pipeline;
    let v = pl.vertex;
    let theirs = pl.state.outputs >> 24;
    let point = pl.state.outputs & POINT_SIZE != 0;
    if v[1] != BLOCK || pl.state.outputs & 0xff_ffff != OUTPUTS | pl.state.outputs & POINT_SIZE {
        return Err(format!("vert-vendor: vertex block {:08x}, outputs {:08x}", v[1], pl.state.outputs));
    }
    let Some(iterated) = iterated(pl.state.varyings) else { return Err(format!("vert-varyings: {:08x}", pl.state.varyings)) };
    // The one set of varyings the vendor's compile has.
    let fits: Vec<&Candidate> = found.iter().filter(|c| {
        // The vendor's program fetches the same words to the same registers, or, where ours comes with instances, nothing: it loads them.
        let fetch = match &c.fetch { Fetch::Vendors(f) => fetches(&pl.fetch, f) && v[3] >> 22 == c.registers.div_ceil(2), _ => pl.fetch.bindings.is_empty() };
        // Which component it is, the vendor's own program says.
        let same = c.alpha.is_none_or(|(from, slot)| start(pl).ok().and_then(|s| programs.blocks.iter().find(|b| b.0 == USC + ((s[0] as u64) << 2))).is_some_and(|b| vgen::moves_high_half(&b.1, from, slot)));
        c.outputs + point as u32 == theirs && c.outputs - 4 == iterated && fetch && same
    }).collect();
    let [c] = fits[..] else {
        return Err(format!("vert-varyings: {} of {} sets of varyings are the vendor's ({theirs} outputs, {:08x})", fits.len(), found.len(), pl.state.varyings));
    };
    if level(c, pl.state.varyings) > most {
        return Err(format!("vert-level: SMELT_UI_VERT={} takes it", level(c, pl.state.varyings)));
    }
    let header = vertex_header(c.outputs).ok_or_else(|| format!("vert-outputs: no header is known for {}", c.outputs))?;
    let data = c.data.clone();
    let mut slots: BTreeSet<u32> = data.block.iter().filter_map(|w| match w { BlockWord::F32 { binding, .. } => Some(*binding), _ => None }).collect();
    slots.extend(c.fetch.slots());
    for b in slots {
        if made.push.fields.iter().filter(|f| f.stage == Stage::Vertex && matches!(f.kind, Kind::Buffer { slot, .. } if slot == b)).count() != 1 {
            return Err(format!("vert-block: buffer {b} is not in the push block"));
        }
    }
    if data.block.is_empty() || data.block.len() > 32 || data.block.iter().any(|w| !matches!(w, BlockWord::F32 { .. } | BlockWord::Bits(_))) {
        return Err(format!("vert-form: {} constants", data.block.len()));
    }
    let used = (made.push.len as usize).div_ceil(4).max(made.own.as_ref().map_or(0, |o| o.end()));
    if used > data.at() {
        return Err(format!("vert-room: {used} words of the push block are used, ours start at {}", data.at()));
    }
    let hi = c.hi;
    let was = start(pl)?;
    let (usc, code) = (USC + ((was[0] as u64) << 2), PDS + ((pl.shared[0] as u64) << 4));
    let mut vendors = vec![usc, code];
    vendors.extend(pl.shared_usc.map(|u| USC + ((u[0] as u64) << 2)));
    if [usc, code].iter().any(|a| !programs.blocks.iter().any(|b| b.0 == *a)) {
        return Err("vert-vendor: its programs are not placed".into());
    }
    let saved = programs.clone();
    let theirs = PDS + (v[2] & 0xff_ffff) as u64 * 16;
    let own = c.fetch.own(hi);
    if own.is_some() { vendors.push(theirs) }
    let mut all = || -> Result<_, String> {
        Ok((programs.place(usc, c.words.clone())?, programs.place(code, ONE_DMA.to_vec())?, own.as_ref().map(|o| programs.place(theirs, o.code.clone())).transpose()?))
    };
    let (program, shared, fetch_code) = all().inspect_err(|_| *programs = saved)?;
    let theirs = Theirs { vertex: v, vertex_data: pl.vertex_data.clone(), fetch: pl.fetch.clone(), outputs: pl.state.outputs, shared: pl.shared, dmas: pl.shared_dma.clone(), usc: pl.shared_usc, lits: pl.lits.clone() };
    let o = Placed { theirs, program: (program, c.words.clone()), shared: (shared, ONE_DMA.to_vec()), hi, header, outputs: c.outputs << 24 | OUTPUTS, fetch: c.fetch.clone(), registers: c.registers, data,
        code: fetch_code.map(|a| (a, own.as_ref().unwrap().code.clone())), vendors };
    let pl = &mut made.compiled.pipeline;
    if let (Some(f), Some(a)) = (own, fetch_code) {
        pl.vertex_data = f.data;
        pl.fetch = smelt_cmd::vfetch::layout(&f.code, &pl.vertex_data)?;
        pl.vertex[2] = f.length | v[2] & 0xf00_0000 | ((a - PDS) >> 4) as u32;
        pl.vertex[3] = size(c.registers, pl.vertex_data.len());
    }
    let n = pl.vertex_data.len();
    pl.vertex_data[n - 2..].copy_from_slice(&[((program - USC) >> 2) as u32, hi]);
    pl.vertex[0] = o.header;
    pl.state.outputs = o.outputs;
    pl.shared = [((shared - PDS) >> 4) as u32, ONE_DMA_SIZE];
    (pl.shared_dma, pl.shared_usc) = (vec![o.data.dma()], None);
    // The literals of the vendor's shared program go with it.
    let kept: Vec<usize> = (0..pl.lits.len()).filter(|i| pl.frag_dma.iter().any(|d| d.src == Src::Lit(*i))).collect();
    for d in &mut pl.frag_dma {
        if let Src::Lit(i) = &mut d.src { *i = kept.iter().position(|k| k == i).unwrap() }
    }
    pl.lits = kept.iter().map(|&i| pl.lits[i].clone()).collect();
    Ok((o, c.live.clone()))
}

/// Why draw `d` is not for our program `o`: a number out of its range, a buffer it does not have, more instances or vertices than its page. The same questions [`page`], [`buffers`] and [`fill`]
/// ask, before the pass is built. A draw whose indices lie past their buffer fits nobody: it is refused as before.
fn misfit(p: &Pipe, o: &Placed, d: &Draw, ui: &Ui) -> Option<String> {
    let last = crate::uipass::last_vertex(d, &ui.buffers, &crate::uipass::Outside::default()).ok()?;
    let all = || -> Result<(), String> {
        o.data.words(d, ui)?;
        if let Fetch::Table { record, .. } = &o.fetch { records(record, d, ui)?; }
        // Addresses do not matter here.
        buffers(p, d, ui, &vec![0; ui.buffers.len()], Some((0, (0, 0))), last).map(|_| ())
    };
    all().err()
}

/// In a pass with a draw our vertex program does not fit, its pipeline has the vendor's back, for all of the pass: else the whole pass were refused. Which pipelines, and why: what the picture
/// says of them it does not say of our programs. For passes by copies alone; in a turn such a pass stays refused. After `uiown::settle`, whose literal blocks stay as they are.
pub fn settle(ui: &mut Ui) -> Vec<(usize, String)> {
    let mut back: BTreeMap<usize, String> = BTreeMap::new();
    for d in &ui.draws {
        let p = &ui.pipes[d.pipe];
        let Some(o) = &p.vert else { continue };
        if back.contains_key(&d.pipe) { continue }
        if let Some(why) = misfit(p, o, d, ui) { back.insert(d.pipe, why); }
    }
    for &k in back.keys() {
        let p = &mut ui.pipes[k];
        let Some(o) = p.vert.take() else { continue };
        let (t, pl) = (&o.theirs, &mut p.compiled.pipeline);
        (pl.vertex, pl.vertex_data, pl.fetch, pl.state.outputs) = (t.vertex, t.vertex_data.clone(), t.fetch.clone(), t.outputs);
        (pl.shared, pl.shared_dma, pl.shared_usc) = (t.shared, t.dmas.clone(), t.usc);
        // Its literal blocks went with it; they come behind those that are there.
        let mut at: BTreeMap<usize, usize> = BTreeMap::new();
        for d in &mut pl.shared_dma {
            if let Src::Lit(i) = &mut d.src {
                *i = *at.entry(*i).or_insert_with(|| { pl.lits.push(t.lits[*i].clone()); pl.lits.len() - 1 });
            }
        }
    }
    back.into_iter().collect()
}

/// The vertex block's size word: the registers in twos, and the PDS data with the 4 words the hardware puts before them, in fours; the captures leave one more word, zero, for the start's control.
fn size(registers: u32, words: usize) -> u32 {
    registers.div_ceil(2) << 22 | ((words as u32 + 4 + 1).div_ceil(4)) << 1
}

/// The first word of the push block that is ours (its end where the pipeline has no program of ours): `uiown` holds those before it to be zero.
pub fn from(p: &Pipe) -> usize {
    p.vert.as_ref().map_or(WORDS, |v| v.data.at())
}

/// Puts the constants of our program, if the draw's pipeline has one, into its finished push block. After `uiown::fill`.
pub fn fill(p: &Pipe, d: &Draw, ui: &Ui, push: &mut [u32]) -> Result<(), String> {
    let Some(o) = &p.vert else { return Ok(()) };
    // Our programs write no point size, the vendor's do. Another topology must be thought of here before it draws.
    match d.topology {
        multi::Topology::Triangles | multi::Topology::Strip | multi::Topology::Lines => {}
        multi::Topology::Points => return Err("refused: ui-points: the vertex program is ours, and says no size".into()),
    }
    if push.len() != WORDS || 4 * o.data.at() < p.push.len as usize || push[o.data.at()..].iter().any(|&x| x != 0) {
        return Err("refused: vert-room: the push block is not free there".into());
    }
    push[o.data.at()..LAST].copy_from_slice(&o.data.words(d, ui)?);
    Ok(())
}

/// How many of the pass's draws use a vertex program of ours.
pub fn draws(ui: &Ui) -> usize {
    ui.draws.iter().filter(|d| ui.pipes[d.pipe].vert.is_some()).count()
}

/// [`uiown::ours`](crate::uiown::ours) with the vertex programs: which of `made` have a program of ours of either stage. None: both switches are off.
pub fn ours(pipes: &Pipes, made: &[Pipe]) -> Option<BTreeSet<usize>> {
    let own = crate::uiown::ours(pipes, made);
    if pipes.vert.is_none() { return own }
    let mut s = own.unwrap_or_default();
    s.extend(made.iter().enumerate().filter(|(_, p)| p.vert.is_some()).map(|(i, _)| i));
    Some(s)
}

/// [`uiown::idle`](crate::uiown::idle) with the vertex programs.
pub fn idle(pipes: &Pipes, ui: &Ui, equal_clears: u32) -> bool {
    (pipes.own.is_some() || pipes.vert.is_some()) && equal_clears > 0 && draws(ui) == 0 && crate::uiown::draws(ui) == 0
}

/// Part of `uipass::check`: from the job's memory alone (`rd`), each draw of a pipeline of ours starts our vertex program and nothing of the vendor's, whole
/// and as placed, with the fetch it was compiled for and with the draw's own constants; and no other draw starts ours. `back`: the stream as read back.
pub fn check(rd: &dyn Fn(u64, usize) -> Option<Vec<u32>>, back: &multi::Pass, ui: &Ui) -> Result<(), String> {
    let ours: Vec<u64> = ui.pipes.iter().filter_map(|p| p.vert.as_ref()).flat_map(|o| o.places()).collect();
    for (k, (d, u)) in back.draws.iter().zip(&ui.draws).enumerate() {
        let no = |e: &str| Err(format!("draw {k}: our vertex program: {e}"));
        let p = &back.pipes[d.pipe];
        let s = start(p)?;
        let (usc, code) = (USC + ((s[0] as u64) << 2), PDS + ((p.shared[0] as u64) << 4));
        let Some(o) = &ui.pipes[u.pipe].vert else {
            if [usc, code].iter().any(|a| ours.contains(a)) { return no("another pipeline's draw starts it") }
            continue;
        };
        if usc != o.program.0 || s[1] != o.hi { return no("the draw starts another") }
        if d.instances != u.instances { return no("it draws another number of instances") }
        if code != o.shared.0 || p.shared[1] != ONE_DMA_SIZE || p.shared_usc.is_some() || p.shared_dma != [o.data.dma()] { return no("the vendor's shared program is still there") }
        let words = |(a, w): &(u64, Vec<u32>)| rd(*a, w.len()).filter(|x| x == w);
        let (Some(w), Some(c)) = (words(&o.program), words(&o.shared)) else { return no("its programs are not as placed") };
        if w.iter().position(|&x| x == END) != Some(w.len() - 1) { return no("no end word at its end") }
        if c != ONE_DMA { return no("its DMA code is another") }
        if p.vertex[..2] != [o.header, BLOCK] || p.state.outputs != o.outputs { return no("the output count is not its own") }
        // One header per count, and no point size: position and as many components as the pipeline iterates.
        let n = p.state.outputs >> 24;
        if vertex_header(n) != Some(p.vertex[0]) || p.state.outputs != n << 24 | OUTPUTS || iterated(p.state.varyings).is_none_or(|i| n != 4 + i) { return no("its outputs are not the varyings the pipeline iterates") }
        let vertex_code = PDS + (p.vertex[2] & 0xff_ffff) as u64 * 16;
        match (&o.fetch, &o.code) {
            (Fetch::Vendors(f), None) => if !fetches(&p.fetch, f) || p.vertex[3] >> 22 != o.registers.div_ceil(2) { return no("the fetch is not the one it was compiled for") },
            (fetch @ (Fetch::Instances(_) | Fetch::Vertices(_) | Fetch::Table { .. }), Some(c)) => {
                let own = fetch.own(o.hi).unwrap();
                if vertex_code != c.0 || words(c).is_none_or(|w| w != own.code) || p.vertex[2] >> 28 != own.length >> 28 || p.vertex[3] != size(o.registers, p.vertex_data.len()) { return no("its fetch code is not as placed") }
                // The data but for the buffers and the start, which are looked at apart.
                let (mut d, n) = (p.vertex_data.clone(), p.vertex_data.len());
                let mut want = own.data;
                if n != want.len() { return no("its fetch has other data") }
                for (k, _) in p.fetch.written() { d[k] = 0; want[k] = 0; }
                (d[n - 2], want[n - 2]) = (0, 0);
                if d != want { return no("its fetch has other data") }
                // Where the vendor's program would look for buffer `slot`: at the address in the push block.
                let push = back.draws[k].push.as_deref().unwrap_or_default();
                let described = |slot: u32| ui.pipes[u.pipe].push.fields.iter().find(|f| f.stage == Stage::Vertex && matches!(f.kind, Kind::Buffer { slot: s, .. } if s == slot)).map(|f| f.offset as usize / 4)
                    .filter(|f| f + 1 < push.len()).map(|f| (push[f] as u64 | (push[f + 1] as u64) << 32).wrapping_add(1 << 31));
                if let Fetch::Table { table, record } = fetch {
                    let b = &back.draws[k].buffers;
                    let own = match records(record, u, ui) { Ok(r) => r, Err(e) => return no(&e) };
                    if b.len() != 1 + !record.is_empty() as usize { return no("it fetches another number of buffers") }
                    let holds = |b: &smelt_cmd::vfetch::Buffer, stride: u32, want: Vec<u32>| (b.stride, b.size as usize) == (stride, 4 * want.len()) && rd(b.va, want.len()) == Some(want);
                    if !holds(&b[0], MASK_STRIDE, table.iter().flatten().map(|x| x.to_bits()).collect()) { return no("its table is not in memory") }
                    if let Some(b) = b.get(1) {
                        if !holds(b, 4 * record.len() as u32, own.iter().map(|x| x.to_bits()).collect()) { return no("its instances' records are not in memory") }
                        // The vendor's program would find the integers at the address in the push block: they are the ones the records were made of.
                        let Some(a) = described(record[0].binding) else { return no("its instance buffer is not described") };
                        for (i, r) in own.chunks(record.len()).enumerate() {
                            for (f, x) in record.iter().zip(r) {
                                let at = a + i as u64 * f.stride as u64 + f.offset as u64;
                                let Some(w) = rd(at & !3, 1).map(|w| w[0]) else { return no("its instance buffer is not in memory") };
                                if *x != if f.short { (w >> (8 * (at & 3))) as u16 as i16 as f32 } else { w as i32 as f32 } { return no("a record is not what its buffer holds") }
                            }
                        }
                    }
                }
                if let Fetch::Vertices(r) = fetch {
                    let b = &back.draws[k].buffers;
                    if b.len() != 2 { return no("it fetches another number of buffers") }
                    for (r, b) in r.iter().zip(b) {
                        let Some(a) = described(r.slot) else { return no("a vertex buffer is not described") };
                        match r.buffer(u, ui, 0) { Ok((_, _, size)) if (b.stride, b.va, b.size as u64) == (r.stride, a + r.offset as u64, size) => {} Ok(_) => return no("it fetches another vertex buffer"), Err(e) => return no(&e) }
                    }
                }
                if let Fetch::Instances(i) = fetch {
                // The masks, and the instance's record where the vendor's program would look for it: at the address in the push block.
                let (m, own, b) = match (&back.draws[k].buffers[..], i.stepped) { (&[m, b], false) => (m, None, b), (&[m, p, b], true) => (m, Some(p), b), _ => return no("it fetches another number of buffers") };
                if let Some(p) = own {
                    let want: Vec<u32> = (0..u.instances).flat_map(passes::path_params).map(f32::to_bits).collect();
                    if p.stride != PARAM_STRIDE || (p.size as usize) < 4 * want.len() || rd(p.va, want.len()).as_ref() != Some(&want) { return no("its instances' parameters are not in memory") }
                }
                let mask: Vec<u32> = (0..MASKS as u32).flat_map(lower::vertex_mask).map(f32::to_bits).collect();
                if (m.stride, m.size as usize) != (MASK_STRIDE, 4 * mask.len()) || rd(m.va, mask.len()).as_ref() != Some(&mask) { return no("its masks are not in memory") }
                let Some(a) = described(i.slot).map(|a| a + i.offset as u64) else { return no("its instance buffer is not described") };
                match i.buffer(u, ui) { Ok((_, _, size)) if (b.stride, b.va, b.size as u64) == (i.stride, a, size) => {} Ok(_) => return no("it fetches another instance buffer"), Err(e) => return no(&e) }
                }
            }
            _ => return no("its fetch is of two kinds"),
        }
        if [usc, code].iter().chain(o.code.is_some().then_some(&vertex_code)).any(|a| o.vendors.contains(a)) { return no("a part of the vendor's is still named") }
        // The constants, out of the push block as the DMA will read it.
        let push = d.push.as_deref().unwrap_or_default();
        let at = o.data.at();
        let before = (ui.pipes[u.pipe].push.len as usize).div_ceil(4).max(ui.pipes[u.pipe].own.as_ref().map_or(0, |o| o.end()));
        if push.len() != WORDS || before > at || push[before..at].iter().chain(&push[LAST..]).any(|&x| x != 0) { return no("its constants lie outside the push block's free part") }
        match o.data.words(u, ui) {
            Ok(w) if w == push[at..LAST] => {}
            Ok(_) => return no("its constants are not the draw's"),
            Err(e) => return no(&e),
        }
        // The same by the vendor's road: the addresses the push block's described fields hold, out of memory.
        for (w, x) in o.data.block.iter().zip(&push[at..]) {
            let (slot, byte) = match *w { BlockWord::F32 { binding, byte } => (binding, byte), BlockWord::Bits(b) if b == *x => continue, _ => return no("a constant is another") };
            let field = ui.pipes[u.pipe].push.fields.iter().find(|f| f.stage == Stage::Vertex && matches!(f.kind, Kind::Buffer { slot: s, .. } if s == slot));
            let Some(f) = field.map(|f| f.offset as usize / 4) else { return no("a constant's buffer is not described") };
            let a = (push[f] as u64 | (push[f + 1] as u64) << 32).wrapping_add(1 << 31) + byte as u64;
            if rd(a, 1) != Some(vec![*x]) { return no("a constant is not what its buffer holds") }
        }
    }
    Ok(())
}

/// The log's line for a submit: how many draws were ours, and how many ours in both stages. (`uilive` says how many pixels the pass changes.)
pub fn report(pipes: &Pipes, n: u32, ui: &Ui) {
    if pipes.vert.is_none() { return }
    let both = ui.draws.iter().filter(|d| ui.pipes[d.pipe].vert.is_some() && ui.pipes[d.pipe].own.is_some()).count();
    say!("submit {n}: {} of {} draws with OUR vertex program, {both} with both programs ours", draws(ui), ui.draws.len());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::uiown::tests::{again_with, dumped, library, Pass};
    use crate::uipass::tests::{rd, region};
    use crate::uipass::{build, check as pass_check, Reload};
    use smelt_cmd::multi::Part;
    use smelt_cmd::snap::Snapshot;
    use std::collections::BTreeMap;

    const STREAM: u64 = 0xeb_0000_2000;

    pub(crate) fn vert(level: &str) -> Option<Vert> {
        let d = std::env::var("PVRSP").ok()? + "/hybrid/own/air";
        std::path::Path::new(&d).is_dir().then(|| read(Some(level), Some(&d)).unwrap().unwrap())
    }

    /// A grabbed `fixed_vert_lph_spc` pipeline whose record names no library, as iOS's own record has it: library, constants, vertex descriptor.
    pub(crate) fn live(p: &RecPipeline) -> RecPipeline {
        const HASH: &str = "255d0ba5d72bfedaf4e0e2b4cb80c95c30355cd409dfa9b0ebb7824decb988ad";
        let mut p = p.clone();
        let hash: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&HASH[2 * i..2 * i + 2], 16).unwrap()).collect();
        let f = Arc::make_mut(&mut p.vertex);
        f.library_hash = hash.try_into().ok();
        f.constants = vec![(0, 53, vec![0]), (3, 49, vec![0]), (46, 53, vec![0]), (53, 49, vec![1]), (54, 49, vec![1])];
        p.vertex_layout = Some((vec![(1, 48)], vec![(0, 31, 0, 1), (1, 29, 16, 1), (2, 29, 24, 1), (3, 27, 32, 1)]));
        p
    }

    /// Our vertex program in `made`, compiled from `p` as [`live`] has it. false: there is no library folder.
    pub(crate) fn put_ours(pipes: &mut Pipes, made: &mut Pipe, p: &RecPipeline) -> bool {
        let Some(v) = vert("5") else { return false };
        let was = pipes.vert.replace(v);
        replace(pipes, made, &live(p));
        pipes.vert = was;
        assert!(made.vert.is_some(), "the grabbed pipeline takes none of ours");
        true
    }

    /// The dumped passes with `fixed_vert_lph_spc` in them, by name, each pass once: those listed in `tests/recorded-dumps.txt`, or with `SMELT_DUMPS=all` every one there is.
    fn passes() -> &'static [String] {
        static ALL: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            use crate::testdumps;
            let Some(out) = testdumps::out() else { return vec![] };
            let list = testdumps::listed("vert", &out);
            // `VERT_DUMP`: only the dumps with this in their name.
            let only = std::env::var("VERT_DUMP").ok();
            let (mut names, mut new, mut seen) = (vec![], vec![], BTreeSet::new());
            // The listed first: what is a copy of one of them is not new.
            for (name, is_listed) in list.iter().map(|n| (n.clone(), true)).chain(testdumps::on_disk(&out).into_iter().filter(|n| !list.contains(n)).map(|n| (n, false))) {
                let t = std::fs::read_to_string(out.join(&name).join("pass.txt")).unwrap_or_default();
                let ours = t.contains("vertex: RecFn") && ["fixed_vert_lph_spc", "displayPresentVertex"].iter().any(|n| t.contains(&format!("name: \"{n}\""))) && out.join(&name).join("tri_va.bin").exists();
                // `last` is a copy of another dump.
                let once = ours && seen.insert(t[t.find("pipelines ").unwrap_or(0)..].to_string());
                assert!(once || !is_listed, "{name}: listed, and it is no pass with these functions, or a copy of another");
                if !once { continue }
                if !is_listed { new.push(name.clone()) }
                if (is_listed || testdumps::whole()) && only.as_ref().is_none_or(|o| name.contains(o.as_str())) { names.push(name) }
            }
            testdumps::not_listed("vert", &new);
            names
        })
    }

    /// The first recording with path blit that can be made again. None: there are no recordings or no library, or `VERT_DUMP` leaves this one out.
    fn with_path_blit() -> Option<String> {
        let found = passes().iter().find(|n| dumped(n).is_some_and(|p| p.recs.iter().any(|r| r.vertex.name == "path_blit_vert_lph")) && two(n, None, "7").is_some()).cloned();
        assert!(found.is_some() || crate::testdumps::out().is_none() || vert("7").is_none() || std::env::var_os("VERT_DUMP").is_some(), "no recording with path blit that can be made again");
        found
    }

    /// The strides of the buffers a fetch of our own has, in their order, by its kind: masks or a table by vertices, what follows by instances or vertices. Said here once more, not asked of [`buffers`].
    fn strides(f: &Fetch) -> Vec<u32> {
        match f {
            Fetch::Vendors(_) => panic!("no fetch of our own"),
            Fetch::Instances(i) if i.stepped => vec![16, 8, i.stride],
            Fetch::Instances(i) => vec![16, i.stride],
            Fetch::Vertices(r) => r.iter().map(|r| r.stride).collect(),
            Fetch::Table { record, .. } if record.is_empty() => vec![16],
            Fetch::Table { record, .. } => vec![16, 4 * record.len() as u32],
        }
    }

    fn reload() -> Reload {
        Reload(BTreeMap::from([((80, 0), vec![2; 19]), ((80, 2), vec![2; 18])]))
    }

    /// The pass with the vendor's vertex programs and with ours, both as jobs.
    struct Two { p: Pass, theirs: Snapshot, ours: Snapshot, job: crate::uipass::Job, pipes: Pipes, vendors: Ui, ui: Ui, desc: smelt_cmd::Desc }

    /// `f`'s result, or what it panicked with, without the panic's message. This thread alone is silent: a hook belongs to the whole process, and other tests fail beside this one.
    fn quietly<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> std::thread::Result<T> {
        thread_local! { static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) } }
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let old = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |i| if !QUIET.with(|q| q.get()) { old(i) }));
        });
        QUIET.with(|q| q.set(true));
        let r = std::panic::catch_unwind(f);
        QUIET.with(|q| q.set(false));
        r
    }

    fn two(name: &str, own: Option<&str>, level: &str) -> Option<Two> {
        let (p, v) = (dumped(name)?, vert(level)?);
        let order: Vec<usize> = (0..p.recs.len()).collect();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let job = |pipes: &Pipes, ui: &Ui| {
            let job = build(&p.base, pipes, ui, Some(&reload())).unwrap_or_else(|e| panic!("{name}: {e}"));
            let size = crate::uipass::target_for(ui.width, ui.height);
            let (desc, s) = kicker.on(size, smelt_cmd::desc::Format::Bgra8).finish_as(size, &job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            (job, desc, s)
        };
        let own = |()| own.and_then(library);
        // Some dumps are of jobs with our fragment programs in them, or too large for the test's way to make the pass again: no vendor's side then.
        let first = quietly(std::panic::AssertUnwindSafe(|| { let (vp, vendors) = again_with(&p, own(()), None, &order); let (_, _, theirs) = job(&vp, &vendors); (vendors, theirs) }));
        let (vendors, theirs) = match first {
            Ok(x) => x,
            Err(e) => {
                let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                println!("VERT not made again: {name}: {}", why.lines().next().unwrap_or_default().chars().take(150).collect::<String>());
                return None;
            }
        };
        let (pipes, ui) = again_with(&p, own(()), Some(v), &order);
        let (job, desc, ours) = job(&pipes, &ui);
        Some(Two { p, theirs, ours, job, pipes, vendors, ui, desc })
    }

    impl Two {
        fn run(&self, s: &Snapshot, ui: &Ui) -> Result<(), String> {
            pass_check(&self.p.base, s, &self.job, ui, &self.pipes, &self.desc, &crate::pvrexec::reserved(&self.desc)).map(|_| ())
        }
        /// Draw by draw, as the streams read back: nothing differs but what the module's comment lists.
        fn same_but_for_ours(&self, name: &str) {
            let read = |s: &Snapshot| multi::read(&|a, n| rd(s, a, n), STREAM).unwrap().pass;
            let (a, b) = (read(&self.theirs), read(&self.ours));
            assert_eq!(a.draws.len(), b.draws.len());
            for (k, (x, y)) in a.draws.iter().zip(&b.draws).enumerate() {
                let q = &self.ui.pipes[self.ui.draws[k].pipe];
                let (mut u, mut v) = (x.clone(), y.clone());
                (u.pipe, v.pipe) = (0, 0);
                v.push.as_mut().unwrap()[from(q)..].fill(0);
                let instances = q.vert.as_ref().is_some_and(|o| o.code.is_some());
                if let Some(o) = q.vert.as_ref().filter(|_| instances) {
                    let function = &self.p.recs[self.ui.draws[k].pipe].vertex.name;
                    // The vendor's programs of these load their vertices themselves.
                    assert!(u.buffers.is_empty(), "{name}: draw {k}, {function}: the vendor's fetches {} buffers: {:x?}", u.buffers.len(), u.buffers);
                    let (has, want) = (v.buffers.iter().map(|b| b.stride).collect::<Vec<_>>(), strides(&o.fetch));
                    assert_eq!(has, want, "{name}: draw {k}, {function}: ours fetches {} buffers, its kind has {}: {:x?}", has.len(), want.len(), v.buffers);
                    v.buffers.clear();
                }
                assert_eq!(u, v, "{name}: draw {k}");
                let (mut m, mut n) = (a.pipes[x.pipe].clone(), b.pipes[y.pipe].clone());
                // Where the two sessions placed their blocks.
                for p in [&mut m, &mut n] { p.state.ed &= !0xfff; p.shared[0] = 0; p.vertex[2] = 0; p.frag_usc = p.frag_usc.map(|u| [0, u[1]]); for (i, _) in p.fetch.written() { p.vertex_data[i] = 0 } let l = p.vertex_data.len(); p.vertex_data[l - 2] = 0 }
                m.shared_usc = m.shared_usc.map(|u| [0, u[1]]);
                n.shared_usc = n.shared_usc.map(|u| [0, u[1]]);
                if instances { (m.vertex_data, m.fetch, m.vertex[3]) = (n.vertex_data.clone(), n.fetch.clone(), n.vertex[3]) }
                if let Some(o) = &q.vert {
                    let last = m.vertex_data.len() - 1;
                    assert_eq!((n.vertex_data[last], n.vertex[0], n.state.outputs, n.shared[1]), (o.hi, o.header, o.outputs, ONE_DMA_SIZE));
                    assert_eq!((m.state.outputs >> 24) - 1, n.state.outputs >> 24, "the point size alone is gone");
                    m.vertex_data[last] = o.hi;
                    (m.vertex[0], m.state.outputs, m.shared[1]) = (o.header, o.outputs, ONE_DMA_SIZE);
                    (m.shared_dma, m.shared_usc) = (n.shared_dma.clone(), None);
                    // The fragment side's literals are the same words, whatever their numbers.
                    let of = |p: &multi::Pipeline| p.frag_dma.iter().map(|d| match d.src { Src::Lit(i) => Some(p.lits[i].clone()), _ => None }).collect::<Vec<_>>();
                    assert_eq!(of(&m), of(&n));
                    for p in [&mut m, &mut n] { p.lits.clear(); for d in &mut p.frag_dma { if let Src::Lit(i) = &mut d.src { *i = 0 } } }
                }
                assert_eq!(m, n, "{name}: draw {k}'s pipeline");
            }
        }
    }

    /// What [`walk`] found in the recordings: for [`recorded_passes_with_our_vertex_programs`] the first five, for [`no_changed_bit_passes`] the forms, the rest for
    /// [`the_session_with_our_programs`].
    #[derive(Default)]
    struct Found {
        count: BTreeMap<(String, String), usize>,
        /// How many draws, and the first: the recording's number and the text.
        kinds: BTreeMap<(String, Vec<u32>), (usize, usize, String)>,
        passes_ours: usize,
        n: usize,
        skipped: usize,
        /// Each form of our program, without and with our fragment programs beside it: the first recording that has it, and the draw there.
        forms: BTreeMap<(Vec<u32>, Option<&'static str>), (usize, usize)>,
        jobs: usize,
        both: usize,
        /// The recordings, jobs and draws with both programs ours each thread's session had.
        shares: Vec<[usize; 3]>,
        /// The recordings that failed in the first test and in the last, and with what.
        failed: [Vec<(usize, String)>; 2],
    }

    /// The session of [`the_session_with_our_programs`].
    struct Rounds { k: crate::iosgpu::ReplayKicker, w: Arc<std::sync::Mutex<crate::uisession::tests::World>>, maker: crate::uisession::TestMaker, base: crate::iosgpu::IosBase, times: BTreeMap<&'static str, Vec<u64>> }

    impl Rounds {
        fn new() -> Option<Rounds> {
            let (dir, base) = crate::uipass::tests::base()?;
            let (k, w) = crate::uisession::tests::kicker(&dir, &base);
            let maker = crate::uisession::TestMaker::new(&base);
            k.exec.ui_rest(maker.rest.clone());
            assert_eq!(k.exec.ui_slots(), 3);
            Some(Rounds { k, w, maker, base, times: BTreeMap::new() })
        }

        /// The rounds of recording `i`: how many jobs.
        fn round(&mut self, i: usize, name: &str, t: &Two) -> usize {
            let (k, w, maker, base, times) = (&self.k, &self.w, &mut self.maker, &self.base, &mut self.times);
            let mut jobs = 0;
            let mut half = t.ui.clone();
            half.draws.truncate(half.draws.len().div_ceil(2));
            // Another matrix in every draw of ours.
            let mut moved = t.ui.clone();
            for d in &t.ui.draws {
                if let Some(o) = &t.ui.pipes[d.pipe].vert {
                    let b = o.data.block.iter().filter_map(|b| match b { BlockWord::F32 { binding, .. } => Some(*binding), _ => None }).min();
                    // `displayPresentVertex` has no constants to move.
                    let Some(b) = b else { continue };
                    let b = d.buffers[&(Stage::Vertex, b)];
                    let bytes = &mut Arc::make_mut(&mut moved.buffers[b.buffer])[b.offset as usize..][..64];
                    bytes[48] ^= 1 + i as u8 % 7;
                }
            }
            let cleared = Ui { load: false, ..t.ui.clone() };
            for ui in [&t.ui, &t.ui, &moved, &half, &cleared, &t.ui] {
                crate::uisession::tests::slim_is_whole(name, (k, w), maker, base, &t.pipes, ui, &reload(), times);
                jobs += 1;
            }
            jobs
        }
    }

    /// `f`, and what it panicked with if it did: the other recordings are looked at all the same, and each test says its own.
    fn caught(f: impl FnOnce()) -> Option<String> {
        let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).err()?;
        Some(e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "a panic without words".into()))
    }

    /// Every recording's jobs, built once for the three tests that take them all: they were two thirds of these tests' time. Three threads, for three of the harness's four wait here
    /// meanwhile. Each takes every third recording, always the same ones, and has a session of its own: nothing found depends on which was faster.
    fn walk() -> &'static Found {
        static ALL: std::sync::OnceLock<Found> = std::sync::OnceLock::new();
        const THREADS: usize = 3;
        ALL.get_or_init(|| {
            let passes = passes();
            let some = |mine: usize| {
                let (mut f, mut rounds, mut rounds_of) = (Found::default(), None, 0);
                for (i, name) in passes.iter().enumerate().skip(mine).step_by(THREADS) {
                    for own in [None, Some("4")] {
                        let mut t = None;
                        // What `two` itself does not forgive is a failure of both tests.
                        if let Some(e) = caught(|| t = two(name, own, "7")) { f.failed.iter_mut().for_each(|v| v.push((i, format!("{name}: {e}")))); continue }
                        let Some(t) = t else { f.skipped += 1; continue };
                        if let Some(e) = caught(|| f.compare(i, name, own, &t)) { f.failed[0].push((i, e)) }
                        if own.is_none() || draws(&t.ui) == 0 || crate::uipass::target_for(t.ui.width, t.ui.height) != crate::uipass::TARGET { continue }
                        rounds_of += 1;
                        f.both += t.ui.draws.iter().filter(|d| t.ui.pipes[d.pipe].vert.is_some() && t.ui.pipes[d.pipe].own.is_some()).count();
                        if let Some(e) = caught(|| f.jobs += rounds.get_or_insert_with(|| Rounds::new().unwrap()).round(i, name, &t)) {
                            f.failed[1].push((i, format!("{name}: {e}")));
                            // What it left behind is nobody's to go on from, nor to take down: its fake GPU is locked for good, and a panic there would end all tests.
                            std::mem::forget(rounds.take());
                        }
                    }
                }
                f.shares.push([rounds_of, f.jobs, f.both]);
                f
            };
            let all: Vec<Found> = std::thread::scope(|s| (0..THREADS).map(|n| { let some = &some; s.spawn(move || some(n)) }).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
            let mut f = Found::default();
            for g in all {
                (f.passes_ours, f.n, f.skipped, f.jobs, f.both) = (f.passes_ours + g.passes_ours, f.n + g.n, f.skipped + g.skipped, f.jobs + g.jobs, f.both + g.both);
                f.shares.extend(g.shares);
                for (k, n) in g.count { *f.count.entry(k).or_default() += n }
                for (k, (n, i, first)) in g.kinds { let e = f.kinds.entry(k).or_insert((0, i, first.clone())); e.0 += n; if i < e.1 { (e.1, e.2) = (i, first) } }
                for (k, at) in g.forms { f.forms.entry(k).and_modify(|x| *x = at.min(*x)).or_insert(at); }
                for (all, mine) in f.failed.iter_mut().zip(g.failed) { all.extend(mine) }
            }
            f.failed.iter_mut().for_each(|v| v.sort());
            f
        })
    }

    impl Found {
        fn compare(&mut self, i: usize, name: &str, own: Option<&'static str>, t: &Two) {
            // Before anything can fail: a form is looked at whatever else is wrong with its recording.
            for (k, d) in t.ui.draws.iter().enumerate() {
                if let Some(o) = &t.ui.pipes[d.pipe].vert { self.forms.entry((o.program.1.clone(), own)).or_insert((i, k)); }
            }
            t.run(&t.ours, &t.ui).unwrap_or_else(|e| panic!("{name}: {e}"));
            t.same_but_for_ours(name);
            for (k, d) in t.ui.draws.iter().enumerate() {
                if let Some(o) = t.ui.pipes[d.pipe].vert.as_ref().filter(|o| o.code.is_some()) { self.kinds.entry((t.p.recs[d.pipe].vertex.name.clone(), strides(&o.fetch))).or_insert((0, i, format!("{name} draw {k}"))).0 += 1 }
            }
            self.n += 1;
            self.passes_ours += (draws(&t.ui) == t.ui.draws.len()) as usize;
            for d in &t.ui.draws {
                let p = &t.ui.pipes[d.pipe];
                let v = &t.p.recs[d.pipe].vertex;
                let on: Vec<u32> = v.constants.iter().filter(|c| c.2.iter().any(|&b| b != 0)).map(|c| c.0).collect();
                let what = match &p.vert { Some(o) => format!("OURS, {} words, {} outputs", o.program.1.len(), o.outputs >> 24), None => "the vendor's".into() };
                *self.count.entry((format!("{}{on:?}{}", v.name, if own.is_some() { " with SMELT_UI_OWN=4" } else { "" }), what)).or_default() += 1;
            }
            assert_eq!(draws(&t.vendors), 0);
        }
    }

    fn none_failed(v: &[(usize, String)]) {
        assert!(v.is_empty(), "{} recordings failed:\n{}", v.len(), v.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join("\n"));
    }

    /// All of iOS's dumped passes with that vertex function, at level 3, alone and next to our fragment programs: which draws are ours, by the function's
    /// constants, and that the jobs differ in our words alone.
    #[test]
    fn recorded_passes_with_our_vertex_programs() {
        let f = walk();
        for ((f, w), n) in &f.count { println!("VERT {n} draws {f}: {w}") }
        for ((f, s), (n, _, first)) in &f.kinds { println!("VERT fetch of our own: {f}: strides {s:?}: {n} draws, the first {first}") }
        println!("VERT {} jobs, {} of them with our vertex program in every draw; {} not made again", f.n, f.passes_ours, f.skipped);
        none_failed(&f.failed[0]);
    }

    /// One pass of each form: every changed bit of our words, and of the words of the stream, state, PDS data and constants that hold them, is refused.
    #[test]
    fn no_changed_bit_passes() {
        let forms = &walk().forms;
        // The recordings that have a form first, made again: a few of them all.
        let mut by = BTreeMap::<(usize, Option<&str>), Vec<usize>>::new();
        for ((_, own), (i, k)) in forms { by.entry((*i, *own)).or_default().push(*k) }
        // One recording has nothing to do with another: three at a time, whichever thread is free. Alone, this test was the end of the suite that all others waited for.
        let (by, next, failed) = (by.into_iter().collect::<Vec<_>>(), std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
        let one = |i: usize, own: Option<&str>, draws: &[usize]| {
            let name = &passes()[i];
            let t = two(name, own, "7").unwrap();
            for &k in draws {
                let pipe = &t.ui.pipes[t.ui.draws[k].pipe];
                let o = pipe.vert.as_ref().unwrap();
                let mut places: BTreeSet<u64> = [&o.program, &o.shared].into_iter().chain(&o.code).flat_map(|(a, w)| (0..w.len()).map(move |i| a + 4 * i as u64)).collect();
                for b in t.job.built.blocks.iter().filter(|b| b.draw == k) {
                    let from = match b.part {
                        Part::Push => (pipe.push.len as usize).div_ceil(4),
                        Part::VertexData | Part::SharedData | Part::StreamVertex | Part::StreamHead | Part::State => 0,
                        _ => continue,
                    };
                    places.extend(b.words.iter().enumerate().skip(from).filter(|(_, w)| w.is_some()).map(|(i, _)| b.va + 4 * i as u64));
                }
                t.run(&t.ours, &t.ui).unwrap_or_else(|e| panic!("{name}: {e}"));
                let mut s = t.ours.clone();
                for &va in &places {
                    let (i, j) = s.find(va, 1).unwrap();
                    for bit in 0..32 {
                        s.bufs[i].words[j] ^= 1 << bit;
                        assert!(t.run(&s, &t.ui).is_err(), "{name}: {va:#x} bit {bit}");
                        s.bufs[i].words[j] ^= 1 << bit;
                    }
                }
                println!("VERT {name} draw {k}: {} outputs, own {own:?}: {} words, every bit refused", o.outputs >> 24, places.len());

                // And what is placed is judged too, not only that it is as placed.
                let back = multi::read(&|a, n| rd(&t.ours, a, n), STREAM).unwrap().pass;
                let refused = |what: &str, change: &dyn Fn(&mut Placed, &mut multi::Pipeline)| {
                    let (mut ui, mut q, mut b) = (t.ui.clone(), (**o).clone(), back.clone());
                    change(&mut q, &mut b.pipes[back.draws[k].pipe]);
                    let mut s = t.ours.clone();
                    for (a, w) in [&q.program, &q.shared] { for (i, &x) in w.iter().enumerate() { let (k, j) = s.find(a + 4 * i as u64, 1).unwrap(); s.bufs[k].words[j] = x } }
                    ui.pipes[t.ui.draws[k].pipe].vert = Some(Arc::new(q));
                    let e = check(&|a, n| rd(&s, a, n), &b, &ui).expect_err(what);
                    println!("VERT {what}: {e}");
                };
                refused("no end word", &|q, _| *q.program.1.last_mut().unwrap() = 0);
                refused("other DMA code", &|q, _| q.shared.1[0] = 0xf000_1000);
                refused("the vendor's program", &|q, b| { q.program = (q.vendors[0], q.program.1.clone()); let n = b.vertex_data.len(); b.vertex_data[n - 2] = ((q.vendors[0] - USC) >> 2) as u32 });
                refused("a point size", &|q, b| { q.outputs |= POINT_SIZE; b.state.outputs = q.outputs });
                refused("one output more", &|q, b| { q.outputs += 1 << 24; b.state.outputs = q.outputs; q.header = vertex_header(q.outputs >> 24).unwrap_or(0); b.vertex[0] = q.header });
                refused("another register of the constants", &|q, _| q.data.reg += 4);
                refused("another buffer's constants", &|q, _| match &mut q.data.block[0] { BlockWord::F32 { byte, .. } => *byte += 4, w => *w = BlockWord::Bits(1) });
                refused("another fetch", &|q, _| match &mut q.fetch { Fetch::Vendors(f) => f[0].0 += 1, Fetch::Instances(i) => i.words -= 1, Fetch::Vertices(r) => r[1].words -= 1, Fetch::Table { record, .. } => { record.pop(); } });
                refused("another count of registers", &|q, _| q.registers += 2);
                // The vendor's draw may not start ours.
                let mut ui = t.ui.clone();
                let i = ui.pipes.len();
                let mut other = pipe.clone();
                other.vert = None;
                ui.pipes.push(other);
                ui.draws[k].pipe = i;
                assert!(check(&|a, n| rd(&t.ours, a, n), &back, &ui).unwrap_err().contains("another pipeline"));
            }
        };
        let some = || while let Some(((i, own), draws)) = by.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            if let Some(e) = caught(|| one(*i, *own, draws)) { failed.lock().unwrap().push((*i, format!("{}: {e}", passes()[*i]))) }
        };
        std::thread::scope(|s| for _ in 0..3 { s.spawn(some); });
        none_failed(&failed.into_inner().unwrap());
        assert!(vert("3").is_none() || forms.len() >= 4, "{} forms", forms.len());
    }

    /// In the session, with three slots: each pass with our programs of both stages, several times and changed in between, each job made in the memory of the one before. Every one is the
    /// whole job word for word, in the slot when it is kicked too; other constants, fewer draws and other pipelines leave nothing of the last ones.
    #[test]
    fn the_session_with_our_programs() {
        if crate::uipass::tests::base().is_none() { return println!("SKIP: no pm4") }
        let f = walk();
        println!("VERT session: {} jobs, {} draws a round with both programs ours, each the whole job word for word", f.jobs, f.both);
        for (n, [passes, jobs, both]) in f.shares.iter().enumerate() { println!("VERT session {n}: {passes} recordings, {jobs} jobs, {both} draws a round with both programs ours") }
        none_failed(&f.failed[1]);
        assert!(vert("3").is_none() || f.jobs > 0 && f.both > 0);
        // Each session, not their sum; `VERT_DUMP` may leave one without a recording.
        assert!(vert("3").is_none() || std::env::var_os("VERT_DUMP").is_some() || f.shares.iter().all(|s| s[1] > 0 && s[2] > 0), "a session had nothing to do: {:?}", f.shares);
    }

    /// A pipeline that is dropped gives back the room of our programs too.
    #[test]
    fn a_dropped_pipeline_frees_ours() {
        let Some(t) = two("ui9/smelt-ui/last", Some("4"), "7") else { return println!("SKIP: no ui9 dump or no library folder") };
        let mut pipes = t.pipes;
        let ours: Vec<u64> = t.ui.pipes.iter().filter_map(|p| p.vert.as_ref()).flat_map(|o| o.places()).collect();
        assert!(!ours.is_empty() && ours.iter().all(|a| pipes.programs.used().contains(a)));
        for p in &t.ui.pipes { pipes.drop(p) }
        assert!(pipes.programs.used().is_empty());
    }

    /// The fetch with instances is the vendor's: code, data and the vertex block's size word of the captures that load a rectangle, or a rectangle and a colour, per instance. Addresses, sizes
    /// and the stride of the per-vertex buffer are the draw's and left out.
    #[test]
    fn the_fetch_by_instances_is_the_vendors() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut n = 0;
        let l9 = [("n", 4), ("q", 4), ("c_1", 6), ("c_2", 6), ("c_3", 6), ("c_4", 6), ("c_2f1", 6), ("c_3f1", 6)].map(|(n, w)| (format!("learn9/out/v9_in_{n}"), 24, w, false));
        let cv = [("fr_20_5", 20, 5), ("pr_5", 20, 5), ("fr_24_6", 24, 6), ("fr_16_4", 16, 4), ("fr_32_8", 32, 8), ("fr_64_5", 64, 5), ("ft_8", 40, 10), ("pc_two_b", 40, 9), ("pc_two_s", 40, 9)].map(|(n, s, w)| (format!("capvin/out/{n}"), s, w, w > 8));
        for (name, stride, words, stepped) in l9.into_iter().chain(cv) {
            let Ok(d) = std::fs::read(std::path::Path::new(&sp).join(format!("{name}.va.ta3d"))) else { println!("SKIP {name}"); continue };
            let (mut o, mut b) = (0, vec![]);
            while o + 24 <= d.len() {
                let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
                b.push((q(0), o + 24, q(8) as usize));
                o += 24 + q(8) as usize;
            }
            let rd = |a: u64| b.iter().find(|x| x.0 <= a && a + 4 <= x.0 + x.2 as u64).map(|x| { let i = x.1 + (a - x.0) as usize; u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) });
            let s: Vec<u32> = (0..64).map_while(|i| rd(0xeb_0000_2000 + 4 * i)).collect();
            let v = &s[s.windows(2).position(|w| w[0] >> 24 == 8 && w[0] & 0xff_0000 != 0 && w[1] & 0xffff_00ff == 0x0402_0000).unwrap()..][..6];
            let i = Instances { slot: 1, stride, offset: 0, words, stepped };
            // Our own cubic reads one word less of its record than iOS's.
            assert_eq!(i.captured().is_ok(), words != 9);
            let (ours, length) = i.code();
            let used = ours.iter().position(|x| x >> 28 == 0xf).unwrap() + 1;
            let code: Vec<u32> = (0..used as u64).map(|k| rd(PDS + (v[2] as u64 & 0xff_ffff) * 16 + 4 * k).unwrap()).collect();
            assert_eq!(code, ours[..used], "{name}");
            assert_eq!(v[2] >> 28, length >> 28, "{name}: length");
            let n_data = i.data(0).len();
            let hi = rd(PDS + v[4] as u64 + 4 * (n_data as u64 - 1)).unwrap();
            let want = i.data(hi);
            assert_eq!(v[3], size(4 + 2 * stepped as u32 + words, want.len()), "{name}: size word");
            let mut got: Vec<u32> = (0..want.len() as u64).map(|k| rd(PDS + v[4] as u64 + 4 * k).unwrap()).collect();
            let mut mine = want.clone();
            // The stride per vertex, {address, size} of each buffer, the address in the record's middle, the start.
            let draws: &[usize] = if stepped { &[0, 2, 3, 4, 8, 9, 10, 16, 17, 18, 22, 23, 26] } else { &[0, 2, 3, 4, 8, 9, 10, 14] };
            for &k in draws { (got[k], mine[k]) = (0, 0) }
            assert_eq!(got, mine, "{name}");
            // The start's control, zero, behind them.
            assert_eq!(rd(PDS + v[4] as u64 + 4 * want.len() as u64), Some(0), "{name}");
            n += 1;
        }
        println!("VERT {n} of 17 captures have our fetch by instances");
        assert!(n == 17 || !std::path::Path::new(&sp).join("capvin/out").is_dir());
    }

    /// The fetch by vertices from two buffers is the vendor's in the captures that have one: code, data and the block's size word. `o14_v4b2` is `displayPresentVertex`'s: a vec4 and a vec2.
    #[test]
    fn the_fetch_of_two_vertex_buffers_is_the_vendors() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut n = 0;
        for (name, first) in [("cap4/out/v12_bind2", 2), ("cap5/out/o14_v4b2", 4), ("cap5/out/o15_v4b2dir", 4), ("cap5/out/o16_v3b2", 3)] {
            let Ok(d) = std::fs::read(std::path::Path::new(&sp).join(format!("{name}.va.ta3d"))) else { println!("SKIP {name}"); continue };
            let (mut o, mut b) = (0, vec![]);
            while o + 24 <= d.len() {
                let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
                b.push((q(0), o + 24, q(8) as usize));
                o += 24 + q(8) as usize;
            }
            let rd = |a: u64| b.iter().find(|x| x.0 <= a && a + 4 <= x.0 + x.2 as u64).map(|x| { let i = x.1 + (a - x.0) as usize; u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) });
            let s: Vec<u32> = (0..64).map_while(|i| rd(0xeb_0000_2000 + 4 * i)).collect();
            let v = &s[s.windows(2).position(|w| w[0] >> 24 == 8 && w[0] & 0xff_0000 != 0 && w[1] & 0xffff_00ff == 0x0402_0000).unwrap()..][..6];
            let run = |slot, words| Run { slot, stride: 4 * words, offset: 0, words };
            let hi = rd(PDS + v[4] as u64 + 4 * 15).unwrap();
            let own = Fetch::Vertices([run(0, first), run(1, 2)]).own(hi).unwrap();
            let code: Vec<u32> = (0..3).map(|k| rd(PDS + (v[2] as u64 & 0xff_ffff) * 16 + 4 * k).unwrap()).collect();
            assert_eq!(code, own.code[..3], "{name}");
            assert_eq!((v[2] >> 28, v[3]), (own.length >> 28, size(first + 2, own.data.len())), "{name}");
            let (mut got, mut mine): (Vec<u32>, _) = ((0..16).map(|k| rd(PDS + v[4] as u64 + 4 * k).unwrap()).collect(), own.data);
            for k in [2, 3, 4, 8, 9, 10, 14] { (got[k], mine[k]) = (0, 0) }
            assert_eq!(got, mine, "{name}");
            n += 1;
        }
        println!("VERT {n} of 4 captures have our fetch of two vertex buffers");
        // Captures that are there and were not compared are no success.
        assert!(n == 4 || !std::path::Path::new(&sp).join("cap5/out").is_dir());
        // One buffer, four words: capvin `rc_v0` to `rc_v3` fetch the vertex's place alone.
        for name in ["rc_v0", "rc_v3"] {
            let Some((v, code, data)) = pds(&sp, &format!("capvin/out/{name}"), 10) else { assert!(!std::path::Path::new(&sp).join("capvin/out").is_dir()); continue };
            let own = Fetch::Table { table: Arc::new(vec![]), record: vec![] }.own(data[9]).unwrap();
            assert_eq!((&code[..2], v[2] >> 28, v[3]), (&own.code[..2], own.length >> 28, size(4, own.data.len())), "{name}");
            let mut got = data.clone();
            for k in [2, 3, 4, 8] { got[k] = 0 }
            assert_eq!(got, own.data, "{name}");
        }
        // What was not captured is named.
        let a = |binding: u32, stride: u32, offset: u32, ao, words| AttrFetch { location: passes::PARAM_LOCATION | binding << 24 | (stride / 4) << 12 | offset / 4, ao, words };
        assert!(matches!(Run::two(&[a(0, 16, 0, 0, 4), a(1, 8, 0, 4, 2)]), Some(Ok(_))));
        for bad in [[a(0, 16, 0, 0, 4), a(1, 16, 0, 4, 2)], [a(0, 32, 16, 0, 4), a(1, 8, 0, 4, 2)], [a(0, 16, 0, 0, 4), a(1, 16, 0, 4, 4)]] { assert!(matches!(Run::two(&bad), Some(Err(_)))); }
        assert!(Run::two(&[a(0, 16, 0, 0, 4)]).is_none());
    }

    /// The vertex block, PDS code and `n` words of PDS data of a capture.
    fn pds(sp: &str, name: &str, n: usize) -> Option<(Vec<u32>, Vec<u32>, Vec<u32>)> {
        let d = std::fs::read(std::path::Path::new(sp).join(format!("{name}.va.ta3d"))).ok()?;
        let (mut o, mut b) = (0, vec![]);
        while o + 24 <= d.len() {
            let q = |i: usize| u64::from_le_bytes(d[o + i..o + i + 8].try_into().unwrap());
            b.push((q(0), o + 24, q(8) as usize));
            o += 24 + q(8) as usize;
        }
        let rd = |a: u64| b.iter().find(|x| x.0 <= a && a + 4 <= x.0 + x.2 as u64).map(|x| { let i = x.1 + (a - x.0) as usize; u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) });
        let s: Vec<u32> = (0..64).map_while(|i| rd(0xeb_0000_2000 + 4 * i)).collect();
        let v = s[s.windows(2).position(|w| w[0] >> 24 == 8 && w[0] & 0xff_0000 != 0 && w[1] & 0xffff_00ff == 0x0402_0000)?..][..6].to_vec();
        let code = (0..4).map(|k| rd(PDS + (v[2] as u64 & 0xff_ffff) * 16 + 4 * k)).collect::<Option<_>>()?;
        let data = (0..n as u64).map(|k| rd(PDS + v[4] as u64 + 4 * k)).collect::<Option<_>>()?;
        Some((v, code, data))
    }

    /// `plane__vertex` and `mask__vertex` as jobs, in place of a recorded path blit: built, read back and checked, and refused when a word of the table or of a record, the buffer or the number of
    /// instances is another. Their library is beside the other two in a folder of this work alone.
    #[test]
    fn tables_and_records_become_jobs() {
        const HASH: &str = "88b0364afbfa19ed4fd0abf59b4b489448a1ff698b93001b45b2c57b74aece84";
        let Some(dir) = std::env::var("PVRSP").ok().map(|p| p + "/hybrid/vert/air").filter(|d| std::path::Path::new(d).join(HASH).exists()) else { return println!("SKIP: no folder with the library") };
        let Some(name) = with_path_blit() else { return println!("SKIP: no recording with path blit") };
        let mut v = read(Some("7"), Some(&dir)).unwrap().unwrap();
        for (function, varyings, instances) in [("plane__vertex", 0, 1), ("mask__vertex", 3, 5)] {
            let p = dumped(&name).unwrap();
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let (mut pipes, mut ui) = again_with(&p, None, None, &order);
            let i = p.recs.iter().position(|r| r.vertex.name == "path_blit_vert_lph").unwrap();
            let k = ui.draws.iter().position(|d| d.pipe == i).unwrap();
            let mut rec = p.recs[i].clone();
            let f = Arc::make_mut(&mut rec.vertex);
            f.name = function.into();
            f.constants.clear();
            f.library_hash = (0..32).map(|i| u8::from_str_radix(&HASH[2 * i..2 * i + 2], 16).unwrap()).collect::<Vec<_>>().try_into().ok();
            let mut made = ui.pipes[i].clone();
            let st = &mut made.compiled.pipeline.state;
            let point = st.outputs >> 18 & 1;
            (st.outputs, st.varyings) = ((4 + varyings + point) << 24 | st.outputs & 0xff_ffff, varyings);
            made.push.fields.push(crate::pushbind::Field { stage: Stage::Vertex, offset: 24, kind: Kind::Buffer { slot: 0, mask: 15 } });
            let found = v.compile(&rec).unwrap_or_else(|e| panic!("{function}: {e}"));
            assert!(put(&mut pipes.programs.clone(), &mut made.clone(), &found, 6).unwrap_err().starts_with("vert-level: SMELT_UI_VERT=7"));
            let (o, _) = put(&mut pipes.programs, &mut made, &found, 7).unwrap_or_else(|e| panic!("{function}: {e}"));
            made.vert = Some(Arc::new(o));
            ui.pipes[i] = made;
            let n = ui.buffers.len();
            ui.buffers.push(Arc::new([0.002f32, 0.0, 0.0, -0.001, -1.0, 1.0, 3.0, 0.0].into_iter().flat_map(f32::to_le_bytes).collect()));
            // Whole numbers of both signs: four halves and two words an instance.
            ui.buffers.push(Arc::new((0..8).flat_map(|i: i32| { let mut b = vec![]; for h in [7 - 9 * i, -3 * i, 100 + i, 40] { b.extend((h as i16).to_le_bytes()) } for w in [70000 * i, -5 - i] { b.extend(w.to_le_bytes()) } b }).collect()));
            let d = &mut ui.draws[k];
            d.buffers.insert((Stage::Vertex, 0), crate::uipass::Bind { buffer: n, offset: 0 });
            d.buffers.insert((Stage::Vertex, 1), crate::uipass::Bind { buffer: n + 1, offset: 0 });
            d.instances = instances;
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let size = crate::uipass::target_for(ui.width, ui.height);
            let job = build(&p.base, &pipes, &ui, Some(&reload())).unwrap_or_else(|e| panic!("{function}: {e}"));
            let (desc, s) = kicker.on(size, smelt_cmd::desc::Format::Bgra8).finish_as(size, &job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let run = |s: &Snapshot, ui: &Ui| pass_check(&p.base, s, &job, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).map(|_| ());
            run(&s, &ui).unwrap_or_else(|e| panic!("{function}: {e}"));
            let b = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass.draws[k].buffers.clone();
            println!("VERT {function} with {instances} instances: a job in {name}, buffers {b:x?}, {} words", ui.pipes[i].vert.as_ref().unwrap().program.1.len());
            assert_eq!(b.len(), if function == "mask__vertex" { 2 } else { 1 });
            for a in &b {
                let mut s = s.clone();
                let w = s.bufs.iter_mut().find(|x| x.va <= a.va && a.va < x.va + 4 * x.words.len() as u64).unwrap();
                let at = ((a.va - w.va) / 4) as usize;
                w.words[at] ^= 1;
                assert!(run(&s, &ui).is_err(), "{function}: a changed word at {:#x}", a.va);
            }
            let mut u = ui.clone();
            u.draws[k].instances += 1;
            println!("VERT refused: {}", run(&s, &u).unwrap_err());
            if function == "mask__vertex" {
                let refused = |f: &dyn Fn(&mut Ui)| { let mut u = ui.clone(); f(&mut u); build(&p.base, &pipes, &u, Some(&reload())).err().unwrap() };
                assert!(refused(&|u| u.draws[k].instances = 9).contains("vert-instances"));
                assert!(refused(&|u| Arc::make_mut(&mut u.buffers[n + 1])[8..12].copy_from_slice(&(1i32 << 25).to_le_bytes())).contains("vert-domain"));
            }
        }
    }

    /// Path rect and path cubic as jobs. No recording the tests can make again has them, so a pass with path blit gets their functions in its place, as a pipeline whose vendor's program
    /// writes as much as theirs: built, read back and checked as any job, and refused when a parameter, a record's place or the number of instances is another.
    #[test]
    fn path_shapes_become_jobs() {
        let Some(name) = with_path_blit() else { return println!("SKIP: no recording with path blit") };
        let Some(mut v) = vert("5") else { return println!("SKIP: no library folder") };
        // The state words are those of iOS's live pipelines (set2).
        for (function, word, varyings, instances) in [("path_blit_vert_lph", 0x400, 4, 2), ("path_rect_vert_lph", 3, 3, 3), ("path_cubic_vert_1_lph", 6, 6, 40), ("path_cubic_vert_1_lph", 6, 6, 1)] {
            let p = dumped(&name).unwrap();
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let (mut pipes, mut ui) = again_with(&p, None, None, &order);
            let i = p.recs.iter().position(|r| r.vertex.name == "path_blit_vert_lph").unwrap();
            let k = ui.draws.iter().position(|d| d.pipe == i).unwrap();
            let mut rec = p.recs[i].clone();
            let f = Arc::make_mut(&mut rec.vertex);
            f.name = function.into();
            f.constants.clear();
            let mut made = ui.pipes[i].clone();
            let st = &mut made.compiled.pipeline.state;
            let point = st.outputs >> 18 & 1;
            st.outputs = (4 + varyings + point) << 24 | st.outputs & 0xff_ffff;
            st.varyings = word;
            made.push.fields.push(crate::pushbind::Field { stage: Stage::Vertex, offset: 24, kind: Kind::Buffer { slot: 5, mask: 15 } });
            let found = v.compile(&rec).unwrap_or_else(|e| panic!("{function}: {e}"));
            if function.contains("cubic") { assert!(put(&mut pipes.programs.clone(), &mut made.clone(), &found, 4).unwrap_err().starts_with("vert-level: SMELT_UI_VERT=5")); }
            let (o, _) = put(&mut pipes.programs, &mut made, &found, 6).unwrap_or_else(|e| panic!("{function}: {e}"));
            made.vert = Some(Arc::new(o));
            ui.pipes[i] = made;
            // 40 bytes a record are enough for both; the target's size; the matrix stays the recorded one.
            let n = ui.buffers.len();
            ui.buffers.push(Arc::new((0..10 * 64).flat_map(|x| (x as f32 / 7.0).to_le_bytes()).collect()));
            ui.buffers.push(Arc::new([780f32, 1740.0, 1.0, 1.0].into_iter().flat_map(f32::to_le_bytes).collect()));
            let d = &mut ui.draws[k];
            d.buffers.insert((Stage::Vertex, 1), crate::uipass::Bind { buffer: n, offset: 0 });
            d.buffers.insert((Stage::Vertex, 5), crate::uipass::Bind { buffer: n + 1, offset: 0 });
            d.instances = instances;
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let job = build(&p.base, &pipes, &ui, Some(&reload())).unwrap_or_else(|e| panic!("{function}: {e}"));
            let (desc, s) = kicker.on(crate::uipass::target_for(ui.width, ui.height), smelt_cmd::desc::Format::Bgra8).finish_as(crate::uipass::target_for(ui.width, ui.height), &job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let run = |s: &Snapshot, ui: &Ui| pass_check(&p.base, s, &job, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).map(|_| ());
            run(&s, &ui).unwrap_or_else(|e| panic!("{function}: {e}"));
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let b = &back.draws[k].buffers;
            println!("VERT {function} with {instances} instances: a job in {name}, buffers {b:x?}, start {:?}, {} words", start(&back.pipes[back.draws[k].pipe]).unwrap(), ui.pipes[i].vert.as_ref().unwrap().program.1.len());
            assert_eq!(b.len(), if function.contains("cubic") { 3 } else { 2 });
            assert_eq!(b.iter().map(|b| b.stride).collect::<Vec<_>>(), strides(&ui.pipes[i].vert.as_ref().unwrap().fetch), "{function}");
            // Each fetched word that is ours, changed: refused.
            for a in b[..b.len() - 1].iter().map(|b| b.va) {
                let mut s = s.clone();
                let w = s.bufs.iter_mut().find(|x| x.va <= a && a < x.va + 4 * x.words.len() as u64).unwrap();
                let at = ((a - w.va) / 4) as usize;
                w.words[at] ^= 1;
                assert!(run(&s, &ui).is_err(), "{function}: a changed word at {a:#x}");
            }
            let changed = |f: &dyn Fn(&mut Draw)| { let mut u = ui.clone(); f(&mut u.draws[k]); run(&s, &u).unwrap_err() };
            println!("VERT refused: {}", changed(&|d| d.buffers.get_mut(&(Stage::Vertex, 1)).unwrap().offset = 40));
            println!("VERT refused: {}", changed(&|d| d.instances += 1));
            // Records past the buffer, more vertices than masks; for path cubic, a target of no size.
            let refused = |f: &dyn Fn(&mut Ui)| { let mut u = ui.clone(); f(&mut u); build(&p.base, &pipes, &u, Some(&reload())).err().unwrap_or_else(|| panic!("{function}: not refused")) };
            let e = refused(&|u| u.draws[k].instances = if function.contains("cubic") { 8 * 64 + 1 } else { 129 });
            assert!(e.contains("vert-instances") || e.contains("ui-limit"), "{e}");
            if function.contains("cubic") {
                let e = refused(&|u| u.buffers[n + 1] = Arc::new([0f32, 1740.0, 1.0, 1.0].into_iter().flat_map(f32::to_le_bytes).collect()));
                assert!(e.contains("vert-domain"), "{e}");
            }
        }
    }

    /// Where one draw does not fit our program, its pipeline has the vendor's again for the pass, whole: every draw of it is then the vendor's in every word but for where blocks lie. The other
    /// programs of ours stay, and the pass builds and passes the check.
    #[test]
    fn a_draw_ours_does_not_fit_has_the_vendors_program() {
        for (name, level) in [("ui9/smelt-ui/last", "3"), ("step3/smelt-ui/into-2", "7")] {
            let Some(t) = two(name, None, level) else { println!("SKIP: no {name}"); continue };
            let mut u = t.ui.clone();
            assert!(settle(&mut u).is_empty() && u.pipes.iter().zip(&t.ui.pipes).all(|(a, b)| a.vert == b.vert && a.compiled == b.compiled), "{name}: all fit");
            for k in (0..t.ui.pipes.len()).filter(|&k| t.ui.pipes[k].vert.is_some()) {
                // A buffer of the last draw of it that ends inside our program's constants.
                let d = t.ui.draws.iter().rposition(|d| d.pipe == k).unwrap();
                let slot = t.ui.pipes[k].vert.as_ref().unwrap().data.block.iter().find_map(|w| match w { BlockWord::F32 { binding, .. } => Some(*binding), _ => None }).unwrap();
                let mut u = t.ui.clone();
                let b = u.draws[d].buffers[&(Stage::Vertex, slot)];
                u.buffers.push(Arc::new(u.buffers[b.buffer][..b.offset as usize + 4].to_vec()));
                let n = u.buffers.len() - 1;
                u.draws[d].buffers.get_mut(&(Stage::Vertex, slot)).unwrap().buffer = n;
                let e = build(&t.p.base, &t.pipes, &u, Some(&reload())).err().unwrap();
                let left = settle(&mut u);
                assert!(matches!(&left[..], [(i, why)] if *i == k && why.starts_with("refused: vert-block") && e.starts_with(why.as_str())), "{name}: {k}: {e}, {left:?}");
                assert!(u.pipes.iter().enumerate().all(|(i, q)| if i == k { q.vert.is_none() } else { q.vert == t.ui.pipes[i].vert && q.compiled == t.ui.pipes[i].compiled }), "the others keep theirs");
                // With the buffer whole again: the job builds, passes the check, and those draws are the vendor's.
                u.buffers.pop();
                u.draws[d].buffers.get_mut(&(Stage::Vertex, slot)).unwrap().buffer = b.buffer;
                let (kicker, _) = crate::hybrid::tests::kicker_into(&t.p.dir, region());
                let size = crate::uipass::target_for(u.width, u.height);
                let job = build(&t.p.base, &t.pipes, &u, Some(&reload())).unwrap_or_else(|e| panic!("{name}: {k}: {e}"));
                let (desc, s) = kicker.on(size, smelt_cmd::desc::Format::Bgra8).finish_as(size, &job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
                pass_check(&t.p.base, &s, &job, &u, &t.pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap_or_else(|e| panic!("{name}: {k}: {e}"));
                let read = |s: &Snapshot| multi::read(&|a, n| rd(s, a, n), STREAM).unwrap().pass;
                let (a, b) = (read(&t.theirs), read(&s));
                let mut same = 0;
                // Where the blocks lie differs; what lies there does not: the vertex program, the code that starts it and the shared program's.
                let there = |s: &Snapshot, q: &multi::Pipeline| {
                    let start = q.vertex_data[q.vertex_data.len() - 2] as u64;
                    let at = [USC + (start << 2), PDS + (q.vertex[2] & 0xff_ffff) as u64 * 16, PDS + q.shared[0] as u64 * 16];
                    // As long as the block is that was placed there.
                    at.map(|a| { let n = t.pipes.programs.blocks.iter().find(|b| b.0 == a).map_or(4, |b| b.1.len()); (a >= USC, rd(s, a, n).unwrap()) })
                };
                for (n, (x, y)) in a.draws.iter().zip(&b.draws).enumerate().filter(|(n, _)| u.draws[*n].pipe == k) {
                    let whole = |q: &multi::Pipeline| {
                        let mut q = q.clone();
                        let lits: Vec<_> = q.shared_dma.iter().chain(&q.frag_dma).map(|d| if let Src::Lit(i) = d.src { Some(q.lits[i].clone()) } else { None }).collect();
                        for d in q.shared_dma.iter_mut().chain(&mut q.frag_dma) { if let Src::Lit(i) = &mut d.src { *i = 0 } }
                        // Where the two sessions placed their blocks.
                        (q.state.ed, q.shared[0], q.vertex[2]) = (q.state.ed & !0xfff, 0, q.vertex[2] & 0xff00_0000);
                        let start = q.vertex_data.len() - 2;
                        q.vertex_data[start] = 0;
                        for (i, _) in q.fetch.written() { q.vertex_data[i] = 0 }
                        for u in [&mut q.shared_usc, &mut q.frag_usc].into_iter().flatten() { u[0] = 0 }
                        q.lits.clear();
                        (q, lits)
                    };
                    assert_eq!((&x.push, &x.buffers, whole(&a.pipes[x.pipe])), (&y.push, &y.buffers, whole(&b.pipes[y.pipe])), "{name}: draw {n}");
                    // Compared as far as the shorter of the two is known.
                    for ((i, u), (_, v)) in there(&t.theirs, &a.pipes[x.pipe]).into_iter().enumerate().zip(there(&s, &b.pipes[y.pipe]).into_iter().enumerate()) {
                        let n = u.1.len().min(v.1.len());
                        assert_eq!(u.1[..n], v.1[..n], "{name}: draw {n}: block {i}");
                    }
                    same += 1;
                }
                println!("VERT {name}: pipeline {k} ({}) gives way: its {same} draws are the vendor's, {} others ours", t.p.recs[k].vertex.name, draws(&u));
            }
        }
    }

    /// Each reason not to take a pipeline has a name, leaves the vendor's program, and places nothing.
    #[test]
    fn what_we_do_not_take_is_named() {
        assert!(read(None, Some("x")).unwrap().is_none() && read(Some("0"), None).unwrap().is_none());
        assert!(read(Some("1"), None).is_err_and(|e| e.contains("SMELT_UI_AIR")) && ["8", "x", "-1"].iter().all(|l| read(Some(l), Some("x")).is_err_and(|e| e.contains("not known"))));
        let (Some(p), Some(mut v)) = (dumped("ui9/smelt-ui/last"), vert("3")) else { return println!("SKIP: no ui9 dump or no library folder") };
        let order: Vec<usize> = (0..p.recs.len()).collect();
        let (pipes, ui) = again_with(&p, None, None, &order);
        // A pipeline with one coordinate, and what comes of it changed.
        let (i, _) = ui.pipes.iter().enumerate().find(|(i, q)| p.recs[*i].vertex.name == "fixed_vert_lph_spc" && q.compiled.pipeline.state.outputs >> 24 == 7).unwrap();
        let found = v.compile(&p.recs[i]).unwrap();
        println!("VERT {} sets of varyings compile", found.len());
        let with = |level: u32, change: &dyn Fn(&mut Pipe)| -> String {
            let (mut programs, mut made) = (pipes.programs.clone(), ui.pipes[i].clone());
            change(&mut made);
            let was = (made.compiled.clone(), programs.blocks.len());
            let e = put(&mut programs, &mut made, &found, level).err().unwrap_or_default();
            assert_eq!((made.compiled, programs.blocks.len()), was, "{e}");
            println!("VERT refused: {e}");
            e
        };
        assert!(put(&mut pipes.programs.clone(), &mut ui.pipes[i].clone(), &found, 2).is_ok());
        assert!(with(1, &|_| {}).starts_with("vert-level: SMELT_UI_VERT=2"));
        assert!(with(3, &|m| m.push.len = 184).starts_with("vert-room"));
        assert!(with(3, &|m| m.compiled.pipeline.state.varyings = 0x3_0000).starts_with("vert-varyings: 0 of"));
        for bad in [0x800, 0xc00, 0x1000, 0x402, 0x2_0400] { assert!(with(3, &|m| m.compiled.pipeline.state.varyings = bad).starts_with("vert-varyings: 0"), "{bad:x}"); }
        assert!(with(3, &|m| m.compiled.pipeline.vertex[1] = 0x0402_6e00).starts_with("vert-vendor"));
        assert!(with(3, &|m| m.compiled.pipeline.fetch.fetches[0].reg = 1).starts_with("vert-varyings: 0 of"));
        assert!(with(3, &|m| m.compiled.pipeline.fetch.fetches[0].instance = true).starts_with("vert-varyings: 0 of"));
        assert!(with(3, &|m| m.push.fields.retain(|f| f.stage != Stage::Vertex)).starts_with("vert-block"));
        let mut q = p.recs[i].clone();
        q.vertex_layout = None;
        assert!(v.compile(&q).err().unwrap().starts_with("vert-compile"));
        // Without a vertex descriptor and a function by instances.
        for (stride, words, offset, stepped, ok) in [(20, 5, 0, false, true), (24, 9, 0, false, false), (68, 4, 0, false, false), (40, 10, 0, true, true), (40, 8, 0, true, false), (40, 10, 4, true, false)] {
            let i = Instances { slot: 1, stride, offset, words, stepped };
            assert_eq!(i.captured().is_ok(), ok, "{i:?}");
        }
        let mut general = vert("5").unwrap();
        let mut path = |name: &str| { let mut r = q.clone(); let f = Arc::make_mut(&mut r.vertex); f.name = name.into(); f.constants.clear(); general.compile(&r).map(|c| c.len()) };
        for name in ["path_blit_vert_lph", "path_rect_vert_lph", "path_cubic_vert_1_lph"] { assert!(path(name).is_ok_and(|n| n > 0), "{name}"); }
        let mut q = p.recs[i].clone();
        Arc::make_mut(&mut q.vertex).library_hash = Some([7; 32]);
        assert!(v.compile(&q).err().unwrap().starts_with("own-library: 0707"));
        // A buffer that ends inside the matrix is refused when the job is built.
        let (pipes, mut ui) = again_with(&p, None, vert("3"), &order);
        let d = ui.draws.iter().find(|d| ui.pipes[d.pipe].vert.is_some()).unwrap();
        let b = d.buffers[&(Stage::Vertex, 2)];
        Arc::make_mut(&mut ui.buffers[b.buffer]).truncate(b.offset as usize + 60);
        println!("VERT refused: {}", build(&p.base, &pipes, &ui, Some(&reload())).err().unwrap());
    }

    /// The fetch codes, as they were captured: the words themselves stand in the captures' notes (pvr/VERTEX-NOTES.md 10.3 and the learn9 and capvin packages).
    #[test]
    fn the_fetch_codes_are_the_captured_ones() {
        let h = |v: Vec<u32>| v.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, w| w.to_le_bytes().iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)));
        assert_eq!([two_fetches(true), two_fetches(false), one_fetch(), stepped_fetches()].map(h), [0x6d45fe2df3075cf0, 0x6cfca248d97ddf70, 0x7cfb8060e6a27385, 0xa3ce924667254bf1]);
    }
}
