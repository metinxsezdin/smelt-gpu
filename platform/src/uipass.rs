//! One of iOS's own UI passes as a job of ours: a plain description of the pass ([`Ui`]) to the finished memory of the job ([`build`]),
//! and the check every job must pass before it is submitted ([`check`]).
//!
//! The job is pm4's (the only iOS-layout job that ran, `iosgpu::IosBase`) with the pass's own draws: `manydraws::Programs` gives the
//! vendor's programs, `pushbind` each draw's push block, `smelt_cmd::multi` the stream, `passes::ios_pass_atts` the pass's words.
//! Everything the pass reads is copied into memory of the job, so the job is one `Snapshot` and nothing else.
//!
//! - **Target.** The linear 780x1740 one that ran, or one of 832x1792 for a pass that does not fit ([`target_for`]). A smaller pass draws into its
//!   corner: its viewport and scissor are its own.
//! - **RGBA16F as colour 0**, with RGBA16F behind it and nothing else, loaded or cleared (all of iOS's, and what capui1 `h_*` captured), or alone. The
//!   job is the BGRA8 one but for the target's own words, the stored tile word and its format, and, loaded, the background's ([`HALF_LOAD`]).
//! - **Attachments.** Always a pass of 4 tile words, as pm4's (but for [`RGBA8`]'s). Which of them is colour 0 the pipelines say ([`Pipe::colour0`]): the vendor keeps
//!   it at word 2 where RGBA16F lies behind it, at 0 where it is alone. The end-of-tile program stores that word. (The first run, ui1, stored
//!   word 0 of a pass whose programs wrote word 2: a picture of zeros.)
//! - **Load.** The earlier contents go into the target before the submit, and the background program becomes the vendor's reload program of
//!   that layout ([`Reload`]; capshare1 `p3_ld_780x1740`: every word as we build it).
//!
//! No iDroid type here: `uilive` translates the record.

use std::collections::BTreeMap;
use std::sync::Arc;

use smelt_cmd::draws::Rect;
use smelt_cmd::multi::{self, Index, Place, Src, Topology, Viewport};
use smelt_cmd::passes::{self, IosLoad, LoadOp};
use smelt_cmd::snap::{Buf, Snapshot};
use smelt_cmd::desc::Format;
use smelt_cmd::{mtlstate, texstate, vfetch, Desc};

use crate::iosgpu::{assemble_in, IosBase};
use crate::manydraws::{self, Arena, Compiled, Programs};
use crate::{uimips, uipool};
use crate::pvrexec::{pass_limit_n, MAX_IOS_DRAWS_PER_PASS, MAX_TRIANGLES_PER_PASS};
use crate::pvrexec::DEPTH_AT;
use crate::pushbind::{self, Bound, Handle, Kind, Push, Stage};
use crate::vcown::{VendorFound, SAMPLER_ARRAYS};

/// The target every pass is drawn into.
pub const TARGET: (u32, u32) = (780, 1740);
/// `MTLPixelFormatBGRA8Unorm`: colour attachment 0 of the UI passes.
pub const BGRA8: u64 = 80;
/// `MTLPixelFormatRGBA8Unorm`: the display's own pass, colour 0 alone with undefined contents, as it ran in shadow110: one tile word. The
/// target's words follow from the format (`ReplayKicker`).
pub const RGBA8: u64 = 70;
/// `MTLPixelFormatRGBA16Float`.
pub const RGBA16F: u64 = 115;
/// The target of passes that are larger than [`TARGET`]: the size of iOS's own largest pictures. capui1 `h_832x1792_ld` has the vendor's words for it.
pub const WIDE: (u32, u32) = (832, 1792);
/// The bytes of the largest target.
pub const ROOM: usize = WIDE.0 as usize * WIDE.1 as usize * 8;

/// The target a pass of this size is drawn into.
pub fn target_for(width: u32, height: u32) -> (u32, u32) {
    if width <= TARGET.0 && height <= TARGET.1 { TARGET } else { WIDE }
}

/// Colour 0's format as `smelt_cmd` calls it.
pub fn target_format(mtl: u64) -> Option<Format> {
    Some(match mtl { BGRA8 => Format::Bgra8, RGBA8 => Format::Rgba8, RGBA16F => Format::Rgba16f, _ => return None })
}

const GEN: u64 = 0x80_0000_0000;
pub(crate) const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;
const IND: u64 = 0xed_0000_0000;
pub(crate) const STREAM: u64 = 0xeb_0000_2000;
const MASK40: u64 = 0xff_ffff_ffff;
/// The images' array (metal2vulkan set 1, binding 0): 0x20 bytes an element. Ours are 2 to 127, in its first page: 0 and 1 are pm4's own
/// entries, of its partial render.
pub(crate) const IMAGES: u64 = 0xf0_4001_0000;
pub(crate) const IMAGE_FIRST: usize = 2;
const IMAGES_MOST: usize = 0x80 - IMAGE_FIRST;
/// The second planes' array (metal2vulkan set 2, binding 0): the RG8 plane of a two-plane texture lies at the element its first has in [`IMAGES`]. A place the
/// vendor had it at (capui2 `p_*`), of one page here. The pixel program of a compile that reads one loads the array's address >> 4 as a constant.
pub(crate) const PLANES: u64 = 0xf0_40c7_0000;
/// `MTLPixelFormatRGB8_444_2P`: a plane of a byte a texel, and one of two, both of the texture's size.
pub const TWO_PLANES: u32 = 542;
/// Ours in the sampler arrays are 1 to 255, in their first page; a shader's own samplers lie near element 4000.
const SAMPLERS_MOST: usize = 0xff;

/// Memory of the job, clear of pm4's buffers, the target, the GPU-only buffers (`check` holds that) and the imports' window.
const CONSTS_VA: u64 = 0x80_1000_0000;
const CONSTS_END: u64 = 0x80_1100_0000;
pub(crate) const DATA_VA: u64 = 0x80_1100_0000;
/// Where a job's first buffer lies.
pub const DATA: u64 = DATA_VA;
const DATA_END: u64 = 0x80_4000_0000;
/// PDS data goes behind the base pass's own, in the same buffer.
const PDS_DATA: (u64, u64) = (0xda_0002_1000, 0xda_0004_0000);
/// Programs: PDS and USC code in buffers of their own, 0xed entries the base leaves zero (pm4 has 0 to 0xd1), below 0x1a9: iOS's own passes name
/// entries up to 0x1a8, and how wide the state word's index is was not measured. Its PDS code goes up to 0xda00454580. That is room for some 215
/// pipelines; then those not used for longest make room (`Programs::release`): all2 had 214.
pub const ARENA: Arena = Arena { pds: (0xda_0010_0000, 0xda_0020_0000), usc: (0xe0_0040_0000, 0xe0_0060_0000), entries: (0xd2, 0x1a9) };
const FLAGS: u64 = 0x333;
/// The most bytes in one buffer (`render` takes no larger one).
const PART: u64 = 0x10_0000;
/// The most bytes a pass may read.
pub const DATA_MOST: u64 = 0x600_0000;

/// A pipeline as a session keeps it.
#[derive(Clone, Debug)]
pub struct Pipe {
    /// metal2vulkan's description of its push block.
    pub push: Push,
    pub compiled: Compiled,
    /// The driver's constants its programs load (`manydraws::needs`): address, words.
    needs: Vec<(u64, Vec<u32>)>,
    /// Where among them the address of the second planes' array is, in a compile that reads one ([`second_array`]).
    planes: Option<u64>,
    /// The process's sampler arrays when it was compiled. Shared: a pass's description has its pipelines by value, and these are pages.
    samplers: Arc<Vec<Buf>>,
    /// The tile word its pixel program has colour 0 in (`vcown::colour0`); None: not in the compile's dump.
    pub colour0: Option<u32>,
    /// Our program, where it took the place of the vendor's (`uiown`).
    pub own: Option<Arc<crate::uiown::Placed>>,
    /// The pipeline's id in the log and whose fragment program it has (`uiown::report`).
    pub told: Option<String>,
    /// Our vertex program, likewise (`uivert`).
    pub vert: Option<Arc<crate::uivert::Placed>>,
    /// The 0xed entry its lines use, if they have one ([`Pipes::lines`]).
    pub lines: Option<u32>,
}

/// See [`Pipes::print`].
pub type Print = [u8; 32];

/// Compiles kept for a session: their programs placed once.
pub struct Pipes {
    pub(crate) programs: Programs,
    /// `SMELT_UI_OWN=1`.
    pub(crate) own: Option<crate::uiown::Own>,
    /// `SMELT_UI_VERT`.
    pub(crate) vert: Option<crate::uivert::Vert>,
    /// The most triangles of a pass, instances counted: [`TRIANGLES_MOST`] unless a run asks for fewer.
    pub triangles: u64,
}

/// No switch goes above this: iOS's largest pass has 3,238. Nothing of ours holds a partial render (UI-PASSES-PLAN, "Over 1000 triangles"), so
/// a pass must stay well inside the parameter memory: 2.3 MiB before it first grows, against 0.73 MiB for 4,000 triangles of separate corners
/// with 16 words each (the most of a recorded pipeline), and what their lists take. Shown on the phone (tria1 to tria3, 2026-12-24): 42 passes of 1,212 to
/// 3,238 triangles, all equal, with up to 0.39 MiB of corners and 2.2 million tiles in the draws' scissors; all of one kind (`path_cubic`, `path_rect`,
/// `path_blit`), and none slower than smaller passes. The older paths keep [`MAX_TRIANGLES_PER_PASS`].
pub const TRIANGLES_MOST: u64 = 4000;

impl Default for Pipes {
    fn default() -> Self {
        Pipes { programs: Programs::new(ARENA), own: None, vert: None, triangles: TRIANGLES_MOST }
    }
}

impl Pipes {
    /// The pipeline of a scratch draw (`vcown::find_programs`) described by `push`.
    pub fn add(&mut self, f: &VendorFound, push: Push) -> Result<Pipe, String> {
        let compiled = self.programs.add(f)?;
        let places = compiled.places.clone();
        self.described(f, push, compiled).inspect_err(|_| self.programs.release(&places))
    }

    /// A name for all we give the GPU of `pipe` (SHA-256): every block of the vendor's and of ours by address and words, as [`Programs::blocks`] holds them now, and
    /// whatever else the pipeline is described by. Two pipelines of the same functions have two, and so has one that is placed elsewhere, or was damaged as it was
    /// placed. It is of our own list, which is written to the slots: a slot whose memory changed afterwards is not seen. None: a block is not
    /// where it was placed, so nothing can be said of the pipeline.
    pub fn print(&self, pipe: &Pipe) -> Option<Print> {
        use sha2::Digest;
        // No `..`: a new field has to be put in here, too. `told` is a name for the log alone.
        let Pipe { push, compiled, needs, planes, samplers, colour0, own, told: _, vert, lines } = pipe;
        let mut h = sha2::Sha256::new();
        let mut words = |va: u64, w: &[u32]| {
            h.update(va.to_le_bytes());
            h.update((w.len() as u64).to_le_bytes());
            w.iter().for_each(|x| h.update(x.to_le_bytes()));
        };
        let mut at: Vec<u64> = compiled.places.clone();
        if let Some(o) = own {
            at.extend([o.entry.0, o.start.0, o.program.0]);
            // One that iterates nothing has no such block: then there is none to look for, and it can be proved like any other.
            at.extend((!o.iterators.1.is_empty()).then_some(o.iterators.0));
            at.extend(o.data.iter().map(|(_, d)| d.0));
        }
        if let Some(o) = vert { at.extend(o.places()) }
        for a in at {
            let (va, w) = self.programs.blocks.iter().find(|(b, _)| *b == a)?;
            words(*va, w);
        }
        needs.iter().for_each(|(va, w)| words(*va, w));
        samplers.iter().for_each(|b| words(b.va, &b.words));
        h.update(format!("{push:?} {compiled:?} {planes:?} {colour0:?} {own:?} {vert:?} {lines:?}"));
        Some(h.finalize().into())
    }

    /// Gives `pipe` an entry of the 0xed table for its lines, beside the one its triangles use: bits 8 and 9 of word 2 are 2 there, where a triangle's are 1
    /// (capui2 and capui7: 20 captures of lines, with 3 programs; everything else in it is the same). Programs whose triangles have another value there, those
    /// that sample with a bias, were not captured with lines.
    pub fn lines(&mut self, pipe: &mut Pipe) -> Result<(), String> {
        if pipe.own.is_some() {
            return Err("refused: ui-lines: the pixel program is ours, and has no such entry".into());
        }
        let at = IND + 16 * (pipe.compiled.pipeline.state.ed & 0xfff) as u64;
        let e = self.programs.blocks.iter().find(|b| b.0 == at).and_then(|b| b.1.first_chunk::<4>()).ok_or("refused: ui-lines: the entry is not placed")?;
        if e[2] >> 8 & 3 != 1 {
            return Err(format!("refused: ui-lines: no lines were captured with an entry of {:08x}", e[2]));
        }
        let to = self.programs.place_entry([e[0], e[1], e[2] ^ 0x300, e[3]])?;
        pipe.compiled.places.push(to);
        pipe.lines = Some(((to - IND) / 16) as u32);
        Ok(())
    }

    /// `pipe` is used no more: others may get its programs' room.
    pub fn drop(&mut self, pipe: &Pipe) {
        self.programs.release(&pipe.compiled.places);
        if let Some(o) = &pipe.own {
            self.programs.release(&[o.entry.0, o.start.0, o.iterators.0, o.program.0]);
            if let Some((_, d)) = &o.data { self.programs.release(&[d.0]) }
        }
        if let Some(o) = &pipe.vert { self.programs.release(&o.places()) }
    }

    fn described(&self, f: &VendorFound, push: Push, compiled: Compiled) -> Result<Pipe, String> {
        // The description is of this very program: each stage loads the bytes it names.
        let p = &compiled.pipeline;
        let first = |d: &[multi::Dma]| d.iter().find_map(|d| match d.src { Src::Push(o) => Some((o as u64, d.words)), _ => None });
        let at = pushbind::locate(&push, first(&p.shared_dma), first(&p.frag_dma)).map_err(|e| e.to_string())?;
        if at.block != 0 {
            return Err(format!("push-other-program: the programs' push block starts at +{:#x}", at.block));
        }
        // A program that leaves out its first fields says less of whose it is: then the block itself must be this description's.
        if at.short {
            pushbind::scratch_block(&push, &compiled.push).map_err(|e| e.to_string())?;
        }
        let needs = manydraws::needs(p).into_iter().map(|(a, bytes)| {
            let b = f.bufs.iter().find(|b| b.va <= a && a + bytes as u64 <= b.va + 4 * b.words.len() as u64)
                .ok_or_else(|| format!("refused: the driver's constants at {a:#x} are not in the compile"))?;
            let at = ((a - b.va) / 4) as usize;
            Ok((a, b.words[at..at + bytes as usize / 4].to_vec()))
        }).collect::<Result<Vec<_>, String>>()?;
        let planes = second_array(&p.frag_dma, &needs)?;
        if p.fetch.bindings.len() != push.bindings.len() {
            return Err(format!("refused: the vertex program fetches {} buffers, the pipeline describes {}", p.fetch.bindings.len(), push.bindings.len()));
        }
        Ok(Pipe { push, compiled, needs, planes, samplers: Arc::new(f.samplers.clone()), colour0: f.colour0, own: None, told: None, vert: None, lines: None })
    }
}

/// Where a pixel program's constants have the address of the second planes' array: a word of its own from the driver's memory whose value names, >> 4, an array
/// in the heap of texture states that is none of set 1's (capui2: set 1's words come together, set 2's one behind them). None: it reads no second plane.
fn second_array(dmas: &[multi::Dma], needs: &[(u64, Vec<u32>)]) -> Result<Option<u64>, String> {
    let arrays = [IMAGES, SAMPLER_ARRAYS[0], SAMPLER_ARRAYS[1], SAMPLER_ARRAYS[2]];
    let mut found = dmas.iter().filter_map(|d| match d.src { Src::Va(a) if d.words == 1 => Some(a), _ => None }).filter(|a| {
        let w = needs.iter().find(|n| n.0 == *a).and_then(|n| n.1.first());
        w.is_some_and(|&w| { let at = 0xf0 << 32 | (w as u64) << 4; w >> 24 == 4 && at & 0xffff == 0 && !arrays.contains(&at) })
    });
    let one = found.next();
    if found.any(|a| Some(a) != one) { return Err("refused: ui-planes: the pixel program loads two arrays that set 1 does not have".into()) }
    Ok(one)
}

/// A texture the pass samples: rows without gaps, of level 0 alone or of every level, one behind the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// `MTLPixelFormat`.
    pub format: u32,
    /// Red, green, blue, alpha: `MTLTextureSwizzle` (0 zero, 1 one, 2 red .. 5 alpha).
    pub swizzle: [u32; 4],
    pub width: u32,
    pub height: u32,
    /// metal2vulkan's word of it.
    pub word: u32,
    /// The levels in `bytes`. More than 1: the job holds them in the vendor's layout (`uimips`), not in rows. A view that starts at a later level
    /// is a texture of its own here, of that level's size: so Metal names it, and so the hook copies it.
    pub levels: u32,
    pub bytes: Arc<Vec<u8>>,
}

impl Texture {
    /// A texel's bytes; 0 for a format without rows.
    pub fn texel_bytes(&self) -> u64 {
        texel_bytes(self.format).unwrap_or(0) as u64
    }
}

/// A sampler state: its entries as the process has them now in its three arrays ([`SAMPLER_ARRAYS`]), and metal2vulkan's word of it.
/// Not the arrays of a compile: those are as old as the compile, and a sampler made since is not in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub entries: [[u32; 4]; 3],
    pub word: u32,
}

/// What an element of the arrays holds until a sampler is made there (all dumps).
pub const NO_SAMPLER: [u32; 2] = [0xfe00_0fff, 0x0012_401f];

/// A bound buffer: which one, and the bind offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bind {
    pub buffer: usize,
    pub offset: u64,
}

#[derive(Clone, Debug)]
pub struct Draw {
    pub pipe: usize,
    pub buffers: BTreeMap<(Stage, u32), Bind>,
    pub textures: BTreeMap<(Stage, u32), usize>,
    pub samplers: BTreeMap<(Stage, u32), usize>,
    pub topology: Topology,
    /// Buffer and byte offset of the first index, and its bits.
    pub index: Option<(Bind, u32)>,
    pub count: u32,
    pub instances: u32,
    /// First vertex (without indices).
    pub first: u32,
    pub base_vertex: i32,
    pub scissor: Rect,
    /// The viewport's size; its origin is 0, 0.
    pub viewport: (u32, u32),
}

/// The programs a loading pass needs beside pm4's: vendor code, taken at run time from files next to pm4's (never in git). By colour 0's
/// format and the tile word they put the earlier picture in, which must be the one the pass's pipelines have colour 0 in.
///
/// Both load colour 0 through the target's state and clear RGBA16F and R32F, from the same four words: `reload3.bin` is capshare1's
/// (`p3_ld_*`: colour 0 at word 0); `reload2.bin` is iOS's own, of the layout its pipelines are compiled for (word 2), in the grabs of three boots.
/// They have the same fetch, word for word, and differ in the tile words they write; the descriptor that starts each has the same second word.
/// `reload0_rgba16f.bin` (capui1 `h_*_ld`, cap21, and iOS's in the grabs) loads RGBA16F into words 0 and 1 and clears the RGBA16F behind it. It has
/// the same fetch and word 0 as `reload3.bin`: only [`HALF_LOADER`] tells the two apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reload(pub BTreeMap<(u64, u32), Vec<u32>>);

/// The one program of [`RGBA16F`]: how many words, and the first after the fetch. What the word's bits say is not decoded.
const HALF_LOADER: (usize, u32) = (15, 0x8012_4a6a);

/// The fetch both start with: the target's state from the first word, the pixel's own texel.
const RELOAD_FETCH: [u32; 8] = [0x4301_e1e0, 0xd091_a13a, 0x3380_303e, 0x4240_0008, 0x820d_0100, 0x8001_01dc, 0x0000_029c, 0x8004_0000];

impl Reload {
    /// The files `dir` has; None where it has no good one.
    pub fn read(dir: &std::path::Path) -> Option<Reload> {
        let at = [(BGRA8, 0, "reload3.bin"), (BGRA8, 2, "reload2.bin"), (RGBA16F, 0, "reload0_rgba16f.bin")].into_iter().filter_map(|(format, word, name)| {
            let b = std::fs::read(dir.join(name)).ok()?;
            let w: Vec<u32> = b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
            (b.len() % 4 == 0 && Reload::loads(&w) == Some((format, word))).then_some(((format, word), w))
        }).collect::<BTreeMap<_, _>>();
        (!at.is_empty()).then_some(Reload(at))
    }

    /// The format such a program loads and the tile word it puts the picture in, from its first tile write (`passes::tile_write`, one word); None:
    /// not such a program, or not one whole program.
    pub fn loads(w: &[u32]) -> Option<(u64, u32)> {
        let whole = w.len() <= 19 && w.iter().position(|&x| x == 0x8000_031c) == Some(w.len().checked_sub(1)?);
        let write = *w.get(8).filter(|_| whole && w[..8] == RELOAD_FETCH)?;
        let format = if (w.len(), write) == HALF_LOADER { RGBA16F } else { BGRA8 };
        Some((format, (write >> 18 & 1) << 1 | write >> 19 & 1))
    }
}

/// Depth32Float_Stencil8, the one format of a depth and stencil buffer that was captured with colours behind colour 0.
pub const DEPTH_STENCIL: u64 = 260;

/// The depth and stencil buffer of a pass, cleared and not stored: the clear depth's bits and the clear stencil value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depth {
    pub clear: u32,
    pub stencil: u8,
}

/// The 3D command's words of a depth and stencil buffer: (offset, the bits they are, the words). capui1 `z_*`, capui2 `d_*`, `f_*`: 11 sizes; +0x34 of
/// 0, 0.25, 0.5 and 1.0, +0x38 of 0, 1, 90 and 255.
fn depth_words(target: (u32, u32), d: Depth) -> Vec<(usize, u32, u32)> {
    let (wp, hp) = (target.0.next_power_of_two(), target.1.next_power_of_two());
    let sides = (wp.trailing_zeros() as u64) << 24 | (hp.trailing_zeros() as u64) << 29 | 0x40_0000;
    let (lo, hi, bytes) = (DEPTH_AT.0 as u32, (DEPTH_AT.0 >> 32) as u32, wp * hp * 8);
    let mut v = vec![(0x34, !0, d.clear), (0x38, 0xff, d.stencil as u32), (0x60, !0, 0x46_0000)];
    v.extend([0xb8, 0xc0, 0xc8, 0xd0].into_iter().flat_map(|o| [(o, !0, lo), (o + 4, !0, hi)]));
    v.extend([(0xe0, !0, sides as u32), (0xe4, !0, (sides >> 32) as u32), (0xe8, !0, target.1 - 1), (0xec, !0, target.0 - 1)]);
    v.extend([(0x220, 0x180, 0x180), (0x224, !0, bytes), (0x228, !0, bytes)]);
    v
}

/// What a draw asks of depth and stencil, as its state items have it (capui2 `d_*`, 215 of 215 draws): the bits [`Test::ITEM1`] of item 1, and
/// items 2 and 4, which are the same, with the stencil test on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Test {
    pub item1: u32,
    pub stencil: Option<u32>,
}

impl Test {
    /// The reference, the depth comparison, and "depth is not written".
    const ITEM1: u32 = 0x002e_00ff;
    /// No test, nothing written: what every pipeline is compiled with.
    pub const NONE: Test = Test { item1: 0x002e_0000, stencil: None };
    /// The stencil test that lets all through and changes nothing.
    const ALWAYS: u32 = 7 << 25 | 0xffff;

    /// Metal's numbers, which are the hardware's. `stencil`: comparison, stencil failure, depth failure and pass operation, read and write mask.
    pub fn new(compare: u32, write: bool, stencil: Option<[u32; 6]>, reference: u32) -> Option<Test> {
        let small = |x: u32| x < 8;
        if !small(compare) || stencil.is_some_and(|s| !s[..4].iter().all(|&x| small(x))) {
            return None;
        }
        let item = stencil.map(|[c, sf, df, p, read, write]| write & 0xff | (read & 0xff) << 8 | p << 16 | df << 19 | sf << 22 | c << 25);
        let item1 = compare << 17 | (!write as u32) << 21 | if item.is_some() { reference & 0xff } else { 0 };
        Some(Test { item1, stencil: item })
    }
}

