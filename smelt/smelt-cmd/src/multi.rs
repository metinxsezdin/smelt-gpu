//! One render pass of N draws and M vendor-compiled pipelines (UI-PASSES-PLAN step 5): the whole VDM control stream, the PPP
//! state, the PDS data, the constants, the index and draw records and the term block. [`read`] is the inverse: a recorded
//! stream as a [`Pass`]. `tests/multi_grabs.rs` reads iOS's own streams, builds them again and compares every word.
//!
//! Not `draws::layout_prog`: that one knows one topology, one instance, fixed ISPCTL/ISPA words, four state headers and
//! no scissor above 32x32. iOS's passes break each of these. What it knows of the layout is the same here, with two
//! rules more general: a state block holds exactly the items that changed, and no block crosses 2 KiB.
//!
//! Rules (numbers: draws that show them, of the recorded iOS streams; `pvr/DRAWS-NOTES.md` "multi.rs"):
//! - S1 stream of a draw: shared-program header (6 words), [F, rectangles], state pointer, vertex block (6), draw block (6).
//!   The three 6-word blocks never cross 2 KiB of the stream; the gap keeps whatever was there.
//! - S2 state: header bit b = item b follows. The first draw has all of them, later ones the items that changed; item 0 also comes
//!   with every pipeline change, items 2 and 4 with every change to a stencil pipeline (a pipeline without stencil leaves them).
//!   Item 7 (fragment PDS data) comes with every draw that has one.
//! - S3 item 10 = the scissor in 32-pixel tiles.
//! - C1 constants of a draw: push block (0x100 reserved), the program's literal blocks, state, records, tail; each starts on 16 bytes
//!   and none crosses 2 KiB (the term block may).
//! - P1 PDS data of a draw: vertex block (kept while the pipeline stays and fetches nothing), fragment block, shared block; none
//!   crosses 2 KiB.
//! - T1 term: {offset of the 2 KiB stream chunk / 8, its length / 8} per chunk, the count, the pass's own words.

use crate::draws::{frag_block, rect_words, term_extent, viewport_item, FragDma, Rect, GEN, PDS, USC};
use crate::vfetch;

/// Primitive type of a draw. Words of the three captured forms; the names follow Vulkan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topology {
    Triangles,
    /// Indexed strips always come with 16-bit restart (0xffff), as Metal's do.
    Strip,
    Lines,
    /// As large as the vertex program says; the size is in no word of ours.
    Points,
}

/// The two words before the tail pointer and the one after the record pointer.
fn topology_words(t: Topology, index: Option<Index>) -> Result<[u32; 3], String> {
    match (t, index.map(|i| i.bits)) {
        (Topology::Triangles, _) => Ok([0x0020_0080, 0x0600_0000, 0x00fc_0020]),
        (Topology::Strip, Some(16)) => Ok([0xffa8_0080, 0x0600_00ff, 0x00f8_0020]),
        (Topology::Strip, None) => Ok([0x0028_0080, 0x0600_0000, 0x00f8_0020]),
        (Topology::Strip, Some(b)) => Err(format!("refused: triangle strip with {b}-bit indices (16 only: the restart index of others was not captured)")),
        // With 16-bit indices or none (capui2 `l_*`: 76, 126 and 314 corners).
        (Topology::Lines, None | Some(16)) => Ok([0x0008_0080, 0x0600_0000, 0x0100_0020]),
        (Topology::Lines, Some(b)) => Err(format!("refused: lines with {b}-bit indices (not captured)")),
        // capui7 `o_*`: 13 captures, 40 to 676 points of 1 to 511 pixels.
        (Topology::Points, None) => Ok([0x0000_0080, 0x0600_0000, 0x0100_0020]),
        (Topology::Points, Some(_)) => Err("refused: points with indices (not captured)".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Index {
    /// Buffer address + bind offset.
    pub va: u64,
    pub bits: u32,
}

/// Where a PDS DMA of a pipeline reads from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Src {
    /// Byte offset in the draw's push block.
    Push(u32),
    /// Literal block of the program.
    Lit(usize),
    /// Fixed memory (descriptor or driver constants), the same for every draw.
    Va(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dma {
    pub src: Src,
    pub reg: u32,
    pub words: u32,
}

/// The PPP state items a pipeline brings, by header bit. What each value means is mostly not needed: the vendor's compile
/// gives them (`vcown::find`'s state block).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct State {
    /// Item 0: 0x20110000, with bit 18 when `stencil` is there.
    pub ispctl: u32,
    /// Item 1: blend is bit 25. Follows the pass too: one program pair has two values in different passes, never in one.
    pub ispa: u32,
    /// Items 2 and 4 (front, back) of a stencil pipeline.
    pub stencil: Option<[u32; 2]>,
    /// Item 8: the 0xed entry, bit 31 with varyings.
    pub ed: u32,
    /// Items 17 (vertex outputs), 18 (varyings), 21.
    pub outputs: u32,
    pub varyings: u32,
    pub item21: u32,
}

impl State {
    /// What of the state says that lines are drawn: a bit of item 1 and one of item 21. With the same program all 226 states of triangle draws have both off,
    /// all 5 of line draws both on (capui2 to capui6, `tex/flat`; lines by Bresenham's rule, as iOS's runtime has them). Not all of it: a line draw's 0xed entry
    /// has 2 in bits 8 and 9 of word 2, a triangle's 1 (capui7); `uipass::Pipes::lines` makes it.
    pub const LINES: (u32, u32) = (1 << 28, 1 << 15);
    /// The same for points: the top four bits of item 1 say what is drawn, 0 triangles, 1 lines, 4 points (capui7, one program: 2, 3 and 4 captures; 9 more of points
    /// with another). Of 1 to 511 pixels, with their middles inside the target or outside, the state is the same.
    pub const POINTS: (u32, u32) = (4 << 28, 0);

    /// The state for `t` of a pipeline compiled for triangles; None: it is not such a one.
    pub fn for_topology(self, t: Topology) -> Option<State> {
        let (a, b) = match t { Topology::Triangles | Topology::Strip => (0, 0), Topology::Lines => State::LINES, Topology::Points => State::POINTS };
        (self.ispa >> 28 == 0 && self.item21 & State::LINES.1 == 0).then_some(State { ispa: self.ispa | a, item21: self.item21 | b, ..self })
    }
}

/// A compiled pipeline: what one scratch draw of it holds in GPU memory. Program code is not touched here: the words
/// that name it (`shared[0]`, `vertex[2]`, the USC words, the 0xed entry) are inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pipeline {
    /// Stream words: shared program {code >> 4, size word}, vertex block {header, word 1, code, size word}.
    pub shared: [u32; 2],
    pub vertex: [u32; 4],
    /// The vertex program's PDS data as compiled, and where the guest's buffers go in it.
    pub vertex_data: Vec<u32>,
    pub fetch: vfetch::Layout,
    /// DMAs and USC start {address >> 2, high word} of the shared and of the fragment program (None: no program data).
    pub shared_dma: Vec<Dma>,
    pub shared_usc: Option<[u32; 2]>,
    pub frag_dma: Vec<Dma>,
    pub frag_usc: Option<[u32; 2]>,
    /// Literal blocks in memory order.
    pub lits: Vec<Vec<u32>>,
    pub state: State,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    /// Index into [`Pass::pipes`].
    pub pipe: usize,
    /// The finished push block (`platform::pushbind`), at most 64 words. None: the previous draw's stays.
    pub push: Option<Vec<u32>>,
    /// One per vertex binding of the pipeline.
    pub buffers: Vec<vfetch::Buffer>,
    pub topology: Topology,
    pub index: Option<Index>,
    /// Indices or vertices, instances, first index or vertex, base vertex.
    pub count: u32,
    pub instances: u32,
    pub first: u32,
    pub base_vertex: i32,
    pub scissor: Rect,
    pub viewport: Viewport,
}

/// The viewport's PPP item and its clip rectangle in the stream.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub item: [u32; 6],
    pub rect: [u32; 2],
}

impl Viewport {
    pub fn of(r: Rect) -> Viewport {
        Viewport { item: viewport_item(r), rect: rect_words(r) }
    }
    /// Upside down, as iOS's Metal passes come through Vulkan: y scale negative, and the rectangle ends at 2 h. `w`, `h`: the viewport's
    /// size, which is not always the target's. Only an origin of 0, 0 was recorded: the caller refuses others. The recorded passes that are
    /// not flipped ([`Viewport::of`]) are one helper family without varyings (`tests/multi_grabs.rs` counts both).
    pub fn flipped(w: u32, h: u32) -> Viewport {
        let mut item = viewport_item(Rect { x: 0, y: 0, w, h });
        item[3] ^= 1 << 31;
        Viewport { item, rect: rect_words(Rect { x: 0, y: 0, w, h: 2 * h }) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub pipes: Vec<Pipeline>,
    pub draws: Vec<Draw>,
    /// The size the term block names in 32-pixel tiles: the render target's, in every capture that tells it apart from the scissor.
    pub width: u32,
    pub height: u32,
    /// Samples per pixel: 1, 2, 4 or 8. The word after the first draw's viewport rectangle has one bit each.
    pub samples: u32,
    /// The pass's own words after the term block's chunk list (clear values, end-of-tile word), as `passes::ios_pass` makes them.
    pub pass_words: Vec<u32>,
    /// Only [`read`] sets it: the vendor's own first draw. [`build`] keeps its words and draws nothing for it.
    pub prologue: Option<Prologue>,
}

/// The vendor's internal full-target draw at the start of some streams (vertex word 1 0x0402fe00, no shared program). Its
/// programs are the vendor's; a pass of ours never needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Prologue {
    pub stream: Vec<u32>,
    /// Bytes from the pass's constants and PDS data bases to the first real draw's.
    pub consts: u64,
    pub pds: u64,
}

/// Where the pass goes. `stream` on 2 KiB, `consts` and `pds_data` on 16 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub stream: u64,
    pub consts: u64,
    pub pds_data: u64,
}

/// How [`build`] knows a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    /// Made by the layout rules: addresses of what was laid out, sizes, headers, tiles, records, constants of the form.
    Rule,
    /// Copied from the compiled pipeline.
    Pipe,
    /// The caller's: push block, vertex and index buffers, counts, rectangles, pass words.
    Draw,
}

/// The rule that placed a block (for the score).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    StreamHead,
    StreamState,
    StreamVertex,
    StreamDraw,
    StreamEnd,
    Push,
    Literals,
    State,
    IndexRecord,
    DrawRecord,
    Tail,
    VertexData,
    FragmentData,
    SharedData,
    Term,
}

/// A run of words at an address. None: a word the vendor leaves unwritten (padding).
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub part: Part,
    /// The draw it belongs to.
    pub draw: usize,
    pub va: u64,
    pub words: Vec<Option<(u32, Origin)>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Built {
    pub blocks: Vec<Block>,
    /// Bytes of the stream, constants and PDS data used, from their bases.
    pub stream_bytes: u64,
    pub consts_bytes: u64,
    pub pds_bytes: u64,
    /// The term block and the index of its count word; the pass words start 2 words after it.
    pub term: u64,
    pub count_word: usize,
    /// Each draw's state block (item 1 of the first draw is `passes::ios_pass`'s ISPA slot: + 8).
    pub states: Vec<u64>,
}

const CHUNK: u64 = 0x800;
fn pad16(n: u64) -> u64 {
    n.next_multiple_of(16)
}

/// A bump allocator of 16-byte steps whose blocks never cross 2 KiB.
struct Bump {
    base: u64,
    at: u64,
}
impl Bump {
    fn take(&mut self, bytes: u64) -> Result<u64, String> {
        let n = pad16(bytes);
        if n > CHUNK {
            return Err(format!("refused: a block of {bytes:#x} bytes (2 KiB at most)"));
        }
        if self.at % CHUNK + n > CHUNK {
            self.at = self.at.next_multiple_of(CHUNK);
        }
        self.at += n;
        Ok(self.at - n)
    }
    fn used(&self) -> u64 {
        self.at - self.base
    }
}

const NITEMS: usize = 24;
/// Words of state item `b`; None for the header bits never seen.
fn item_words(b: usize) -> Option<usize> {
    match b {
        0 | 1 | 2 | 4 | 7 | 8 | 16..=22 => Some(1),
        10 | 23 => Some(2),
        11 => Some(6),
        _ => None,
    }
}
type Items = [Vec<(u32, Origin)>; NITEMS];

/// The scissor in 32-pixel tiles (item 10): first and last tile of x and of y, bit 31 set.
pub fn tiles(r: Rect) -> [u32; 2] {
    [1 << 31 | (r.x / 32) << 16 | (r.x + r.w - 1) / 32, (r.y / 32) << 16 | (r.y + r.h - 1) / 32]
}