/// `ui` with a pipeline of its own for every state its draws have, `tests` by draw. How the vendor goes from a draw with the stencil test to one without
/// was not captured: a draw behind one that has it gets the one that does nothing. One before the first is as the vendor's (capui2 `d_ios`).
pub fn with_tests(mut ui: Ui, tests: &[Test]) -> Result<Ui, String> {
    if tests.is_empty() && ui.depth.is_none() {
        return Ok(ui);
    }
    if tests.len() != ui.draws.len() || ui.depth.is_none() {
        return Err(format!("refused: ui-depth: {} states for {} draws", tests.len(), ui.draws.len()));
    }
    let mut before = false;
    let mut made: Vec<(usize, Test)> = Vec::new();
    let mut pipes = Vec::new();
    for (d, t) in ui.draws.iter_mut().zip(tests) {
        let t = Test { stencil: t.stencil.or(before.then_some(Test::ALWAYS)), ..*t };
        before |= t.stencil.is_some();
        let i = match made.iter().position(|m| *m == (d.pipe, t)) {
            Some(i) => i,
            None => {
                let mut p = ui.pipes.get(d.pipe).ok_or("refused: ui-pipeline: no such pipeline")?.clone();
                let s = &mut p.compiled.pipeline.state;
                if s.ispctl >> 18 & 1 == 1 || s.stencil.is_some() || s.ispa & Test::ITEM1 != Test::NONE.item1 {
                    return Err(format!("refused: ui-depth: a compile with a test of its own ({:08x} {:08x})", s.ispctl, s.ispa));
                }
                // capui2 `d_frag`: a program that writes depth itself.
                if s.ispa >> 27 & 1 == 1 {
                    return Err("refused: ui-depth-output: the pixel program writes depth".into());
                }
                s.ispa = s.ispa & !Test::ITEM1 | t.item1;
                if let Some(x) = t.stencil {
                    s.ispctl |= 1 << 18;
                    s.stencil = Some([x; 2]);
                }
                pipes.push(p);
                made.push((d.pipe, t));
                made.len() - 1
            }
        };
        d.pipe = i;
    }
    ui.pipes = pipes;
    Ok(ui)
}

/// A pass, everything it reads included.
#[derive(Clone, Debug)]
pub struct Ui {
    pub width: u32,
    pub height: u32,
    /// Its depth and stencil buffer, where it has one ([`with_tests`] gives the draws their states).
    pub depth: Option<Depth>,
    /// Colour attachment 0: `MTLPixelFormat`.
    pub format: u64,
    /// It is loaded: the target holds its earlier contents before the submit.
    pub load: bool,
    /// Its earlier contents are nobody's (load action dontCare): the pass is cleared to [`UNDRAWN`], so what no draw touched shows.
    /// To draw in Vulkan's place set this false and `clear` to zeros: that is what the runtime leaves there.
    pub undefined: bool,
    /// What it is cleared to otherwise, as the tile holds it ([`clear_words`]).
    pub clear: [u32; 2],
    pub pipes: Vec<Pipe>,
    pub draws: Vec<Draw>,
    pub buffers: Vec<Arc<Vec<u8>>>,
    pub textures: Vec<Texture>,
    pub samplers: Vec<Sampler>,
}

/// A job as built, before the target's words are patched in (`ReplayKicker::finish`).
#[derive(Clone, Debug)]
pub struct Job {
    pub snap: Snapshot,
    /// What the stream must read back as.
    pub pass: multi::Pass,
    pub built: multi::Built,
    /// The buffers that are not pm4's: (address, bytes).
    pub ours: Vec<(u64, u64)>,
    /// The pass's own words as they must stay: background data, its fixed programs, the clear values.
    pub fixed: Vec<(u64, Vec<u32>)>,
    /// The tile word of colour 0 in this pass.
    pub colour0: u32,
    /// Each of `Ui::buffers`' and `Ui::textures`' address.
    pub buffers: Vec<u64>,
    pub textures: Vec<u64>,
}

/// A picture that lies in memory of its own beside the job (`uishared`): its GPU address, its memory's bytes, texels a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub va: u64,
    pub size: u64,
    pub row: u32,
    /// All the texture's levels, as [`uimips::place`] lays them: memory of ours that a session holds (`uisession::Beside::texels`), no other driver's.
    pub placed: bool,
}

/// What of a pass is not the job's own memory (`uishared`). Nothing, by default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outside {
    /// The target is as large as the pass, and not the corner of [`TARGET`].
    pub own_size: bool,
    /// By index into [`Ui::textures`]; their `bytes` are not looked at.
    pub textures: BTreeMap<usize, Span>,
    /// By index into [`Ui::buffers`], whose own bytes are then not looked at: where the GPU finds it, and where the CPU does.
    pub buffers: BTreeMap<usize, (u64, crate::uirings::Ring)>,
    /// The program areas only as far as programs lie in them, and a page more (`uisession`).
    pub tight: bool,
}

impl Outside {
    fn target(&self, ui: &Ui) -> (u32, u32) {
        if self.own_size { (ui.width, ui.height) } else { target_for(ui.width, ui.height) }
    }
    /// The memories, each once: two textures may be one.
    fn spans(&self) -> Vec<(u64, u64)> {
        let mut v: Vec<_> = self.textures.values().map(|s| (s.va, s.size)).chain(self.buffers.values().map(|(va, r)| (va - r.offset, r.block.len() as u64))).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    /// The same places, without a hold of iOS's memory.
    fn places(&self) -> Outside {
        Outside { buffers: self.buffers.iter().map(|(i, (va, r))| (*i, (*va, r.place()))).collect(), ..self.clone() }
    }
    /// The bytes of the pass's buffer `i`.
    fn len(&self, ui: &Ui, i: usize) -> Option<u64> {
        self.buffers.get(&i).map(|b| b.1.len).or_else(|| ui.buffers.get(i).map(|b| b.len() as u64))
    }
    /// Whether these bytes are one buffer's of those that stay where they are. Only what a draw reads as data may lie there (`check_beside`), nothing else of the job.
    fn holds(&self, a: u64, n: u64) -> bool {
        self.buffers.values().any(|(va, r)| a >= *va && a.checked_add(n).is_some_and(|e| e <= va + r.len))
    }
    /// The words at `a` in the buffers that stay where they are.
    fn read(&self, a: u64, n: usize) -> Option<Vec<u32>> {
        let (va, r) = self.buffers.values().find(|(va, r)| *va <= a && a + 4 * n as u64 <= va + r.len.next_multiple_of(4))?;
        // A last word that the buffer ends in: what is not its own is zero, as behind one in a job.
        let from = a - va;
        let mut b = r.read(from, (4 * n as u64).min(r.len - from))?;
        b.resize(4 * n, 0);
        Some(b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect())
    }
}

/// Memory of ours: whole pages at the next free address, in buffers of at most [`PART`].
struct Memory {
    at: u64,
    bufs: Vec<Buf>,
}

/// A texture's texels as they lie in the job: its rows, or, of one with levels, all of them placed, or two planes, each on a page of its own. The making and the patch of a kept job both take them from here.
fn texels(t: &Texture) -> Result<std::borrow::Cow<'_, [u8]>, String> {
    if t.format == TWO_PLANES { return Ok(laid_planes(t).into()) }
    if t.levels > 1 { uimips::place(&t.bytes, t.width, t.height, t.levels, texel_bytes(t.format).unwrap_or(0)).map(Into::into) } else { Ok(t.bytes.as_slice().into()) }
}

impl Memory {
    /// The address of each of the pass's buffers: those that stay where they are take no room.
    fn buffers(&mut self, ui: &Ui, outside: &Outside) -> Result<Vec<u64>, String> {
        ui.buffers.iter().enumerate().map(|(i, b)| outside.buffers.get(&i).map_or_else(|| self.put(b), |b| Ok(b.0))).collect()
    }
    /// `bytes`, then at least a page of zeros: a load the vendor's compiler widened past the end stays in the job.
    fn put(&mut self, bytes: &[u8]) -> Result<u64, String> {
        let len = (bytes.len() as u64).next_multiple_of(0x1000) + 0x1000;
        if self.at + len > DATA_END || self.at + len - DATA_VA > DATA_MOST {
            return Err(format!("refused: ui-size: the pass reads more than {DATA_MOST:#x} bytes"));
        }
        let va = self.at;
        for part in (0..len).step_by(PART as usize) {
            let n = (len - part).min(PART) as usize;
            let from = bytes.get(part as usize..).unwrap_or_default();
            let (whole, rest) = from[..from.len().min(n)].as_chunks::<4>();
            let mut words = uipool::room(n / 4);
            // SAFETY: any four bytes are a u32, and these are the machine's own order (little endian).
            let (before, aligned, after) = unsafe { whole.as_flattened().align_to::<u32>() };
            if uipool::fast() && cfg!(target_endian = "little") && before.is_empty() && after.is_empty() {
                words.extend_from_slice(aligned);
            } else {
                words.extend(whole.iter().map(|c| u32::from_le_bytes(*c)));
            }
            if !rest.is_empty() {
                let mut w = [0; 4];
                w[..rest.len()].copy_from_slice(rest);
                words.push(u32::from_le_bytes(w));
            }
            words.resize(n / 4, 0);
            self.bufs.push(Buf { va: va + part, flags: FLAGS, words });
        }
        self.at += len;
        Ok(va)
    }
}

fn swizzle(s: [u32; 4]) -> Result<String, String> {
    s.iter().map(|&c| "01rgba".chars().nth(c as usize).ok_or_else(|| format!("refused: ui-texture: swizzle {s:?}"))).collect()
}

/// MTLPixelFormatASTC_4x4_LDR: blocks of 4 by 4 texels, placed ([`uimips::place_blocks`]). It has no bytes a texel and no rows, so nothing else takes it.
pub const ASTC: u32 = 204;

/// MTLPixelFormatBGR10_XR.
pub const TEN_BITS: u32 = 554;

/// Bytes of a texel of the formats [`image`] has an entry for (`MTLPixelFormat`): the one list of them.
pub fn texel_bytes(format: u32) -> Option<u32> {
    Some(match format { 1 | 10 => 1, 30 => 2, 55 | 70 | 80 | TEN_BITS => 4, 115 => 8, _ => return None })
}

/// The image entry of `t` at `va`, rows without gaps, or of the picture `outside`.
///
/// Formats with a linear entry seen in 3 or more captures: BGRA8, RGBA8, RGBA16F, R32F (capshare1), R8 and A8 (R8 with another swizzle), RG8
/// (capst `a_rg8_lin`, capui1 `s_rg8_*`; nearest filter only, but the filter is the sampler's).
/// Where the second plane of a two-plane texture lies behind its first in a job.
fn second_plane(t: &Texture) -> u64 {
    (t.width as u64 * t.height as u64).next_multiple_of(0x1000)
}

/// The entries of a two-plane texture at `va`, for [`IMAGES`] and for [`PLANES`]: R8 and RG8 in rows, each channel its own (capui2 `p_*`).
fn planes(t: &Texture, va: u64, outside: Option<&Span>) -> Result<[[u32; 8]; 2], String> {
    if outside.is_some() || t.levels > 1 || t.swizzle != [2, 3, 4, 5] {
        return Err(format!("refused: ui-planes: {} levels, channels {:?}{}", t.levels, t.swizzle, if outside.is_some() { ", in a picture of another driver's" } else { "" }));
    }
    let n = t.width as u64 * t.height as u64;
    if t.bytes.len() as u64 != 3 * n { return Err(format!("refused: ui-planes: {} bytes of a {}x{} texture", t.bytes.len(), t.width, t.height)) }
    let one = |format: u32, va: u64, bpp: u32| {
        let (f, s) = mtlstate::texture_from_metal(format, &swizzle(t.swizzle)?).map_err(|e| format!("refused: ui-texture: {e}"))?;
        texstate::guest_linear_image(va, (n * bpp as u64).next_multiple_of(0x1000), 0, t.width, t.height, f, &s, t.width * bpp, 1).map_err(|e| format!("refused: ui-texture: {e}"))
    };
    Ok([one(10, va, 1)?, one(30, va + second_plane(t), 2)?])
}

/// Its bytes as a job has them: the planes, the second on a page of its own.
fn laid_planes(t: &Texture) -> Vec<u8> {
    let (n, second) = ((t.width * t.height) as usize, second_plane(t) as usize);
    let mut v = vec![0; second + 2 * n];
    v[..n].copy_from_slice(&t.bytes[..n]);
    v[second..].copy_from_slice(&t.bytes[n..]);
    v
}

pub(crate) fn image(t: &Texture, va: u64, outside: Option<&Span>) -> Result<[u32; 8], String> {
    if t.format == TWO_PLANES { return Ok(planes(t, va, outside)?[0]) }
    if t.format == ASTC {
        if t.levels > 1 || outside.is_some() {
            return Err(format!("refused: ui-astc: {} levels{}", t.levels, if outside.is_some() { ", in a picture of another driver's" } else { "" }));
        }
        return texstate::sampled_image(t.width, t.height, va, texstate::Format::Astc4x4, &swizzle(t.swizzle)?, None).map_err(|e| format!("refused: ui-astc: {e}"));
    }
    if texel_bytes(t.format).is_none() {
        return Err(format!("refused: ui-texture-format: MTLPixelFormat {} has no linear entry", t.format));
    }
    let (f, s) = mtlstate::texture_from_metal(t.format, &swizzle(t.swizzle)?).map_err(|e| format!("refused: ui-texture: {e}"))?;
    let bpp = f.bpp().ok_or("refused: ui-texture-format: compressed")?;
    if t.levels > 1 {
        let held = |o: &Span| o.placed && o.size >= uimips::offsets(t.width, t.height, t.levels, texel_bytes(t.format).unwrap_or(4))[t.levels as usize];
        let why = uimips::refusal(t.format, t.width, t.height, t.levels).or_else(|| (!outside.is_none_or(held)).then(|| "levels in a picture of another driver's".into()));
        return match why { Some(why) => Err(format!("refused: ui-mipmaps: {why}")), None => uimips::entry(t.format, va, t.width, t.height, &s, t.levels, 0, t.levels) };
    }
    if let Some(o) = outside {
        if o.placed {
            return Err("refused: ui-texture: one level, but not in rows".into());
        }
        return texstate::guest_linear_image(va, o.size, 0, t.width, t.height, f, &s, o.row * bpp, 1).map_err(|e| format!("refused: ui-texture: {e}"));
    }
    let row = t.width * bpp;
    let need = row as u64 * t.height as u64;
    if t.bytes.len() as u64 != need {
        return Err(format!("refused: ui-texture: {} bytes of a {}x{} texture of format {}", t.bytes.len(), t.width, t.height, t.format));
    }
    texstate::guest_linear_image(va, need.next_multiple_of(0x1000), 0, t.width, t.height, f, &s, row, 1).map_err(|e| format!("refused: ui-texture: {e}"))
}

/// The triangles of a pass, those of every instance.
pub fn triangles(draws: &[Draw]) -> u64 {
    draws.iter().map(|d| d.instances as u64 * per_instance(d.topology, d.count)).sum()
}

/// What a pass of more than [`MAX_TRIANGLES_PER_PASS`] triangles may ask of the parameter memory; under that the count alone decides, as before.
/// We have no memory behind a partial render, so such a pass is refused before its submit, not found out by a hang.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    /// Bytes of transformed corners, none shared between triangles: three a triangle, each with all its pipeline's output words.
    pub corners: u64,
    /// Tiles of 32x32 in the draws' scissors, each instance counted: how long the tiles' lists can get. How many bytes an entry has is not known.
    pub tiles: u64,
}

/// Half of the common free list's first 0x200 pages less the 13 % the firmware keeps ready (`pvrexec`'s `FreeList::new`, the vendor's numbers). A page
/// is 4 KiB [inf]. The pass's own list (0x4a pages) and the growth (to 0x10000 pages) are not counted on: neither was seen at work.
pub const CORNERS_MOST: u64 = 0x200 * 4096 * 87 / 100 / 2;
/// The most changes of the scissor of a pass into such a target: as many as the vendor was captured with. BGRA8 at [`TARGET`]'s size: 130 (capui5); at 832x1792,
/// 352x352 and 390x102, and RGBA16F alone: 65 (capui6). The rule is the same in all of them. Any other format: what every pass had before, 16.
pub fn scissors_most(target: (u32, u32), format: u64) -> u64 {
    match format { BGRA8 if target == TARGET => crate::kickopts::SCISSORS_MOST, BGRA8 | RGBA16F => 65, _ => 16 }
}

/// The draws that name a scissor or viewport unlike the draw's before them: `multi::build` writes one change for each.
pub fn scissors(draws: &[Draw]) -> u64 {
    draws.iter().enumerate().filter(|(i, d)| *i == 0 || (draws[i - 1].scissor, draws[i - 1].viewport) != (d.scissor, d.viewport)).count() as u64
}

/// Whether a pass has more changes than the vendor was seen to make room for: class and detail. No switch raises that.
pub fn over(draws: &[Draw], most: u64) -> Option<(&'static str, String)> {
    let n = scissors(draws);
    // A viewport of its own is a change like a scissor, and both at one draw are one: captured up to 33 (capui6).
    let most = if draws.windows(2).any(|d| d[0].viewport != d[1].viewport) { most.min(33) } else { most };
    (n > most).then(|| ("ui-scissors", format!("{n} changes of the scissor in one pass (at most {most})")))
}

/// The output words of a vertex, from its pipeline's vertex block (`draws::vertex_header`: 8 counts seen, 4 to 12).
fn outputs(p: &multi::Pipeline) -> Result<u64, String> {
    let h = p.vertex[0];
    let n = h >> 19 & 0x1f;
    if h >> 24 != 8 || n < 4 { return Err(format!("refused: ui-parameters: vertex block {h:08x} does not say its output words")) }
    Ok(n as u64)
}

/// `draws`: pipeline, triangles of an instance, instances, scissor.
pub fn asks<'a>(draws: impl Iterator<Item = (&'a multi::Pipeline, u64, u64, Rect)>) -> Result<Load, String> {
    let mut l = Load::default();
    for (p, triangles, instances, r) in draws {
        l.corners += 3 * triangles * instances * 4 * outputs(p)?;
        l.tiles += instances * tiles_of(r);
    }
    Ok(l)
}

/// The tiles a rectangle touches.
pub fn tiles_of(r: Rect) -> u64 {
    if r.w == 0 || r.h == 0 { return 0 }
    ((r.x + r.w - 1) / 32 - r.x / 32 + 1) as u64 * ((r.y + r.h - 1) / 32 - r.y / 32 + 1) as u64
}

fn per_instance(topology: Topology, count: u32) -> u64 {
    // A line or a point counts as a triangle: it has fewer corners.
    match topology { Topology::Strip => (count as u64).saturating_sub(2), Topology::Triangles => count as u64 / 3, Topology::Lines => count as u64 / 2, Topology::Points => count as u64 }
}

impl Load {
    pub fn of(pipes: &[Pipe], draws: &[Draw]) -> Result<Load, String> {
        asks(draws.iter().map(|d| (&pipes[d.pipe].compiled.pipeline, per_instance(d.topology, d.count), d.instances as u64, d.scissor)))
    }

    fn fits(&self) -> Result<(), String> {
        if self.corners > CORNERS_MOST { return Err(format!("refused: ui-parameters: up to {} bytes of corners (at most {CORNERS_MOST})", self.corners)) }
        Ok(())
    }
}

/// Writes `words` at `va` in `s`.
fn put(s: &mut Snapshot, va: u64, words: &[u32], what: &str) -> Result<(), String> {
    // The job's buffers are in the order of their addresses, apart from each other: the last one that begins here or before is the only one that can hold it.
    let near = || {
        let b = s.bufs.partition_point(|b| b.va <= va).checked_sub(1)?;
        let at = va - s.bufs[b].va;
        (at.is_multiple_of(4) && at / 4 + words.len() as u64 <= s.bufs[b].words.len() as u64).then_some((b, (at / 4) as usize))
    };
    let (i, at) = uipool::fast().then(near).flatten().or_else(|| s.find(va, words.len())).ok_or_else(|| format!("refused: ui-memory: {what}: {} words at {va:#x} not in the job", words.len()))?;
    s.bufs[i].words[at..at + words.len()].copy_from_slice(words);
    uipool::wrote(va, words.len());
    Ok(())
}

/// The highest vertex index a draw names, read from its index buffer (restart indices left out).
pub(crate) fn last_vertex(d: &Draw, buffers: &[Arc<Vec<u8>>], outside: &Outside) -> Result<u64, String> {
    let Some((b, bits)) = d.index else { return Ok(d.first as u64 + d.count as u64 - 1) };
    let n = bits as usize / 8;
    let end = b.offset as usize + d.count as usize * n;
    let there = outside.buffers.get(&b.buffer).map(|(_, r)| (r.read(b.offset, d.count as u64 * n as u64), r.len));
    let short = |len: u64| format!("refused: ui-index: indices to byte {end} of a buffer of {len}");
    let ix = match &there {
        Some((ix, len)) => ix.as_deref().ok_or_else(|| short(*len))?,
        None => buffers[b.buffer].get(b.offset as usize..end).ok_or_else(|| short(buffers[b.buffer].len() as u64))?,
    };
    let strip = d.topology == Topology::Strip;
    let of = |c: &[u8]| c.iter().rev().fold(0u64, |x, &b| x << 8 | b as u64);
    let most = ix.chunks_exact(n).map(of).filter(|&i| !(strip && i == (1u64 << bits) - 1)).max().unwrap_or(0);
    u64::try_from(most as i64 + d.base_vertex as i64).map_err(|_| "refused: ui-index: a negative vertex".into())
}

pub(crate) mod keep;
pub use keep::Kept;

/// The draws of a pass as the stream has them, and what they need of the job's other memory.
struct Drawn {
    draws: Vec<multi::Draw>,
    /// By sampler array: element, entry.
    elements: [BTreeMap<u32, [u32; 4]>; 3],
    zero_pages: Vec<u64>,
    /// Which of the pass's pipelines draw.
    used: Vec<bool>,
}

/// `buffers`: the address of each of the pass's; `page`: that of the vertices' own ([`crate::uivert::page`]); `which`: each pipeline's number in the stream.
fn drawn(ui: &Ui, outside: &Outside, buffers: &[u64], page: Option<(u64, Vec<(u64, u64)>)>, which: &[usize]) -> Result<Drawn, String> {
    // Sampler elements: the pass's own from 1 on; a shader's own where the compile has it.
    let mut elements: [BTreeMap<u32, [u32; 4]>; 3] = Default::default();
    let entry = |p: &Pipe, array: usize, element: u32| -> Result<[u32; 4], String> {
        let b = p.samplers.iter().find(|b| b.va == SAMPLER_ARRAYS[array]).ok_or("refused: ui-sampler: the compile has no sampler arrays")?;
        let e: [u32; 4] = b.words.get(4 * element as usize..4 * element as usize + 4).and_then(|w| w.try_into().ok())
            .ok_or_else(|| format!("refused: ui-sampler: element {element}"))?;
        Ok(e)
    };
    let mut add = |array: usize, element: u32, e: [u32; 4]| match elements[array].insert(element, e) {
        Some(old) if old != e => Err(format!("refused: ui-sampler: element {element} is two samplers ({old:08x?}, {e:08x?})")),
        _ => Ok(()),
    };

    let mut draws = Vec::new();
    let mut zero_pages: Vec<u64> = Vec::new();
    let mut used = vec![false; ui.pipes.len()];
    for (k, d) in ui.draws.iter().enumerate() {
        let no = |e: String| format!("{e} (draw {k})");
        let p = ui.pipes.get(d.pipe).ok_or_else(|| no("refused: ui-pipeline: no such pipeline".into()))?;
        let buffer = |b: Bind| -> Result<pushbind::Buffer, String> {
            let length = outside.len(ui, b.buffer).ok_or_else(|| no("refused: ui-buffer: no such buffer".into()))?;
            Ok(pushbind::Buffer { address: buffers[b.buffer] + b.offset, offset: b.offset, length })
        };
        let mut bound = Bound::default();
        for (&at, &b) in &d.buffers {
            bound.buffers.insert(at, buffer(b)?);
        }
        for (&at, &t) in &d.textures {
            let of = ui.textures.get(t).ok_or_else(|| no("refused: ui-texture: no such texture".into()))?;
            // The runtime lowers a function apart for such a texture; any other program of it would read the first plane as the colour.
            if of.format == TWO_PLANES && (p.planes.is_none() || at.0 != Stage::Fragment || p.own.is_some() || p.vert.is_some()) {
                return Err(no("refused: ui-planes: the pipeline is not compiled for a texture of two planes".into()));
            }
            // The programs learn from the word that such a texel is a code of an extended range (metal2vulkan's `lower::texture::extended_unorm`).
            if of.format == TEN_BITS && of.word >> 16 != TEN_BITS {
                return Err(no(format!("refused: ui-texture-format:{TEN_BITS}: the texture's word is {:#x}", of.word)));
            }
            let word = of.word;
            bound.textures.insert(at, Handle { element: (t + IMAGE_FIRST) as u32, word });
        }
        for (&at, &s) in &d.samplers {
            let s0 = ui.samplers.get(s).ok_or_else(|| no("refused: ui-sampler: no such sampler".into()))?;
            bound.samplers.insert(at, Handle { element: s as u32 + 1, word: s0.word });
        }
        let block = pushbind::write(&p.push, &bound, &p.compiled.push).map_err(|e| no(format!("refused: {e}")))?;
        for f in &p.push.fields {
            let at = f.offset as usize / 4;
            match f.kind {
                Kind::Sampler { slot } => {
                    let s = d.samplers[&(f.stage, slot)];
                    if ui.samplers[s].entries[0][..2] == NO_SAMPLER {
                        return Err(no("refused: ui-sampler: the process has no sampler at its element".into()));
                    }
                    for (a, e) in ui.samplers[s].entries.iter().enumerate() {
                        add(a, s as u32 + 1, *e).map_err(no)?;
                    }
                }
                Kind::ConstexprSampler => {
                    for a in 0..3 {
                        add(a, block.words[at], entry(p, a, block.words[at])?).map_err(no)?;
                    }
                }
                Kind::ZeroAddress => zero_pages.push((block.words[at] as u64 | (block.words[at + 1] as u64) << 32) & !0xfff),
                _ => {}
            }
        }
        used[d.pipe] = true;
        let last = last_vertex(d, &ui.buffers, outside).map_err(no)?;
        let mut order = p.push.bindings.clone();
        order.sort_by_key(|b| b.binding);
        let fetched = order.iter().map(|b| {
            let stride = b.stride.ok_or_else(|| no("refused: ui-vertex: a stride set at each bind".into()))?;
            let v = buffer(*d.buffers.get(&(Stage::Vertex, b.slot)).ok_or_else(|| no(format!("refused: ui-vertex: buffer {} not bound", b.slot)))?)?;
            let size = v.length.checked_sub(v.offset).filter(|&s| s > 0 && s <= u32::MAX as u64)
                .ok_or_else(|| no(format!("refused: ui-vertex: offset {} of {} bytes", v.offset, v.length)))?;
            if (last + 1) * stride as u64 > size {
                return Err(no(format!("refused: ui-vertex: vertex {last} of {stride} bytes past the buffer's {size}")));
            }
            Ok(vfetch::Buffer { stride, va: v.address, size: size as u32 })
        }).collect::<Result<Vec<_>, String>>()?;
        let fetched = crate::uivert::buffers(p, d, ui, &buffers, page.as_ref().map(|(va, at)| (*va, at[k])), last).map_err(no)?.unwrap_or(fetched);
        let index = d.index.map(|(b, bits)| buffer(b).map(|v| Index { va: v.address, bits })).transpose()?;
        let mut push = block.words;
        push.resize(pushbind::WINDOW as usize / 4, 0);
        crate::uiown::fill(p, d, ui, &mut push).map_err(no)?;
        crate::uivert::fill(p, d, ui, &mut push).map_err(no)?;
        draws.push(multi::Draw { pipe: which[d.pipe], push: Some(push), buffers: fetched, topology: d.topology, index, count: d.count, instances: d.instances,
            first: if d.index.is_some() { 0 } else { d.first }, base_vertex: d.base_vertex, scissor: d.scissor, viewport: Viewport::flipped(d.viewport.0, d.viewport.1) });
    }
    Ok(Drawn { draws, elements, zero_pages, used })
}