/// `new` in the place of the draws `b` was built from (`old`, a pass whose words [`build`] laid out): the words of `b` that say something of a draw's own are written anew where they stand, and
/// `wrote` gets the block and the word of each that is another now. It is what [`build`] gives for a pass with these draws, or an error, after which `b` is of no more use: another layout was needed.
///
/// What moves nothing: push blocks, vertex and index buffers, counts, instances, and scissors and viewports as long as they change at the same draws as before (S2, S3: a state block holds what changed,
/// and the stream a rectangle only where there is another).
pub fn patch(b: &mut Built, old: &Pass, new: &[Draw], wrote: &mut Vec<(usize, usize)>) -> Result<(), String> {
    let no = |k: usize, e: &str| format!("another layout: draw {k}: {e}");
    if new.len() != old.draws.len() || old.prologue.is_some() || old.samples != 1 { return Err("another layout: the number of draws".into()) }
    let bits = |d: &Draw| d.index.map(|i| i.bits);
    // What is another than at the draw before: scissor, its tiles, viewport, its item.
    let turns = |d: &[Draw], k: usize| match k.checked_sub(1) {
        None => [true; 4],
        Some(q) => [d[q].scissor != d[k].scissor, tiles(d[q].scissor) != tiles(d[k].scissor), d[q].viewport != d[k].viewport, d[q].viewport.item != d[k].viewport.item],
    };
    for (k, (o, n)) in old.draws.iter().zip(new).enumerate() {
        if (o.pipe, o.topology, bits(o), o.buffers.len(), o.push.as_ref().map(Vec::len)) != (n.pipe, n.topology, bits(n), n.buffers.len(), n.push.as_ref().map(Vec::len)) { return Err(no(k, "another pipeline or form")) }
        if turns(&old.draws, k) != turns(new, k) { return Err(no(k, "scissor or viewport change elsewhere")) }
        // As `build` has it.
        let r = n.scissor;
        if n.count == 0 || n.instances == 0 || r.w == 0 || r.h == 0 || r.x.max(r.w).max(r.y).max(r.h) > 0x7fff || r.x + r.w > old.width || r.y + r.h > old.height {
            return Err(format!("refused: draw {k}: nothing to draw, or scissor {r:?} outside the {}x{} target", old.width, old.height));
        }
        if n.index.is_none() && n.base_vertex != 0 { return Err(format!("refused: draw {k}: a base vertex without indices")) }
    }
    for (i, bl) in b.blocks.iter_mut().enumerate() {
        let Some(n) = new.get(bl.draw) else { continue };
        let words = &mut bl.words;
        let mut put = |at: usize, x: u32| -> Result<(), String> {
            let w = words.get_mut(at).and_then(|w| w.as_mut()).ok_or_else(|| no(n.pipe, "a word is not there"))?;
            if w.0 != x { w.0 = x; wrote.push((i, at)) }
            Ok(())
        };
        match bl.part {
            Part::VertexData => {
                let f = &old.pipes[n.pipe].fetch;
                let mut w = old.pipes[n.pipe].vertex_data.clone();
                vfetch::bind(f, &mut w, &n.buffers).map_err(|e| format!("{e} (draw {})", bl.draw))?;
                for (at, _) in f.written() { put(at, w[at])? }
            }
            Part::Push => for (at, &x) in n.push.iter().flatten().enumerate() { put(at, x)? },
            Part::State => {
                let header = words_at(words, 0)?;
                let mut at = 1;
                for item in (0..NITEMS).filter(|i| header >> i & 1 == 1) {
                    let new: &[u32] = match item { 10 => &tiles(n.scissor), 11 => &n.viewport.item, _ => &[] };
                    for (j, &x) in new.iter().enumerate() {
                        let w = words.get_mut(at + j).and_then(|w| w.as_mut()).ok_or_else(|| no(bl.draw, "a state word is not there"))?;
                        if w.0 != x { w.0 = x; wrote.push((i, at + j)) }
                    }
                    at += item_words(item).ok_or_else(|| no(bl.draw, "an unknown state item"))?;
                }
            }
            Part::IndexRecord => {
                let ix = n.index.ok_or_else(|| no(bl.draw, "no index buffer"))?;
                let size = ix.bits as u64 / 8;
                if ix.va % size != 0 { return Err(format!("refused: draw {}: index buffer address {:#x} is not on an index", bl.draw, ix.va)) }
                let used = u32::try_from((n.first as u64 + n.count as u64) * size).map_err(|_| no(bl.draw, "index range over 4 GiB"))?;
                for (at, x) in [ix.va as u32, (ix.va >> 32) as u32, used].into_iter().enumerate() { put(at, x)? }
            }
            Part::DrawRecord => for (at, x) in [n.count, n.instances, n.first, n.base_vertex as u32].into_iter().enumerate() { put(at, x)? },
            Part::StreamState => {
                let [sc, _, vp, _] = turns(new, bl.draw);
                let rects = [(sc, rect_words(n.scissor)), (vp, n.viewport.rect)];
                for (j, (_, r)) in rects.iter().filter(|r| r.0).enumerate() { for (o, &x) in r.iter().enumerate() { put(1 + 4 * j + 1 + o, x)? } }
            }
            _ => {}
        }
    }
    Ok(())
}

fn words_at(w: &[Option<(u32, Origin)>], at: usize) -> Result<u32, String> {
    w.get(at).copied().flatten().map(|w| w.0).ok_or_else(|| "another layout: a block without its header".into())
}

/// A PDS data block: the DMAs and the USC start in first-fit slots (`draws::frag_block`), padding unwritten.
fn dma_block(dmas: &[FragDma], usc: Option<[u32; 2]>) -> Vec<Option<(u32, Origin)>> {
    let w = frag_block(dmas, usc.map(|u| (USC + ((u[0] as u64) << 2), u[1])));
    let mut v: Vec<_> = w.into_iter().map(|x| Some((x, Origin::Rule))).collect();
    v.resize(v.len().next_multiple_of(4), None);
    v
}

/// Builds `p` at `at`. Everything not measured is an error that starts with "refused".
pub fn build(p: &Pass, at: &Place) -> Result<Built, String> {
    use Origin::*;
    if at.stream % CHUNK != 0 || at.consts % 16 != 0 || at.pds_data % 16 != 0 {
        return Err(format!("refused: places {at:x?} (stream on 2 KiB, the others on 16 bytes)"));
    }
    if ![1, 2, 4, 8].contains(&p.samples) {
        return Err(format!("refused: {} samples", p.samples));
    }
    // Without a draw the stream is the end word alone (13 captures, capempty): there is nothing a pipeline or the vendor's own first draw could belong to.
    if p.draws.is_empty() && !(p.pipes.is_empty() && p.prologue.is_none()) {
        return Err("refused: a pass without draws, but with pipelines or a prologue".into());
    }
    // State and record addresses are stream words >> 2 from 0x8000000000, PDS data 32-bit heap offsets.
    let heap = |a: u64, base: u64, size: u64| a >= base && a < base + size;
    if !heap(at.consts, GEN, 1 << 34) || !heap(at.pds_data, PDS, 1 << 32) || at.stream >> 32 != 0xeb {
        return Err(format!("refused: places {at:x?} outside the heaps the stream can name"));
    }
    let mut b = Built::default();
    let mut s: Vec<u32> = Vec::new();
    // Where the written part of each 2 KiB chunk of the stream stops, if it is not full.
    let mut gaps: Vec<usize> = Vec::new();
    let (mut c, mut d) = (Bump { base: at.consts, at: at.consts }, Bump { base: at.pds_data, at: at.pds_data });
    if let Some(g) = &p.prologue {
        s.extend(&g.stream);
        c.at += g.consts;
        d.at += g.pds;
    }
    let mut items: Items = Default::default();
    let (mut push, mut vs) = (None::<u64>, 0u64);
    let rule = |w: &[u32]| w.iter().map(|&x| Some((x, Rule))).collect::<Vec<_>>();
    for (k, dr) in p.draws.iter().enumerate() {
        let no = |e: &str| format!("refused: draw {k}: {e}");
        let pi = p.pipes.get(dr.pipe).ok_or_else(|| no("no such pipeline"))?;
        let prev = k.checked_sub(1).map(|i| &p.draws[i]);
        let same_pipe = prev.is_some_and(|q| q.pipe == dr.pipe);
        if dr.count == 0 || dr.instances == 0 {
            return Err(no("nothing to draw (leave it out)"));
        }
        if dr.scissor.w == 0 || dr.scissor.h == 0 {
            return Err(no("an empty scissor (leave the draw out)"));
        }
        let r = dr.scissor;
        if r.x.max(r.w).max(r.y).max(r.h) > 0x7fff || r.x + r.w > p.width || r.y + r.h > p.height {
            return Err(no(&format!("scissor {r:?} outside the {}x{} target", p.width, p.height)));
        }
        if pi.shared_dma.is_empty() && pi.shared_usc.is_none() {
            return Err(no("a pipeline without a shared program (captures have the form, no iOS pass does: not built)"));
        }
        if prev.is_some_and(|q| q.viewport != dr.viewport) && !same_pipe {
            return Err(no("viewport and pipeline change together (no capture)"));
        }
        // P1: PDS data.
        let new_vs = !(same_pipe && pi.fetch.bindings.is_empty());
        if new_vs {
            let n = (pi.vertex[3] >> 1 & 0x3f) as usize * 4;
            let mut w = pi.vertex_data.clone();
            if w.len() + vfetch::PRELOAD > n {
                return Err(no("vertex PDS data longer than its size word says"));
            }
            vfetch::bind(&pi.fetch, &mut w, &dr.buffers).map_err(|e| format!("{e} (draw {k})"))?;
            let guest = pi.fetch.written();
            let mut w: Vec<_> = w.iter().enumerate().map(|(i, &x)| Some((x, if guest.iter().any(|g| g.0 == i) { Draw } else { Pipe }))).collect();
            w.resize(n, None);
            vs = d.take(4 * n as u64)?;
            b.blocks.push(Block { part: Part::VertexData, draw: k, va: vs, words: w });
        }
        // C1: push block and literals, which the DMAs name.
        if let Some(w) = &dr.push {
            if w.len() > 64 {
                return Err(no("push block over 256 bytes"));
            }
            let a = c.take(0x100)?;
            push = Some(a);
            b.blocks.push(Block { part: Part::Push, draw: k, va: a, words: w.iter().map(|&x| Some((x, Draw))).collect() });
        }
        let mut lits = Vec::new();
        for l in &pi.lits {
            let a = c.take(4 * l.len() as u64)?;
            lits.push(a);
            b.blocks.push(Block { part: Part::Literals, draw: k, va: a, words: l.iter().map(|&x| Some((x, Pipe))).collect() });
        }
        let resolve = |l: &[Dma]| l.iter().map(|x| Ok(FragDma {
            src: match x.src {
                Src::Push(o) => push.ok_or_else(|| no("no push block yet"))? + o as u64,
                Src::Lit(i) => *lits.get(i).ok_or_else(|| no("no such literal block"))?,
                Src::Va(a) => a,
            },
            dst: x.reg,
            words: x.words,
        })).collect::<Result<Vec<_>, String>>();
        let mut data = |part, dmas: &[Dma], usc| -> Result<(u64, usize), String> {
            let w = dma_block(&resolve(dmas)?, usc);
            let (a, n) = (d.take(4 * w.len() as u64)?, w.len());
            b.blocks.push(Block { part, draw: k, va: a, words: w });
            Ok((a, n))
        };
        let fs = if pi.frag_dma.is_empty() && pi.frag_usc.is_none() { 0 } else { (data(Part::FragmentData, &pi.frag_dma, pi.frag_usc)?.0 - PDS) as u32 };
        let (sh, shn) = data(Part::SharedData, &pi.shared_dma, pi.shared_usc)?;
        if (pi.shared[1] >> 1 & 0x3f) as usize * 4 != shn {
            return Err(no("the shared program's size word does not fit its data"));
        }
        // S2, S3: state.
        let one = |x: u32, o| vec![(x, o)];
        let t = &pi.state;
        let mut now: Items = Default::default();
        now[0] = one(t.ispctl, Pipe);
        now[1] = one(t.ispa, Pipe);
        if (t.ispctl >> 18 & 1 == 1) != t.stencil.is_some() {
            return Err(no("ISPCTL bit 18 and the stencil items disagree"));
        }
        if let Some([f, b]) = t.stencil {
            (now[2], now[4]) = (one(f, Pipe), one(b, Pipe));
        } else if k == 0 {
            now[2] = one(0x0e00_0000, Rule);
        }
        if k == 0 || fs != 0 {
            now[7] = one(fs, Rule);
        }
        now[8] = one(t.ed, Pipe);
        now[10] = tiles(dr.scissor).map(|x| (x, Rule)).to_vec();
        now[11] = dr.viewport.item.map(|x| (x, Draw)).to_vec();
        now[16] = one(0x29e1_2e13, Rule);
        now[17] = one(t.outputs, Pipe);
        now[18] = one(t.varyings, Pipe);
        now[19] = one(0, Rule);
        now[20] = one(0, Rule);
        now[21] = one(t.item21, Pipe);
        now[22] = one(0, Rule);
        now[23] = vec![(0, Rule); 2];
        let same = |a: &[(u32, Origin)], b: &[(u32, Origin)]| a.iter().map(|x| x.0).eq(b.iter().map(|x| x.0));
        let mut header = 0u32;
        for i in 0..NITEMS {
            let stencil = matches!(i, 2 | 4);
            // The prologue's state has item 16 already.
            let emit = match k {
                0 => !(i == 16 && p.prologue.is_some()),
                _ => !same(&now[i], &items[i]) || (!same_pipe && (i == 0 || stencil)),
            };
            if emit && !now[i].is_empty() {
                header |= 1 << i;
            }
        }
        let mut w = vec![Some((header, Rule))];
        for i in (0..NITEMS).filter(|i| header >> i & 1 == 1) {
            // A first draw without a fragment program data block: the vendor leaves the last pass's offset there. We write 0.
            w.extend(now[i].iter().map(|&x| (i != 7 || fs != 0).then_some(x)));
        }
        let bytes = 4 * w.len() as u64;
        let st = c.take(bytes)?;
        b.states.push(st);
        b.blocks.push(Block { part: Part::State, draw: k, va: st, words: w });
        for (old, new) in items.iter_mut().zip(now) {
            if !new.is_empty() {
                *old = new;
            }
        }
        // Records.
        let (rec, tail, nrec, nt);
        let inst = Some((dr.instances, Draw));
        let words = vec![Some((dr.count, Draw)), inst, Some((dr.first, Draw)), Some((dr.base_vertex as u32, Draw))];
        if let Some(ix) = dr.index {
            let size = match ix.bits {
                16 => 2,
                32 => 4,
                x => return Err(no(&format!("{x}-bit indices"))),
            };
            if ix.va % size != 0 {
                return Err(no(&format!("index buffer address {:#x} is not on an index", ix.va)));
            }
            let used = (dr.first as u64 + dr.count as u64) * size;
            let used = u32::try_from(used).map_err(|_| no("index range over 4 GiB"))?;
            rec = c.take(0x30)?;
            tail = c.take(0x10)?;
            (nrec, nt) = (2, vec![Some((0, Rule)), Some((0, Rule)), Some((4, Rule)), Some((0x2000_0000, Rule))]);
            b.blocks.push(Block { part: Part::IndexRecord, draw: k, va: rec, words: vec![Some((ix.va as u32, Draw)), Some(((ix.va >> 32) as u32, Draw)),
                Some((used, Rule)), Some(((ix.bits == 32) as u32, Rule))] });
            b.blocks.push(Block { part: Part::DrawRecord, draw: k, va: rec + 0x10, words });
        } else {
            if dr.base_vertex != 0 {
                return Err(no("a base vertex without indices"));
            }
            rec = c.take(0x10)?;
            tail = c.take(0x10)?;
            (nrec, nt) = (1, vec![Some((0, Rule)), Some((0x1000_0000, Rule)), None, None]);
            b.blocks.push(Block { part: Part::DrawRecord, draw: k, va: rec, words });
        }
        b.blocks.push(Block { part: Part::Tail, draw: k, va: tail, words: nt });
        // S1: stream.
        let mut six = |blocks: &mut Vec<Block>, s: &mut Vec<u32>, part, w: Vec<Option<(u32, Origin)>>| {
            if s.len() % 512 + w.len() > 512 {
                gaps.push(s.len());
                s.resize(s.len().next_multiple_of(512), 0);
            }
            blocks.push(Block { part, draw: k, va: at.stream + 4 * s.len() as u64, words: w.clone() });
            s.extend(w.iter().map(|x| x.unwrap().0));
        };
        let mut head = rule(&[0x0800_0000, 0x0480_0000, 0, 0, (sh - PDS) as u32, 0]);
        head[2] = Some((pi.shared[0], Pipe));
        head[3] = Some((pi.shared[1], Pipe));
        six(&mut b.blocks, &mut s, Part::StreamHead, head);
        let mut w = Vec::new();
        let sc = rect_words(dr.scissor);
        let (new_sc, new_vp) = (prev.is_none_or(|q| q.scissor != dr.scissor), prev.is_none_or(|q| q.viewport != dr.viewport));
        let mut rects = Vec::new();
        rects.extend(new_sc.then_some(sc));
        rects.extend(new_vp.then_some(dr.viewport.rect));
        if !rects.is_empty() {
            if p.samples > 1 && k > 0 {
                return Err(no("a new scissor or viewport in a pass with more than one sample (no capture)"));
            }
            w.extend(rule(&[!new_sc as u32]));
            for (j, r) in rects.iter().enumerate() {
                // 1 = more follows, 2 = the last of a later draw; the first draw ends its two with 1 and {0x08000000, 3}.
                let last = if j + 1 < rects.len() { 1 } else if k > 0 { 2 } else { (1 << p.samples) - 1 };
                w.extend([Some((0x0900_0000, Rule)), Some((r[0], Draw)), Some((r[1], Draw)), Some((last, Rule))]);
            }
            if k == 0 {
                w.extend(rule(&[0x0800_0000, 3]));
            }
            w.extend(rule(&[0x0a00_0000]));
        }
        w.extend(rule(&[((st - GEN) >> 2) as u32, 0x0100_0020 | (bytes as u32) << 12]));
        b.blocks.push(Block { part: Part::StreamState, draw: k, va: at.stream + 4 * s.len() as u64, words: w.clone() });
        s.extend(w.iter().map(|x| x.unwrap().0));
        let v = pi.vertex;
        let mut w: Vec<_> = v.iter().map(|&x| Some((x, Pipe))).collect();
        w.extend(rule(&[(vs - PDS) as u32, 0]));
        six(&mut b.blocks, &mut s, Part::StreamVertex, w);
        let tw = topology_words(dr.topology, dr.index).map_err(|e| format!("{e} (draw {k})"))?;
        six(&mut b.blocks, &mut s, Part::StreamDraw, rule(&[tw[0], tw[1], ((tail - GEN) >> 3) as u32, nrec << 23 | 0x10, ((rec - GEN) >> 2) as u32, tw[2]]));
    }
    // T1.
    if s.len() % 512 + 2 > 512 {
        gaps.push(s.len());
        s.resize(s.len().next_multiple_of(512), 0);
    }
    let chunks = s.len() / 512 + 1;
    let count = (2 * chunks + 6 + 2 * (chunks % 2)).max(10);
    let mut w = rule(&[0x0200_0000, term_extent(p.width, p.height), 0]);
    w[1] = Some((term_extent(p.width, p.height), Draw));
    w.push(None);
    for i in 0..chunks {
        let from = 512 * i;
        let words = if i + 1 == chunks { s.len() - from + 2 } else { gaps.iter().find(|&&g| g > from && g < from + 512).map_or(512, |g| g - from) };
        w.extend(rule(&[((at.stream as u32) >> 3) + (from as u32 >> 1), words.div_ceil(2) as u32]));
    }
    w.resize(count, None);
    w.extend(rule(&[chunks as u32]));
    w.push(None);
    w.extend(p.pass_words.iter().map(|&x| Some((x, Draw))));
    // The only block that may cross 2 KiB.
    b.term = c.at;
    c.at += pad16(4 * w.len() as u64);
    b.count_word = count;
    b.blocks.push(Block { part: Part::Term, draw: p.draws.len(), va: b.term, words: w });
    let end = rule(&[((b.term - GEN) >> 2) as u32, 0x0100_c020]);
    b.blocks.push(Block { part: Part::StreamEnd, draw: p.draws.len(), va: at.stream + 4 * s.len() as u64, words: end });
    if !heap(c.at, GEN, 1 << 34) || !heap(d.at, PDS, 1 << 32) {
        return Err("refused: the pass runs out of its heap".into());
    }
    b.stream_bytes = 4 * (s.len() as u64 + 2);
    b.consts_bytes = c.used();
    b.pds_bytes = d.used();
    Ok(b)
}