/// `ui` as a job on `base` (pm4). Errors start with "refused: " and a class.
pub fn build(base: &IosBase, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>) -> Result<Job, String> {
    build_beside(base, pipes, ui, reload, &Outside::default())
}

/// [`build`] with some of the pass's pictures in memory of their own.
pub fn build_beside(base: &IosBase, pipes: &Pipes, ui: &Ui, reload: Option<&Reload>, outside: &Outside) -> Result<Job, String> {
    let target = outside.target(ui);
    if ui.width == 0 || ui.height == 0 || ui.width > WIDE.0 || ui.height > WIDE.1 {
        return Err(format!("refused: ui-size: a target of {}x{} (at most {}x{})", ui.width, ui.height, WIDE.0, WIDE.1));
    }
    if !match ui.format { BGRA8 => true, RGBA8 => !ui.load && ui.undefined, RGBA16F => true, _ => false } {
        return Err(format!("refused: ui-target-format: MTLPixelFormat {}", ui.format));
    }
    if ui.textures.len() > IMAGES_MOST || ui.samplers.len() > SAMPLERS_MOST {
        return Err(format!("refused: ui-size: {} textures, {} samplers", ui.textures.len(), ui.samplers.len()));
    }
    let began = std::time::Instant::now();
    let mut mem = Memory { at: DATA_VA, bufs: Vec::new() };
    let buffers = mem.buffers(ui, outside)?;
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut seconds: Vec<(usize, [u32; 8])> = Vec::new();
    for (i, t) in ui.textures.iter().enumerate() {
        let out = outside.textures.get(&i);
        let va = match out {
            Some(o) => o.va,
            None => {
                // The entry first: a refused format costs no copy.
                image(t, DATA_VA, None)?;
                if t.format == ASTC { mem.put(&uimips::place_blocks(&t.bytes, t.width, t.height)?)? } else { mem.put(&texels(t)?)? }
            }
        };
        images.extend(image(t, va, out)?);
        if t.format == TWO_PLANES { seconds.push((i, planes(t, va, out)?[1])) }
        textures.push(va);
    }

    uipool::data(began);

    let page = crate::uivert::page(ui)?.map(|p| Ok::<_, String>((mem.put(&p.bytes)?, p.at))).transpose()?;

    // The pipelines, each once: the stream names no pipeline, so two equal ones are one.
    let mut unique: Vec<&multi::Pipeline> = Vec::new();
    let which: Vec<usize> = ui.pipes.iter().map(|p| {
        let p = &p.compiled.pipeline;
        unique.iter().position(|q| *q == p).unwrap_or_else(|| {
            unique.push(p);
            unique.len() - 1
        })
    }).collect();

    // The limits of the other iOS passes (no repeated full-screen count there either).
    let triangles = triangles(&ui.draws);
    let most = pipes.triangles.min(TRIANGLES_MOST);
    if triangles > most {
        return Err(format!("refused: ui-limit: {triangles} triangles in one pass (at most {most})"));
    }
    if let Some((class, why)) = over(&ui.draws, scissors_most(target, ui.format)) { return Err(format!("refused: {class}: {why}")) }
    if triangles > MAX_TRIANGLES_PER_PASS { Load::of(&ui.pipes, &ui.draws)?.fits()? }
    pass_limit_n(MAX_IOS_DRAWS_PER_PASS, ui.draws.len(), triangles.min(MAX_TRIANGLES_PER_PASS), target.0 as u64, target.1 as u64, 0).map_err(|e| format!("refused: ui-limit: {e:?}"))?;
    // A clear alone. What it would load it would store again, and what nobody defined stays so: no job is made for those.
    if ui.draws.is_empty() && (ui.load || ui.undefined || ui.depth.is_some() || !(ui.pipes.is_empty() && ui.buffers.is_empty() && ui.textures.is_empty() && ui.samplers.is_empty())) {
        return Err("refused: ui-empty: no draw in a pass that does more than clear".into());
    }
    if ui.draws.iter().any(|d| d.topology == Topology::Lines) && (ui.depth.is_some() || !lines_alone(ui)) {
        return Err("refused: ui-lines: beside other draws or with a depth buffer: `parts` was not asked".into());
    }

    let Drawn { mut draws, elements, zero_pages, used } = drawn(ui, outside, &buffers, page, &which)?;
    // Lines and points have states of their own; the runtime's scratch draw, which our compiles come from, draws a triangle.
    let mut all: Vec<multi::Pipeline> = unique.into_iter().cloned().collect();
    for (d, asked) in draws.iter_mut().zip(&ui.draws).filter(|(d, _)| matches!(d.topology, Topology::Lines | Topology::Points)) {
        let p = &all[d.pipe];
        let mut state = p.state.for_topology(d.topology).ok_or("refused: ui-lines: the pipeline is not compiled for triangles")?;
        if d.topology == Topology::Lines {
            state.ed = state.ed & !0xfff | ui.pipes[asked.pipe].lines.ok_or("refused: ui-lines: the pipeline has no 0xed entry for them")?;
        }
        let own = multi::Pipeline { state, ..p.clone() };
        d.pipe = all.iter().position(|q| *q == own).unwrap_or_else(|| { all.push(own); all.len() - 1 });
    }
    if draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points)) {
        // In the order of their first draw, and none without one, as the stream reads back (`check`).
        let mut order: Vec<usize> = Vec::new();
        for d in &mut draws {
            d.pipe = order.iter().position(|&i| i == d.pipe).unwrap_or_else(|| { order.push(d.pipe); order.len() - 1 });
        }
        all = order.into_iter().map(|i| all[i].clone()).collect();
    }
    let pass = multi::Pass { pipes: all, draws, width: target.0, height: target.1, samples: 1, pass_words: vec![0; 5], prologue: None };
    let built = multi::build(&pass, &Place { stream: STREAM, consts: CONSTS_VA, pds_data: PDS_DATA.0 })?;
    if PDS_DATA.0 + built.pds_bytes > PDS_DATA.1 || CONSTS_VA + built.consts_bytes > CONSTS_END || built.stream_bytes > 0x2_0000 {
        return Err(format!("refused: ui-size: {:#x} bytes of PDS data, {:#x} of constants, {:#x} of stream", built.pds_bytes, built.consts_bytes, built.stream_bytes));
    }

    // One end-of-tile program for the pass: all its pipelines must have colour 0 in the same word.
    let mut colour0 = ui.pipes.iter().zip(&used).filter(|(_, u)| **u).filter_map(|(p, _)| p.colour0);
    // Without a pipeline nothing else says a word of the tile: the first, as in pm4.
    let c0 = if ui.draws.is_empty() { 0 } else { colour0.next().ok_or("refused: ui-tile: no compile shows where colour 0 lies in the tile")? };
    if ui.format == RGBA8 && c0 != 0 {
        return Err("refused: ui-target-format: RGBA8 with other colours behind it".into());
    }
    if ui.format == RGBA16F && c0 != 0 {
        return Err(format!("refused: ui-tile: RGBA16F at tile word {c0}, captured at 0 only"));
    }
    if let Some(other) = colour0.find(|&o| o != c0) {
        return Err(format!("refused: ui-tile: colour 0 lies at tile word {c0} for one pipeline, at {other} for another"));
    }

    // The job's memory: pm4's, and ours beside it.
    let mut snap = if outside.tight { uipool::start(&base.snap, pipes.programs.stamp) } else { uipool::copy(&base.snap) };
    let mut ours: BTreeMap<u64, Buf> = mem.bufs.into_iter().map(|b| (b.va, b)).collect();
    let mut region = |va: u64, bytes: u64| for at in (0..bytes).step_by(PART as usize) {
        ours.insert(va + at, Buf { va: va + at, flags: FLAGS, words: uipool::page(va + at, ((bytes - at).min(PART) / 4) as usize) });
    };
    region(CONSTS_VA, built.consts_bytes.next_multiple_of(0x1000) + 0x1000);
    let (pds, usc) = if outside.tight { pipes.programs.ends() } else { (ARENA.pds.1, ARENA.usc.1) };
    region(ARENA.pds.0, pds - ARENA.pds.0);
    region(ARENA.usc.0, usc - ARENA.usc.0);
    for (array, e) in SAMPLER_ARRAYS.iter().zip(&elements) {
        for &i in e.keys() {
            region((array + 0x10 * i as u64) & !0xfff, 0x1000);
        }
    }
    for &z in &zero_pages {
        region(z, 0x1000);
    }
    if !seconds.is_empty() { region(PLANES, 0x1000) }
    let needs: Vec<&(u64, Vec<u32>)> = ui.pipes.iter().zip(&used).filter(|(_, u)| **u).flat_map(|(p, _)| &p.needs).collect();
    for (va, w) in &needs {
        if va >> 12 != (va + 4 * w.len() as u64 - 1) >> 12 {
            return Err(format!("refused: ui-memory: the driver's constants at {va:#x} cross a page"));
        }
        region(va & !0xfff, 0x1000);
    }
    let spans: Vec<(u64, u64)> = ours.values().map(|b| (b.va, 4 * b.words.len() as u64)).collect();
    snap.bufs.extend(ours.into_values());
    snap.bufs.sort_by_key(|b| b.va);
    let mut constants: BTreeMap<u64, u32> = BTreeMap::new();
    let arrays: Vec<u64> = ui.pipes.iter().zip(&used).filter(|(_, u)| **u).filter_map(|(p, _)| p.planes).collect();
    for (i, x) in needs.iter().flat_map(|(va, w)| w.iter().enumerate().map(move |(i, &x)| (va + 4 * i as u64, x))) {
        // The compile's process has its second planes elsewhere.
        let x = if arrays.contains(&i) { (PLANES >> 4) as u32 } else { x };
        if constants.insert(i, x).is_some_and(|old| old != x) {
            return Err(format!("refused: ui-memory: two compiles disagree on the driver's constant at {i:#x}"));
        }
        put(&mut snap, i, &[x], "driver constants")?;
    }
    put(&mut snap, IMAGES + 0x20 * IMAGE_FIRST as u64, &images, "image entries")?;
    for (i, e) in &seconds {
        put(&mut snap, PLANES + 0x20 * (i + IMAGE_FIRST) as u64, e, "second plane's entry")?;
    }
    for (array, e) in SAMPLER_ARRAYS.iter().zip(&elements) {
        for (&i, w) in e {
            put(&mut snap, array + 0x10 * i as u64, w, "sampler entry")?;
        }
    }
    if !(outside.tight && uipool::placed()) {
        uipool::placing(|| pipes.programs.blocks.iter().try_for_each(|(va, w)| put(&mut snap, *va, w, "program")))?;
    }
    // A block lies in one buffer, or its words go one run after the other.
    let whole = uipool::fast() && built.blocks.iter().all(|b| snap.bufs.partition_point(|x| x.va <= b.va).checked_sub(1).is_some_and(|i| b.va - snap.bufs[i].va + 4 * b.words.len() as u64 <= 4 * snap.bufs[i].words.len() as u64));
    if whole {
        for b in &built.blocks {
            let i = snap.bufs.partition_point(|x| x.va <= b.va) - 1;
            let there = &mut snap.bufs[i];
            if !uipool::write_block(there.va, &mut there.words, b.va, &b.words) { return Err(format!("refused: ui-memory: stream, constants or PDS data at {:#x} not in the job", b.va)) }
        }
    } else {
        for (va, w) in manydraws::writes(&built) {
            put(&mut snap, va, &w, "stream, constants or PDS data")?;
        }
    }
    let fixed = pass_words(base, &mut snap, &built, ui, target, c0, reload)?;
    Ok(Job { snap, pass, built, fixed, colour0: c0, ours: spans, buffers, textures })
}

/// Whether the pass goes to the GPU as more than one ([`parts`]).
pub fn split(draws: &[Draw]) -> bool {
    draws.windows(2).any(|d| (d[0].topology == Topology::Lines) != (d[1].topology == Topology::Lines))
}

/// A pass cut where lines begin and end; None: it is one. The vendor's driver never draws lines beside anything else in one render: each run of them gets one of its
/// own (capui8, 19 passes in 37 renders, iOS's four shapes among them). It carries the whole tile from one to the next; here each part but the first loads colour 0,
/// as any pass that loads it. That is the same picture unless a draw reads another attachment, or there is a depth buffer.
pub fn parts(ui: &Ui) -> Result<Option<Vec<Ui>>, String> {
    if !split(&ui.draws) { return Ok(None) }
    if ui.depth.is_some() {
        return Err("refused: ui-lines: a pass in parts with a depth buffer, which is not carried over".into());
    }
    if ui.format == RGBA8 {
        return Err("refused: ui-lines: a pass in parts into RGBA8, which none of ours loads".into());
    }
    if ui.draws.iter().any(|d| ui.pipes.get(d.pipe).is_none_or(|p| p.push.fields.iter().any(|f| matches!(f.kind, Kind::FetchedColor { color } if color > 0)))) {
        return Err("refused: ui-lines: a pass in parts that reads an attachment behind colour 0, which is not carried over".into());
    }
    // What would refuse a later part is asked before the first is drawn.
    if ui.draws.iter().any(|d| d.topology == Topology::Lines && ui.pipes[d.pipe].lines.is_none()) {
        return Err("refused: ui-lines: the pipeline has no 0xed entry for them".into());
    }
    let runs = ui.draws.chunk_by(|a, b| (a.topology == Topology::Lines) == (b.topology == Topology::Lines));
    Ok(Some(runs.enumerate().map(|(k, draws)| {
        let mut part = Ui { draws: draws.to_vec(), ..ui.clone() };
        if k > 0 { (part.load, part.undefined, part.clear) = (true, false, [0; 2]) }
        part
    }).collect()))
}

/// Bits of 3D +0x44 and +0x48: off in every render of lines the vendor made (capui2, capui7, capui8) and without a draw (capempty), on in every other
/// of one sample. It makes none of both.
const NOT_LINES: u32 = 0x3000;

/// Also of a pass without a draw.
fn lines_alone(ui: &Ui) -> bool {
    ui.draws.iter().all(|d| d.topology == Topology::Lines)
}

/// Where a partial render would store its tiles; nothing is allocated there. [`TARGET`]'s place by the vendor's rule for every size: the
/// rule's place for a smaller one lies under our target.
pub(crate) fn spill_va() -> u64 {
    passes::pass_spm(&passes::ios_attachments(0), TARGET.0, TARGET.1, true)
}

/// `SMELT_UI_SPILL=1`: memory behind a partial render, as the vendor hands it over with every kick ([`crate::kickopts::spill`]). Without it a pass that filled the parameter memory would store its tiles
/// to addresses with nothing behind them: a fault or a hang. In the session alone (`uisession`), whose slots make that memory. For every pass into BGRA8 of [`TARGET`]'s or [`WIDE`]'s size: the vendor does it
/// in passes with a depth buffer (capui2 `d_780x1740`, `d_832x1792`) and in passes without a draw (capempty `e_780x1740`), too. Of other formats and sizes we do not know every word. No partial render of
/// ours was seen yet, so nothing shows that these words are right when it comes to one, and no bound may rest on them.
#[cfg(not(test))]
pub fn spill_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SMELT_UI_SPILL").is_ok_and(|v| v == "1")) && crate::uisession::on()
}
#[cfg(test)]
thread_local!(pub(crate) static SPILL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) });
#[cfg(test)]
pub fn spill_on() -> bool {
    SPILL.get().unwrap_or_else(|| std::env::var("SMELT_UI_SPILL").is_ok_and(|v| v == "1") && crate::uisession::on())
}

fn spills(ui: &Ui, target: (u32, u32)) -> bool {
    spill_on() && ui.format == BGRA8 && (target == TARGET || target == WIDE)
}

/// The pass's own words: the state record, the background's sources, clear or load, and the fixed programs (`vcown::place` step 5 for one
/// draw; its step 6 must not run here, see `manydraws::state_record`).
fn pass_words(base: &IosBase, snap: &mut Snapshot, built: &multi::Built, ui: &Ui, target: (u32, u32), c0: u32, reload: Option<&Reload>) -> Result<Vec<(u64, Vec<u32>)>, String> {
    let part = |p: &str, off: usize| base.snap.parts.get(p).and_then(|v| v.get(off / 4)).copied().ok_or_else(|| format!("refused: ui-base: no {p} +{off:#x}"));
    let rec = (part("TA", 0x18)? as u64 | (part("TA", 0x1c)? as u64) << 32) & MASK40;
    let [w0, w2] = manydraws::state_record(built);
    put(snap, rec, &[w0], "TA state record")?;
    put(snap, rec + 8, &[w2], "TA state record")?;
    let mut places = base.places;
    places.clear_values = built.term + 4 * (built.count_word as u64 + 2);
    places.second_word = places.clear_values + 0x10;
    for (o, to) in [(0x1c8, places.clear_values), (0x1e0, places.second_word)] {
        let d = PDS + part("3D", o + 8)? as u64;
        put(snap, d, &[to as u32, (to >> 32) as u32], "background source")?;
    }
    for (at, w) in store(ui.format, c0) {
        put(snap, at, &[w], "end-of-tile program")?;
    }
    let mut atts = passes::ios_attachments(0);
    let e = |e: smelt_cmd::Error| format!("refused: ui-pass: {e}");
    let inputs = base.inputs()?;
    let memory = if spills(ui, target) { Some(crate::kickopts::spill(target.0, target.1).map_err(|e| format!("refused: ui-spill: {e}"))?) } else { None };
    let spill = Some(memory.as_ref().map_or_else(spill_va, |m| m.va));
    let mut blocks = if ui.load {
        // 3D +0x4c / +0x50 bit 6: some attachment is cleared in memory; here c0 is loaded and the others never reach memory.
        for w in snap.parts.get_mut("3D").and_then(|w| w.get_mut(0x4c / 4..0x54 / 4)).ok_or("refused: ui-base: no 3D +0x4c")? {
            *w &= !0x40;
        }
        let r = reload.and_then(|r| r.0.get(&(ui.format, c0))).ok_or_else(|| format!("refused: ui-load: no program beside pm4's files that loads MTLPixelFormat {} at tile word {c0}", ui.format))?;
        atts[0].load = LoadOp::Load;
        // As the vendor's pass without a texture has it: the target's state at 0xf040011000, its copy at + 0x40, both named by
        // 04001100 / 04001104. `ReplayKicker::finish` writes the words of the target; these places are pm4's own texture, unused here.
        places.second_word_base = LOAD_SECOND;
        let l = IosLoad { reload: Default::default(), target_state_va: LOAD_STATE, state: [0; 8] };
        let mut b = passes::ios_pass_atts(target.0, target.1, true, spill, &atts, &[], &places, &inputs, Some(&l)).map_err(e)?;
        // The reload program of three attachments is not that of one, and it lies where the clear program does.
        b.retain(|b| !["clear program", "reload program", "second target image state"].contains(&b.name));
        b.push(passes::IosBlock { va: smelt_cmd::fixed::U_BG, words: r.clone(), origin: passes::IosOrigin::Input, name: "reload program" });
        if ui.format == RGBA16F {
            for (name, words) in HALF_LOAD {
                let x = b.iter_mut().find(|x| x.name == name).filter(|x| x.words.len() == words.len()).ok_or_else(|| format!("refused: ui-pass: no {name}"))?;
                x.words = words.to_vec();
            }
        }
        b
    } else if ui.format == RGBA8 {
        // The vendor's words of colour 0 alone and dontCare; pm4's clear program still runs, as it did in shadow110.
        atts[0].load = LoadOp::DontCare;
        let mut b = passes::ios_pass_atts(target.0, target.1, true, spill, &atts[..1], &[], &places, &inputs, None).map_err(e)?;
        b.extend([(places.clear_values, vec![0; 4], "clear values"), (places.second_word, vec![places.second_word_base], "second DMA word")]
            .map(|(va, words, name)| passes::IosBlock { va, words, origin: passes::IosOrigin::Ours, name }));
        b
    } else {
        passes::ios_pass_atts(target.0, target.1, true, spill, &atts, &[], &places, &inputs, None).map_err(e)?
    };
    if ui.undefined && !ui.load {
        // Every tile word the same, so it does not matter which one colour 0 is.
        blocks.iter_mut().filter(|b| b.name == "clear values").for_each(|b| b.words.fill(UNDRAWN));
    } else if !ui.load && ui.clear != [0; 2] {
        let b = blocks.iter_mut().find(|b| b.name == "clear values" && b.words.len() == 4).ok_or("refused: ui-pass: no clear values")?;
        let at = |word: u32| CLEAR_AT.get(word as usize).copied().ok_or_else(|| format!("refused: ui-tile: a clear at tile word {word}"));
        b.words[at(c0)?] = ui.clear[0];
        if ui.format == RGBA16F { b.words[at(c0 + 1)?] = ui.clear[1] }
    }
    if let Some(m) = &memory {
        blocks.push(passes::IosBlock { va: m.state.0, words: m.state.1.to_vec(), origin: passes::IosOrigin::Ours, name: "the spill buffer's image state" });
        m.command(snap.parts.get_mut("3D").filter(|w| w.len() > 0x220 / 4).ok_or("refused: ui-base: no 3D command")?);
    }
    assemble_in(snap, &blocks).map_err(|e| format!("refused: ui-pass: {e}"))?;
    if lines_alone(ui) {
        for w in snap.parts.get_mut("3D").and_then(|w| w.get_mut(0x44 / 4..0x4c / 4)).ok_or("refused: ui-base: no 3D +0x44")? {
            *w &= !NOT_LINES;
        }
    }
    if let Some(d) = ui.depth {
        let d3 = snap.parts.get_mut("3D").ok_or("refused: ui-base: no 3D")?;
        for (o, mask, w) in depth_words(target, d) {
            let x = d3.get_mut(o / 4).ok_or_else(|| format!("refused: ui-base: no 3D +{o:#x}"))?;
            *x = *x & !mask | w;
        }
    }
    // The end-of-tile program names the target, which `ReplayKicker::finish` writes; `check` reads that one itself.
    Ok(blocks.into_iter().filter(|b| b.va != smelt_cmd::fixed::U_EOR).map(|b| (b.va, b.words)).collect())
}