/// A recorded stream as a pass, where its parts lay, and the stream words that hold it.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub pass: Pass,
    pub at: Place,
    pub stream_words: usize,
}

type Rd<'a> = &'a dyn Fn(u64, usize) -> Option<Vec<u32>>;

/// The DMAs and USC start of a PDS program of DOUT words (`draws.rs`: src0 bits 3-9 a 64-bit register, src1 bits 10-17 twice a
/// data word, bits 0-2 the target: 0 D, 1 W, 2 U; bit 26 end).
pub fn dout(code: &[u32], data: &[u32]) -> Result<(Vec<(u64, u32)>, Option<[u32; 2]>), String> {
    let g = |i: usize| data.get(i).copied().ok_or_else(|| format!("PDS data word {i} missing"));
    let (mut d, mut u) = (Vec::new(), None);
    for &x in code {
        if x >> 28 != 0xf {
            return Err(format!("PDS word {x:08x} is no DOUT"));
        }
        let (a, c) = (2 * (x >> 3 & 0x7f) as usize, (x >> 10 & 0xff) as usize / 2);
        match x & 7 {
            0 => {
                let c = g(c)?;
                if c >> 28 & 1 != 1 || c & 0xfff == 0 || c >> 26 & 3 != 0 || c & 0x1000 != 0 {
                    return Err(format!("DMA control {c:08x}"));
                }
                d.push((g(a)? as u64 | (g(a + 1)? as u64) << 32, c));
            }
            2 => {
                let lo = g(a)?;
                if g(c)? != 0 || lo >> 28 != 0 {
                    return Err(format!("USC start {lo:08x}"));
                }
                u = Some([lo, g(a + 1)?]);
            }
            t => return Err(format!("DOUT target {t}")),
        }
        if x >> 26 & 1 == 1 {
            return Ok((d, u));
        }
    }
    Err("PDS code without an end".into())
}

fn is_vertex(w: &[u32]) -> bool {
    w[0] >> 24 == 8 && w[0] & 0xff_0000 != 0 && w[1] & 0xffff_00ff == 0x0402_0000
}
fn is_draw(w: &[u32]) -> bool {
    // The primitive, bits 19 to 21, is 0 for points.
    w[0] & 0xff == 0x80 && w[1] >> 16 == 0x0600 && w[3] & 0x7f_ffff == 0x10 && w[5] & 0xffff == 0x20
}

/// The state items at `st` (`bytes` long), by header bit.
fn read_items(r: Rd, st: u64, bytes: usize) -> Result<(u32, Vec<Option<Vec<u32>>>), String> {
    let w = r(st, bytes / 4).ok_or("state block not in memory")?;
    let (mut at, mut v) = (1, vec![None; 32]);
    for b in (0..32).filter(|b| w[0] >> b & 1 == 1) {
        let n = item_words(b).ok_or_else(|| format!("state header {:08x} has bit {b}", w[0]))?;
        v[b] = Some(w.get(at..at + n).ok_or("state block shorter than its header")?.to_vec());
        at += n;
    }
    if 4 * at != bytes {
        return Err(format!("state header {:08x} is not {bytes:#x} bytes", w[0]));
    }
    Ok((w[0], v))
}

/// PDS code words from `a` to its end bit.
fn code(r: Rd, a: u64) -> Result<Vec<u32>, String> {
    let w = r(a, 16).ok_or_else(|| format!("PDS code at {a:#x} not in memory"))?;
    let n = w.iter().position(|x| x >> 28 == 0xf && x >> 26 & 1 == 1).ok_or_else(|| format!("no PDS program at {a:#x}: {:08x}", w[0]))?;
    Ok(w[..=n].to_vec())
}

/// Reads the pass whose stream starts at `stream`. What a pipeline brings (literals, state, programs' words) is taken from the
/// first draw that uses it; the caller finds out whether that explains its later draws by building the pass.
/// An error that starts with "memory" means the recorded memory no longer holds the stream's data (iOS reuses its buffers).
pub fn read(r: Rd, stream: u64) -> Result<Recorded, String> {
    // Who looks for passes in a memory finds an end word in many places.
    read_any(r, stream).and_then(|x| if x.pass.draws.is_empty() { Err("no stream starts here, or one without a draw".into()) } else { Ok(x) })
}