/// The words of the background of a pass that loads RGBA16F and clears the RGBA16F behind it to zero, where they differ from BGRA8's (capui1 `h_*_ld`,
/// 4 sizes): fewer tile words are cleared, so fewer are fetched. The fourth clear value is not read. What a partial render would run is not among
/// them, and neither are its words right for these formats: no pass of ours may have one (`MAX_TRIANGLES_PER_PASS`).
const HALF_LOAD: [(&str, &[u32]); 3] = [("bg USC start: tile mask", &[0x000f_0002]), ("bg DMA 1: clear words", &[0x9000_0003]), ("clear values", &[LOAD_SECOND, 0, 0, 0])];

/// The end-of-tile program's words B, which names the format and the tile word it stores, and D, for tile word `c0` (`vcown::colour0` the other way).
/// 0080019c and 0090019c: the vendor's own, of iOS's passes that store colour 0 alone; 0400019c: capui1 `h_*`, capshare1 `t_rgba16f_*`.
const STORE: u64 = smelt_cmd::fixed::U_EOR + 8;
fn store(format: u64, c0: u32) -> [(u64, u32); 2] {
    let (b, d) = if format == RGBA16F { (0x0400_019c, 0x0000_019c) } else { (0x0080_019c, 0x0000_419c) };
    [(STORE, b | (c0 & 1) << 22 | (c0 >> 1 & 1) << 20 | (c0 >> 2 & 1) << 27), (STORE + 8, d)]
}

/// Which of the four clear values pm4's clear program puts into tile words 0 to 3. The vendor keeps the values in slot order (capshare1 `p3_clr_*`,
/// 3 sizes: colour 0, both words of the RGBA16F, the R32F), its pass has those at words 0, 2 and 3, and 1, and its clear program is pm4's.
const CLEAR_AT: [usize; 4] = [0, 3, 1, 2];

/// Colour 0's clear as the tile holds it: red in the low byte, or red and green, blue and alpha as halves. None: the format cannot hold it exactly,
/// and how the vendor rounds was not measured (capfmt81: a half is cut off, not rounded).
pub fn clear_words(format: u64, clear: [f64; 4]) -> Option<[u32; 2]> {
    let byte = |c: f64| { let x = c * 255.0; ((0.0..=255.0).contains(&x) && (x - x.round()).abs() < 1e-3).then_some(x.round() as u32) };
    // Exact: the bits of the f64 with 10 of its fraction's and an exponent of a normal half, or zero.
    let half = |c: f64| {
        let (b, e) = (c.to_bits(), (c.to_bits() >> 52 & 0x7ff) as i64 - 1023 + 15);
        let sign = (b >> 63 << 15) as u32;
        if c == 0.0 { Some(sign) } else if (1..31).contains(&e) && b << 22 == 0 { Some(sign | (e as u32) << 10 | (b >> 42 & 0x3ff) as u32) } else { None }
    };
    let [r, g, b, a] = clear;
    if format == RGBA16F { return Some([half(r)? | half(g)? << 16, half(b)? | half(a)? << 16]) }
    Some([byte(r)? | byte(g)? << 8 | byte(b)? << 16 | byte(a)? << 24, 0])
}

/// What a pass with undefined contents is cleared to: the same with red and blue exchanged. Not the target's filling before a submit (0x5a5a5a5a): the two and zero tell what
/// was never written, what no draw covered, and what a draw wrote as zero.
pub const UNDRAWN: u32 = 0x5a00_ff00;

/// The pixels of `ours`, of a pass with undefined contents, that still hold [`UNDRAWN`] where Vulkan has zeros: no draw of either covered them, so they
/// say nothing about ours. They become zeros; how many. A mark where Vulkan drew something stays: a draw of ours is missing there.
pub fn unmark(theirs: &[u8], ours: &mut [u8], pixel: usize) -> usize {
    let marked = |p: &[u8]| p.as_chunks::<4>().0.iter().all(|w| u32::from_le_bytes(*w) == UNDRAWN);
    theirs.chunks_exact(pixel).zip(ours.chunks_exact_mut(pixel)).filter(|(t, o)| marked(o) && t.iter().all(|&b| b == 0)).map(|(_, o)| o.fill(0)).count()
}

/// The loaded target's image state, and the word that names it.
pub const LOAD_STATE: u64 = 0xf0_4001_1000;
const LOAD_SECOND: u32 = 0x0400_1100;

/// The target's image state for a pass that loads it, at [`LOAD_STATE`] and again at + 0x40 (`ts`: `build::target_state`'s words).
pub fn load_state(snap: &mut Snapshot, ts: &[u32]) -> Result<(), String> {
    let mut w = ts.get(..8).ok_or("refused: ui-load: target state")?.to_vec();
    w.extend(smelt_cmd::fixed::TARGET_STATE_20);
    put(snap, LOAD_STATE, &w, "target state")?;
    put(snap, LOAD_STATE + 0x40, &w, "target state")
}

/// What [`check`] followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    pub draws: usize,
    /// Addresses followed to mapped memory.
    pub addresses: usize,
}

/// The mapped bytes of a job as runs without gaps.
struct Mapped(Vec<(u64, u64)>);

impl Mapped {
    fn of(bufs: impl Iterator<Item = (u64, u64)>) -> Result<Mapped, String> {
        let mut v: Vec<_> = bufs.collect();
        v.sort();
        let mut runs: Vec<(u64, u64)> = Vec::new();
        for (a, n) in v {
            match runs.last_mut() {
                Some(r) if a < r.1 => return Err(format!("the buffer at {a:#x} lies over the one that ends at {:#x}", r.1)),
                Some(r) if a == r.1 => r.1 = a + n,
                _ => runs.push((a, a + n)),
            }
        }
        Ok(Mapped(runs))
    }
    fn holds(&self, a: u64, n: u64) -> bool {
        a.checked_add(n).is_some_and(|e| self.0.iter().any(|r| r.0 <= a && e <= r.1))
    }
}

/// The last look at a finished job before its submit. First, nothing was written over what [`build`] laid out. Then, from the job's memory
/// alone: every address that the TA record, the stream, the constants, the PDS data, the 0xed entries, the push blocks and the image
/// entries name lies in a buffer the job really maps, whole, and the stream reads back as the draws and pipelines that were asked for.
/// A wrong address can hang the GPU, so any doubt is an error.
///
/// `hidden`: the GPU-only buffers (`pvrexec::tri_hidden`), where `render` leaves out a buffer of the job that lies over one, without a word;
/// `desc`: what the job is submitted with; the TA command is made from it (`build::ta`). Not looked at: addresses inside USC code (not decoded; the vendor's programs take theirs from the
/// registers the DMAs fill), and pm4's own commands and programs, which are as they ran.
pub fn check(base: &IosBase, s: &Snapshot, job: &Job, ui: &Ui, pipes: &Pipes, desc: &Desc, hidden: &[(u64, u64)]) -> Result<Checked, String> {
    check_beside(base, s, job, ui, pipes, desc, hidden, &Outside::default())
}