/// [`read`], and a pass without a draw: the end word alone (capempty).
pub fn read_any(r: Rd, stream: u64) -> Result<Recorded, String> {
    let get = |i: usize, n: usize| r(stream + 4 * i as u64, n).ok_or_else(|| format!("stream word {i} not in memory"));
    let mem = |e: String| format!("memory: {e}");
    // A block of 6 words, or the same at the next 2 KiB.
    let six = |i: &mut usize, ok: &dyn Fn(&[u32]) -> bool| -> Result<Vec<u32>, String> {
        let mut w = get(*i, 6)?;
        if !ok(&w) {
            *i = (*i / 512 + 1) * 512;
            w = get(*i, 6)?;
        }
        if !ok(&w) {
            return Err(format!("stream word {i} is no block of the known forms"));
        }
        *i += 6;
        Ok(w)
    };
    let mut p = Pass { pipes: vec![], draws: vec![], width: 0, height: 0, samples: 1, pass_words: vec![], prologue: None };
    let mut keys: Vec<Vec<u32>> = Vec::new();
    let mut items: Vec<Option<Vec<u32>>> = vec![None; 32];
    let mut at = Place { stream, consts: 0, pds_data: 0 };
    // The current push block; where the last draw's constants end; the first draw's constants if it has no push block.
    let (mut push_at, mut ends, mut base0) = (0u64, 0u64, 0u64);
    let (mut sc, mut vp) = ([0u32; 2], [0u32; 2]);
    let mut i = 0;
    let w = get(0, 14)?;
    if w[1] & 0xff00_0fff == 0x0100_0020 && w[3] == 0x0402_fe00 {
        at.consts = GEN + ((w[0] as u64) << 2);
        at.pds_data = PDS + w[6] as u64;
        let (_, it) = read_items(r, at.consts, (w[1] >> 12 & 0xfff) as usize).map_err(mem)?;
        items = it;
        p.prologue = Some(Prologue { stream: w, consts: 0, pds: 0 });
        i = 14;
    } else if w[1] == 0x0100_c020 {
        // A pass without a draw: the end word alone. Its constants begin with the term block (tri `r05_clear`, cap27 to cap29 `*_clr`).
        at.consts = GEN + ((w[0] as u64) << 2);
    } else if w[..2] != [0x0800_0000, 0x0480_0000] {
        return Err("no stream starts here".into());
    }
    loop {
        let w = get(i, 2)?;
        if w[1] == 0x0100_c020 {
            break;
        }
        if get(i, 4)?[3] == 0x0402_fe00 {
            return Err("vendor's internal draw inside the stream".into());
        }
        let mut j = i;
        let h = match six(&mut j, &|w| w[0] == 0x0800_0000 && w[1] == 0x0480_0000 || w[1] == 0x0100_c020)? {
            w if w[1] == 0x0100_c020 => {
                i = j - 6;
                break;
            }
            w => w,
        };
        i = j;
        let k = p.draws.len();
        let mut rects = Vec::new();
        let f = get(i, 2)?;
        if f[0] <= 1 && f[1] == 0x0900_0000 {
            i += 1;
            loop {
                let w = get(i, 4)?;
                if w[0] != 0x0900_0000 {
                    break;
                }
                rects.push([w[1], w[2]]);
                if k == 0 && w[3] != 1 {
                    p.samples = w[3].trailing_ones();
                }
                i += 4;
            }
            if get(i, 2)? == [0x0800_0000, 3] {
                i += 2;
            }
            if get(i, 1)? != [0x0a00_0000] {
                return Err(format!("stream word {i}: no state after the rectangles"));
            }
            i += 1;
        }
        match (f[0], &rects[..]) {
            (_, []) if k > 0 => {}
            (0, [a]) => sc = *a,
            (1, [b]) => vp = *b,
            (0, [a, b]) => (sc, vp) = (*a, *b),
            _ if k == 0 => return Err("no stream starts here (the rest of an older one)".into()),
            _ => return Err(format!("draw {k}: {} rectangles, form {}", rects.len(), f[0])),
        }
        let w = get(i, 2)?;
        i += 2;
        if w[1] & 0xff00_0fff != 0x0100_0020 {
            return Err(format!("stream word {i}: state word {:08x}", w[1]));
        }
        let st = GEN + ((w[0] as u64) << 2);
        let (_, it) = read_items(r, st, (w[1] >> 12 & 0xfff) as usize).map_err(mem)?;
        for (o, n) in items.iter_mut().zip(it) {
            if n.is_some() {
                *o = n;
            }
        }
        let v = six(&mut i, &is_vertex)?;
        let d = six(&mut i, &is_draw)?;
        // Programs and their data.
        let item = |b: usize| items[b].as_ref().map(|x| x[0]).ok_or_else(|| mem(format!("no state item {b}")));
        let vcode = code(r, PDS + ((v[2] & 0xff_ffff) as u64) * 16).map_err(mem)?;
        let n = ((v[3] >> 1 & 0x3f) as usize * 4).checked_sub(vfetch::PRELOAD).ok_or("memory: vertex PDS data without a size")?;
        let mut vdata = r(PDS + v[4] as u64, n).ok_or("memory: vertex PDS data")?;
        // The block ends with the USC start its last DOUT names; that DOUT's own control word is 0.
        let e = *vcode.last().unwrap();
        let used = (2 * (e >> 3 & 0x7f) as usize + 2).checked_sub(vfetch::PRELOAD).filter(|u| *u >= 2).ok_or("memory: a vertex start among the preloaded words")?;
        let ctrl = ((e >> 10 & 0xff) as usize / 2).checked_sub(vfetch::PRELOAD);
        if used > n || vdata[used - 2] >> 28 != 0 || ctrl.is_none_or(|c| vdata.get(c) != Some(&0)) {
            return Err(mem(format!("vertex PDS data {vdata:08x?}, code {vcode:08x?}")));
        }
        vdata.truncate(used);
        let fetch = vfetch::layout(&vcode, &vdata).map_err(mem)?;
        let shdata = r(PDS + h[4] as u64, 16).ok_or("memory: shared PDS data")?;
        let (sd, su) = dout(&code(r, PDS + ((h[2] as u64) << 4)).map_err(mem)?, &shdata).map_err(mem)?;
        let ed = item(8)?;
        let e = r(0xed_0000_0000 + 16 * (ed & 0xfff) as u64, 4).ok_or("memory: 0xed entry")?;
        if e[0] == 0 {
            return Err(mem(format!("0xed entry {ed:#x} is empty")));
        }
        let fs = item(7)?;
        let (fd, fu) = if e[1] == 0 {
            (vec![], None)
        } else {
            let fcode = code(r, PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80).map_err(mem)?;
            dout(&fcode, &r(PDS + fs as u64, 32).ok_or("memory: fragment PDS data")?).map_err(mem)?
        };
        // The draw's own constants are the DMA sources below its state: parts of its push block, then its literal blocks.
        let mut own: Vec<(u64, u64)> = sd.iter().chain(&fd).filter(|x| x.0 >= GEN && x.0 < st && st - x.0 < 0x1000).map(|x| (x.0, 4 * (x.1 & 0xfff) as u64)).collect();
        own.sort();
        own.dedup();
        let bytes = (w[1] >> 12 & 0xfff) as u64;
        let mut push = None;
        let la: Vec<(u64, u64)> = if push_at != 0 && own.iter().any(|x| x.0 >= push_at && x.0 < push_at + 0x100) {
            own.into_iter().filter(|x| x.0 >= push_at + 0x100).collect()
        } else if ends != 0 && own.first().is_some_and(|x| x.0 >= ends && x.0 < ends + 0x100) {
            // A draw's constants follow the last draw's.
            push_at = ends;
            push = Some(r(ends, 64).ok_or_else(|| mem(format!("draw {k}: the push block at {ends:#x}, behind the last draw's constants")))?);
            own.into_iter().filter(|x| x.0 >= ends + 0x100).collect()
        } else {
            // Rule C1 finds the push block's start: 0x100 before the first literal (or the state), with every literal block and the state
            // where the rule puts it. The fewest sources in the push block that fit.
            let fits = |from: u64, l: &[(u64, u64)]| {
                let mut c = Bump { base: from, at: from };
                l.iter().all(|x| c.take(x.1) == Ok(x.0)) && c.take(bytes) == Ok(st)
            };
            let split = (1..=own.len()).find_map(|i| {
                let next = own.get(i).map_or(st, |x| x.0);
                let base = next - 0x100;
                // A push block lies in memory. One of ours whose second part ends just where a literal begins fits a start before the constants as well (our corner rim as a pass's first draw).
                (base % 16 == 0 && base <= own[0].0 && own[i - 1].0 < next && fits(next, &own[i..]) && r(base, 64).is_some()).then_some((i, base))
            });
            // Else a literal or the state moved to the next 2 KiB, and only a program that reads the first push word tells the start. Without the
            // fragment program's sources too: a first draw can reuse the data block of the last pass, which names that pass's constants.
            let split = split.or_else(|| {
                let mut only: Vec<u64> = sd.iter().map(|x| x.0).filter(|&a| own.iter().any(|x| x.0 == a)).collect();
                only.sort();
                [own.first().map(|x| x.0), only.first().copied()].into_iter().flatten().find_map(|base| {
                    let i = own.partition_point(|x| x.0 < base + 0x100);
                    let mut c = Bump { base, at: base };
                    (base % 16 == 0 && c.take(0x100) == Ok(base) && fits(c.at, &own[i..])).then_some((i, base))
                })
            });
            let near = own.first().map_or(st, |x| x.0);
            match split {
                Some((i, base)) => {
                    push_at = base;
                    push = Some(r(base, 64).ok_or_else(|| mem(format!("draw {k}: the push block at {base:#x}, before the state {st:#x}, for sources {sd:x?} {fd:x?}")))?);
                    own.split_off(i)
                }
                // Nobody reads a push block.
                None if fits(near, &own) => {
                    if k == 0 {
                        base0 = near;
                    }
                    own
                }
                None => return Err(mem(format!("constants {own:x?} before the state {st:#x}"))),
            }
        };
        let in_push = |a: u64| push_at != 0 && a >= push_at && a < push_at + 0x100;
        let to = |l: &[(u64, u32)]| l.iter().map(|&(a, c)| Dma {
            src: match la.iter().position(|x| x.0 == a) {
                Some(i) => Src::Lit(i),
                None if in_push(a) => Src::Push((a - push_at) as u32),
                None => Src::Va(a),
            },
            reg: c >> 13 & 0xfff,
            words: c & 0xfff,
        }).collect::<Vec<_>>();
        let lits = la.iter().map(|&(a, n)| r(a, n as usize / 4)).collect::<Option<Vec<_>>>().ok_or("memory: literals")?;
        let ispctl = item(0)?;
        let stencil = if ispctl >> 18 & 1 == 1 { Some([item(2)?, item(4)?]) } else { None };
        let state = State { ispctl, ispa: item(1)?, stencil, ed,
            outputs: item(17)?, varyings: item(18)?, item21: item(21)? };
        let key = vec![h[2], h[3], v[0], v[1], v[2], v[3], state.ispctl, state.ispa, ed, state.outputs, state.varyings, state.item21];
        let key: Vec<u32> = key.into_iter().chain(stencil.into_iter().flatten()).collect();
        let pipe = keys.iter().position(|x| *x == key).unwrap_or_else(|| {
            keys.push(key);
            p.pipes.push(Pipeline { shared: [h[2], h[3]], vertex: [v[0], v[1], v[2], v[3]], vertex_data: vdata.clone(), fetch: fetch.clone(),
                shared_dma: to(&sd), shared_usc: su, frag_dma: to(&fd), frag_usc: fu, lits, state });
            p.pipes.len() - 1
        });
        // Records.
        let rec = r(GEN + ((d[4] as u64) << 2), 8).ok_or("memory: draw record")?;
        let (index, dw) = match d[3] >> 23 {
            1 => (None, &rec[..4]),
            2 => (Some(Index { va: rec[0] as u64 | (rec[1] as u64) << 32, bits: match rec[3] { 0 => 16, 1 => 32, x => return Err(mem(format!("index record size {x}"))) } }), &rec[4..]),
            x => return Err(format!("{x} records")),
        };
        let topology = [Topology::Triangles, Topology::Strip, Topology::Lines, Topology::Points].into_iter()
            .find(|&t| topology_words(t, index).is_ok_and(|w| w == [d[0], d[1], d[5]]))
            .ok_or_else(|| format!("draw words {:08x} {:08x} {:08x}", d[0], d[1], d[5]))?;
        let e = GEN + ((d[2] as u64) << 3) + 0x10;
        ends = if e % CHUNK + 0x100 > CHUNK { e.next_multiple_of(CHUNK) } else { e };
        let rect = |w: [u32; 2]| Rect { x: w[0] & 0xffff, y: w[1] & 0xffff, w: (w[0] >> 16) - (w[0] & 0xffff), h: (w[1] >> 16) - (w[1] & 0xffff) };
        let vi: [u32; 6] = items[11].clone().ok_or("memory: no viewport")?.try_into().unwrap();
        if k == 0 {
            let vs = PDS + v[4] as u64;
            let first = if push.is_some() { push_at } else { base0 };
            match &mut p.prologue {
                Some(g) => (g.consts, g.pds) = (first.wrapping_sub(at.consts), vs.wrapping_sub(at.pds_data)),
                None => (at.consts, at.pds_data) = (first, vs),
            }
        }
        p.draws.push(Draw { pipe, push, buffers: vfetch::read(&fetch, &vdata).map_err(mem)?, topology, index, count: dw[0], instances: dw[1], first: dw[2],
            base_vertex: dw[3] as i32, scissor: rect(sc), viewport: Viewport { item: vi, rect: vp } });
    }
    if p.draws.is_empty() && p.prologue.is_some() {
        return Err("only the vendor's internal draw".into());
    }
    let term = GEN + ((get(i, 1)?[0] as u64) << 2);
    let t = r(term, 2).ok_or("memory: term block")?;
    if t[0] != 0x0200_0000 {
        return Err(mem(format!("term block {:08x}", t[0])));
    }
    // Word 1 is ceil(size / 32) - 1 per axis; the pass's exact size is not in the stream.
    (p.width, p.height) = (32 * ((t[1] >> 18) + 1), 32 * ((t[1] & 0x3ffff) + 1));
    Ok(Recorded { pass: p, at, stream_words: i + 2 })
}