/// [`check`] for a job of [`build_beside`]: its pictures lie clear of everything else of the job, and count as mapped.
#[allow(clippy::too_many_arguments)]
pub fn check_beside(base: &IosBase, s: &Snapshot, job: &Job, ui: &Ui, pipes: &Pipes, desc: &Desc, hidden: &[(u64, u64)], outside: &Outside)
    -> Result<Checked, String> {
    let target = (desc.layout.image, desc.layout.image_size);
    let no = |e: String| format!("refused: ui-check: {e}");
    let len = |b: &Buf| 4 * b.words.len() as u64;
    for &(a, n) in &job.ours {
        if let Some(h) = hidden.iter().chain([&target]).find(|h| a < h.0 + h.1 && h.0 < a + n) {
            return Err(no(format!("our buffer {a:#x}+{n:#x} lies over the GPU's {:#x}+{:#x}", h.0, h.1)));
        }
        let b = s.bufs.iter().find(|b| b.va == a).ok_or_else(|| no(format!("our buffer {a:#x} is gone")))?;
        // As `render` takes them.
        if len(b) != n || n % 0x1000 != 0 || n > PART || b.flags & 0x30 != 0x30 {
            return Err(no(format!("buffer {a:#x}: {:#x} bytes, flags {:#x}", len(b), b.flags)));
        }
    }
    // Nor any page of pm4's: `render` leaves such a one out (shadow125 hung so).
    let spans = outside.spans();
    if let Some(e) = crate::pvrexec::lost(desc, s, &spans) {
        return Err(no(e));
    }
    if let Some((p, h)) = spans.iter().find_map(|p| Some((p, hidden.iter().chain([&target]).find(|h| p.0 < h.0 + h.1 && h.0 < p.0 + p.1)?))) {
        return Err(no(format!("the picture {:#x}+{:#x} lies over the GPU's {:#x}+{:#x}", p.0, p.1, h.0, h.1)));
    }
    // The buffers `render` maps: those not over a GPU-only one.
    let mut kept: Vec<&Buf> = s.bufs.iter().filter(|b| !hidden.iter().chain([&target]).any(|h| b.va < h.0 + h.1 && h.0 < b.va + len(b))).collect();
    kept.sort_by_key(|b| b.va);
    let map = Mapped::of(kept.iter().map(|b| (b.va, len(b)))).map_err(no)?;
    // The pictures lie apart, from each other too.
    Mapped::of(kept.iter().map(|b| (b.va, len(b))).chain(spans.iter().copied())).map_err(no)?;
    let rd = |a: u64, n: usize| -> Option<Vec<u32>> {
        if a % 4 != 0 || !map.holds(a, 4 * n as u64) {
            return None;
        }
        let mut v = Vec::with_capacity(n);
        while v.len() < n {
            let at = a + 4 * v.len() as u64;
            let b = kept[kept.partition_point(|b| b.va <= at).checked_sub(1)?];
            let k = ((at - b.va) / 4) as usize;
            v.extend_from_slice(&b.words[k..(k + n - v.len()).min(b.words.len())]);
        }
        Some(v)
    };
    // `rd(a, w.len()) == w`.
    let fast = uipool::fast();
    let same = |a: u64, w: &[u32]| -> bool {
        if !fast { return rd(a, w.len()).as_deref() == Some(w) }
        if a % 4 != 0 || !map.holds(a, 4 * w.len() as u64) { return false }
        let mut n = 0;
        while n < w.len() {
            let at = a + 4 * n as u64;
            let Some(i) = kept.partition_point(|b| b.va <= at).checked_sub(1) else { return false };
            let there = &kept[i].words[((at - kept[i].va) / 4) as usize..];
            let k = there.len().min(w.len() - n);
            if there[..k] != w[n..n + k] { return false }
            n += k;
        }
        true
    };
    let term_words = job.built.count_word as u64 + 2;
    let laid = |va: u64, w: &[u32]| {
        // The pass's own words, behind the term block's, come after it.
        let n = if (job.built.term..CONSTS_END).contains(&va) { (job.built.term + 4 * term_words).saturating_sub(va) as usize / 4 } else { w.len() }.min(w.len());
        if same(va, &w[..n]) { Ok(()) } else { Err(no(format!("the words at {va:#x} are not as laid out"))) }
    };
    // The same of a block that lies in one buffer, word by word where it is.
    let laid_block = |va: u64, words: &[Option<(u32, multi::Origin)>]| -> Option<bool> {
        let b = kept[kept.partition_point(|b| b.va <= va).checked_sub(1)?];
        let there = b.words.get(((va - b.va) / 4) as usize..)?.get(..words.len()).filter(|_| va % 4 == 0)?;
        // Where the run a word belongs to begins: what of the term block's runs is looked at goes by that.
        let (term, end, mut from) = (job.built.term..CONSTS_END, job.built.term + 4 * term_words, None);
        Some(words.iter().zip(there).enumerate().all(|(i, (w, t))| {
            let a = va + 4 * i as u64;
            let Some((w, _)) = w else { from = None; return true };
            let from = *from.get_or_insert(a);
            w == t || term.contains(&from) && a >= end
        }))
    };
    let one_by_one = || manydraws::writes(&job.built).iter().try_for_each(|(va, w)| laid(*va, w));
    // What does not lie so, and what is not right, goes the old way, which has the words for it.
    if !fast || !job.built.blocks.iter().all(|b| laid_block(b.va, &b.words) == Some(true)) { one_by_one()? }
    let mut out = Checked::default();
    let mut follow = |a: u64, n: u64, what: &dyn Fn() -> String| -> Result<(), String> {
        out.addresses += 1;
        if map.holds(a, n) { Ok(()) } else { Err(no(format!("{}: {a:#x}+{n:#x} is not mapped", what()))) }
    };
    let part = |p: &str, off: usize| s.parts.get(p).and_then(|v| v.get(off / 4)).copied().ok_or_else(|| no(format!("no {p} +{off:#x}")));

    // The pass's own words, and those of the target: its end-of-tile program and its image states.
    for (va, w) in &job.fixed {
        if !same(*va, w) {
            return Err(no(format!("the pass's words at {va:#x} are not as laid out")));
        }
    }
    let spilled = spills(ui, outside.target(ui));
    if (part("3D", 0x220)? & crate::kickopts::HAS_SPILL != 0) != spilled || spilled && part("3D", 0x1f0)? != 0x0800_0001 {
        return Err(no("the 3D command does not say what is behind a partial render".into()));
    }
    let kind = if lines_alone(ui) { 0 } else { NOT_LINES };
    if [part("3D", 0x44)? & NOT_LINES, part("3D", 0x48)? & NOT_LINES] != [kind; 2] {
        return Err(no("the pass's words are not those of what it draws, lines or others".into()));
    }
    if let Some(d) = ui.depth {
        if !hidden.contains(&DEPTH_AT) {
            return Err(no("the session maps no depth buffer".into()));
        }
        for (o, mask, w) in depth_words(outside.target(ui), d) {
            if part("3D", o)? & mask != w {
                return Err(no(format!("3D +{o:#x} is not the depth buffer's {w:#x}")));
            }
        }
    } else if part("3D", 0x60)? != 0 || part("3D", 0x220)? & 0x180 != 0 || ui.pipes.iter().any(|p| p.compiled.pipeline.state.stencil.is_some()) {
        return Err(no("a depth buffer or a stencil test in a pass without".into()));
    }
    if rd(smelt_cmd::fixed::U_EOR, 2).as_deref() != Some(&smelt_cmd::size::usc_addr_words(target.0)[..]) {
        return Err(no("the end-of-tile program does not name the target".into()));
    }
    if (Some(desc.target.format), (desc.target.width, desc.target.height)) != (target_format(ui.format), outside.target(ui)) {
        return Err(no(format!("the target is {:?}, the pass {}x{} of MTLPixelFormat {}", desc.target, ui.width, ui.height, ui.format)));
    }
    if store(ui.format, job.colour0).iter().any(|&(at, w)| rd(at, 1) != Some(vec![w])) || ui.draws.iter().any(|d| ui.pipes[d.pipe].colour0.is_some_and(|c| c != job.colour0)) {
        return Err(no("the end-of-tile program does not store the tile word the pipelines have colour 0 in".into()));
    }
    let state = &smelt_cmd::build::target_state(desc).words[..8];
    // An image state is named by its address in the heap of texture states >> 4; bit 26 and bit 2 (a pass that loads) are flags.
    let names_target = |word: u32, what: &str| -> Result<(), String> {
        let a = 0xf0_4000_0000 + (((word & 0xff_ffff) as u64 & !4) << 4);
        if word >> 24 != 4 || rd(a, 8).as_deref() != Some(state) {
            return Err(no(format!("{what} {word:08x} does not name the target's state")));
        }
        Ok(())
    };

    // The TA command as it is submitted, and its record: the term block's first {stream / 8, length / 8} and the word before the count.
    let ta = smelt_cmd::build::ta(desc, 0).words;
    let rec = (ta[0x18 / 4] as u64 | (ta[0x1c / 4] as u64) << 32) & MASK40;
    if [ta[0x18 / 4], ta[0x1c / 4] & 0xff] != [part("TA", 0x18)?, part("TA", 0x1c)? & 0xff] {
        return Err(no(format!("the TA command names the record {rec:#x}, the job's is another")));
    }
    // The table of the scissors, which the GPU writes: as long as the vendor's for as many. A short one ran over what is behind it, and the pass was dropped.
    let [from, end] = if ui.draws.is_empty() { [0; 2] } else { [crate::kickopts::SCISSORS_AT as u32, crate::kickopts::scissors_end(scissors(&ui.draws))? as u32] };
    let names = [ta[0x48 / 4], part("3D", 0x98)?, ta[0x50 / 4], part("3D", 0xa0)?, part("3D", 0xa8)?];
    if names != [from, from, end, end, end] {
        return Err(no(format!("the table of {} scissors must end at {end:#x}: {names:08x?}", scissors(&ui.draws))));
    }
    let r = rd(rec, 4).ok_or_else(|| no(format!("the TA record {rec:#x} is not mapped")))?;
    let was = base.snap.find(rec, 4).map(|(i, k)| &base.snap.bufs[i].words[k..k + 4]).ok_or_else(|| no("pm4 has no TA record".into()))?;
    if [r[1], r[3]] != [was[1], was[3]] {
        return Err(no(format!("the TA record {r:08x?} is not pm4's {was:08x?} beside its two addresses")));
    }
    let (first, count) = (GEN + ((r[0] as u64) << 3), (r[2] as u64 | ((r[3] & 0xff) as u64) << 32) + 8);
    let count = rd(count, 1).ok_or_else(|| no(format!("the stream's chunk count at {count:#x}")))?[0] as usize;
    if count == 0 || count > 64 {
        return Err(no(format!("{count} chunks of stream")));
    }
    let chunks = rd(first, 2 * count).ok_or_else(|| no(format!("the stream's chunks at {first:#x}")))?;
    for (i, c) in chunks.chunks(2).enumerate() {
        let (a, n) = (0xeb_0000_0000 + 8 * c[0] as u64, 8 * c[1] as u64);
        if a != STREAM + 0x800 * i as u64 || n == 0 || n > 0x800 {
            return Err(no(format!("stream chunk {i} is {a:#x}+{n:#x}")));
        }
        follow(a, n, &|| format!("stream chunk {i}"))?;
    }
    // The last chunk ends with the end word.
    let end = STREAM + 0x800 * (count as u64 - 1) + 8 * chunks[2 * count - 1] as u64;
    // Of a pass without a draw the end word is all there is.
    let from = (end - 16).max(STREAM);
    let tail = rd(from, ((end - from) / 4) as usize).unwrap_or_default();
    if !tail.contains(&0x0100_c020) {
        return Err(no(format!("the stream's last chunk, to {end:#x}, has no end word")));
    }

    // The stream, read back. `read` follows its pointers through `rd`, so an unmapped one ends here.
    let read = if ui.draws.is_empty() { multi::read_any } else { multi::read };
    let back = read(&|a, n| rd(a, n), STREAM).map_err(|e| no(format!("the stream does not read back: {e}")))?;
    let pds_data = if ui.draws.is_empty() { 0 } else { PDS_DATA.0 };
    if back.pass.draws != job.pass.draws || back.at != (Place { stream: STREAM, consts: CONSTS_VA, pds_data }) {
        let k = back.pass.draws.iter().zip(&job.pass.draws).position(|(a, b)| a != b).unwrap_or(back.pass.draws.len().min(job.pass.draws.len()));
        return Err(no(format!("the stream reads back as other draws, from draw {k} of {}", job.pass.draws.len())));
    }

    // The pipelines, but for the buffers in their vertex data, which `draws` holds.
    let still = |p: &multi::Pipeline| {
        let mut p = p.clone();
        for (i, _) in p.fetch.written() {
            p.vertex_data[i] = 0;
        }
        p
    };
    // Two draws of the same two pipelines say nothing twice.
    let mut alike = std::collections::BTreeSet::new();
    for (k, d) in job.pass.draws.iter().enumerate() {
        if fast && !alike.insert((back.pass.draws[k].pipe, d.pipe)) { continue }
        if back.pass.pipes.get(back.pass.draws[k].pipe).map(still) != job.pass.pipes.get(d.pipe).map(still) {
            return Err(no(format!("draw {k} reads back with another pipeline")));
        }
    }
    // The bytes of indices the GPU may read ahead.
    for b in job.built.blocks.iter().filter(|b| b.part == multi::Part::IndexRecord) {
        let w = rd(b.va, 3).ok_or_else(|| no("an index record".into()))?;
        let (a, n) = (w[0] as u64 | (w[1] as u64) << 32, w[2] as u64);
        if !outside.holds(a, n) { follow(a, n, &|| format!("draw {}: index bytes", b.draw))? }
    }
    // The one pointer `read` does not follow: a draw's tail.
    for b in job.built.blocks.iter().filter(|b| b.part == multi::Part::StreamDraw) {
        let w = rd(b.va, 6).ok_or_else(|| no("a draw block".into()))?;
        let a = GEN + ((w[2] as u64) << 3);
        follow(a, 0x10, &|| format!("draw {}: tail", b.draw))?;
        let t = rd(a, 4).unwrap();
        if t[..2] != [0, 0x1000_0000] && t != [0, 0, 4, 0x2000_0000] {
            return Err(no(format!("draw {}: the tail at {a:#x} is {t:08x?}", b.draw)));
        }
    }

    // Every program named is one we placed, whole.
    let block = |a: u64| pipes.programs.blocks.iter().find(|(b, _)| *b == a);
    let mut program = |a: u64, what: &dyn Fn() -> String| -> Result<(), String> {
        let (_, w) = block(a).ok_or_else(|| no(format!("{}: no program of ours starts at {a:#x}", what())))?;
        if !same(a, w) {
            return Err(no(format!("{}: the program at {a:#x} is not in the job as placed", what())));
        }
        Ok(())
    };
    for (i, p) in back.pass.pipes.iter().enumerate() {
        let at = |x: &str| format!("pipeline {i}: {x}");
        program(PDS + ((p.shared[0] as u64) << 4), &|| at("shared PDS code"))?;
        program(PDS + (p.vertex[2] & 0xff_ffff) as u64 * 16, &|| at("vertex PDS code"))?;
        for (u, what) in [(p.shared_usc, "shared USC"), (p.frag_usc, "fragment USC")] {
            if let Some(u) = u {
                program(USC + ((u[0] as u64) << 2), &|| at(what))?;
            }
        }
        let n = p.vertex_data.len();
        let u = *p.vertex_data.get(n.wrapping_sub(2)).ok_or_else(|| no(at("vertex PDS data")))?;
        program(USC + ((u as u64) << 2), &|| at("vertex USC"))?;
        let e = IND + 16 * (p.state.ed & 0xfff) as u64;
        program(e, &|| at("0xed entry"))?;
        let e = rd(e, 4).unwrap();
        let d = PDS + (((e[0] & !(1 << 31)) as u64) << 4);
        program(d, &|| at("per-pixel descriptor"))?;
        program(USC + ((rd(d, 1).unwrap()[0] as u64) << 2), &|| at("per-pixel USC"))?;
        if e[1] != 0 {
            program(PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80, &|| at("fragment PDS code"))?;
        }
        if e[3] != 0 {
            program(PDS + e[3] as u64, &|| at("varyings' PDS block"))?;
        }
        for d in p.shared_dma.iter().chain(&p.frag_dma) {
            if let Src::Va(a) = d.src {
                follow(a, 4 * d.words as u64, &|| at("driver constants"))?;
            }
        }
    }

    crate::uiown::check(&rd, &back.pass, ui, job.colour0).map_err(no)?;
    crate::uivert::check(&rd, &back.pass, ui).map_err(no)?;

    // What each draw reads.
    for (k, (d, u)) in back.pass.draws.iter().zip(&ui.draws).enumerate() {
        let at = |x: &str| format!("draw {k}: {x}");
        out.draws += 1;
        for b in &d.buffers {
            if !outside.holds(b.va, b.size as u64) { follow(b.va, b.size as u64, &|| at("vertex buffer"))? }
        }
        let mut last = d.first as u64 + d.count as u64 - 1;
        if let Some(i) = d.index {
            let n = i.bits as u64 / 8;
            let (a, bytes) = (i.va + d.first as u64 * n, d.count as u64 * n);
            if !outside.holds(a, bytes) { follow(a, bytes, &|| at("index buffer"))? }
            let from = i.va & !3;
            let count = ((i.va + d.count as u64 * n - from).div_ceil(4)) as usize;
            let words = rd(from, count).or_else(|| outside.read(from, count)).ok_or_else(|| no(at("index buffer")))?;
            let of = |j: u64| -> u64 {
                let b = i.va - from + j * n;
                let w = words[(b / 4) as usize] as u64;
                if n == 4 { w } else { w >> (8 * (b % 4)) & 0xffff }
            };
            last = (0..d.count as u64).map(of).filter(|&x| !(d.topology == Topology::Strip && x == (1u64 << i.bits) - 1)).max().unwrap_or(0);
            last = u64::try_from(last as i64 + d.base_vertex as i64).map_err(|_| no(at("a negative vertex")))?;
        }
        // A record per vertex, or per instance; the last one as far as it is read.
        let f = &back.pass.pipes[d.pipe].fetch;
        for (i, b) in d.buffers.iter().enumerate() {
            let by_instance = f.fetches.iter().any(|x| x.binding == i && x.instance);
            let step = f.fetches.iter().find(|x| x.binding == i).and_then(|x| x.step).map_or(1, |s| back.pass.pipes[d.pipe].vertex_data[s].max(1));
            let reads = f.fetches.iter().filter(|x| x.binding == i).map(|x| x.offset + 4 * x.words).max().unwrap_or(b.stride) as u64;
            let (n, to) = if by_instance { ((d.instances as u64 - 1) / step as u64, reads) } else { (last, b.stride as u64) };
            if n * b.stride as u64 + to > b.size as u64 {
                return Err(no(at(&format!("{} {n} of {} bytes past {:#x} bytes", if by_instance { "record" } else { "vertex" }, b.stride, b.size))));
            }
        }
        let push = d.push.as_ref().ok_or_else(|| no(at("no push block")))?;
        let p = &ui.pipes[u.pipe].push;
        if push.len() * 4 < p.len as usize {
            return Err(no(at("a short push block")));
        }
        for f in &p.fields {
            let i = f.offset as usize / 4;
            let pair = || push[i] as u64 | (push[i + 1] as u64) << 32;
            let bound = |slot: u32| u.buffers.get(&(f.stage, slot)).and_then(|b| Some((b.offset, outside.len(ui, b.buffer)?))).ok_or_else(|| no(at("a slot without a buffer")));
            match f.kind {
                Kind::Buffer { slot, .. } => {
                    // The whole buffer, also before the bind offset: a shader may reach back.
                    let (offset, length) = bound(slot)?;
                    let a = pair().wrapping_add(1 << 31).wrapping_sub(offset);
                    if !outside.holds(a, length) { follow(a, length, &|| at(&format!("{:?} buffer {slot}", f.stage)))? }
                }
                Kind::Bounds { slot } => {
                    let (offset, length) = bound(slot)?;
                    if pair() != offset | length << 32 {
                        return Err(no(at(&format!("{:?} buffer {slot}'s bounds are {:#x}", f.stage, pair()))));
                    }
                }
                Kind::ZeroAddress => {
                    follow(pair(), 16, &|| at("the zero range"))?;
                    if rd(pair(), 4) != Some(vec![0; 4]) {
                        return Err(no(at("the zero range is not zero")));
                    }
                }
                Kind::Texture { slot } => {
                    let e = IMAGES + 0x20 * push[i] as u64;
                    follow(e, 0x20, &|| at(&format!("texture {slot}'s entry")))?;
                    let e: [u32; 8] = rd(e, 8).unwrap().try_into().unwrap();
                    let ti = u.textures[&(f.stage, slot)];
                    let (t, o) = (&ui.textures[ti], outside.textures.get(&ti));
                    let (w, h) = ((e[0] >> 27 | (e[1] & 0x3ff) << 5) + 1, (e[1] >> 10 & 0x3fff) + 1);
                    let (va, row) = (e[2] as u64 | ((e[3] & 0xff) as u64) << 32, (e[3] >> 14 & 0xffff) as u64 + 1);
                    if t.format == TWO_PLANES {
                        // Both entries at one element, their texels, and the word by which the program finds the second array.
                        let [first, second] = planes(t, va, o)?;
                        let there = PLANES + 0x20 * push[i] as u64;
                        follow(there, 0x20, &|| at(&format!("texture {slot}'s second entry")))?;
                        follow(va, second_plane(t) + 2 * t.width as u64 * t.height as u64, &|| at(&format!("texture {slot}'s planes")))?;
                        let word = ui.pipes[u.pipe].planes.and_then(|a| rd(a, 1));
                        if va % 0x1000 != 0 || e != first || rd(there, 8).as_deref() != Some(&second[..]) || word != Some(vec![(PLANES >> 4) as u32]) {
                            return Err(no(at(&format!("texture {slot}'s planes: {e:08x?}, array {word:08x?}"))));
                        }
                        continue;
                    }
                    if t.format == ASTC {
                        // Blocks and no rows: as many bytes as `place_blocks` makes, and the entry of just this picture.
                        let blocks = t.width.div_ceil(4).next_power_of_two() as u64 * t.height.div_ceil(4).next_power_of_two() as u64;
                        follow(va, 16 * blocks, &|| at(&format!("texture {slot}'s blocks")))?;
                        if va % 0x1000 != 0 || image(t, va, o).as_ref() != Ok(&e) {
                            return Err(no(at(&format!("texture {slot}'s entry {e:08x?} is not its own"))));
                        }
                        continue;
                    }
                    let bpp = texel_bytes(t.format).ok_or_else(|| no(at(&format!("texture {slot} of format {}", t.format))))?;
                    // With levels there are no rows, and bit 29 is not theirs; `image` below holds the entry's other words.
                    let (row, size) = if t.levels > 1 { (w as u64, uimips::offsets(w, h, t.levels, bpp)[t.levels as usize]) } else { (row, row * h as u64 * bpp as u64) };
                    if (w, h) != (t.width, t.height) || row < w as u64 {
                        return Err(no(at(&format!("texture {slot}'s entry is {w}x{h}, rows of {row}, of a {}x{} one", t.width, t.height))));
                    }
                    match o {
                        // `image` below holds its rows to its memory.
                        Some(o) if o.va == va => {}
                        Some(o) => return Err(no(at(&format!("texture {slot}'s texels are at {va:#x}, the picture at {:#x}", o.va)))),
                        None => follow(va, size, &|| at(&format!("texture {slot}'s texels")))?,
                    }
                    if va % 0x1000 != 0 || image(t, va, o).as_ref() != Ok(&e) {
                        return Err(no(at(&format!("texture {slot}'s entry {e:08x?} is not its own"))));
                    }
                }
                Kind::Sampler { .. } | Kind::ConstexprSampler => {
                    for a in SAMPLER_ARRAYS {
                        let e = a + 0x10 * push[i] as u64;
                        follow(e, 0x10, &|| at("sampler entry"))?;
                        if rd(e, 4) == Some(vec![0; 4]) {
                            return Err(no(at(&format!("the sampler entry {e:#x} is empty"))));
                        }
                    }
                }
                Kind::FetchedColor { .. } => if push[i] != pushbind::IN_PLACE {
                    return Err(no(at("a colour not read in place")));
                },
                Kind::Other(n) => return Err(no(at(n))),
            }
        }
    }

    // The background's two sources, with the words after them, and the program it starts, which stays pm4's.
    let d = PDS + part("3D", 0x1d0)? as u64;
    let x = rd(d, 9).ok_or_else(|| no(format!("the background's PDS data {d:#x}")))?;
    if part("3D", 0x1e8)? as u64 != d - PDS + 0x10 || [x[1], x[5]] != [0x80; 2] || x[8] != base.places.usc_word {
        return Err(no(format!("the background's PDS data is {x:08x?}")));
    }
    for w in [&x[0..3], &x[4..7]] {
        let words = (w[2] & 0xfff) as u64;
        if w[2] >> 28 != 9 || words == 0 || words > 4 {
            return Err(no(format!("the background's DMA {w:08x?}")));
        }
        follow(w[0] as u64 | (w[1] as u64) << 32, 4 * words, &|| "the background's words".into())?;
    }
    let at = |i: usize| rd(x[i] as u64 | (x[i + 1] as u64) << 32, 1).unwrap()[0];
    names_target(at(4), "the second word")?;
    if ui.load {
        names_target(at(0), "the loaded target's word")?;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pushbind::{Binding, Field};
    use crate::vcown;
    use std::path::PathBuf;

    pub(crate) use crate::pushbind::grabs::grabs;

    pub(crate) fn base() -> Option<(PathBuf, IosBase)> {
        let d = PathBuf::from(std::env::var("PVRSP").ok()?).join("ios3pm/pm4");
        let mut b = IosBase::load_pm4(&d).ok()?;
        b.size = TARGET;
        Some((d, b))
    }

    /// A target region, as large as the largest of a pass.
    pub(crate) fn region() -> crate::pvrexec::HostRegion {
        zeroed(ROOM)
    }

    /// `len` zeros for an executor to draw into, given back as it goes; kept for good after a hang, as the phone's. Every test's kicker has one, some a hundred: left
    /// behind, they were half of the 13 GB the whole suite had grown to.
    pub(crate) fn zeroed(len: usize) -> crate::pvrexec::HostRegion {
        let layout = std::alloc::Layout::from_size_align(len, 0x4000).unwrap();
        // SAFETY: a layout of nonzero size.
        let p = unsafe { std::alloc::alloc_zeroed(layout) };
        let at = p as usize;
        // SAFETY: allocated right here with this layout, used by nothing else, and given back once, as the region goes.
        unsafe { crate::pvrexec::HostRegion::new(p, len, Some(Box::new(move || std::alloc::dealloc(at as *mut u8, layout)))) }
    }

    /// Words of a recording: zeros past the end of a buffer.
    pub(crate) fn rd(s: &Snapshot, a: u64, n: usize) -> Option<Vec<u32>> {
        let b = s.bufs.iter().find(|b| b.va <= a && a < b.va + 4 * b.words.len() as u64)?;
        let at = ((a - b.va) / 4) as usize;
        let mut v = b.words[at..(at + n).min(b.words.len())].to_vec();
        v.resize(n, 0);
        (a % 4 == 0).then_some(v)
    }

    /// The vertex and the per-pixel USC program a pipeline names, in memory `r`.
    pub(crate) fn usc(r: &dyn Fn(u64, usize) -> Option<Vec<u32>>, p: &multi::Pipeline) -> Option<[Vec<u32>; 2]> {
        let one = |start: u32| {
            let a = USC + ((start as u64) << 2);
            let mut w = Vec::new();
            loop {
                let x = r(a + 4 * w.len() as u64, 1)?[0];
                w.push(x);
                if [0x8000_031c, 0x8000_071c, 0x8000_0b1c].contains(&x) { return Some(w) }
                if w.len() > 0x4000 { return None }
            }
        };
        let e = r(IND + 16 * (p.state.ed & 0xfff) as u64, 1)?[0] & !(1 << 31);
        let d = r(PDS + ((e as u64) << 4), 1)?[0];
        Some([one(p.vertex_data[p.vertex_data.len() - 2])?, one(d)?])
    }

    /// `p` without what depends on where its programs and buffers lie.
    fn placeless(p: &multi::Pipeline) -> multi::Pipeline {
        let mut p = p.clone();
        (p.shared[0], p.vertex[2], p.state.ed) = (0, 0, p.state.ed & !0xfff);
        for u in [&mut p.shared_usc, &mut p.frag_usc].into_iter().flatten() { u[0] = 0 }
        let n = p.vertex_data.len();
        p.vertex_data[n - 2] = 0;
        for (i, _) in p.fetch.written() { p.vertex_data[i] = 0 }
        p
    }

    pub(crate) struct Kept { pub(crate) pipe: Pipe, pub(crate) usc: [Vec<u32>; 2] }

    /// The compiles of all grabs that have a description, in one session. Made once for all tests: each gets a copy of its own to place more in.
    fn compiles() -> (Pipes, &'static [Kept]) {
        static ALL: std::sync::OnceLock<(Programs, u64, Vec<Kept>)> = std::sync::OnceLock::new();
        let (p, triangles, kept) = ALL.get_or_init(|| for_all(|| { let (p, kept) = compile_all(grabs()); (p.programs, p.triangles, kept) }));
        (Pipes { programs: p.clone(), own: None, vert: None, triangles: *triangles }, kept)
    }

    /// `f` on a thread of its own: what is made once for all tests has nothing of the switches ([`SPILL`], `uipool::FAST`) of the test that asks first.
    fn for_all<T: Send>(f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| s.spawn(f).join()).unwrap_or_else(|e| std::panic::resume_unwind(e))
    }

    fn compile_all(g: &[(String, Snapshot)]) -> (Pipes, Vec<Kept>) {
        let (mut pipes, mut kept) = (Pipes::default(), Vec::new());
        for (n, s) in g {
            let mut f = vcown::find_programs(s).unwrap();
            // On the phone such a compile is asked for again; here the pixel program says the same (test below).
            f.colour0 = f.colour0.or_else(|| written(&f.fragment.1));
            let Some(mut push) = pushbind::grabs::describe(&Programs::new(ARENA).add(&f).unwrap()) else {
                println!("UI {n}: no description of this pair in the tables");
                continue;
            };
            // fixed_vert_lph_spc and std_vert0_lph: one buffer, Metal index 1, 48 bytes a vertex.
            if !n.contains("displayPresent") {
                push.bindings = vec![Binding { binding: 0, slot: 1, stride: Some(48) }];
            }
            let pipe = pipes.add(&f, push).unwrap_or_else(|e| panic!("{n}: {e}"));
            let u = usc(&|a, k| rd(s, a, k), &multi::read(&|a, k| if a == STREAM || a > STREAM && a < STREAM + 136 {
                f.vdm.get(((a - STREAM) / 4) as usize..).and_then(|w| w.get(..k)).map(|w| w.to_vec()) } else { rd(s, a, k) }, STREAM).unwrap().pass.pipes[0]).unwrap();
            kept.push(Kept { pipe, usc: u });
        }
        (pipes, kept)
    }

    /// The tile word of a pixel program's last write (`passes::tile_write`): bits 18 and 19 are the word's bits 1 and 0. Its bit 2, bit 17, is
    /// also set by a write of two registers: such a word of 4 and more does not occur here.
    fn written(program: &[u32]) -> Option<u32> {
        let w = *program.get(program.len().checked_sub(2)?)?;
        Some((w >> 18 & 1) << 1 | w >> 19 & 1)
    }

    /// A pipeline's print is of its words as placed: one word of any block changed, another print; a block gone, none; placed at another place, another.
    #[cfg(feature = "ui")]
    #[test]
    fn a_print_is_of_what_was_placed() {
        let Some((p, found)) = crate::uilive::tests::fixed() else { return println!("SKIP: no grabs") };
        let push = || crate::bridge::push(p.push.as_ref().unwrap());
        let mut pipes = Pipes::default();
        let one = pipes.add(&found, push()).unwrap();
        let print = pipes.print(&one).unwrap();
        assert_eq!(pipes.print(&one), Some(print));
        for a in &one.compiled.places {
            let k = pipes.programs.blocks.iter().position(|b| b.0 == *a).unwrap();
            let last = pipes.programs.blocks[k].1.len() - 1;
            for w in [0, last] {
                pipes.programs.blocks[k].1[w] ^= 1;
                assert_ne!(pipes.print(&one), Some(print), "{a:#x} word {w}");
                pipes.programs.blocks[k].1[w] ^= 1;
            }
            let gone = pipes.programs.blocks.remove(k);
            assert_eq!(pipes.print(&one), None, "{a:#x} is gone");
            pipes.programs.blocks.insert(k, gone);
        }
        let at = std::time::Instant::now();
        assert_eq!(pipes.print(&one), Some(print));
        println!("a print takes {:?}", at.elapsed());
        // What is no block counts, too: where the app's words go, and where colour 0 is.
        for change in [(|p| p.push.clone_from(&Default::default())) as fn(&mut Pipe), |p| p.colour0 = Some(p.colour0.map_or(0, |c| c + 1)), |p| p.compiled.push.push(7), |p| p.needs.push((0x1000, vec![1]))] {
            let mut other = one.clone();
            change(&mut other);
            assert_ne!(pipes.print(&other), Some(print));
        }
        // The same compile where another one lies before it.
        let further = Arena { usc: (ARENA.usc.0 + 0x1000, ARENA.usc.1), ..ARENA };
        let mut later = Pipes { programs: Programs::new(further), ..Pipes::default() };
        let two = later.add(&found, push()).unwrap();
        assert_ne!(later.print(&two), Some(print));
    }

    /// The depth buffer's words of the 3D command are the vendor's but for its address, at 9 sizes; and what a draw asks for makes the items the vendor's
    /// draws have (`d_ios`, `d_depth`, `d_stencil`, `d_masks`: 16 of the 67 states; all 215 draws are checked in `tools/uicover_read.py`'s notes).
    #[test]
    fn depth_is_as_the_vendor_has_it() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut sizes = std::collections::BTreeSet::new();
        for (job, w, h, clear, stencil) in [("1/out/z_478x243_ds", 478, 243, 0.0f32, 0), ("1/out/z_478x243_dsclr", 478, 243, 1.0, 0), ("1/out/z_74x44_ds", 74, 44, 0.0, 0), ("1/out/z_698x338_ds", 698, 338, 0.0, 0),
            ("2/out/d_ios", 64, 64, 0.0, 0), ("2/out/d_clr1", 64, 64, 1.0, 1), ("2/out/d_clr2", 64, 64, 0.5, 90), ("2/out/d_clr3", 64, 64, 0.25, 255), ("2/out/d_780x1740", 780, 1740, 0.0, 0),
            ("2/out/d_832x1792", 832, 1792, 0.0, 0), ("2/out/d_200x440", 200, 440, 0.0, 0), ("2/out/f_352x352_ld", 352, 352, 0.0, 0), ("2/out/f_704x352_ld", 704, 352, 0.0, 0)] {
            let Ok(log) = std::fs::read(format!("{sp}/capui{job}.log")) else { return println!("SKIP: no {job}") };
            let log = String::from_utf8_lossy(&log);
            let x = log.lines().rfind(|l| l.starts_with("CMD 130.10 3D ")).unwrap().split(' ').nth(4).unwrap();
            let d3: Vec<u32> = (0..x.len() / 8).map(|i| u32::from_str_radix(&x[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect();
            let place = [d3[0xb8 / 4], d3[0xbc / 4]];
            for (o, mask, want) in depth_words((w, h), Depth { clear: clear.to_bits(), stencil }) {
                let want = if (0xb8..0xd8).contains(&o) { place[o / 4 % 2] } else { want };
                assert_eq!(d3[o / 4] & mask, want, "{job} +{o:#x}");
            }
            sizes.insert((w, h));
        }
        assert_eq!(sizes.len(), 9);
        for size in [TARGET, WIDE] {
            assert!(depth_words(size, Depth { clear: 0, stencil: 0 }).contains(&(0x224, !0, DEPTH_AT.1 as u32)));
        }
        // Depth comparison, depth written, test on, comparison, stencil failure, depth failure, pass, read and write mask, reference: items 1 and 2.
        for (c, w, on, sc, sf, df, sp, read, write, r, item1, item2) in [
            (0, 0, 0, 7, 0, 0, 0, 255, 255, 0, 0x20_0000, 0), (0, 0, 1, 7, 0, 4, 0, 255, 255, 2, 0x20_0002, 0x0e20_ffff), (0, 1, 0, 7, 0, 0, 0, 255, 255, 0, 0, 0),
            (2, 1, 0, 7, 0, 0, 0, 255, 255, 0, 0x4_0000, 0), (4, 1, 0, 7, 0, 0, 0, 255, 255, 0, 0x8_0000, 0), (6, 0, 1, 2, 0, 0, 2, 1, 2, 2, 2883586, 67240194),
            (6, 0, 1, 7, 0, 0, 2, 255, 255, 255, 2883839, 235077631), (7, 0, 1, 0, 0, 0, 0, 255, 255, 2, 3014658, 65535), (7, 0, 1, 2, 0, 0, 0, 255, 255, 2, 3014658, 67174399),
            (7, 0, 1, 2, 3, 0, 0, 255, 255, 2, 3014658, 79757311), (7, 0, 1, 2, 5, 0, 2, 15, 240, 3, 3014659, 88215536), (7, 0, 1, 2, 5, 0, 2, 255, 255, 1, 3014657, 88276991),
            (7, 0, 1, 4, 0, 0, 0, 255, 255, 2, 3014658, 134283263), (7, 0, 1, 7, 0, 0, 1, 255, 255, 2, 3014658, 235012095), (7, 0, 1, 7, 0, 0, 2, 128, 255, 170, 3014826, 235045119),
            (7, 0, 1, 7, 0, 0, 2, 255, 255, 3, 3014659, 235077631)] {
            let t = Test::new(c, w == 1, (on == 1).then_some([sc, sf, df, sp, read, write]), r).unwrap();
            assert_eq!((t.item1, t.stencil.unwrap_or(0)), (item1, item2));
        }
        assert_eq!(Test::new(7, false, None, 9), Some(Test::NONE));
        assert_eq!(Test::new(8, false, None, 0), None);
        assert_eq!(Test::new(7, false, Some([7, 0, 0, 0, !0, !0]), 0).unwrap().stencil, Some(Test::ALWAYS));
    }

    /// Where the vendor keeps colour 0 in the tile, from two sides: the end-of-tile program of the scratch draw's pass, and the last write of the
    /// pixel program. And the job of the first run on the phone (ui1), whose picture was all zeros: its program wrote word 2, its pass stored word 0.
    #[test]
    fn the_pixel_programs_write_the_word_their_pass_stores() {
        let g = grabs();
        if g.is_empty() { return println!("SKIP: no recorded grabs") }
        let mut n = BTreeMap::new();
        for (name, s) in g {
            let f = vcown::find_programs(s).unwrap();
            let w = written(&f.fragment.1);
            assert!(f.colour0.is_none_or(|c| Some(c) == w), "{name}: stored {:?}, written {w:?}", f.colour0);
            assert_eq!(w, Some(if name.contains("displayPresent") { 0 } else { 2 }), "{name}");
            *n.entry((f.colour0, w)).or_insert(0) += 1;
        }
        println!("UI colour 0: (stored, written) {n:?}");
        assert!(n[&(Some(2), Some(2))] >= 3 && n[&(Some(0), Some(0))] >= 3);
        let d = PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/shadow1/out/ui1/smelt-ui/first");
        let Ok(s) = Snapshot::load_tri(&d) else { return println!("SKIP: no ui1") };
        let p = multi::read(&|a, k| rd(&s, a, k), STREAM).unwrap().pass;
        assert_eq!(written(&usc(&|a, k| rd(&s, a, k), &p.pipes[0]).unwrap()[1]), Some(2));
        assert_eq!(vcown::colour0(&rd(&s, smelt_cmd::fixed::U_EOR, 10).unwrap()), Some(0));
    }

    /// A pipeline of iOS's own passes in `s` as a scratch compile of it would be: `s` with one draw of it, and a kick that names that draw.
    pub(crate) fn as_compile(s: &Snapshot, p: &multi::Pipeline, push: &[u32]) -> Snapshot {
        const RECORD: u64 = 0x80_7100_0000;
        let small = Rect { x: 0, y: 0, w: 16, h: 16 };
        let draw = multi::Draw { pipe: 0, push: Some(push.to_vec()), buffers: vec![vfetch::Buffer { stride: 48, va: 0x80_0030_0000, size: 1 << 20 }; p.fetch.bindings.len()], topology: Topology::Triangles, index: None, count: 3, instances: 1, first: 0, base_vertex: 0,
            scissor: small, viewport: Viewport::flipped(16, 16) };
        let pass = multi::Pass { pipes: vec![p.clone()], draws: vec![draw], width: 16, height: 16, samples: 1, pass_words: vec![0; 5], prologue: None };
        let at = Place { stream: 0xeb_00f0_0000, consts: 0x80_7000_0000, pds_data: 0xda_00f0_0000 };
        let b = multi::build(&pass, &at).unwrap();
        let mut s = s.clone();
        s.bufs.extend([at.stream, at.consts, at.pds_data, RECORD].map(|va| Buf { va, flags: FLAGS, words: vec![0; 0x400] }));
        for (va, w) in manydraws::writes(&b) { put(&mut s, va, &w, "test").unwrap() }
        let ta = s.parts.get_mut("TA").unwrap();
        let was = (ta[6] as u64 | (ta[7] as u64) << 32) & MASK40;
        (ta[6], ta[7]) = (RECORD as u32, ta[7] & !0xff | 0x80);
        let mut r = rd(&s, was, 4).unwrap();
        [r[0], r[2]] = manydraws::state_record(&b);
        put(&mut s, RECORD, &r, "test").unwrap();
        s.bufs.sort_by_key(|b| b.va);
        s
    }

    /// iOS's pipelines whose fragment program loads its push block from the second field on, as ui4's refused compile does ("Fragment program loads
    /// (38, d)"): the description is theirs, for the field left out holds what it says. They compile, and their passes read as recorded.
    #[test]
    fn a_program_may_leave_out_its_first_field() {
        let (g, Some((dir, base))) = (grabs(), base()) else { return println!("SKIP: no pm4") };
        let (mut n, mut seen) = (Compared::default(), std::collections::HashSet::new());
        for (name, s) in g {
            for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
                for o in (0..b.words.len()).step_by(512) {
                    let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                    let first = |p: &multi::Pipeline| p.frag_dma.iter().find_map(|d| match d.src { Src::Push(o) => Some((o, d.words)), _ => None });
                    let Some(i) = r.pass.pipes.iter().position(|p| first(p) == Some((0x38, 0xd))) else { continue };
                    if !seen.insert((name.split(' ').next_back().map(str::to_owned), b.va + 4 * o as u64, b.words[o..o + r.stream_words].to_vec())) { continue }
                    let push = pushbind::grabs::skipped_first();
                    // The buffer at 48 was pushed though the program does not load it: an address, on what the shader's buffer needs.
                    let mut block = Vec::new();
                    for d in &r.pass.draws {
                        block = d.push.clone().unwrap_or(block);
                        if d.pipe == i { assert_eq!((block[13], block[12] % 16), (0x7f, 0), "{name}") }
                    }
                    let scratch = pushbind::grabs::scratch_words(&push);
                    let f = vcown::find_programs(&as_compile(s, &r.pass.pipes[i], &scratch));
                    let Ok(mut f) = f else { println!("UI {name}: {}", f.unwrap_err()); continue };
                    f.colour0 = written(&f.fragment.1);
                    let mut pipes = Pipes::default();
                    let pipe = pipes.add(&f, push.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
                    // The same programs with a block that is not the description's are another pipeline's.
                    let mut wrong = scratch.clone();
                    (wrong[12], wrong[13]) = (0x0050_0d24, 0);
                    let mut g = vcown::find_programs(&as_compile(s, &r.pass.pipes[i], &wrong)).unwrap();
                    g.colour0 = f.colour0;
                    assert!(Pipes::default().add(&g, push).unwrap_err().contains("push-other-program"));
                    let kept = [Kept { pipe, usc: usc(&|a, k| rd(s, a, k), &r.pass.pipes[i]).unwrap() }];
                    let rec = Recording { s, index: Default::default() };
                    let (ui, taken) = match translate(&rec, &r.pass, &kept) { Ok(x) => x, Err(e) => { println!("UI {name}: {e}"); continue } };
                    let job = build(&base, &pipes, &ui, None).unwrap();
                    let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
                    let (desc, finished) = kicker.finish(&job.snap, false).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                    check(&base, &finished, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
                    compare(&rec, &r.pass, &taken, &finished, &ui, &mut n);
                    n.passes += 1;
                }
            }
        }
        println!("UI first field left out: {n:?}");
        if !g.is_empty() { assert!(n.passes > 0) }
    }

    /// iOS's instanced draws (without stencil), whose pipelines no scratch draw was recorded of: as jobs of ours they read as recorded, the number
    /// of instances included. And that number is what the recording's own data say: a draw of 4 corners an instance reads 16 bytes for each,
    /// and what it reads next starts right behind them.
    #[test]
    fn instanced_draws_read_the_same() {
        let (g, Some((dir, base))) = (grabs(), base()) else { return println!("SKIP: no pm4") };
        let (mut n, mut seen, mut numbers) = (Compared::default(), std::collections::HashSet::new(), std::collections::BTreeSet::new());
        let mut not: BTreeMap<String, usize> = BTreeMap::new();
        for (name, s) in g {
            for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
                for o in (0..b.words.len()).step_by(512) {
                    let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                    if !seen.insert((name.split(' ').next_back().map(str::to_owned), b.va + 4 * o as u64, b.words[o..o + r.stream_words].to_vec())) { continue }
                    let mut push = Vec::new();
                    let (mut pipes, mut kept, mut done) = (Pipes::default(), Vec::new(), std::collections::HashSet::new());
                    for d in &r.pass.draws {
                        push = d.push.clone().unwrap_or(push);
                        let p = &r.pass.pipes[d.pipe];
                        if d.instances < 2 { continue }
                        if (d.topology, d.count) == (Topology::Strip, 4) {
                            let at = |i: usize| push[i] as u64 | (push[i + 1] as u64) << 32;
                            assert_eq!(at(0) - at(2), 16 * d.instances as u64, "{name}");
                            numbers.insert(d.instances);
                        }
                        if !done.insert(d.pipe) { continue }
                        let why = if p.state.stencil.is_some() { Err("a stencil pipeline".to_string()) } else {
                            let f = vcown::find_programs(&as_compile(s, p, &push)).map_err(|e| format!("find: {e}"));
                            f.and_then(|mut f| {
                                f.colour0 = written(&f.fragment.1);
                                let d = pushbind::grabs::describe_loads(p).ok_or("no description")?;
                                Ok(Kept { pipe: pipes.add(&f, d)?, usc: usc(&|a, k| rd(s, a, k), p).ok_or("a program is not in the dump")? })
                            })
                        };
                        match why { Ok(k) => kept.push(k), Err(e) => *not.entry(e.chars().take(80).collect()).or_default() += 1 }
                    }
                    if kept.is_empty() { continue }
                    let rec = Recording { s, index: Default::default() };
                    let (ui, taken) = translate(&rec, &r.pass, &kept).unwrap();
                    assert!(ui.draws.iter().any(|d| d.instances > 1));
                    let job = build(&base, &pipes, &ui, None).unwrap();
                    let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
                    let (desc, finished) = kicker.finish(&job.snap, false).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                    check(&base, &finished, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
                    compare(&rec, &r.pass, &taken, &finished, &ui, &mut n);
                    n.passes += 1;
                }
            }
        }
        println!("UI instanced: {n:?}, instances {numbers:?}");
        for (e, k) in &not { println!("UI   instanced, not taken {k}: {e}") }
        if !g.is_empty() { assert!(n.passes > 0 && numbers.len() >= 3) }
    }

    /// A recording's memory. The dumps never hold iOS's own vertex, index and constant buffers (the CPU cannot read them), so there every
    /// word is made from its address: a job that reads it from any other place than the recording does shows at once. Index buffers get
    /// indices below the number of vertices.
    pub(crate) struct Recording<'a> {
        pub(crate) s: &'a Snapshot,
        pub(crate) index: std::cell::RefCell<std::collections::HashMap<u64, u16>>,
    }

    impl Recording<'_> {
        fn half(&self, a: u64) -> u16 {
            if let Some(&x) = self.index.borrow().get(&a) { return x }
            let w = rd(self.s, a & !3, 1).map_or_else(|| ((a & !3).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 24) as u32, |w| w[0]);
            (w >> (8 * (a & 2))) as u16
        }
        /// Bytes `start..end`, both even.
        fn bytes(&self, start: u64, end: u64) -> Vec<u8> {
            (start..end).step_by(2).flat_map(|a| self.half(a).to_le_bytes()).collect()
        }
        /// Gives the indices at `i` where the dump has none: at most `vertices - 1` each.
        fn indices(&self, i: Index, count: u64, vertices: u64) {
            for k in 0..count * i.bits as u64 / 16 {
                let a = i.va + 2 * k;
                if rd(self.s, a & !3, 1).is_none() {
                    let low = i.bits == 16 || k % 2 == 0;
                    self.index.borrow_mut().entry(a).or_insert(if low { (a / 2 % vertices.clamp(1, 0xffff)) as u16 } else { 0 });
                }
            }
        }
    }

    /// A recorded pass of iOS's as the plain description the live path makes of a record, and the draws of it that are in it: those of
    /// pipelines with a recorded compile. What the recording cannot give: texels (the vendor's compressed layout), so each texture gets a
    /// pattern of its size and format; the lengths of buffers without bounds; and most buffers' bytes ([`Recording`]).
    pub(crate) fn translate(rec: &Recording, r: &multi::Pass, kept: &[Kept]) -> Result<(Ui, Vec<usize>), &'static str> {
        let s = rec.s;
        if r.prologue.is_some() || r.samples != 1 { return Err("the driver's own draw, or samples") }
        let mut which = Vec::new();
        for p in &r.pipes {
            let u = usc(&|a, k| rd(s, a, k), p).ok_or("a program is not in the dump")?;
            which.push(kept.iter().position(|k| k.usc == u && placeless(&k.pipe.compiled.pipeline) == placeless(p)));
        }
        let known: Vec<usize> = which.iter().flatten().copied().collect();
        if known.is_empty() { return Err("no pipeline with a recorded compile") }
        let mut ui = Ui { depth: None, width: 0, height: 0, format: BGRA8, load: false, undefined: false, clear: [0; 2], pipes: known.iter().map(|&k| kept[k].pipe.clone()).collect(), draws: vec![],
            buffers: vec![], textures: vec![], samplers: vec![] };
        // First, as the buffers of one draw may lie next to the indices of another.
        let vertices = r.draws.iter().flat_map(|d| &d.buffers).map(|b| (b.size as u64).min(0x1000) / b.stride.max(1) as u64).min().unwrap_or(16);
        for d in &r.draws {
            if let Some(i) = d.index { rec.indices(i, d.count as u64, vertices) }
        }
        let mut push = Vec::new();
        let mut taken = Vec::new();
        for (k, d) in r.draws.iter().enumerate() {
            push = d.push.clone().unwrap_or(push);
            let Some(pipe) = which[d.pipe].map(|_| which[..d.pipe].iter().flatten().count()) else { continue };
            taken.push(k);
            let p = &ui.pipes[pipe].push.clone();
            let (mut buffers, mut textures, mut samplers) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
            let add = |ui: &mut Ui, start: u64, a: u64, end: u64| -> Bind {
                ui.buffers.push(Arc::new(rec.bytes(start, end)));
                Bind { buffer: ui.buffers.len() - 1, offset: a - start }
            };
            let pair = |o: u32| push[o as usize / 4] as u64 | (push[o as usize / 4 + 1] as u64) << 32;
            for f in &p.fields {
                match f.kind {
                    Kind::Buffer { slot, .. } => {
                        let a = pair(f.offset) + (1 << 31);
                        let bounds = p.fields.iter().find(|x| x.stage == f.stage && x.kind == Kind::Bounds { slot }).map(|x| pair(x.offset));
                        // With bounds the buffer's own start and length are known; else a page or two around the address.
                        let b = match bounds {
                            Some(b) => {
                                let start = a - (b & 0xffff_ffff);
                                add(&mut ui, start, a, start + (b >> 32))
                            }
                            None => add(&mut ui, a & !0xfff, a, a + 0x200),
                        };
                        buffers.insert((f.stage, slot), b);
                    }
                    Kind::Texture { slot } => {
                        let (element, word) = (push[f.offset as usize / 4], push[f.offset as usize / 4 + 1]);
                        // Without its entry (a dump of limited size) the size is made up.
                        let (w, h) = rd(s, IMAGES + 0x20 * element as u64, 8).map_or((64, 48), |e| ((e[0] >> 27 | (e[1] & 0x3ff) << 5) + 1, (e[1] >> 10 & 0x3fff) + 1));
                        let Some(bpp) = texel_bytes(word >> 16) else { return Err("a texture format without a linear entry") };
                        // As many levels as the recorded entry has, where we can make them.
                        let levels = rd(s, IMAGES + 0x20 * element as u64, 8).filter(|e| e[3] >> 29 & 1 == 1 && e[4] & 15 == 0).map_or(1, |e| (e[4] >> 10 & 15) + 1);
                        let levels = if uimips::refusal(word >> 16, w, h, levels).is_none() { levels } else { 1 };
                        let n = uimips::rows_bytes(w, h, levels, bpp) as usize;
                        ui.textures.push(Texture { format: word >> 16, swizzle: [2, 3, 4, 5], width: w, height: h, word, levels, bytes: Arc::new((0..n).map(|i| (i * 7 + ui.textures.len()) as u8).collect()) });
                        textures.insert((f.stage, slot), ui.textures.len() - 1);
                    }
                    Kind::Sampler { slot } => {
                        let element = push[f.offset as usize / 4] as u64;
                        let e = SAMPLER_ARRAYS.map(|a| rd(s, a + 0x10 * element, 4).unwrap_or_default().try_into().unwrap_or_default());
                        ui.samplers.push(Sampler { entries: e, word: push[f.offset as usize / 4 + 1] });
                        samplers.insert((f.stage, slot), ui.samplers.len() - 1);
                    }
                    _ => {}
                }
            }
            for (b, v) in p.bindings.iter().zip(&d.buffers) {
                // The recorded size runs to the end of the vendor's allocation: a page is enough here, and `compare` knows.
                let size = (v.size as u64).min(0x1000);
                buffers.insert((Stage::Vertex, b.slot), add(&mut ui, v.va & !0xff, v.va, v.va + size));

            }
            let n = |i: Index| i.va + d.count as u64 * i.bits as u64 / 8;
            let index = d.index.map(|i| (add(&mut ui, i.va & !0x3f, i.va, n(i)), i.bits));
            let v = [d.viewport.rect[0] >> 16, d.viewport.rect[1] >> 17];
            if d.viewport != Viewport::flipped(v[0], v[1]) { return Err("an upright viewport") }
            (ui.width, ui.height) = (ui.width.max(v[0]).max(d.scissor.x + d.scissor.w), ui.height.max(v[1]).max(d.scissor.y + d.scissor.h));
            ui.draws.push(Draw { pipe, buffers, textures, samplers, topology: d.topology, index, count: d.count, instances: d.instances, first: d.first,
                base_vertex: d.base_vertex, scissor: d.scissor, viewport: (v[0], v[1]) });
        }
        Ok((ui, taken))
    }

    /// Compares the finished job `j` with the recorded pass, both read from memory: what every draw reads, byte for byte.
    fn compare(rec: &Recording, r: &multi::Pass, taken: &[usize], j: &Snapshot, ui: &Ui, n: &mut Compared) {
        let s = rec.s;
        let ours = |a: u64, k: usize| rd(j, a, k);
        let b = multi::read(&ours, STREAM).unwrap().pass;
        assert_eq!(b.draws.len(), taken.len());
        let mut same = |a: u64, b: u64, len: u64| {
            let w = (0..len.div_ceil(4) + 1).step_by(0x400).flat_map(|k| rd(j, (b & !3) + 4 * k, 0x400).unwrap()).collect::<Vec<_>>();
            for i in (0..len).step_by(2) {
                let at = b % 4 + i;
                assert_eq!(rec.half(a + i), (w[(at / 4) as usize] >> (8 * (at & 2))) as u16, "{a:#x} / {b:#x} + {i:#x}");
            }
            n.bytes += len;
        };
        // A draw without a push block of its own uses the one before.
        let mut push = Vec::new();
        let pushes: Vec<Vec<u32>> = r.draws.iter().map(|d| {
            push = d.push.clone().unwrap_or(std::mem::take(&mut push));
            push.clone()
        }).collect();
        for (k, (&t, y)) in taken.iter().zip(&b.draws).enumerate() {
            let (x, push) = (&r.draws[t], &pushes[t]);
            let (p, q) = (&r.pipes[x.pipe], &b.pipes[y.pipe]);
            assert_eq!(placeless(p), placeless(q), "draw {k}: pipeline");
            assert_eq!(usc(&|a, k| rd(s, a, k), p), usc(&ours, q), "draw {k}: programs");
            assert_eq!((x.topology, x.count, x.instances, x.first, x.base_vertex, x.scissor, x.viewport), (y.topology, y.count, y.instances, y.first, y.base_vertex, y.scissor, y.viewport));
            for (v, w) in x.buffers.iter().zip(&y.buffers) {
                assert_eq!((v.stride, v.size.min(0x1000)), (w.stride, w.size), "draw {k}");
                same(v.va, w.va, w.size as u64);
            }
            if let (Some(i), Some(l)) = (x.index, y.index) {
                assert_eq!((i.bits, i.va % 4), (l.bits, l.va % 4));
                same(i.va, l.va, x.count as u64 * i.bits as u64 / 8);
            }
            let ours = y.push.as_ref().unwrap();
            let d = &ui.pipes[ui.draws[k].pipe].push;
            let mut seen = [false; 64];
            for f in &d.fields {
                let i = f.offset as usize / 4;
                let size = match f.kind { Kind::ConstexprSampler | Kind::FetchedColor { .. } => 1, _ => 2 };
                seen[i..i + size].fill(true);
                let pair = |w: &[u32]| w[i] as u64 | (w[i + 1] as u64) << 32;
                n.fields += 1;
                match f.kind {
                    Kind::Buffer { slot, .. } => {
                        let b = ui.draws[k].buffers[&(f.stage, slot)];
                        let len = ui.buffers[b.buffer].len() as u64 - b.offset;
                        same(pair(push) + (1 << 31), pair(ours) + (1 << 31), len);
                    }
                    Kind::Texture { .. } => {
                        assert_eq!(push[i + 1], ours[i + 1]);
                        let Some(e) = rd(s, IMAGES + 0x20 * push[i] as u64, 8) else { continue };
                        let g = rd(j, IMAGES + 0x20 * ours[i] as u64, 8).unwrap();
                        // Size, format and channel order; not the layout (bits 0-2, address, stride).
                        assert_eq!((e[0] & !7, e[1], e[4] & 0x300), (g[0] & !7, g[1], g[4] & 0x300), "draw {k}: image {e:08x?} {g:08x?}");
                        n.images += 1;
                    }
                    Kind::Sampler { .. } => {
                        assert_eq!(push[i + 1], ours[i + 1]);
                        for a in SAMPLER_ARRAYS {
                            assert_eq!(rd(s, a + 0x10 * push[i] as u64, 4), rd(j, a + 0x10 * ours[i] as u64, 4), "draw {k}: sampler");
                        }
                        n.samplers += 1;
                    }
                    // Kept from another compile of the pipeline, whose own sampler lies at another element: the same sampler.
                    Kind::ConstexprSampler => {
                        for a in SAMPLER_ARRAYS {
                            assert_eq!(rd(s, a + 0x10 * push[i] as u64, 4), rd(j, a + 0x10 * ours[i] as u64, 4), "draw {k}: the shader's sampler");
                        }
                        n.samplers += 1;
                    }
                    _ => assert_eq!(push[i..i + size], ours[i..i + size], "draw {k}: {:?}", f.kind),
                }
            }
            // Past the block's length Vulkan leaves an earlier pipeline's bytes; no program loads them.
            for i in (0..d.len as usize / 4).filter(|&i| !seen[i]) {
                assert_eq!(push[i], ours[i], "draw {k}: push word {i}");
            }
            n.draws += 1;
        }
    }

    #[derive(Debug, Default)]
    struct Compared { passes: usize, whole: usize, draws: usize, bytes: u64, fields: usize, images: usize, samplers: usize, most: usize, addresses: usize }

    /// Recorded passes of iOS's through the whole path (description, job, target words, check), each compared with its recording.
    #[test]
    fn recorded_passes_become_jobs_that_read_the_same() {
        let (g, Some((dir, base))) = (grabs(), base()) else { return println!("SKIP: no pm4") };
        if g.is_empty() { return println!("SKIP: no recorded grabs") }
        let (pipes, kept) = compiles();
        let (mut kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, region());
        let mut n = Compared::default();
        #[cfg(feature = "ui")]
        let mut shared = (Compared::default(), 0, 0);
        let mut not: BTreeMap<String, usize> = BTreeMap::new();
        let mut done = std::collections::HashSet::new();
        for (name, s) in g {
            for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
                for o in (0..b.words.len()).step_by(512) {
                    let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                    // Its own words tell a stream from its copies in other grabs.
                    if !done.insert((name.split(' ').next_back().map(str::to_owned), b.va + 4 * o as u64, b.words[o..o + r.stream_words].to_vec())) { continue }
                    let rec = Recording { s, index: Default::default() };
                    let (ui, taken) = match translate(&rec, &r.pass, &kept) {
                        Ok(x) => x,
                        Err(e) => { *not.entry(e.into()).or_default() += 1; continue }
                    };
                    let job = match build(&base, &pipes, &ui, None) {
                        Ok(j) => j,
                        Err(e) => { *not.entry(e.split(" (draw").next().unwrap().chars().take(90).collect()).or_default() += 1; continue }
                    };
                    let (desc, finished) = kicker.finish(&job.snap, false).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                    let hidden = crate::pvrexec::reserved(&desc);
                    // What the fix of ui1 is: the pass stores the word every one of its pixel programs writes.
                    let stored = vcown::colour0(&rd(&finished, smelt_cmd::fixed::U_EOR, 10).unwrap());
                    let back = multi::read(&|a, k| rd(&finished, a, k), STREAM).unwrap().pass;
                    for p in &back.pipes {
                        assert_eq!(stored, written(&usc(&|a, k| rd(&finished, a, k), p).unwrap()[1]), "{name}");
                    }
                    let c = check(&base, &finished, &job, &ui, &pipes, &desc, &hidden).unwrap_or_else(|e| panic!("{name} {:#x}: {e}", b.va + 4 * o as u64));
                    compare(&rec, &r.pass, &taken, &finished, &ui, &mut n);
                    // Again with its textures, and the target where we can, in memory of their own.
                    #[cfg(feature = "ui")]
                    {
                        let (s, pictures, target) = crate::uishared::tests::all_shared(&base, &pipes, &kicker, &ui);
                        compare(&rec, &r.pass, &taken, &s, &ui, &mut shared.0);
                        shared = (shared.0, shared.1 + pictures, shared.2 + target as usize);
                    }
                    n.passes += 1;
                    n.whole += (taken.len() == r.pass.draws.len()) as usize;
                    n.addresses += c.addresses;
                    n.most = n.most.max(c.draws);
                    // One in twenty to the end: the fake kernel gets every buffer, and holds the job's words at the kick.
                    if n.passes % 20 == 1 {
                        kicks.lock().unwrap().clear();
                        kicker.kick_finished(&desc, &finished, None).map_err(|e| format!("{e:?}")).unwrap();
                        let k = kicks.lock().unwrap();
                        let mem = &k[0].0;
                        for &(a, len) in &job.ours {
                            let w: Vec<u8> = finished.bufs.iter().find(|b| b.va == a).unwrap().words.iter().flat_map(|w| w.to_le_bytes()).collect();
                            #[cfg(feature = "ui")]
                            if crate::uisession::on() {
                                // A slot maps larger pieces than the job's buffers.
                                assert!(crate::uisession::tests::at(mem, a, w.len()).as_ref() == Some(&w), "{name}: buffer {a:#x}");
                                continue;
                            }
                            if a >> 32 == 0xf0 && !mem.contains_key(&a) { panic!("{a:#x} not given to the kernel") }
                            assert!(mem[&a][..] == w[..] && w.len() as u64 == len, "{name}: buffer {a:#x}");
                        }
                    }
                }
            }
        }
        println!("UI {n:?}");
        #[cfg(feature = "ui")]
        println!("UI in shared memory: {shared:?} (pictures, targets)");
        for (e, k) in &not { println!("UI   not taken {k}: {e}") }
        assert!(n.passes > 0);
    }

    /// Every recorded pass that becomes a job, in the order recorded: (the grab, the pass).
    pub(crate) fn recorded() -> Option<(PathBuf, IosBase, Pipes, Vec<(String, Ui)>)> {
        // Made once for all tests; the passes' bytes are behind `Arc`s.
        static ALL: std::sync::OnceLock<Vec<(String, Ui)>> = std::sync::OnceLock::new();
        let (dir, base) = base()?;
        let v = ALL.get_or_init(|| for_all(|| recorded_passes(&base))).clone();
        (!v.is_empty()).then(|| (dir, base, compiles().0, v))
    }

    fn recorded_passes(base: &IosBase) -> Vec<(String, Ui)> {
        let (g, (pipes, kept)) = (grabs(), compiles());
        let (mut done, mut v) = (std::collections::HashSet::new(), Vec::new());
        for (name, s) in g {
            for (b, o) in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400).flat_map(|b| (0..b.words.len()).step_by(512).map(move |o| (b, o))) {
                let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                if !done.insert((name.split(' ').next_back().map(str::to_owned), b.va + 4 * o as u64, b.words[o..o + r.stream_words].to_vec())) { continue }
                let Ok((ui, _)) = translate(&Recording { s, index: Default::default() }, &r.pass, &kept) else { continue };
                if build(base, &pipes, &ui, None).is_ok() { v.push((name.clone(), ui)) }
            }
        }
        v
    }

    /// A small recorded pass, finished: what the check is tried on. `load`: it loads colour 0, at this tile word.
    pub(crate) fn small(load: Option<u32>) -> Option<(IosBase, Pipes, Ui, Job, smelt_cmd::Desc, Snapshot)> {
        small_as(load, BGRA8, None)
    }

    /// [`small`] into another format, as large as `size`.
    fn small_as(load: Option<u32>, format: u64, size: Option<(u32, u32)>) -> Option<(IosBase, Pipes, Ui, Job, smelt_cmd::Desc, Snapshot)> {
        let (dir, base) = base()?;
        let g = grabs();
        let (pipes, kept) = compiles();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let reload = Reload(BTreeMap::from([((BGRA8, 0), vec![1; 19]), ((BGRA8, 2), loader(g).map_or(vec![2; 18], |l| l.0)), ((RGBA16F, 0), vec![3; 15])]));
        for (_, s) in g {
            for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
                for o in (0..b.words.len()).step_by(512) {
                    let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                    let rec = Recording { s, index: Default::default() };
                    let Ok((mut ui, _)) = translate(&rec, &r.pass, &kept) else { continue };
                    if ui.draws.len() < 3 || ui.textures.len() < 2 || ui.pipes.len() < 2 { continue }
                    ui.draws.truncate(3);
                    ui.load = load.is_some();
                    // capshare1's pass keeps colour 0 at tile word 0, these pipelines at 2.
                    if load.is_some() { ui.pipes.iter_mut().for_each(|p| p.colour0 = load) }
                    if format == RGBA16F { ui.pipes.iter_mut().for_each(|p| p.colour0 = Some(0)) }
                    ui.format = format;
                    if let Some(s) = size { (ui.width, ui.height) = s }
                    let job = build(&base, &pipes, &ui, Some(&reload)).unwrap();
                    let to = target_for(ui.width, ui.height);
                    let (desc, s) = kicker.on(to, target_format(format).unwrap()).finish_as(to, &job.snap, ui.load).map_err(|e| format!("{e:?}")).unwrap();
                    return Some((base, pipes, ui, job, desc, s));
                }
            }
        }
        None
    }

    /// iOS's own program for a pass that loads colour 0 and has RGBA16F and R32F behind it, and in how many grabs a descriptor of the second word
    /// 000f0004 (capshare1's `p3_ld_*` has the same) names it.
    fn loader(g: &[(String, Snapshot)]) -> Option<(Vec<u32>, usize)> {
        let mut found: BTreeMap<Vec<u32>, usize> = BTreeMap::new();
        for (_, s) in g {
            let mut here = std::collections::BTreeSet::new();
            for w in s.bufs.iter().filter(|b| b.va >> 32 == 0xda).flat_map(|b| b.words.chunks_exact(4)).filter(|w| w[1] == 0x000f_0004) {
                let Some(p) = rd(s, USC + ((w[0] as u64) << 2), 19) else { continue };
                let Some(n) = p.iter().position(|&x| x == 0x8000_031c) else { continue };
                if Reload::loads(&p[..=n]).is_some() { here.insert(p[..=n].to_vec()); }
            }
            for p in here { *found.entry(p).or_default() += 1 }
        }
        assert!(found.len() <= 1, "{found:08x?}");
        found.pop_first()
    }

    /// RG8 in rows: the entries of three captures whose pictures were right, but for the address (word 2 and the low byte of word 3).
    #[test]
    fn an_rg8_entry_is_the_captured_one() {
        for (w, h, want) in [(129, 129, [0x0003_8364, 0x0002_0004, 0, 0x4020_0000, 0x200, 0, 0, 0]), (23, 23, [0xb003_8364, 0x0000_5800, 0, 0x4005_8000, 0x200, 0, 0, 0]),
            (16, 16, [0x7803_8364, 0x0000_3c00, 0, 0x4003_c000, 0x200, 0, 0, 0u32])] {
            let t = Texture { format: 30, swizzle: [2, 3, 4, 5], width: w, height: h, word: 0, levels: 1, bytes: Arc::new(vec![0; (2 * w * h) as usize]) };
            let mut e = image(&t, 0x80_0037_4000, None).unwrap();
            assert_eq!((e[2], e[3] & 0xff), (0x0037_4000, 0x80));
            (e[2], e[3]) = (0, e[3] & !0xff);
            assert_eq!(e, want, "{w}x{h}");
        }
        assert_eq!([1, 10, 30, 55, 70, 80, 115, 542].map(texel_bytes), [Some(1), Some(1), Some(2), Some(4), Some(4), Some(4), Some(8), None]);
    }

    /// The display's pass into RGBA8, against the job that drew it right on the phone (shadow110): everything that names or describes the target.
    #[test]
    fn an_rgba8_target_has_the_words_that_ran() {
        let (g, Some((dir, base))) = (grabs(), base()) else { return println!("SKIP: no pm4") };
        let ran = PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/shadow1/kick/shadow110/smelt-kick/0");
        let (Ok(ran), false) = (Snapshot::load_tri(&ran), g.is_empty()) else { return println!("SKIP: no shadow110 or grabs") };
        let (pipes, kept) = compiles();
        let pipe = kept.iter().find(|k| k.pipe.colour0 == Some(0)).unwrap().pipe.clone();
        let (mut buffers, mut textures) = (BTreeMap::new(), BTreeMap::new());
        for f in &pipe.push.fields {
            match f.kind {
                Kind::Buffer { slot, .. } => { buffers.insert((f.stage, slot), Bind { buffer: 0, offset: 0 }); }
                Kind::Texture { slot } => { textures.insert((f.stage, slot), 0); }
                _ => {}
            }
        }
        let draw = Draw { pipe: 0, buffers, textures, samplers: BTreeMap::new(), topology: Topology::Strip, index: None, count: 4, instances: 1, first: 0, base_vertex: 0,
            scissor: Rect { x: 0, y: 0, w: 780, h: 1740 }, viewport: TARGET };
        let texture = Texture { format: 80, swizzle: [2, 3, 4, 5], width: 780, height: 1740, word: 0x0050_0d24, levels: 1, bytes: Arc::new(vec![7; 780 * 1740 * 4]) };
        let mut ui = Ui { depth: None, width: 780, height: 1740, format: RGBA8, load: false, undefined: true, clear: [0; 2], pipes: vec![pipe], draws: vec![draw], buffers: vec![Arc::new(vec![0; 0x1000])],
            textures: vec![texture], samplers: vec![] };
        let (mut kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        crate::iosgpu::Kicker::set_format(&mut kicker, RGBA8).unwrap();
        let job = build(&base, &pipes, &ui, None).unwrap();
        let (desc, s) = kicker.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
        check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        assert_eq!(s.parts["3D"], ran.parts["3D"]);
        assert_eq!(desc.target.format, smelt_cmd::desc::Format::Rgba8);
        // Beside the target's: the tile words of the clear and the reload program, and the clear program.
        for (a, n) in [(smelt_cmd::fixed::U_EOR, 10), (0xf0_4003_1000, 10), (PDS + smelt_cmd::fixed::P_BG_DESC as u64, 2), (PDS + smelt_cmd::fixed::P_EOT_DESC as u64, 2),
            (PDS + smelt_cmd::fixed::P_EOT_CODE as u64, 2), (smelt_cmd::fixed::U_BG, 12)] {
            assert_eq!(rd(&s, a, n), rd(&ran, a, n), "{a:#x}");
        }
        // As BGRA8 it is another job, and neither a loaded one nor one with colours behind is taken.
        crate::iosgpu::Kicker::set_format(&mut kicker, BGRA8).unwrap();
        assert_ne!(rd(&kicker.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap().1, 0xf0_4003_1000, 10), rd(&ran, 0xf0_4003_1000, 10));
        ui.load = true;
        assert!(build(&base, &pipes, &ui, None).unwrap_err().contains("ui-target-format"));
        (ui.load, ui.pipes[0].colour0) = (false, Some(2));
        assert!(build(&base, &pipes, &ui, None).unwrap_err().contains("ui-target-format"));
    }

    /// What the background of `s` does: its descriptor's second word, how many clear values it fetches, and those.
    fn background(s: &Snapshot) -> (u32, u32, Vec<u32>) {
        let at = |off: usize| PDS + s.parts["3D"][off / 4] as u64;
        let (desc, data) = (rd(s, at(0x1c8), 2).unwrap(), rd(s, at(0x1d0), 3).unwrap());
        (desc[1], data[2], rd(s, data[0] as u64 | (data[1] as u64) << 32, (data[2] & 0xfff) as usize).unwrap())
    }
    /// The target's state but for its address.
    fn state(s: &Snapshot) -> Vec<u32> {
        let mut w = rd(s, LOAD_STATE, 10).unwrap();
        (w[2], w[3]) = (0, w[3] & !0xff);
        w
    }
    /// The end-of-tile program but for the target's address.
    fn end_of_tile(s: &Snapshot) -> Vec<u32> {
        let mut w = rd(s, smelt_cmd::fixed::U_EOR, 10).unwrap();
        w[..2].fill(0);
        w
    }

    /// A pass into RGBA16F, against the vendor's own of the same formats made as the runtime makes them (capui1 `h_*`): what the pass's own words are,
    /// at the size of the largest also its whole 3D command but for where things lie. And 832x1792 in BGRA8, which differs from that by its format alone.
    #[test]
    fn a_half_float_pass_has_the_vendors_words() {
        let out = PathBuf::from(std::env::var("PVRSP").unwrap_or_default()).join("capui1/out");
        let (Ok(ld), Ok(clr)) = (Snapshot::load_capture(&out, "h_832x1792_ld"), Snapshot::load_capture(&out, "h_200x440_clr")) else { return println!("SKIP: no capui1") };
        let Some((base, pipes, ui, job, desc, s)) = small_as(Some(0), RGBA16F, Some(WIDE)) else { return println!("SKIP: no recorded grabs") };
        println!("UI {:?}", check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap());
        assert_eq!((desc.target.width, desc.target.height, desc.layout.image_size), (832, 1792, ROOM as u64));
        assert_eq!(background(&s), background(&ld));
        assert_eq!(state(&s), state(&ld));
        assert_eq!(end_of_tile(&s), end_of_tile(&ld));
        assert_eq!(rd(&s, smelt_cmd::fixed::U_BG, 15).unwrap(), [3; 15]);
        let differ = |a: &Snapshot, b: &Snapshot| -> Vec<usize> { let (a, b) = (&a.parts["3D"], &b.parts["3D"]); (0..a.len()).filter(|&i| a[i] != b[i]).map(|i| 4 * i).collect() };
        // Where programs and their data lie, the buffer at + 0x90; and the partial render's three (UICAP-NOTES 9): ours is pm4's, whose attachments are transient.
        let places = [0x54, 0x90, 0x1c8, 0x1cc, 0x1d0, 0x1e0, 0x1e4, 0x1e8, 0x1f0, 0x220];
        assert_eq!(differ(&s, &ld), places);

        // Cleared to zero it is the BGRA8 job but for the target.
        let (base, pipes, ui, job, desc, s) = small_as(None, RGBA16F, None).unwrap();
        check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        let (a, b) = (background(&s), background(&clr));
        assert_eq!(((a.0, a.1), a.2), ((b.0, b.1), vec![0; 4]));
        assert_eq!((end_of_tile(&s), s.parts["3D"][0xf8 / 4]), (end_of_tile(&clr), clr.parts["3D"][0xf8 / 4]));

        // The wide target in BGRA8: the vendor's size words, our format's.
        let (base, pipes, ui, job, desc, s) = small_as(Some(2), BGRA8, Some(WIDE)).unwrap();
        check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        assert_eq!(differ(&s, &ld), [&places[..2], &[0xf8], &places[2..]].concat());
        let p3 = Snapshot::load_capture(&out.join("../../capshare1/out"), "p3_ld_780x1740").unwrap();
        assert_eq!(s.parts["3D"][0xf8 / 4], p3.parts["3D"][0xf8 / 4]);
        let (mut a, mut b, c) = (state(&s), state(&ld), state(&p3));
        assert_eq!((a[0] & 0x7ff_ffff, a[4]), (c[0] & 0x7ff_ffff, c[4]));
        for w in [&mut a, &mut b] { (w[0], w[4]) = (w[0] >> 27, 0) }
        assert_eq!(a, b);
        // One target is not another's: a job checked with the wrong one is refused.
        let (base, pipes, mut ui, job, desc, s) = small(None).unwrap();
        ui.format = RGBA16F;
        assert!(check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap_err().contains("the target is"));
    }

    /// A clear lands in colour 0's tile word: pm4's clear program is the one of capshare1's passes, whose values are in slot order.
    #[test]
    fn a_clear_goes_to_its_tile_word() {
        let out = PathBuf::from(std::env::var("PVRSP").unwrap_or_default()).join("capshare1/out");
        let (Some((_, base)), Ok(cap)) = (base(), Snapshot::load_capture(&out, "p3_clr_780x1740")) else { return println!("SKIP: no pm4 or capshare1") };
        let program = rd(&cap, smelt_cmd::fixed::U_BG, 12).unwrap();
        assert_eq!(base.inputs().unwrap().clear_prog.to_vec(), program);
        // Colour 0 (blue 0x40, opaque), the RGBA16F (the same as halves), the R32F (red, 0).
        assert_eq!(background(&cap).2, [0xff40_0000, 0, 0x3c00_3404, 0]);
        assert_eq!(clear_words(BGRA8, [0.0, 0.0, 64.0 / 255.0, 1.0]), Some([0xff40_0000, 0]));
        assert_eq!(clear_words(RGBA16F, [0.5, -2.0, 0.0, 1.0]), Some([0xc000_3800, 0x3c00_0000]));
        assert_eq!((clear_words(BGRA8, [0.1, 0.0, 0.0, 1.0]), clear_words(RGBA16F, [0.1; 4]), clear_words(BGRA8, [2.0; 4])), (None, None, None));
        for (c0, format, want) in [(0, BGRA8, [7, 0, 0, 0]), (2, BGRA8, [0, 7, 0, 0]), (0, RGBA16F, [7, 0, 0, 9])] {
            let (base, pipes, mut ui, ..) = small(None).unwrap();
            (ui.format, ui.clear) = (format, [7, 9]);
            ui.pipes.iter_mut().for_each(|p| p.colour0 = Some(c0));
            assert_eq!(background(&build(&base, &pipes, &ui, None).unwrap().snap).2, want, "tile word {c0}");
        }
    }

    /// all1, submit 196: one draw over the left half of a `dontcare` pass. What neither drew is no difference; what only Vulkan drew is.
    #[test]
    fn what_no_draw_covers_is_no_difference() {
        let mark = UNDRAWN.to_le_bytes();
        let theirs = [[1, 2, 3, 4], [0; 4], [0; 4], [9; 4]].concat();
        let mut ours = [[1, 2, 3, 4], mark, [5; 4], mark].concat();
        assert_eq!(unmark(&theirs, &mut ours, 4), 1);
        assert_eq!(ours, [[1, 2, 3, 4], [0; 4], [5; 4], mark].concat());
        let mut ours = [mark; 4].concat();
        assert_eq!((unmark(&[0; 16], &mut ours, 8), ours), (2, vec![0; 16]));
        // As the tile holds it and as memory does, red and blue exchanged, it is one word.
        assert_eq!([mark[2], mark[1], mark[0], mark[3]], mark);
    }

    /// The larger targets lie over nothing the compiles need: the driver's constants, whose addresses are the process's.
    #[test]
    fn the_larger_targets_are_clear_of_the_compiles() {
        let (_, kept) = compiles();
        let at = crate::iosgpu::RELOCATED_TARGET_VA;
        let pages: std::collections::BTreeSet<u64> = kept.iter().flat_map(|k| &k.pipe.needs).map(|n| n.0 >> 12 << 12).collect();
        println!("UI pages of the driver's constants: {pages:x?}");
        assert!(pages.iter().all(|&p| p + 0x1000 <= at || p >= at + ROOM as u64), "{pages:x?}");
    }

    /// RGBA16F's loading program is told from BGRA8's of the same tile word, and each is taken under its own name only.
    #[test]
    fn a_loading_program_is_taken_for_its_format() {
        let p = PathBuf::from(std::env::var("PVRSP").unwrap_or_default());
        let (Ok(half), Ok(two)) = (std::fs::read(p.join("capui1/reload0_rgba16f.bin")), std::fs::read(p.join("hybrid/ui-refusals/reload2.bin"))) else { return println!("SKIP: no programs") };
        let d = std::env::temp_dir().join(format!("smelt-reload-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let read = |files: &[(&str, &[u8])]| {
            for f in std::fs::read_dir(&d).unwrap().flatten() { std::fs::remove_file(f.path()).unwrap() }
            for (n, b) in files { std::fs::write(d.join(n), b).unwrap() }
            Reload::read(&d).map(|r| r.0.into_keys().collect::<Vec<_>>())
        };
        assert_eq!(read(&[("reload0_rgba16f.bin", &half), ("reload2.bin", &two)]), Some(vec![(BGRA8, 2), (RGBA16F, 0)]));
        assert_eq!(read(&[("reload3.bin", &half), ("reload0_rgba16f.bin", &two)]), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The most tiles, and changes of the scissor, of a pass that ran and came out equal, among the dumped jobs of all runs.
    #[test]
    fn most_tiles_drawn() {
        use crate::testdumps;
        let Some(out) = testdumps::out() else { return println!("SKIP: no runs") };
        let (list, mut new) = (testdumps::listed("tiles", &out), Vec::new());
        let mut seen: Vec<(u64, u64, u64, usize, String)> = Vec::new();
        for run in std::fs::read_dir(&out).unwrap().flatten().map(|r| r.path()) {
            let Ok(log) = std::fs::read(run.join("log.txt")) else { continue };
            let log = String::from_utf8_lossy(&log);
            let clean = log.contains(": EQUAL") && !log.contains(": DIFFERENT") && !log.contains("ui: STOP");
            for job in std::fs::read_dir(run.join("smelt-ui")).into_iter().flatten().flatten().map(|j| j.path()) {
                let name = job.file_name().unwrap().to_string_lossy().into_owned();
                let counts = name.starts_with("equal") || clean && name == "last";
                let id = job.strip_prefix(&out).unwrap().to_string_lossy().into_owned();
                let is_listed = list.contains(&id);
                assert!(counts || !is_listed, "{id}: listed, and not of a pass that ran and came out equal");
                if !counts { continue }
                if !is_listed { new.push(id.clone()); if !testdumps::whole() { continue } }
                let Ok(s) = Snapshot::load_tri(&job) else { continue };
                let Ok(r) = multi::read(&|a, k| rd(&s, a, k), STREAM) else { continue };
                let p = r.pass;
                let l = asks(p.draws.iter().map(|d| (&p.pipes[d.pipe], per_instance(d.topology, d.count), d.instances as u64, d.scissor))).unwrap();
                seen.push((l.tiles, l.corners, p.draws.iter().map(|d| d.instances as u64 * per_instance(d.topology, d.count)).sum(), p.draws.len(), job.display().to_string()));
            }
        }
        new.sort();
        testdumps::not_listed("tiles", &new);
        seen.sort();
        for x in seen.iter().rev().take(6) { println!("LOAD {} tiles, {} bytes of corners, {} triangles, {} draws: {}", x.0, x.1, x.2, x.3, x.4) }
        let Some(most) = seen.last() else { return println!("SKIP: no dumped jobs") };
        assert!(most.0 >= 109_060);
    }

    /// No pass goes to the GPU that changes its scissor more often than one that drew. No run can switch that off.
    #[test]
    fn a_pass_with_too_many_scissors_is_refused() {
        let Some((base, mut pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
        assert_eq!([(TARGET, BGRA8), (WIDE, BGRA8), ((64, 48), BGRA8), (TARGET, RGBA16F), (TARGET, RGBA8)].map(|(t, f)| scissors_most(t, f)), [130, 65, 65, 65, 16]);
        let d = ui.draws[0].clone();
        let mut of = |pipes: &Pipes, draws: Vec<Draw>| {
            ui.draws = draws;
            build(&base, pipes, &ui, None).map(|j| {
                // The count is the one of the changes in the finished stream.
                let w = rd(&j.snap, STREAM, 0x1000).unwrap();
                (scissors(&ui.draws), w.iter().filter(|x| **x == 0x0a00_0000).count() as u64)
            }).map_err(|e| e.split(": ").nth(1).unwrap().to_owned())
        };
        // Tiles of two rows in turn: each unlike the one before.
        let turns = |n: u32| (0..n).map(|i| Draw { scissor: Rect { x: 0, y: i % 2 * 8, w: 16, h: 8 }, ..d.clone() }).collect::<Vec<_>>();
        assert_eq!((of(&pipes, turns(130)), of(&pipes, turns(131))), (Ok((130, 130)), Err("ui-scissors".into())));
        // Any number of draws under one.
        assert_eq!(of(&pipes, vec![d.clone(); 60]), Ok((1, 1)));
        let mut two = turns(130);
        two.extend(vec![two[129].clone(); 3]);
        assert_eq!(of(&pipes, two.clone()), Ok((130, 130)));
        two.push(turns(1)[0].clone());
        assert_eq!(of(&pipes, two), Err("ui-scissors".into()));
        // A viewport alone is a change too.
        let mut v = vec![d.clone(); 34];
        v.iter_mut().step_by(2).for_each(|d| d.viewport.0 += 1);
        assert_eq!((scissors(&v), over(&v, 130).map(|o| o.0), over(&v[..33], 130)), (34, Some("ui-scissors"), None));
        pipes.triangles = TRIANGLES_MOST;
        assert_eq!(of(&pipes, turns(131)), Err("ui-scissors".into()));
    }

    /// The entries of iOS's two ASTC sizes and a third are the vendor's but for the address (capui2 `a_*`).
    #[test]
    fn astc_entries_are_the_vendors() {
        let t = |width: u32, height: u32| Texture { format: ASTC, swizzle: [2, 3, 4, 5], width, height, word: 0, levels: 1, bytes: Arc::new(vec![]) };
        for (w, h, one, two) in [(780, 1740, 0x5831_0299, 0x001b_2c18), (162, 162, 0x0831_0299, 0x0002_8405), (342, 162, 0xa831_0299, 0x0002_840a)] {
            assert_eq!(image(&t(w, h), 0x80_0037_3000, None), Ok([one, two, 0x0037_3000, 0x4000_0080, 0, 0, 0, 0x1_0000]));
        }
        assert!(image(&Texture { levels: 2, ..t(162, 162) }, 0x80_0037_3000, None).unwrap_err().starts_with("refused: ui-astc: 2 levels"));
    }

    /// Lines and points draw with the state the vendor's have, beside triangles of the same pipeline, lines with indices and without; the stream's words are those of
    /// capui2 `l_76` and `l_76_indexed`, and of capui7 `o_*`. `whole_jobs_are_the_vendors` has the rest.
    #[test]
    fn lines_and_points_have_states_of_their_own() {
        let Some((base, mut pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
        let mut d = ui.draws[0].clone();
        (d.index, d.first, d.base_vertex, d.instances, d.topology, d.count) = (None, 0, 0, 1, Topology::Triangles, 6);
        let line = Draw { topology: Topology::Lines, count: 4, ..d.clone() };
        let point = Draw { topology: Topology::Points, count: 5, ..d.clone() };
        ui.buffers.push(Arc::new([0u16, 1, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect()));
        let index = |ui: &Ui, bits| Some((Bind { buffer: ui.buffers.len() - 1, offset: 0 }, bits));
        let indexed = Draw { index: index(&ui, 16), ..line.clone() };
        assert_eq!(triangles(&[d.clone(), line.clone(), indexed.clone(), point.clone()]), 2 + 2 + 2 + 5);
        // Without the entry no line is drawn; with one the print is another, and it goes when the pipeline goes.
        ui.draws = vec![line.clone(), indexed.clone()];
        assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.contains("no 0xed entry")));
        let (before, used) = (pipes.print(&ui.pipes[d.pipe]).unwrap(), pipes.programs.used());
        pipes.lines(&mut ui.pipes[d.pipe]).unwrap();
        assert_ne!(pipes.print(&ui.pipes[d.pipe]).unwrap(), before);
        let to = IND + 16 * ui.pipes[d.pipe].lines.unwrap() as u64;
        assert!(!used.contains(&to) && pipes.programs.used().contains(&to));
        // The draws' states, the words of the draws, those of the pass, and the entry each state names.
        let words = |ui: &Ui| {
            let job = build(&base, &pipes, ui, None).unwrap();
            let states: Vec<_> = job.pass.draws.iter().map(|d| job.pass.pipes[d.pipe].state).collect();
            // The draw's two words, the tail and record pointers, and the word behind them.
            let w = rd(&job.snap, STREAM, 0x400).unwrap();
            let draws: Vec<_> = w.windows(6).filter(|w| w[1] == 0x0600_0000).map(|w| (w[0], w[5])).collect();
            let back = multi::read(&|a, n| rd(&job.snap, a, n), STREAM).unwrap().pass;
            assert_eq!(back.draws.iter().map(|d| (d.topology, d.count, back.pipes[d.pipe].state)).collect::<Vec<_>>(), ui.draws.iter().zip(&states).map(|(d, s)| (d.topology, d.count, *s)).collect::<Vec<_>>());
            let entries: Vec<_> = states.iter().map(|s| rd(&job.snap, IND + 16 * (s.ed & 0xfff) as u64, 4).unwrap()).collect();
            (states, draws, [0x44, 0x48].map(|o| job.snap.parts["3D"][o / 4]), entries)
        };
        let (l, draws, pass, b) = words(&ui);
        assert_eq!((draws, pass), (vec![(0x0008_0080, 0x0100_0020); 2], [0x78_4000; 2]));
        ui.draws = vec![d.clone(), point.clone()];
        let (t, draws, pass, a) = words(&ui);
        assert_eq!((draws, pass), (vec![(0x0020_0080, 0x00fc_0020), (0x0000_0080, 0x0100_0020)], [0x78_7000; 2]));
        assert_eq!((t[0].ispa >> 28, t[0].item21 >> 15 & 1), (0, 0));
        assert_eq!(t[1], multi::State { ispa: t[0].ispa | 4 << 28, ..t[0] });
        assert_eq!(l, [multi::State { ispa: t[0].ispa | 1 << 28, item21: t[0].item21 | 1 << 15, ed: l[0].ed, ..t[0] }; 2]);
        assert_eq!([l[0].for_topology(Topology::Lines), t[1].for_topology(Topology::Points)], [None, None]);
        assert_eq!((a[0][2] >> 8 & 3, b[0][2] >> 8 & 3, a[0][2] ^ b[0][2]), (1, 2, 0x300));
        assert_eq!((a[0][0], a[0][1], a[0][3], t[0].ed >> 12), (b[0][0], b[0][1], b[0][3], l[0].ed >> 12));
        // Lines beside others are no job, but parts of a pass: the later ones load.
        for other in [&d, &point] {
            ui.draws = vec![line.clone(), other.clone()];
            assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.starts_with("refused: ui-lines: beside other draws")));
        }
        // Lines alone: the pipeline for triangles stays unused. No lines with indices of 32 bits, no points with any.
        ui.draws = vec![line];
        assert!(build(&base, &pipes, &ui, None).is_ok());
        ui.draws = vec![Draw { index: index(&ui, 16), count: 2, ..point }];
        assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.contains("points with indices")));
        ui.buffers.push(Arc::new([0u32, 1].iter().flat_map(|i| i.to_le_bytes()).collect()));
        ui.draws = vec![Draw { index: index(&ui, 32), count: 2, ..indexed }];
        assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.contains("lines with 32-bit indices")));
        let mut p = ui.pipes[d.pipe].clone();
        pipes.drop(&p);
        assert!(!pipes.programs.used().contains(&to));
        // One that samples with a bias was not captured with lines.
        let at = IND + 16 * (p.compiled.pipeline.state.ed & 0xfff) as u64;
        pipes.programs.blocks.iter_mut().find(|b| b.0 == at).unwrap().1[2] ^= 0x300;
        assert!(pipes.lines(&mut p).is_err_and(|e| e.contains("no lines were captured")));
    }

    /// Over 1000 triangles a pass must also fit the parameter memory, by its own words.
    #[test]
    fn a_large_pass_must_fit_the_parameter_memory() {
        let Some((base, mut pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
        pipes.triangles = u64::MAX;
        let mut d = ui.draws[0].clone();
        let one = triangles(&ui.draws[..1]);
        (d.scissor, d.instances) = (Rect { x: 0, y: 0, w: 16, h: 16 }, (1200 / one) as u32);
        let words = outputs(&ui.pipes[d.pipe].compiled.pipeline).unwrap();
        ui.draws = vec![d.clone()];
        assert_eq!(Load::of(&ui.pipes, &ui.draws), Ok(Load { corners: 12 * words * (1200 / one * one), tiles: 1200 / one }));
        assert!(build(&base, &pipes, &ui, None).is_ok());
        // With as many output words as the block can say, 3000 triangles are too much.
        (ui.draws[0].scissor, ui.draws[0].instances) = (d.scissor, (3000 / one) as u32);
        ui.pipes[d.pipe].compiled.pipeline.vertex[0] |= 0x1f << 19;
        assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.starts_with("refused: ui-parameters: up to")));
        ui.pipes[d.pipe].compiled.pipeline.vertex[0] = 0;
        assert!(build(&base, &pipes, &ui, None).is_err_and(|e| e.starts_with("refused: ui-parameters: vertex block")));
        assert_eq!([Rect { x: 31, y: 0, w: 2, h: 1 }, Rect { x: 0, y: 0, w: 780, h: 1740 }, Rect { x: 5, y: 5, w: 0, h: 9 }].map(tiles_of), [2, 25 * 55, 0]);
        for n in 4..=12 { if let Some(h) = smelt_cmd::draws::vertex_header(n) { assert_eq!((h >> 19 & 0x1f, h >> 24), (n, 8)) } }
    }

    /// The limit is 4000 unless a run asks for fewer, and nothing raises it.
    #[test]
    fn the_triangle_limit_moves_only_by_a_switch() {
        let Some((base, mut pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
        let d = ui.draws[0].clone();
        let one = triangles(&ui.draws[..1]);
        let mut of = |pipes: &Pipes, n: u64| {
            ui.draws = vec![d.clone(); 2];
            ui.draws[1].scissor = Rect { x: 0, y: 0, w: 32, h: 32 };
            ui.draws[1].instances = (n / one) as u32 - 1;
            assert_eq!(triangles(&ui.draws), n / one * one);
            build(&base, pipes, &ui, None).map(|_| ()).map_err(|e| e.split(" (").next().unwrap().to_owned())
        };
        let over = |r: Result<(), String>| r.is_err_and(|e| e.starts_with("refused: ui-limit"));
        assert_eq!(pipes.triangles, 4000);
        assert_eq!(of(&pipes, 3990), Ok(()));
        assert!(over(of(&pipes, 4100)));
        pipes.triangles = 1000;
        assert_eq!(of(&pipes, 990), Ok(()));
        assert!(over(of(&pipes, 1100)));
        pipes.triangles = 2000;
        assert_eq!(of(&pipes, 1990), Ok(()));
        assert!(over(of(&pipes, 2100)));
        pipes.triangles = u64::MAX;
        assert_eq!(of(&pipes, 3990), Ok(()));
        assert!(over(of(&pipes, 4100)));
    }

    /// The loading program of the layout iOS's pipelines are compiled for: it writes the word they have colour 0 in. And a job made with it: the
    /// job of the other layout but for that program, the stored word, and nothing else.
    #[test]
    fn a_pass_loads_the_word_its_pipelines_have() {
        let g = grabs();
        let Some((program, n)) = loader(g) else { return println!("SKIP: no recorded grabs") };
        println!("UI iOS's loading program: {} words, in {n} grabs", program.len());
        assert!(n >= 3);
        assert_eq!(Reload::loads(&program), Some((BGRA8, 2)));
        let mut cut = program.clone();
        cut.pop();
        assert_eq!((Reload::loads(&cut), Reload::loads(&[0; 19]), Reload::loads(&[])), (None, None, None));
        // The captured loader of the other layout.
        let out = PathBuf::from(std::env::var("PVRSP").unwrap()).join("capshare1/out");
        if let Ok(c) = Snapshot::load_capture(&out, "p3_ld_780x1740") {
            assert_eq!(Reload::loads(&rd(&c, smelt_cmd::fixed::U_BG, 19).unwrap()), Some((BGRA8, 0)));
        }
        let (Some((base, pipes, ui, job, desc, s)), Some((.., other))) = (small(Some(2)), small(Some(0))) else { return println!("SKIP: no pm4") };
        check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        assert_eq!(rd(&s, smelt_cmd::fixed::U_BG, 18).unwrap(), program);
        assert_eq!(vcown::colour0(&rd(&s, smelt_cmd::fixed::U_EOR, 10).unwrap()), Some(2));
        assert_eq!(s.parts, other.parts);
        let differ: Vec<u64> = s.bufs.iter().zip(&other.bufs).flat_map(|(a, b)| {
            assert_eq!(a.va, b.va);
            a.words.iter().zip(&b.words).enumerate().filter(|(_, (x, y))| x != y).map(|(i, _)| a.va + 4 * i as u64).collect::<Vec<_>>()
        }).collect();
        assert!(differ.iter().all(|a| *a == STORE || (smelt_cmd::fixed::U_BG..smelt_cmd::fixed::U_BG + 76).contains(a)), "{differ:x?}");
        // Without a program for the word there is no job.
        let e = build(&base, &pipes, &ui, Some(&Reload(BTreeMap::from([((BGRA8, 0), vec![1; 19])])))).unwrap_err();
        assert!(e.starts_with("refused: ui-load"), "{e}");
    }

    /// Every word of the job that names an address, moved off by a lot: the check must say no to each. What it lets through is listed, and
    /// is no address.
    #[test]
    fn no_wrong_address_passes_the_check() {
        let Some((base, pipes, ui, mut job, desc, s)) = small(None) else { return println!("SKIP: no recorded grabs") };
        let hidden = crate::pvrexec::reserved(&desc);
        let run = |s: &Snapshot, job: &Job| check(&base, s, job, &ui, &pipes, &desc, &hidden);
        println!("UI {:?}", run(&s, &job).unwrap());
        let mut let_through: BTreeMap<(String, usize), usize> = BTreeMap::new();
        let mut tried = 0;
        let mut t = s.clone();
        // Addresses are kept as they are, >> 2, >> 3 or >> 4, in one word or two: both changes leave every buffer of ours.
        let changes = |old: u32| [old ^ 0x0800_0000, old.wrapping_add(0x0140_0000)];
        // As if `build` had laid the wrong word out: in its own list too, so only what the check reads out of the job can say no.
        for (b, i) in job.built.blocks.iter().enumerate().flat_map(|(b, x)| (0..x.words.len()).map(move |i| (b, i))).collect::<Vec<_>>() {
            let (va, part) = (job.built.blocks[b].va + 4 * i as u64, format!("{:?}", job.built.blocks[b].part));
            let Some((old, o)) = job.built.blocks[b].words[i] else { continue };
            let (tb, k) = t.find(va, 1).unwrap();
            let was = t.bufs[tb].words[k];
            for x in changes(old) {
                (t.bufs[tb].words[k], job.built.blocks[b].words[i]) = (x, Some((x, o)));
                if run(&t, &job).is_ok() { *let_through.entry((part.clone(), i)).or_default() += 1 }
                tried += 1;
            }
            (t.bufs[tb].words[k], job.built.blocks[b].words[i]) = (was, Some((old, o)));
            // And written over behind `build`'s back. (The pass's own words are not `build`'s.)
            if !(part == "Term" && i >= job.built.count_word + 2) {
                t.bufs[tb].words[k] ^= 1;
                assert!(run(&t, &job).is_err(), "{part} word {i}");
                t.bufs[tb].words[k] = was;
            }
        }
        let mut one = |va: u64, what: String, i: usize| {
            let (b, k) = t.find(va, 1).unwrap();
            let old = t.bufs[b].words[k];
            for x in changes(old) {
                t.bufs[b].words[k] = x;
                if run(&t, &job).is_ok() { *let_through.entry((what.clone(), i)).or_default() += 1 }
                tried += 1;
            }
            t.bufs[b].words[k] = old;
        };
        for i in 0..8 * ui.textures.len() { one(IMAGES + 0x20 * IMAGE_FIRST as u64 + 4 * i as u64, "Image".into(), i % 8) }
        for i in 0..4 { one(0x80_0002_0e00 + 4 * i as u64, "Record".into(), i) }
        for i in 0..10 { one(0xda_0002_0080 + 4 * i as u64, "Background".into(), i) }
        println!("UI {tried} changes tried; let through:");
        for (k, n) in &let_through { println!("UI   {k:?} {n}") }
        // Constants, sizes, tiles, clear values and the background's DMA controls: none names memory.
        // Background: a gap, and past its nine words. State of a first draw: item 2 (stencil), 10 (tiles), 16, 19, 20, 22 and 23, constants of
        // `multi::build`. Streams: zeros, and the marks of a list's last rectangle. Term: the target's tiles, a zero.
        const NO_ADDRESS: [(&str, &[usize]); 6] = [("Background", &[3, 9]), ("State", &[3, 6, 7, 14, 17, 18, 20, 21, 22]), ("StreamHead", &[5]),
            ("StreamState", &[4, 8]), ("StreamVertex", &[5]), ("Term", &[1, 2])];
        assert!(let_through.keys().all(|(p, i)| NO_ADDRESS.iter().any(|(q, w)| p == q && w.contains(i))), "an address the check does not follow");
    }

    /// The word that names the second planes' array, in the vendor's own programs (capui2 `p_*` as jobs, `cover/capjob.py`): where the array lay in that process.
    #[test]
    fn the_second_planes_array_is_found_in_the_vendors_programs() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut seen = 0;
        for (name, array) in [("p_5_352x352", 0xf0_40c7_0000u64), ("p_300_704x352", 0xf0_40c7_0000), ("p_40000_352x352", 0xf0_40c7_0000), ("p_5_pad1", 0xf0_40e7_0000), ("p_5_pad2", 0xf0_4107_0000), ("p_5_unread", 0), ("p_5_two", 0)] {
            let Ok(s) = Snapshot::load_tri(&PathBuf::from(&d).join("hybrid/planes/cap").join(name)) else { return println!("SKIP: no planes/cap") };
            // Its vertex program loads nothing, so the stream has no head such as `multi::read` wants: the pixel program by its state block, items 7 and 8.
            let w = rd(&s, STREAM, 64).unwrap();
            let k = w.iter().position(|x| *x == 0x0a00_0000).unwrap() + 1;
            let state = rd(&s, (0x80 << 32) + ((w[k] as u64) << 2), 40).unwrap();
            let item = |b: u32| state[1 + (0..b).filter(|i| state[0] >> i & 1 == 1).map(|i| match i { 10 | 23 => 2, 11 => 6, _ => 1 }).sum::<usize>()];
            let e = rd(&s, 0xed_0000_0000 + 16 * (item(8) as u64 & 0xfff), 4).unwrap();
            let code = rd(&s, PDS + ((e[1] as u64) << 8) + (e[0] >> 31) as u64 * 0x80, 16).unwrap();
            let data = rd(&s, PDS + item(7) as u64, 32).unwrap();
            let (d, start) = multi::dout(&code, &data).unwrap_or_else(|e| panic!("{name}: {e}"));
            let dmas: Vec<multi::Dma> = d.iter().map(|&(a, c)| multi::Dma { src: Src::Va(a), reg: c >> 13 & 0xfff, words: c & 0xfff }).collect();
            let needs: Vec<(u64, Vec<u32>)> = dmas.iter().map(|d| { let Src::Va(a) = d.src else { unreachable!() }; (a, rd(&s, a, d.words as usize).unwrap()) }).collect();
            // `multi::build` lays the constants out as the vendor does, four of them too.
            let start = start.unwrap();
            let ours = smelt_cmd::draws::frag_block(&dmas.iter().zip(&needs).map(|(d, n)| smelt_cmd::draws::FragDma { src: n.0, dst: d.reg, words: d.words }).collect::<Vec<_>>(),
                Some(((0xe0 << 32) + ((start[0] as u64) << 2), start[1])));
            assert_eq!(ours, data[..ours.len()], "{name}");
            let at = second_array(&dmas, &needs).unwrap_or_else(|e| panic!("{name}: {e}"));
            let found = at.map_or(0, |a| 0xf0 << 32 | (rd(&s, a, 1).unwrap()[0] as u64) << 4);
            println!("{name}: {} DMAs, {:x?} -> {found:#x}", dmas.len(), at);
            assert_eq!(found, array, "{name}");
            seen += 1;
        }
        assert_eq!(seen, 7);
    }

    /// A texture of one level that only pixel programs of `ui` read.
    pub(crate) fn sampled(ui: &Ui) -> Option<usize> {
        let read = |t: usize, s: Stage| ui.draws.iter().any(|d| d.textures.iter().any(|(at, x)| at.0 == s && *x == t));
        (0..ui.textures.len()).find(|&t| ui.textures[t].levels == 1 && read(t, Stage::Fragment) && !read(t, Stage::Vertex))
    }
    /// One of two planes, its bytes by `seed`.
    pub(crate) fn two_planes(word: u32, width: u32, height: u32, seed: u64) -> Texture {
        Texture { format: TWO_PLANES, swizzle: [2, 3, 4, 5], width, height, word, levels: 1, bytes: Arc::new((0..3 * width as u64 * height as u64).map(|i| (i * (7 + 2 * seed) % 251) as u8).collect()) }
    }
    /// Where the driver's constant of [`for_two_planes`] lies.
    const PLANES_AT: u64 = 0x80_7f3d_3020;
    /// Makes of the pipelines that sample texture `ti` ones compiled for a texture of two planes.
    pub(crate) fn for_two_planes(pipes: &mut Pipes, ui: &mut Ui, ti: usize) {
        // As a compile for two planes has it: one more constant, whose value names an array of another process.
        for d in ui.draws.iter().filter(|d| d.textures.iter().any(|((s, _), t)| *s == Stage::Fragment && *t == ti)).map(|d| d.pipe).collect::<std::collections::BTreeSet<_>>() {
            let p = &mut ui.pipes[d];
            let q = &mut p.compiled.pipeline;
            let reg = q.frag_dma.iter().map(|d| d.reg + d.words).max().unwrap();
            q.frag_dma.push(multi::Dma { src: Src::Va(PLANES_AT), reg, words: 1 });
            p.needs.push((PLANES_AT, vec![0x0410_7000]));
            p.planes = second_array(&q.frag_dma, &p.needs).unwrap();
            // A program that fetches one more, its words by where `frag_block` puts each (f0001000 f0001810 .. f400xxx2 are the vendor's), and an entry that names it.
            let mut free = vec![true; 64];
            let mut put = |n: usize| { let i = (0..).find(|i| (n == 1 || i % 2 == 0) && free[*i..i + n].iter().all(|f| *f)).unwrap(); free[i..i + n].fill(false); i as u32 };
            let mut code: Vec<u32> = q.frag_dma.iter().map(|_| { let (a, c) = (put(2), put(1)); 0xf000_0000 | c * 2 << 10 | a / 2 << 3 }).collect();
            let (a, c) = (put(2), put(1));
            code.push(0xf400_0002 | c * 2 << 10 | a / 2 << 3);
            let there = pipes.programs.place(PDS, code).unwrap();
            let old = 0xed_0000_0000 + 16 * (q.state.ed as u64 & 0xfff);
            let mut e = pipes.programs.blocks.iter().find(|b| b.0 <= old && old + 16 <= b.0 + 4 * b.1.len() as u64).map(|b| b.1[((old - b.0) / 4) as usize..][..4].to_vec()).unwrap();
            (e[0], e[1]) = (e[0] & !(1 << 31), ((there - PDS) >> 8) as u32);
            let entry = pipes.programs.place_entry(e.try_into().unwrap()).unwrap();
            q.state.ed = q.state.ed & !0xfff | ((entry - 0xed_0000_0000) / 16) as u32;
            assert_eq!(p.planes, Some(PLANES_AT));
        }
    }

    /// A job that samples a texture of two planes: both entries at one element, the word of the second array, and what the check says to anything else.
    #[test]
    fn a_texture_of_two_planes_has_both_entries() {
        let Some((base, mut pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
        let Some(ti) = ui.draws.iter().find_map(|d| d.textures.iter().find(|((s, _), _)| *s == Stage::Fragment).map(|(_, t)| *t)) else { return println!("SKIP: no texture") };
        let (w, h) = (352u32, 351u32);
        let n = (w * h) as usize;
        ui.textures[ti] = Texture { format: TWO_PLANES, swizzle: [2, 3, 4, 5], width: w, height: h, word: ui.textures[ti].word, levels: 1, bytes: Arc::new((0..3 * n).map(|i| (i * 7 % 251) as u8).collect()) };
        let class = |r: Result<Job, String>| r.map(|_| ()).map_err(|e| e.split(": ").nth(1).unwrap_or("").to_owned());
        // The plain compile of the pipeline would take the first plane for the colour.
        assert_eq!(class(build(&base, &pipes, &ui, None)), Err("ui-planes".into()));
        for_two_planes(&mut pipes, &mut ui, ti);
        let pipes = pipes;
        let job = build(&base, &pipes, &ui, None).unwrap();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&super::tests::base().unwrap().0, region());
        let (desc, s) = kicker.finish(&job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
        let hidden = crate::pvrexec::reserved(&desc);
        let run = |s: &Snapshot| check(&base, s, &job, &ui, &pipes, &desc, &hidden);
        run(&s).unwrap();
        let e = (ti + IMAGE_FIRST) as u64;
        let (first, second) = (rd(&s, IMAGES + 0x20 * e, 8).unwrap(), rd(&s, PLANES + 0x20 * e, 8).unwrap());
        let at = |e: &[u32]| e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
        assert_eq!((at(&first) % 0x1000, at(&second)), (0, at(&first) + (n as u64).next_multiple_of(0x1000)));
        assert_eq!(rd(&s, PLANES_AT, 1), Some(vec![(PLANES >> 4) as u32]));
        let bytes = |a: u64, n: usize| rd(&s, a, n.div_ceil(4)).unwrap().iter().flat_map(|w| w.to_le_bytes()).take(n).collect::<Vec<u8>>();
        assert!(bytes(at(&first), n) == ui.textures[ti].bytes[..n] && bytes(at(&second), 2 * n) == ui.textures[ti].bytes[n..]);
        // The same words as the vendor's own entries at this size, but for where they lie.
        for (va, what) in [(IMAGES + 0x20 * e + 8, "first"), (PLANES + 0x20 * e + 8, "second"), (PLANES + 0x20 * e, "second's size"), (PLANES_AT, "array")] {
            let mut t = s.clone();
            let (b, k) = t.find(va, 1).unwrap();
            t.bufs[b].words[k] ^= 0x1000;
            assert!(run(&t).is_err(), "{what}");
        }
        // No other shape of it is taken.
        let mut bad = |f: &dyn Fn(&mut Texture)| { let was = ui.textures[ti].clone(); f(&mut ui.textures[ti]); let r = class(build(&base, &pipes, &ui, None)); ui.textures[ti] = was; r };
        assert_eq!([bad(&|t| t.levels = 2), bad(&|t| t.swizzle = [2, 3, 4, 1]), bad(&|t| t.width += 1)], [(); 3].map(|_| Err("ui-planes".into())));
    }

    /// A pass that loads c0, against the vendor's own of the same shape, size and layout (capshare1 `p3_ld_780x1740`): the whole 3D command
    /// but for where things lie, the background's words, and the target's image states.
    #[test]
    fn a_loading_pass_has_the_vendors_words() {
        let out = PathBuf::from(std::env::var("PVRSP").unwrap_or_default()).join("capshare1/out");
        let Ok(cap) = Snapshot::load_capture(&out, "p3_ld_780x1740") else { return println!("SKIP: no capshare1") };
        let Some((base, pipes, ui, job, desc, s)) = small(Some(0)) else { return println!("SKIP: no recorded grabs") };
        check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        let (ours, theirs) = (&s.parts["3D"], &cap.parts["3D"]);
        let differ: Vec<usize> = (0..ours.len()).filter(|&i| ours[i] != theirs[i]).map(|i| 4 * i).collect();
        let bg = |s: &Snapshot| {
            let d = s.parts["3D"][0x1d0 / 4] as u64 + PDS;
            let x = rd(s, d, 7).unwrap();
            let at = |i: usize| rd(s, x[i] as u64 | (x[i + 1] as u64) << 32, (x[i + 2] & 0xfff) as usize).unwrap();
            (x[2], x[6], at(0), at(4))
        };
        let (a, b) = (bg(&s), bg(&cap));
        // c1 and c2 are cleared to 0 here, to other values there.
        assert_eq!((a.0, a.1, a.2[0], &a.3), (b.0, b.1, b.2[0], &b.3));
        assert_eq!((a.2.len(), &a.2[1..]), (b.2.len(), &[0; 3][..]));
        let state = |s: &Snapshot, a: u64| {
            let mut w = rd(s, a, 10).unwrap();
            w[2] = 0; // the target's address
            w
        };
        let ts = state(&s, LOAD_STATE);
        assert_eq!(ts, state(&s, LOAD_STATE + 0x40));
        assert_eq!(rd(&s, LOAD_STATE, 3).unwrap()[2] as u64 | GEN, desc.layout.image);
        assert_eq!(rd(&s, smelt_cmd::fixed::U_BG, 19).unwrap(), [1; 19]);
        // Where the PDS data of render, background and end of tile lie, and the buffer at + 0x90; and the size words, which the vendor rounds
        // up to 8 for several attachments: ours are the exact ones, the vendor's for one attachment. Every displayPresent frame ran so.
        assert_eq!(differ, [0x54, 0x68, 0x6c, 0x74, 0x78, 0x7c, 0x80, 0x84, 0x88, 0x90, 0x1d0, 0x1e8]);
        let one = Snapshot::load_capture(&out, "t_bgra8_780x1740").unwrap();
        assert_eq!(ours[0x68 / 4..0x8c / 4], one.parts["3D"][0x68 / 4..0x8c / 4]);
    }

    include!("uiwhole.rs");
}
