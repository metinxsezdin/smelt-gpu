//! Our compiler's fragment program in place of the vendor's, in iOS's own UI passes (`SMELT_UI_OWN`; shadow mode only, because `uilive`
//! is). The vendor's vertex program, its varyings and every other word of the pass stay, so the picture against Vulkan's judges our program.
//!
//! - `SMELT_UI_OWN=1` to `5`: on, see below. Anything else: this file does nothing.
//! - `SMELT_UI_AIR=dir`: iOS's metallibs, each a file named by the SHA-256 of its bytes (64 hex digits). They are iOS's: on the phone and in
//!   `$PVRSP`, never in git. A library that is not there, or whose bytes are not its name's, is a refusal by name.
//!
//! **What is taken**, by `SMELT_UI_OWN`; each number adds to those before it, everything else keeps the vendor's program and gives a line in the log:
//! - `1`: a pipeline without data whose program from our compiler is the vendor's own word for word, with the same temporaries, iterators and entry
//!   (the moved colour; own1: three equal pictures).
//! - `2`: one texture sample moved to the output or times a uniform, not blended. `3`: also with a clamped coordinate. `4`: also blended, and times the colour.
//!
//! - `5`: also programs that compute in f32 what iOS's shader rounds more than once in half: **off by at most one step**, so not equal. The log says so of each.
//!   The levels before take a program with data only where the vendor's live program for the pipeline was read and rounds where ours does, also with iOS's
//!   factor and for colour x sample ([`SEEN`], 2026-12-23: capfac2, capfac3 and the live pass of both4).
//!
//! From 2 on the vendor's program is another one (it finds its texture through metal2vulkan's arrays, with a per-draw program and four DMAs), so nothing
//! offline can say "equal": the picture against Vulkan's does. Ours is given its data by two DMAs, as learn3 to learn7 captured the program: a block of
//! constants and the pair {image, sampler}, each named by its entry's address (less 0xf0'0000'0000) >> 4. Both lie in the draw's push block **behind** the
//! bytes metal2vulkan describes, so every described field stays true and stays checked. What the vendor's program reads of the texture's and the
//! sampler's words and ours does not is refused where it could matter ([`FORMATS`], [`SAMPLER_WORDS`]).
//!
//! **What a run can show.** The boot logo's pass draws the picture that is there already, so an untouched target would come out nearly equal.
//! Where the first draw is ours, not blended and over the whole target, what was in colour 0 cannot matter: it is filled with [`MARK`]
//! instead ([`laid`]). A pixel our program does not write, or writes elsewhere, is then wrong.
//!
//! The recorded library is not in the hook's record. Where a run must not need the folder, iDroid can hand the bytes over: compiler side
//! note `pvr/SOLVER-NOTES.md`, "Route B".

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use reims_vgpu_vulkan::offload::RecPipeline;
use sha2::{Digest, Sha256};
use smelt_cmd::draws::Rect;
use smelt_cmd::draws::BoundBuf;
use smelt_cmd::multi::{self, Dma, Src, Topology};
use smelt_shaderc::isel::{Blend, BlockWord, ColourState, CLAMP_BLOCK_REG, FIN_BLOCK_REG, PREMUL_BLOCK_REG};
use smelt_shaderc::{lower, passes, varying};

use crate::manydraws::Programs;
use crate::pushbind::{Kind, Push, Stage, WINDOW};
use crate::uipass::{Draw, Pipe, Pipes, Ui, IMAGES, IMAGE_FIRST};
use crate::vcown::SAMPLER_ARRAYS;

macro_rules! say {
    ($($a:tt)*) => { eprintln!("smelt-hybrid: ui: own: {}", format_args!($($a)*)) };
}

const PDS: u64 = 0xda_0000_0000;
const USC: u64 = 0xe0_0000_0000;
const IND: u64 = 0xed_0000_0000;
const END: u32 = 0x8000_031c;
/// PDS code that starts the per-pixel program from the two data words 0x20 before it: the ten words behind every one of the 3,197
/// per-pixel descriptors of the live dumps, and of every captri capture.
const START: [u32; 10] = [0, 0, 0, 0, 0, 0, 0xf400_1002, 0, 0, 0];
/// The write word's bits for the tile word (`passes::tile_write`): 18 and 19 hold its bits 1 and 0. Its bit 2, bit 17, is also set by every write
/// of two registers, ours among them; tile words of 4 and more are not taken here.
#[cfg(test)]
const TILE: u32 = 3 << 18;
/// PDS code of a fragment side with two DMAs and no per-draw program (learn3 to learn7: every program with two).
const TWO_DMAS: [u32; 4] = [0xf000_1000, 0xf400_1810, 0, 0];
/// The same with one, of constants alone: end bit and the first DMA (`varying::DMA_CODE`; every capture of a colour times a uniform, k24 to k31, b27, b32).
const ONE_DMA: [u32; 4] = [varying::DMA_CODE, 0, 0, 0];
/// The heap a descriptor pair's words are an address in, >> 4.
const HEAP: u64 = 0xf0_0000_0000;
/// Texture formats our programs may sample: BGRA8Unorm and A8Unorm. The vendor's program tests the word for the XR formats, whose texels it maps.
const FORMATS: [u32; 2] = [80, 1];
/// Sampler words our programs may sample with: normalized coordinates, clamped to the edge, isotropic, no comparison or reduction, all levels; nearest (0) or
/// linear (6). metal2vulkan's program reads the word for samplers in pixels alone; the rest of the state is the entry's.
const SAMPLER_WORDS: [u32; 2] = [0, 6];
/// A compile that would fit no worker's stack must not take the process with it.
const STACK: usize = 64 << 20;

/// What colour 0 holds before a pass whose first draw must cover all of it (BGRA8, no colour of iOS's boot).
pub const MARK: u32 = 0xff35_c2e7;

/// The libraries, and what came of each pipeline's function.
pub struct Own {
    /// `SMELT_UI_OWN`.
    level: u32,
    dir: PathBuf,
    libraries: BTreeMap<[u8; 32], Result<Arc<Vec<u8>>, String>>,
}

/// A program of ours in the job, with everything that names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Address and words of the 0xed entry, the program's start, its iterators, and the program.
    pub entry: (u64, Vec<u32>),
    pub start: (u64, Vec<u32>),
    pub iterators: (u64, Vec<u32>),
    pub program: (u64, Vec<u32>),
    /// What the program is given, and the PDS code that gives it.
    pub data: Option<(Data, (u64, Vec<u32>))>,
    /// Where the vendor's blocks are: nothing of the pipeline's fragment side may name them.
    pub vendors: Vec<u64>,
    /// The colour is written over what was there: no blending, all channels.
    pub opaque: bool,
    /// It leaves out roundings to half that iOS's shader has: off by up to one step. Level 5 alone.
    pub near: bool,
    /// The vertex shader's position: Metal buffer index, byte offset, stride (four floats), where the pipeline says so.
    position: Option<(u32, u64, u64)>,
}

impl Placed {
    /// The first word of the push block behind this program's data (0: it has none).
    pub(crate) fn end(&self) -> usize {
        self.data.as_ref().map_or(0, |d| d.0.end())
    }
}

/// What a program of ours reads from shared registers: a block of constants, and the image and sampler if it samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    /// Where its words start in the push block, behind the described ones.
    at: usize,
    block: Vec<BlockWord>,
    /// The register of the block's first word. The pair and zeros fill those before it, as the vendor's descriptor DMA does.
    reg: u32,
    /// Metal's fragment slots of the texture and its sampler; None: constants alone, from register 0 on. A sampler of None is made in the shader:
    /// metal2vulkan's element of it is in the push block.
    pair: Option<(u32, Option<u32>)>,
}

impl Data {
    /// The PDS code that starts them.
    fn code(&self) -> [u32; 4] {
        if self.pair.is_some() { TWO_DMAS } else { ONE_DMA }
    }

    /// The two DMAs, in the captured order: the block, then the pair; or the block's alone.
    fn dmas(&self) -> Vec<Dma> {
        let n = self.block.len();
        if self.pair.is_none() { return vec![Dma { src: Src::Push(4 * self.at as u32), reg: self.reg, words: n as u32 }] }
        vec![Dma { src: Src::Push(4 * self.at as u32), reg: self.reg, words: n as u32 }, Dma { src: Src::Push(4 * (self.at + n) as u32), reg: 0, words: self.reg }]
    }

    fn end(&self) -> usize {
        self.at + self.block.len() + self.reg as usize
    }

    /// The words for draw `d` with the described push block `push` of pipeline `p`: the constants out of its buffers, then the pair.
    fn words(&self, d: &Draw, ui: &Ui, p: &Push, push: &[u32]) -> Result<Vec<u32>, String> {
        let bound = |b: u32| {
            let b = d.buffers.get(&(Stage::Fragment, b))?;
            // Our copy, taken when the commit had completed: what the vendor's program reads too.
            Some(BoundBuf { bytes: ui.buffers.get(b.buffer)?.get(b.offset as usize..)?, gpu_writable: false })
        };
        let mut w = smelt_cmd::draws::commit_const_block(&crate::pvrtex::const_block(&self.block), &bound).map_err(|e| format!("refused: own-block: {}", e.trim_start_matches("refused: ")))?;
        let Some((texture, sampler)) = self.pair else { return Ok(w) };
        let t = *d.textures.get(&(Stage::Fragment, texture)).ok_or("refused: own-texture: none bound")?;
        let tex = ui.textures.get(t).ok_or("refused: own-texture: none")?;
        let sampler = match sampler {
            Some(slot) => {
                let s = *d.samplers.get(&(Stage::Fragment, slot)).ok_or("refused: own-sampler: none bound")?;
                let smp = ui.samplers.get(s).ok_or("refused: own-sampler: none")?;
                if !SAMPLER_WORDS.contains(&smp.word) {
                    return Err(format!("refused: own-sampler: word {:#x}", smp.word));
                }
                sampler_entry(s)
            }
            // The compiler refuses one that needs more than its device sampler (pixel coordinates, bicubic, comparing).
            None => made_sampler(p, push).ok_or("refused: own-sampler: the shader's own is not in the push block")?,
        };
        if !FORMATS.contains(&tex.format) || tex.word >> 16 != tex.format {
            return Err(format!("refused: own-texture: format {} (word {:#x})", tex.format, tex.word));
        }
        w.extend([image_entry(t), sampler].map(|a| ((a - HEAP) >> 4) as u32));
        w.resize(self.end() - self.at, 0);
        Ok(w)
    }
}

/// Where `uipass::build` puts the pass's image and sampler of these numbers.
fn image_entry(t: usize) -> u64 {
    IMAGES + 0x20 * (t + IMAGE_FIRST) as u64
}
fn sampler_entry(s: usize) -> u64 {
    SAMPLER_ARRAYS[0] + 0x10 * (s as u64 + 1)
}

/// The entry of the one sampler the shader makes itself: `pushbind::write` keeps its element, 1 to 3,999, and `uipass::build` puts the sampler there.
fn made_sampler(p: &Push, push: &[u32]) -> Option<u64> {
    let mut at = p.fields.iter().filter(|f| f.stage == Stage::Fragment && f.kind == Kind::ConstexprSampler);
    let (Some(f), None) = (at.next(), at.next()) else { return None };
    let e = *push.get(f.offset as usize / 4)? as u64;
    (1..crate::vcown::SAMPLER_ELEMENTS as u64).contains(&e).then_some(SAMPLER_ARRAYS[0] + 0x10 * e)
}

/// The per-pixel program of a pipeline from our compiler.
struct Program {
    pixel: varying::PixelProgram,
    /// The Metal slots of its texture and sampler (None: made in the shader).
    slots: Option<(u32, Option<u32>)>,
    /// See [`Placed::near`].
    near: bool,
}

impl Program {
    /// The least `SMELT_UI_OWN` that takes it.
    fn level(&self, blended: bool, seen: bool) -> u32 {
        match self.slots {
            _ if self.near && !seen => 5,
            None if self.pixel.block.is_empty() => 1,
            None => if blended { 4 } else { 2 },
            Some(_) if blended || self.pixel.state.issues.iter().any(|i| i.comps == 4) => 4,
            Some(_) if self.pixel.block_reg == CLAMP_BLOCK_REG => 3,
            Some(_) => 2,
        }
    }
}

fn hex(h: &[u8; 32]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// `SMELT_UI_OWN` and `SMELT_UI_AIR`. Called by `uilive::install` alone, which shadow mode alone reaches.
pub fn from_env() -> Option<Own> {
    let own = read(std::env::var("SMELT_UI_OWN").ok().as_deref(), std::env::var("SMELT_UI_AIR").ok().as_deref());
    match own {
        Ok(None) => None,
        Ok(Some(o)) => {
            say!("on: level {}, libraries from {}", o.level, o.dir.display());
            Some(o)
        }
        Err(e) => {
            say!("off: {e}");
            None
        }
    }
}

pub(crate) fn read(own: Option<&str>, air: Option<&str>) -> Result<Option<Own>, String> {
    let level = match own {
        None | Some("" | "0") => return Ok(None),
        Some(x) => x.parse().ok().filter(|l| (1..=5).contains(l)).ok_or_else(|| format!("SMELT_UI_OWN={x} is not known (1 to 5)"))?,
    };
    match air {
        Some(d) if !d.is_empty() => Ok(Some(Own { level, dir: d.into(), libraries: BTreeMap::new() })),
        _ => Err("SMELT_UI_AIR is not set".into()),
    }
}

impl Own {
    pub(crate) fn library(&mut self, h: &[u8; 32]) -> Result<Arc<Vec<u8>>, String> {
        let dir = &self.dir;
        self.libraries.entry(*h).or_insert_with(|| {
            let name = hex(h);
            let b = std::fs::read(dir.join(&name)).map_err(|e| format!("own-library: {name}: {e}"))?;
            let is = crate::cmd::library_hash(&b);
            if is != *h { return Err(format!("own-library: {name}: the file's bytes are {}'s", hex(&is))) }
            Ok(Arc::new(b))
        }).clone()
    }

    /// The per-pixel program of `p`'s fragment function for `p`'s own colour state, with colour 0 at `tile_word`.
    fn compile(&mut self, p: &RecPipeline, tile_word: Option<u32>) -> Result<Program, String> {
        let tile_word = tile_word.and_then(|t| u8::try_from(t).ok()).ok_or("own-tile: the compile does not show where colour 0 lies")?;
        let f = p.fragment.as_ref().ok_or("own-function: none")?;
        let b = self.library(&f.library_hash.ok_or("own-library: made before the hook was on")?)?;
        let format = match p.colors.first() {
            Some((0, 80)) => "BGRA8Unorm",
            Some((0, 70)) => "RGBA8Unorm",
            c => return Err(format!("own-colour: colour 0 is {c:?}")),
        };
        let n = |x: u64| u8::try_from(x).map_err(|_| format!("own-colour: blend value {x}"));
        let blend = match p.blends.iter().find(|b| b.0 == 0) {
            Some((_, b)) => Some(Blend { src_rgb: n(b[0])?, dst_rgb: n(b[1])?, op_rgb: n(b[2])?, src_a: n(b[3])?, dst_a: n(b[4])?, op_a: n(b[5])? }),
            None => None,
        };
        let write_mask = n(p.write_masks.iter().find(|m| m.0 == 0).ok_or("own-colour: no write mask")?.1)?;
        // A fault of the compiler must not end the thread that owns the GPU's work, nor a deep shader overrun its stack: one of its own.
        let job = || -> Result<Program, smelt_shaderc::Error> {
            let e = lower::specialize_with(&b, &f.name, &f.constants)?;
            let g = passes::optimise(&lower::lower(&e)?)?;
            let c = ColourState { format, blend, write_mask, tile_word };
            // One that leaves out roundings to half: `put` takes it only where the vendor's own program leaves them out too, or at level 5.
            let (pixel, near) = match varying::select_pixel_for(&g, &c) {
                Err(e) if e.to_string().contains("half-rounding") => (varying::select_pixel_near(&g, &c)?, true),
                r => (r?, false),
            };
            Ok(Program { pixel, slots: lower::sample_slots(&e, &g)?, near })
        };
        std::thread::scope(|s| std::thread::Builder::new().name("smelt-own".into()).stack_size(STACK).spawn_scoped(s, job).map(|t| t.join()))
            .map_err(|e| format!("own-compile: no thread: {e}"))?.map_err(|_| "own-compile: the compiler failed".to_string())?.map_err(|e| {
            // Without the piece of iOS's shader some refusals quote.
            format!("own-compile: {}", e.to_string().split('`').next().unwrap_or_default().trim_end_matches([':', ' ']))
        })
    }
}

fn tile_word(program: &[u32]) -> Option<u32> {
    let w = *program.get(program.len().checked_sub(2)?)?;
    Some((w >> 18 & 1) << 1 | w >> 19 & 1)
}

/// The words of a block that was placed, from its address on.
fn block(p: &Programs, a: u64) -> Option<&[u32]> {
    p.blocks.iter().find_map(|(b, w)| (*b <= a && a < b + 4 * w.len() as u64 && (a - b) % 4 == 0).then(|| &w[((a - b) / 4) as usize..]))
}

/// Puts our program for `p` into `made` in place of the vendor's, if it can (`pipes.own` is None: nothing). One line in the log says which.
pub fn replace(pipes: &mut Pipes, made: &mut Pipe, p: &RecPipeline) {
    let Some(mut own) = pipes.own.take() else { return };
    let id = side(p)[..ID].to_string();
    let name = format!("{id} {}", p.fragment.as_ref().map_or("-", |f| f.name.as_str()));
    let (level, began) = (own.level, std::time::Instant::now());
    // Without data asked for, only a program without data reaches our compiler.
    let made_one = if level < 2 { dataless(&pipes.programs, made) } else { Ok(()) }.and_then(|()| own.compile(p, made.colour0)).and_then(|o| put(&mut pipes.programs, made, p, &o, level));
    match made_one {
        Ok(o) => {
            say!("{name}: OUR program, {} words at {:#x}, entry {:#x}, tile word {:?}{}{}, in {} ms", o.program.1.len(), o.program.0, (o.entry.0 - IND) / 16, tile_word(&o.program.1),
                if o.opaque { "" } else { ", blended" }, o.data.as_ref().map_or(String::new(), |d| format!(", {} and {} constants{}", d.0.pair.map_or("no texture".into(), |p| format!("texture {}", p.0)), d.0.block.len(), if o.near { ", OURS IN F32, OFF BY AT MOST ONE" } else { "" })), began.elapsed().as_millis());
            made.own = Some(Arc::new(o));
            made.told = Some(format!("{id} ours"));
        }
        Err(e) => {
            say!("{name}: the vendor's program stays: {e}");
            // The kind of the refusal; its words are in the line above, once.
            made.told = Some(format!("{id} vendor's:{}", e.split(':').next().unwrap_or_default()));
        }
    }
    pipes.own = Some(own);
}

/// Pipelines of iOS's whose live program from the vendor was read (`pvr/tools/learn/judge.py`) and makes the products and the roundings to half that ours
/// makes: a line for each, the hashes of [`side`], of the vendor's program and of ours. No capture of a module says what the vendor makes of iOS's (capfac2
/// and capfac3 in PHONE-RUNS.md: neither form is the live one), so a program with data is ours only where all three are known; anything else is refused.
const SEEN: &str = include_str!("uiown-seen.txt");

fn sha(words: &[u32]) -> String {
    hex(&Sha256::digest(words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).into())
}

/// A program without what lies behind its last instruction.
fn until_end(program: &[u32]) -> &[u32] {
    &program[..program.iter().position(|&w| w == 0x8000_031c).map_or(program.len(), |i| i + 1)]
}

/// Digits of [`side`] in the log: enough to tell a run's pipelines apart, and to find one in uiown-seen.txt, whose lines begin with it.
const ID: usize = 8;

/// The fragment side of a pipeline: its function with the constants, and all of the colour state.
fn side(p: &RecPipeline) -> String {
    let f = p.fragment.as_ref().map(|f| (f.library_hash, &f.name, &f.constants));
    hex(&Sha256::digest(format!("{f:?} {:?} {:?} {:?}", p.colors, p.blends, p.write_masks)).into())
}

fn seen(p: &RecPipeline, theirs: &[u32], ours: &[u32]) -> bool {
    let line = format!("{} {} {}", side(p), sha(until_end(theirs)), sha(ours));
    SEEN.lines().any(|l| l == line)
}

/// Refuses a pipeline whose program from the vendor is given data.
fn dataless(programs: &Programs, made: &Pipe) -> Result<(), String> {
    let p = &made.compiled.pipeline;
    let e = block(programs, IND + 16 * (p.state.ed & 0xfff) as u64).and_then(|w| w.get(..4)).ok_or("own-vendor: its entry is not placed")?;
    if e[0] >> 31 != 0 || e[1] != 0 || !p.frag_dma.is_empty() || p.frag_usc.is_some() {
        return Err("own-data: the vendor's program is given data (DMAs or a per-draw program): not built yet".into());
    }
    Ok(())
}

/// Which of `made` have a program of ours; None: the switch is off. `uilive` gives its turns to passes with one of them.
pub fn ours(pipes: &Pipes, made: &[Pipe]) -> Option<BTreeSet<usize>> {
    pipes.own.as_ref().map(|_| made.iter().enumerate().filter(|(_, p)| p.own.is_some()).map(|(i, _)| i).collect())
}

/// Our iterators with the offsets the vendor's vertex program put the varyings at: the vendor's own block, if ours is that but for the offsets.
fn iterators(issues: &[varying::Issue], theirs: &[u32]) -> Option<Vec<u32>> {
    let mut found = Vec::new();
    for (k, i) in issues.iter().enumerate() {
        let want = theirs.get(2 * k..2 * k + 2)?;
        found.push((0..=0x3f).map(|offset| varying::Issue { offset, ..*i }).find(|i| i.words().is_ok_and(|w| w == want))?);
    }
    let w = varying::douti_block(&found).ok()?;
    (theirs.get(..w.len()) == Some(&w[..])).then_some(w)
}

/// Word 2 of the 0xed entry (`varying::indirect_entry`, whose bit 8 is bit 9 in every program that samples with a bias), data or none.
fn sizes(issues: &[varying::Issue], data: Option<&Data>) -> u32 {
    let w = varying::indirect_entry(0, None, 0, None, issues)[2];
    match data.map(|d| d.pair) {
        None => w,
        // One DMA: four words of PDS data, and no level from derivatives.
        Some(None) => varying::indirect_entry(0, Some(0), 3, None, issues)[2],
        // Two DMAs: eight.
        Some(Some(_)) => w & !(1 << 8) | 1 << 9 | 1 | 2 << 27,
    }
}

/// The data `o` is given, if `push` leaves room for it and describes its slots.
fn data(push: &Push, o: &Program) -> Result<Option<Data>, String> {
    let fits = |d: Data| if d.end() > WINDOW as usize / 4 { Err(format!("own-data: no room behind the push block's {} bytes", push.len)) } else { Ok(Some(d)) };
    let at = (push.len as usize).next_multiple_of(16) / 4;
    let Some((texture, sampler)) = o.slots else {
        return match (&o.pixel.uniform, o.pixel.block.len(), o.pixel.block_reg) {
            (None, 0, _) => Ok(None),
            (None, 4, 0) => fits(Data { at, block: o.pixel.block.clone(), reg: 0, pair: None }),
            (u, n, r) => Err(format!("own-data: {n} constants at register {r} without a texture{}: not built", if u.is_some() { ", or a plain run" } else { "" })),
        };
    };
    // The program reads its block's registers and the pair's two, none else: known for these blocks (first register, words).
    if o.pixel.uniform.is_some() || ![(FIN_BLOCK_REG, 2), (CLAMP_BLOCK_REG, 5), (CLAMP_BLOCK_REG, 6), (PREMUL_BLOCK_REG, 4)].contains(&(o.pixel.block_reg, o.pixel.block.len())) {
        return Err(format!("own-data: a block of {} constants at register {}", o.pixel.block.len(), o.pixel.block_reg));
    }
    let has = |k: Kind| push.fields.iter().filter(|f| f.stage == Stage::Fragment && f.kind == k).count() == 1;
    if !has(Kind::Texture { slot: texture }) || !has(sampler.map_or(Kind::ConstexprSampler, |slot| Kind::Sampler { slot })) {
        return Err(format!("own-slots: texture {texture} and sampler {sampler:?} are not in the push block"));
    }
    fits(Data { at, block: o.pixel.block.clone(), reg: o.pixel.block_reg, pair: Some((texture, sampler)) })
}

fn put(programs: &mut Programs, made: &mut Pipe, p: &RecPipeline, o: &Program, level: u32) -> Result<Placed, String> {
    let opaque = p.blends.iter().all(|b| b.0 != 0);
    // What it takes if the vendor's program is one of the list.
    if o.level(!opaque, true) > level {
        return Err(format!("own-level: SMELT_UI_OWN={} takes it", o.level(!opaque, true)));
    }
    let data = data(&made.push, o)?;
    if data.is_none() {
        dataless(programs, made)?;
    }
    let pl = &made.compiled.pipeline;
    // The vendor's, from where it was placed.
    let gone = |what: &str| format!("own-vendor: its {what} is not placed");
    let at = IND + 16 * (pl.state.ed & 0xfff) as u64;
    let e: [u32; 4] = block(programs, at).and_then(|w| w.get(..4)).ok_or_else(|| gone("entry"))?.try_into().unwrap();
    let start = PDS + (((e[0] & !(1 << 31)) as u64) << 4);
    let s: [u32; 2] = block(programs, start).and_then(|w| w.get(..2)).ok_or_else(|| gone("start"))?.try_into().unwrap();
    let (usc, iter) = (USC + ((s[0] as u64) << 2), PDS + e[3] as u64);
    let code = PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80;
    let theirs = block(programs, usc).ok_or_else(|| gone("program"))?;
    let program = o.pixel.words.clone();
    let seen = seen(p, theirs, &program);
    if data.is_some() && !seen && level < 5 {
        return Err(format!("own-unseen: the vendor's program ({} words) is not one that was read and rounds where ours does", until_end(theirs).len()));
    }
    let sizes = sizes(&o.pixel.state.issues, data.as_ref());
    if data.is_none() {
        if program != theirs {
            let n = if program.len() == theirs.len() { format!(", {} words of them others", program.iter().zip(theirs).filter(|(a, b)| a != b).count()) } else { String::new() };
            return Err(format!("own-differs: our program has {} words, the vendor's {}{n}", program.len(), theirs.len()));
        }
        if [s[1], e[2]] != [o.pixel.doutu_hi, sizes] {
            return Err(format!("own-sizes: temporaries {} and entry word {sizes:08x}, the vendor's {} and {:08x}", o.pixel.doutu_hi, s[1], e[2]));
        }
    } else if e[1] == 0 {
        return Err("own-vendor: a sampling program without data".into());
    }
    let mut iterators = (e[3] != 0).then(|| block(programs, iter)).flatten().and_then(|w| iterators(&o.pixel.state.issues, w))
        .ok_or("own-iterators: the vendor iterates other varyings")?;
    let position = p.vertex_layout.as_ref().and_then(|(layouts, attributes)| {
        let a = attributes.iter().find(|a| a.0 == 0 && a.1 == 31)?; // MTLVertexFormatFloat4
        Some((a.3 as u32, a.2, layouts.iter().find(|l| l.0 == a.3)?.1))
    });
    iterators.resize(iterators.len().next_multiple_of(4), 0);
    // Each at the vendor's low address bits. All of it or nothing.
    let saved = programs.clone();
    let mut all = || -> Result<Placed, String> {
        let u = programs.place(usc, program.clone())?;
        let i = programs.place(iter, iterators.clone())?;
        let st: Vec<u32> = [((u - USC) >> 2) as u32, o.pixel.doutu_hi].into_iter().chain(START).collect();
        let d = programs.place(start, st.clone())?;
        let mut en = vec![((d - PDS) >> 4) as u32, 0, sizes, (i - PDS) as u32];
        let data = match data.clone() {
            None => None,
            Some(x) => {
                let c = programs.place(code, x.code().to_vec())?;
                (en[0], en[1]) = (en[0] | ((c >> 7 & 1) as u32) << 31, ((c - PDS) >> 8) as u32);
                let words = x.code().to_vec();
                Some((x, (c, words)))
            }
        };
        let mut vendors = vec![at, start, iter, usc];
        vendors.extend((e[1] != 0).then_some(code));
        Ok(Placed { entry: (programs.place_entry(en.clone().try_into().unwrap())?, en), start: (d, st), iterators: (i, iterators.clone()), program: (u, program.clone()), data, vendors, opaque, near: o.near && !seen, position })
    };
    let r = all().inspect_err(|_| *programs = saved)?;
    let pl = &mut made.compiled.pipeline;
    pl.state.ed = pl.state.ed & !0xfff | ((r.entry.0 - IND) / 16) as u32;
    if let Some((d, _)) = &r.data {
        (pl.frag_dma, pl.frag_usc) = (d.dmas(), None);
        // The literals of the vendor's fragment side go with it.
        let kept: Vec<usize> = (0..pl.lits.len()).filter(|i| pl.shared_dma.iter().any(|d| d.src == Src::Lit(*i))).collect();
        for d in &mut pl.shared_dma {
            if let Src::Lit(i) = &mut d.src { *i = kept.iter().position(|k| k == i).unwrap() }
        }
        pl.lits = kept.iter().map(|&i| pl.lits[i].clone()).collect();
    }
    Ok(r)
}

/// Puts the data of our program, if the draw's pipeline has one, into its finished push block.
pub fn fill(p: &Pipe, d: &Draw, ui: &Ui, push: &mut [u32]) -> Result<(), String> {
    let Some((data, _)) = p.own.as_ref().and_then(|o| o.data.as_ref()) else { return Ok(()) };
    if (p.push.len as usize) > 4 * data.at || push.get(data.at..).is_none_or(|w| w.iter().any(|&x| x != 0)) {
        return Err("refused: own-data: the push block is not free there".into());
    }
    let w = data.words(d, ui, &p.push, push)?;
    push[data.at..data.end()].copy_from_slice(&w);
    Ok(())
}

/// How many of the pass's draws use a program of ours.
pub fn draws(ui: &Ui) -> usize {
    ui.draws.iter().filter(|d| ui.pipes[d.pipe].own.is_some()).count()
}

/// Whether to leave `ui` alone: the switch is on, the pass has no program of ours, and the clearing pass that loads wait for has come out equal.
/// (`Ui::turn` says so before the pass is copied; this is for one that got its turn just before.)
pub fn idle(pipes: &Pipes, ui: &Ui, equal_clears: u32) -> bool {
    pipes.own.is_some() && equal_clears > 0 && draws(ui) == 0
}

/// Part of `uipass::check`: from the job's memory alone (`rd`), each draw of a pipeline of ours starts our program and nothing of the
/// vendor's, whole and as placed, and it writes the tile word the pass stores; and no other draw starts ours. `back`: the stream as read back.
pub fn check(rd: &dyn Fn(u64, usize) -> Option<Vec<u32>>, back: &multi::Pass, ui: &Ui, colour0: u32) -> Result<(), String> {
    let ours: Vec<u64> = ui.pipes.iter().filter_map(|p| p.own.as_ref()).map(|o| o.entry.0).collect();
    for (k, (d, u)) in back.draws.iter().zip(&ui.draws).enumerate() {
        let no = |e: &str| Err(format!("draw {k}: our program: {e}"));
        let p = &back.pipes[d.pipe];
        let entry = IND + 16 * (p.state.ed & 0xfff) as u64;
        let Some(o) = &ui.pipes[u.pipe].own else {
            if ours.contains(&entry) { return no("another pipeline's draw starts it") }
            continue;
        };
        if entry != o.entry.0 { return no("the draw starts another") }
        if p.frag_dma != o.data.as_ref().map_or(vec![], |d| d.0.dmas()) || p.frag_usc.is_some() { return no("the vendor's data or per-draw program is still there") }
        let words = |(a, w): &(u64, Vec<u32>)| rd(*a, w.len()).filter(|x| x == w);
        let Some(e) = words(&o.entry) else { return no("its entry is not as placed") };
        let code = (e[1] != 0).then(|| PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80);
        let at = [entry, PDS + (((e[0] & !(1 << 31)) as u64) << 4), PDS + e[3] as u64];
        if code != o.data.as_ref().map(|d| d.1.0) || code.is_none() && e[0] >> 31 != 0 || at[1] != o.start.0 || at[2] != o.iterators.0 { return no("its entry names another block") }
        let (Some(s), Some(i)) = (words(&o.start), words(&o.iterators)) else { return no("its start or iterators are not as placed") };
        let usc = USC + ((s[0] as u64) << 2);
        if usc != o.program.0 || s[2..] != START { return no("its start names another program") }
        let Some(w) = words(&o.program) else { return no("the program is not as placed") };
        if w.iter().position(|&x| x == END) != Some(w.len() - 1) { return no("no end word at its end") }
        // One write, of the tile word the end-of-tile program stores.
        if tile_word(&w) != Some(colour0) { return no("it writes another tile word than the pass stores") }
        // The iterators the entry counts are those that are there.
        let issues = i.iter().step_by(2).zip(i.iter().skip(1).step_by(2)).position(|(_, hi)| hi >> 31 == 1).map(|n| n + 1);
        if issues.map(|n| (2 * n as u32).div_ceil(4)) != Some(e[2] >> 22 & 0x1f) { return no("its iterators are not as many as its entry says") }
        if [at[0], at[1], at[2], usc].iter().chain(&code).any(|a| o.vendors.contains(a)) { return no("a part of the vendor's is still named") }
        // Two DMAs are eight words of data, and the level of a sample comes from derivatives.
        if (e[2] & 1, e[2] >> 27, e[2] >> 8 & 3) != match o.data.as_ref().map(|d| d.0.pair) { Some(Some(_)) => (1, 2, 2), Some(None) => (1, 1, 1), None => (0, 0, 1) } { return no("its entry counts other data") }
        let Some((data, code)) = &o.data else { continue };
        if words(code).is_none_or(|w| w != data.code()) { return no("its DMA code is not as placed") }
        // The data, out of the push block as the GPU's DMAs will read it: behind what is described, the constants the draw's buffers hold, and a pair that
        // names the very entries of the draw's texture and sampler, which `uipass::check` follows by the push block's own fields.
        let push = d.push.as_deref().unwrap_or_default();
        let len = ui.pipes[u.pipe].push.len as usize;
        if 4 * data.at < len || data.end() > push.len() || push[len.div_ceil(4)..data.at].iter().chain(&push[data.end()..crate::uivert::from(&ui.pipes[u.pipe]).max(data.end())]).any(|&x| x != 0) { return no("its data lie outside the push block's free part") }
        let now = &push[data.at..data.end()];
        let described = &ui.pipes[u.pipe].push;
        match data.words(u, ui, described, push) {
            Ok(w) if w == now => {}
            Ok(_) => return no("its data are not the draw's"),
            Err(e) => return no(&e),
        }
        let pair = &now[data.block.len()..];
        let fields = &ui.pipes[u.pipe].push.fields;
        let field = |k: &dyn Fn(Kind) -> bool| fields.iter().find(|f| f.stage == Stage::Fragment && k(f.kind)).map(|f| f.offset as usize / 4);
        if let Some((texture, sampler)) = data.pair {
            let t = u.textures[&(Stage::Fragment, texture)];
            let Some(s) = sampler.map_or_else(|| made_sampler(described, push), |s| Some(sampler_entry(u.samplers[&(Stage::Fragment, s)]))) else { return no("its sampler is not in the push block") };
            for (word, n, want) in [(pair[0], 8, image_entry(t)), (pair[1], 4, s)] {
                let a = HEAP + ((word as u64) << 4);
                if a != want || rd(a, n).is_none_or(|w| w.iter().all(|&x| x == 0)) { return no("its pair names another image or sampler") }
            }
            // The same once more by the other road, the one the vendor's program would take: the push block's described fields, out of memory.
            let (Some(ti), Some(si)) = (field(&|k| k == Kind::Texture { slot: texture }), field(&|k| k == sampler.map_or(Kind::ConstexprSampler, |slot| Kind::Sampler { slot }))) else { return no("its texture or sampler is not described") };
            if [pair[0], pair[1]] != [((IMAGES + 0x20 * push[ti] as u64 - HEAP) >> 4) as u32, ((SAMPLER_ARRAYS[0] + 0x10 * push[si] as u64 - HEAP) >> 4) as u32] { return no("its pair is not what the push block's handles name") }
        }
        for (x, b) in now.iter().zip(&data.block) {
            let (binding, byte, half) = match *b {
                BlockWord::F32 { binding, byte } => (binding, byte, false),
                BlockWord::HalfToF32 { binding, byte } => (binding, byte, true),
                BlockWord::Bits(b) => {
                    if *x != b { return no("a constant is not the shader's") }
                    continue;
                }
                BlockWord::Flag { binding, byte, bits, mask, set } => {
                    let Some(i) = field(&|k| matches!(k, Kind::Buffer { slot, .. } if slot == binding)) else { return no("a flag's buffer is not described") };
                    let a = (push[i] as u64 | (push[i + 1] as u64) << 32).wrapping_add(1 << 31) + byte as u64;
                    let there = rd(a & !3, 1).map(|w| w[0] >> (8 * (a & 3)) & u32::MAX.checked_shr(32 - bits as u32).unwrap_or(0));
                    if there.map(|v| set[(v & mask == 0) as usize]) != Some(*x) { return no("a flag is not what its buffer holds") }
                    continue;
                }
            };
            let Some(i) = field(&|k| matches!(k, Kind::Buffer { slot, .. } if slot == binding)) else { return no("a constant's buffer is not described") };
            let a = (push[i] as u64 | (push[i + 1] as u64) << 32).wrapping_add(1 << 31) + byte as u64;
            let there = rd(a & !3, 1).map(|w| if half { smelt_cmd::draws::half_to_f32((w[0] >> (8 * (a & 2))) as u16) } else { w[0] });
            if there != Some(*x) { return no("a constant is not what its buffer holds") }
        }
        // Behind the constants: the two words of the pair and zeros up to the constants' register; nothing without a texture.
        if pair.len() != data.reg as usize || data.pair.is_some() && pair.len() < 2 || pair.iter().skip(2).any(|&x| x != 0) { return no("its pair is not as long as the registers before its constants") }
    }
    Ok(())
}

/// Colour 0's contents for a loading pass whose first draw is ours, opaque and over all of it: [`MARK`] everywhere. None: as they were.
pub fn laid(ui: &Ui) -> Option<Vec<u8>> {
    let d = ui.draws.first()?;
    let o = ui.pipes[d.pipe].own.as_ref()?;
    let full = Rect { x: 0, y: 0, w: ui.width, h: ui.height };
    (ui.load && o.opaque && d.scissor == full && d.viewport == (ui.width, ui.height) && covers(ui, o) == Some(true))
        .then(|| MARK.to_le_bytes().repeat((ui.width * ui.height) as usize))
}

/// Whether the first draw is two triangles with the four corners of clip space. The vertex shader is `fixed_vert_lph_spc`, position times the
/// matrix in buffer 2 (ui5's pass: (0, 0) and (780, 1740) become (-1, 1) and (1, -1)). A wrong yes gives a wrong picture, nothing worse.
fn covers(ui: &Ui, o: &Placed) -> Option<bool> {
    let d = ui.draws.first()?;
    let (slot, offset, stride) = o.position?;
    let bytes = |b: usize, at: u64, n: usize| ui.buffers.get(b)?.get(at as usize..at as usize + n);
    let floats = |b: usize, at: u64, n: usize| -> Option<Vec<f32>> { Some(bytes(b, at, 4 * n)?.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect()) };
    let (v, m) = (d.buffers.get(&(Stage::Vertex, slot))?, d.buffers.get(&(Stage::Vertex, 2))?);
    let m = floats(m.buffer, m.offset, 16)?;
    let (index, 16) = d.index? else { return None };
    if d.topology != Topology::Triangles || (d.count, d.instances, d.base_vertex) != (6, 1, 0) { return None }
    let mut corners = Vec::new();
    for i in bytes(index.buffer, index.offset, 12)?.as_chunks::<2>().0 {
        let p = floats(v.buffer, v.offset + offset + stride * u16::from_le_bytes(*i) as u64, 4)?;
        let c: Vec<f32> = (0..4).map(|r| (0..4).map(|k| m[4 * k + r] * p[k]).sum()).collect();
        if c[3] != 1.0 || !(0.0..=1.0).contains(&c[2]) || (c[0].abs() - 1.0).abs() > 1e-4 || (c[1].abs() - 1.0).abs() > 1e-4 { return Some(false) }
        corners.push((c[0] > 0.0) as u8 | ((c[1] > 0.0) as u8) << 1);
    }
    // Each triangle leaves one corner out, and the two left out are opposite ones.
    let out = |t: &[u8]| (0..4u8).filter(|c| !t.contains(c)).collect::<Vec<_>>();
    let (a, b) = (out(&corners[..3]), out(&corners[3..]));
    Some(a.len() == 1 && b.len() == 1 && a[0] ^ b[0] == 3)
}

/// The draws of ours whose half factor is neither 0 nor 1. iOS multiplies in half, our programs in f32: with such a factor a pixel may round the other way.
/// So an EQUAL with some of them says more than one without.
fn factors(ui: &Ui) -> usize {
    ui.draws.iter().filter(|d| {
        let p = &ui.pipes[d.pipe];
        let Some((data, _)) = p.own.as_ref().and_then(|o| o.data.as_ref()) else { return false };
        data.block.iter().any(|w| {
            let BlockWord::HalfToF32 { binding, byte } = *w else { return false };
            let at = d.buffers.get(&(Stage::Fragment, binding)).and_then(|b| ui.buffers.get(b.buffer)?.get(b.offset as usize + byte as usize..)?.get(..2));
            at.is_some_and(|b| ![0, 0x8000, 0x3c00].contains(&u16::from_le_bytes([b[0], b[1]])))
        })
    }).count()
}

/// The draws of each pipeline: its id, whose program (and why, if the vendor's), how many.
fn by_pipeline(ui: &Ui) -> String {
    let mut n: Vec<(usize, usize)> = Vec::new();
    for d in &ui.draws {
        match n.iter_mut().find(|x| x.0 == d.pipe) { Some(x) => x.1 += 1, None => n.push((d.pipe, 1)) }
    }
    n.iter().map(|&(p, k)| format!("{} x{k}", ui.pipes[p].told.as_deref().unwrap_or("?"))).collect::<Vec<_>>().join(", ")
}

/// The log's line for a submit: how much of the picture was ours to draw.
pub fn report(pipes: &Pipes, n: u32, ui: &Ui, laid: bool, ours: &[u8]) {
    if pipes.own.is_none() { return }
    let left = ours.as_chunks::<4>().0.iter().filter(|p| u32::from_le_bytes(**p) == MARK).count();
    say!("submit {n}: {} of {} draws with OUR program, {} of them with a factor other than 0 and 1; {}; {}", draws(ui), ui.draws.len(), factors(ui),
        if laid { format!("colour 0 was filled with the mark and not the earlier picture ({left} pixels of it left as they were)") } else { "no mark".into() }, by_pipeline(ui));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pushbind::{Binding, Field, Kind, Push};
    use crate::uipass::tests::{as_compile, base, rd, region, translate, usc, Kept, Recording};
    use crate::uipass::{build, check as pass_check, Reload};
    use crate::vcown;
    use reims_vgpu_vulkan::offload::RecFn;
    use smelt_cmd::snap::{Buf, Snapshot};

    const STREAM: u64 = 0xeb_0000_2000;

    /// The pipelines of a `pass.txt`, as far as this module reads them.
    pub(crate) fn pipelines(text: &str) -> Vec<(RecPipeline, Push)> {
        let between = |s: &str, a: &str, b: &str| -> String { let s = &s[s.find(a).unwrap() + a.len()..]; s[..s.find(b).unwrap()].to_string() };
        let numbers = |s: &str| -> Vec<u64> { s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap()).collect() };
        let text = &text[text.find("pipelines ").unwrap()..text.find("\ntextures ").unwrap()];
        text.split("RecPipeline { ").skip(1).map(|p| {
            let function = |f: &str| -> Arc<RecFn> {
                let hash: Vec<u8> = if f.contains("library_hash: Some([") { numbers(&between(f, "library_hash: Some([", "])")).iter().map(|&x| x as u8).collect() } else { vec![] };
                let constants = if f.contains("constants: []") { String::new() } else { between(f, "constants: [", "] }") };
                let constants = constants.split("), (").filter(|c| !c.is_empty()).map(|c| { let n = numbers(c); (n[0] as u32, n[1] as u32, n[2..].iter().map(|&x| x as u8).collect()) }).collect();
                Arc::new(RecFn { library_hash: hash.try_into().ok(), name: between(f, "name: \"", "\""), constants })
            };
            let at = |x: &str| p.find(x).unwrap();
            let (vertex, fragment) = (function(&p[at("vertex: ")..at("fragment: ")]), function(&p[at("fragment: ")..at("colors: ")]));
            let pairs = |s: &str| numbers(s).chunks(2).map(|x| (x[0], x[1])).collect::<Vec<_>>();
            let blends = numbers(&between(p, "blends: [", "], vertex_layout"));
            let layout = p.contains("vertex_layout: Some(([").then(|| {
                let v = between(p, "vertex_layout: Some(([", "])), raster");
                let (l, a) = v.split_once("], [").unwrap();
                (pairs(l), numbers(a).chunks(4).map(|x| (x[0], x[1], x[2], x[3])).collect())
            });
            let kind = |f: &str| {
                let v = f[f.find("value: ").unwrap() + 7..].to_string();
                let n = numbers(&v);
                match v.split([' ', ',', '}']).next().unwrap() {
                    "Buffer" => Kind::Buffer { slot: n[0] as u32, mask: n[1] },
                    "Bounds" => Kind::Bounds { slot: n[0] as u32 },
                    "Texture" => Kind::Texture { slot: n[0] as u32 },
                    "Sampler" => Kind::Sampler { slot: n[0] as u32 },
                    "ZeroAddress" => Kind::ZeroAddress,
                    "ConstexprSampler" => Kind::ConstexprSampler,
                    "FetchedColor" => Kind::FetchedColor { color: n[0] as u32 },
                    k => panic!("push field {k}"),
                }
            };
            let q = &p[p.find("push: Some(").unwrap()..];
            let ranges = between(q, "ranges: [", "], fields");
            let mut ranges = ranges.replace("None", "None;").replace("))", ");").split(';').filter(|x| x.contains("None") || x.contains("Some")).map(|x| { let n = numbers(x); (n.len() == 2).then(|| (n[0] as u32, n[1] as u32)) }).collect::<Vec<_>>().into_iter();
            let push = Push { len: numbers(&between(q, "len: ", ","))[0] as u32, ranges: [ranges.next().unwrap(), ranges.next().unwrap()],
                fields: q[..q.find("], blocks:").unwrap()].split("PushFieldAt { ").skip(1).map(|f| { let n = numbers(f); Field { stage: if n[0] == 0 { Stage::Vertex } else { Stage::Fragment }, offset: n[1] as u32, kind: kind(f) } }).collect(),
                blocks: [None, None], bindings: numbers(&between(q, "bindings: [", "] }")).chunks(3).map(|b| Binding { binding: b[0] as u32, slot: b[1] as u32, stride: Some(b[2] as u32) }).collect() };
            (RecPipeline { vertex, fragment: Some(fragment), colors: pairs(&between(p, "colors: [", "], blends")),
                blends: blends.chunks(8).map(|b| (b[0], b[1..].try_into().unwrap())).collect(), write_masks: pairs(&between(p, "write_masks: [", "], steps")),
                vertex_layout: layout, ..Default::default() }, push)
        }).collect()
    }

    pub(crate) struct Pass { pub(crate) base: crate::iosgpu::IosBase, pub(crate) dir: PathBuf, pub(crate) s: Snapshot, pub(crate) recs: Vec<RecPipeline>, pub(crate) pushes: Vec<Push>, pub(crate) draws: Vec<usize> }

    /// A dumped pass of a run on the phone, such as `ui5/smelt-ui/equal-3`, the boot logo's: pipeline 0 moves the colour, 1 blends a texture over it, 2
    /// reads the result in place.
    pub(crate) fn dumped(name: &str) -> Option<Pass> {
        let (dir, base) = base()?;
        let d = PathBuf::from(std::env::var("PVRSP").ok()?).join("hybrid/shadow1/out").join(name);
        let text = std::fs::read_to_string(d.join("pass.txt")).ok()?;
        let (recs, pushes) = pipelines(&text).into_iter().unzip();
        let draws = text.lines().filter_map(|l| l.strip_prefix("        pipe: ")?.strip_suffix(',')?.parse().ok()).collect();
        Some(Pass { base, dir, s: Snapshot::load_tri(&d).ok()?, recs, pushes, draws })
    }
    /// Every pipeline of the kept cache ($PVRSP/uicache, vendor code: never in git) again: the list names what our compiler makes today beside the vendor's
    /// program, and nothing else. `SMELT_SEEN_OUT=file`: what `judge.py` reads to make the list.
    #[cfg(feature = "ui")] // `uicache` is
    #[test]
    fn the_list_of_seen_programs_is_of_the_cache_and_of_our_compiler() {
        let (Some(mut own), Ok(d)) = (library("5"), std::env::var("PVRSP")) else { return println!("SKIP: no PVRSP") };
        let files = crate::uicache::kept_files(&std::path::Path::new(&d).join("uicache"));
        if files.is_empty() { return println!("SKIP: no uicache") }
        let (mut out, mut all, mut taken) = (String::new(), BTreeSet::new(), BTreeSet::new());
        let mut ids = BTreeSet::new();
        for (key, vendor, colour0) in &files {
            let Some((p, push)) = pipelines(&format!("pipelines {key}\ntextures ")).pop() else { panic!("{key}") };
            let f = p.fragment.as_ref().unwrap();
            ids.insert(format!("{} {} {:?} {:?} {:?} {:?}\n", &side(&p)[..ID], f.name, f.constants, p.colors, p.blends, p.write_masks));
            let Ok(o) = own.compile(&p, *colour0) else { continue };
            let line = format!("{} {} {}", side(&p), sha(until_end(vendor)), sha(&o.pixel.words));
            if !all.insert(line.clone()) { continue }
            if seen(&p, vendor, &o.pixel.words) { taken.insert(line.clone()); }
            let words = |w: &[u32]| w.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(",");
            // Of the same function: what metal2vulkan says it reads, what ours reads, and ours before instruction selection.
            let f = p.fragment.as_ref().unwrap();
            let function = format!("{}|{}|{}", hex(&f.library_hash.unwrap()), f.name, f.constants.iter().map(|(i, t, v)| format!("{i}:{t}:{}", v.iter().map(|b| format!("{b:02x}")).collect::<String>())).collect::<Vec<_>>().join(","));
            let described: Vec<_> = push.fields.iter().filter(|f| f.stage == Stage::Fragment).map(|f| format!("{:?}", f.kind)).collect();
            let e = lower::specialize_with(&own.library(&f.library_hash.unwrap()).unwrap(), &f.name, &f.constants).unwrap();
            let ir: Vec<_> = passes::optimise(&lower::lower(&e).unwrap()).unwrap().insts.iter().enumerate().map(|(i, x)| format!("{i}: {:?} {:?}", x.ty, x.op)).collect();
            out += &[line, (o.near as u8).to_string(), words(until_end(vendor)), words(&o.pixel.words), function, described.join(";"), format!("{:?}", o.slots), o.pixel.block_reg.to_string(),
                format!("{:?}", o.pixel.block), format!("{:?}", o.pixel.uniform), format!("{:?}", o.pixel.state.issues), ir.join(";;")].join("\t");
            out.push('\n');
        }
        println!("{} files, {} pipelines with a program of ours, {} of them on the list", files.len(), all.len(), taken.len());
        assert_eq!(ids.iter().map(|l| &l[..ID]).collect::<BTreeSet<_>>().len(), ids.len(), "two pipelines of the cache have one id");
        if let Ok(f) = std::env::var("SMELT_SEEN_OUT") {
            // FILE.ids: what each id of the log is.
            std::fs::write(format!("{f}.ids"), ids.into_iter().collect::<String>()).unwrap();
            return std::fs::write(f, out).unwrap();
        }
        let listed: BTreeSet<String> = SEEN.lines().filter(|l| !l.starts_with('#')).map(String::from).collect();
        assert_eq!(listed, taken, "lines of the list that the cache or our compiler no longer gives");
    }

    fn recorded() -> Option<Pass> {
        dumped("ui5/smelt-ui/equal-3")
    }

    pub(crate) fn library(level: &str) -> Option<Own> {
        let d = std::env::var("PVRSP").ok()? + "/hybrid/own/air";
        std::path::Path::new(&d).is_dir().then(|| read(Some(level), Some(&d)).unwrap().unwrap())
    }

    /// The pass again from the recorded one, with our programs where they fit (`own`) or as it was. The pipelines are placed in `order`.
    fn again(p: &Pass, own: Option<Own>, order: &[usize]) -> (Pipes, Ui) {
        again_with(p, own, None, order)
    }
    pub(crate) fn again_with(p: &Pass, own: Option<Own>, vert: Option<crate::uivert::Vert>, order: &[usize]) -> (Pipes, Ui) {
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let mut pipes = Pipes::default();
        (pipes.own, pipes.vert) = (own, vert);
        pipes.programs.skip();
        // The stream has its pipelines in order of first use, `pass.txt` in the record's: the draws say which is which.
        assert_eq!((r.pipes.len(), order.len(), r.draws.len()), (p.recs.len(), p.recs.len(), p.draws.len()));
        let mut kept: Vec<Option<(Kept, Pipe)>> = order.iter().map(|_| None).collect();
        for &i in order {
            let d = &r.draws[p.draws.iter().position(|&q| q == i).unwrap()];
            let theirs = &r.pipes[d.pipe];
            let compile = |block: &[u32]| {
                let mut f = vcown::find_programs(&as_compile(&p.s, theirs, block)).unwrap();
                f.colour0 = Some(if p.recs[i].colors.len() > 1 { 2 } else { 0 });
                // Our job maps only the arrays' pages it needs: the rest is zero here.
                f.samplers = vcown::SAMPLER_ARRAYS.map(|va| Buf { va, flags: 0, words: (0..0x4000).step_by(0x400).flat_map(|i| rd(&p.s, va + 4 * i, 0x400).unwrap_or(vec![0; 0x400])).collect() }).to_vec();
                f
            };
            // A program that leaves out its first field is known by the scratch draw's block alone.
            let mut pipe = pipes.add(&compile(d.push.as_ref().unwrap()), p.pushes[i].clone())
                .or_else(|_| pipes.add(&compile(&crate::pushbind::grabs::scratch_words(&p.pushes[i])), p.pushes[i].clone())).unwrap();
            // `translate` knows a pipeline by the vendor's programs; ours goes in after it.
            let vendors = Kept { pipe: pipe.clone(), usc: usc(&|a, k| rd(&p.s, a, k), theirs).unwrap() };
            replace(&mut pipes, &mut pipe, &p.recs[i]);
            crate::uivert::replace(&mut pipes, &mut pipe, &p.recs[i]);
            kept[i] = Some((vendors, pipe));
        }
        let (vendors, made): (Vec<_>, Vec<_>) = kept.into_iter().flatten().unzip();
        let (mut ui, taken) = translate(&Recording { s: &p.s, index: Default::default() }, &r, &vendors).unwrap();
        assert_eq!(taken.len(), r.draws.len());
        // `translate` takes the first of equal pipelines; the record's own numbers are what they are here.
        ui.pipes = made;
        for (d, &q) in ui.draws.iter_mut().zip(&p.draws) { d.pipe = q }
        ui.load = true;
        (pipes, ui)
    }

    /// The moved colour's pipeline with its push block, a scratch compile of it, and the libraries: what `uilive`'s test drives the live path with.
    pub(crate) fn moved() -> Option<(RecPipeline, Push, vcown::VendorFound, Own)> {
        let (p, own) = (recorded()?, library("1")?);
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let mut f = vcown::find_programs(&as_compile(&p.s, &r.pipes[0], &r.draws[0].push.clone().unwrap())).unwrap();
        f.colour0 = Some(2);
        Some((p.recs[0].clone(), p.pushes[0].clone(), f, own))
    }

    /// The first program of ours in one of iOS's passes, offline: ui5's boot logo pass, built once with the vendor's three programs and once with
    /// ours in place of the first. The two jobs differ in our four blocks and in the entry the first draw's state names, nothing else; the
    /// blocks hold the vendor's words but for the addresses in them. And each changed word of ours is refused.
    #[test]
    fn the_moved_colour_is_ours_and_nothing_else_changes() {
        let (Some(p), Some(own)) = (recorded(), library("1")) else { return println!("SKIP: no ui5 dump or no library folder") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let reload = Reload(BTreeMap::from([((80, 2), vec![2; 18])]));
        let job = |pipes: &Pipes, ui: &Ui| {
            let job = build(&p.base, pipes, ui, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            (job, desc, s)
        };
        let (vp, vu) = again(&p, None, &[1, 2, 0]);
        let (_, _, theirs) = job(&vp, &vu);
        let (op, ou) = again(&p, Some(own), &[1, 2, 0]);
        let (ojob, desc, ours) = job(&op, &ou);
        assert_eq!((draws(&vu), draws(&ou), ou.draws.len()), (0, 1, 3));
        let o = ou.pipes[0].own.clone().expect("the moved colour is ours");
        assert!(ou.pipes[1..].iter().all(|p| p.own.is_none()), "the others keep the vendor's");
        assert_eq!((o.program.1.len(), tile_word(&o.program.1), o.opaque), (7, Some(2), true));

        // Every word that differs, by what it is.
        let mut only = BTreeMap::<&str, Vec<(u64, u32, u32)>>::new();
        let all = |s: &Snapshot| -> BTreeMap<u64, u32> { s.bufs.iter().flat_map(|b| b.words.iter().enumerate().map(|(i, &w)| (b.va + 4 * i as u64, w))).collect() };
        let (a, b) = (all(&theirs), all(&ours));
        assert!(a.keys().eq(b.keys()), "the same memory");
        for ((&va, &x), &y) in a.iter().zip(b.values()).filter(|((_, x), y)| x != y) {
            let what = [("entry", &o.entry), ("start", &o.start), ("iterators", &o.iterators), ("program", &o.program)].into_iter()
                .find(|(_, (at, w))| *at <= va && va < at + 4 * w.len() as u64).map_or("other", |x| x.0);
            only.entry(what).or_default().push((va, x, y));
        }
        for (what, v) in &only { println!("OWN {what}: {} words that differ", v.len()) }
        assert_eq!(only.keys().copied().collect::<Vec<_>>(), ["entry", "iterators", "other", "program", "start"]);
        assert!(["entry", "iterators", "program", "start"].iter().all(|k| only[k].iter().all(|x| x.1 == 0)), "our blocks lie where the vendor's job has nothing");
        let old = vu.pipes[0].compiled.pipeline.state.ed;
        assert_eq!(only["other"].iter().map(|x| (x.1, x.2)).collect::<Vec<_>>(), [(old, old & !0xfff | ((o.entry.0 - IND) / 16) as u32)], "one word of the first draw's state");
        // Our blocks against the vendor's.
        let v = |i: usize, n: usize| rd(&theirs, o.vendors[i], n).unwrap();
        assert_eq!(v(3, o.program.1.len()), o.program.1);
        assert_eq!(v(2, o.iterators.1.len()), o.iterators.1);
        assert_eq!((v(1, 12)[1..].to_vec(), v(0, 4)[1..3].to_vec()), (o.start.1[1..].to_vec(), o.entry.1[1..3].to_vec()));

        // The check follows every word of ours, in the job's memory.
        let hidden = crate::pvrexec::reserved(&desc);
        let run = |s: &Snapshot, ui: &Ui| pass_check(&p.base, s, &ojob, ui, &op, &desc, &hidden).map(|_| ());
        run(&ours, &ou).unwrap();
        let mut t = ours.clone();
        let mut tried = 0;
        let blocks = [&o.entry, &o.start, &o.iterators, &o.program];
        for va in blocks.iter().flat_map(|(a, w)| (0..w.len()).map(move |i| a + 4 * i as u64)).chain([only["other"][0].0]) {
            let (k, i) = t.find(va, 1).unwrap();
            for bit in 0..32 {
                t.bufs[k].words[i] ^= 1 << bit;
                assert!(run(&t, &ou).is_err(), "{va:#x} bit {bit}");
                t.bufs[k].words[i] ^= 1 << bit;
                tried += 1;
            }
        }
        println!("OWN {tried} changed bits, all refused");
        let back = multi::read(&|a, n| rd(&ours, a, n), STREAM).unwrap().pass;
        // And what is placed is judged too, not only that it is as placed: the same wrong word in both.
        let refused = |what: &str, change: &dyn Fn(&mut Placed)| {
            let mut ui = ou.clone();
            let mut q = (*o).clone();
            change(&mut q);
            let mut s = ours.clone();
            for (a, w) in [&q.entry, &q.start, &q.iterators, &q.program] {
                for (i, &x) in w.iter().enumerate() { let (k, j) = s.find(a + 4 * i as u64, 1).unwrap(); s.bufs[k].words[j] = x }
            }
            ui.pipes[0].own = Some(Arc::new(q));
            let e = check(&|a, n| rd(&s, a, n), &back, &ui, 2).expect_err(what);
            println!("OWN {what}: {e}");
        };
        let end = o.program.1.len() - 2;
        refused("tile word 0", &|q| q.program.1[end] &= !TILE);
        refused("tile word 3", &|q| q.program.1[end] |= 1 << 19);
        refused("no end word", &|q| q.program.1[end + 1] = 0);
        refused("the vendor's program", &|q| q.start.1[0] = ((q.vendors[3] - USC) >> 2) as u32);
        refused("the vendor's iterators", &|q| q.entry.1[3] = (q.vendors[2] - PDS) as u32);
        refused("a DMA program", &|q| q.entry.1[1] = 0x1007);
        refused("data it does not have", &|q| q.entry.1[2] |= 2 << 27);
        refused("one iterator more", &|q| q.iterators.1[1] = 0);
        refused("other start code", &|q| q.start.1[8] = 0);
        // A vendor's draw may not start ours, nor may the vendor's data stay.
        let mem = |a: u64, n: usize| rd(&ours, a, n);
        let mut x = back.clone();
        x.pipes[1].state.ed = x.pipes[0].state.ed;
        assert!(check(&mem, &x, &ou, 2).unwrap_err().contains("another pipeline"));
        let mut x = back.clone();
        x.pipes[0].frag_dma = x.pipes[1].frag_dma.clone();
        assert!(!x.pipes[0].frag_dma.is_empty() && check(&mem, &x, &ou, 2).unwrap_err().contains("vendor's data"));
        assert!(check(&mem, &back, &ou, 0).unwrap_err().contains("tile word"));

        // The first draw covers the pass: the earlier picture gives way to the mark.
        let l = laid(&ou).expect("the first draw covers the pass");
        assert!(l.len() == 4 * 780 * 1740 && l[..4] == MARK.to_le_bytes());
        assert_eq!(laid(&vu), None);
        for change in [(|u: &mut Ui| u.draws[0].scissor.w = 779) as fn(&mut Ui), |u| u.draws[0].count = 3, |u| u.draws[0].viewport.1 = 1739, |u| u.load = false, |u| { u.draws.remove(0); }] {
            let mut u = ou.clone();
            change(&mut u);
            assert_eq!(laid(&u), None);
        }
        assert!(idle(&op, &vu, 1) && !idle(&op, &vu, 0) && !idle(&op, &ou, 1) && !idle(&vp, &vu, 1));
    }

    /// Each reason not to take a pipeline has a name, leaves the vendor's program, and places nothing.
    #[test]
    fn what_we_do_not_take_is_named_and_leaves_the_vendors() {
        assert!(read(None, Some("x")).unwrap().is_none() && read(Some("0"), None).unwrap().is_none());
        assert!(read(Some("1"), None).is_err_and(|e| e.contains("SMELT_UI_AIR")) && ["6", "x", "-1"].iter().all(|l| read(Some(l), Some("x")).is_err_and(|e| e.contains("not known"))));
        let (Some(p), Some(mut own)) = (recorded(), library("1")) else { return println!("SKIP: no ui5 dump or no library folder") };
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let block = |i: usize| r.draws.iter().find(|d| d.pipe == i).unwrap().push.clone().unwrap();
        let with = |own: &mut Own, i: usize, c0: Option<u32>, rec: &RecPipeline| -> String {
            let mut f = vcown::find_programs(&as_compile(&p.s, &r.pipes[i], &block(i))).unwrap();
            f.colour0 = c0;
            let mut pipes = Pipes::default();
            let mut made = pipes.add(&f, p.pushes[i].clone()).unwrap();
            let (was, blocks) = (made.compiled.clone(), pipes.programs.blocks.clone());
            let level = own.level;
            let e = own.compile(rec, c0).and_then(|o| put(&mut pipes.programs, &mut made, rec, &o, level)).unwrap_err();
            assert!(made.compiled == was && pipes.programs.blocks == blocks);
            println!("OWN refused: {e}");
            e
        };
        let mut change = |i: usize, c0: Option<u32>, f: &dyn Fn(&mut RecPipeline)| { let mut q = p.recs[i].clone(); f(&mut q); with(&mut own, i, c0, &q) };
        assert!(change(1, Some(2), &|_| {}).starts_with("own-level: SMELT_UI_OWN=4"), "a texture, blended");
        assert!(change(0, Some(0), &|_| {}).starts_with("own-differs"), "another tile word than the vendor's");
        assert!(change(0, Some(3), &|_| {}).contains("tile word 3"));
        assert!(change(0, None, &|_| {}).starts_with("own-tile"));
        assert!(change(0, Some(2), &|q| q.blends = p.recs[1].blends.clone()).starts_with("own-differs"), "blended");
        assert!(change(0, Some(2), &|q| q.write_masks[0].1 = 7).starts_with("own-compile"));
        assert!(change(0, Some(2), &|q| q.colors[0].1 = 115).starts_with("own-colour"));
        let library = |q: &mut RecPipeline, h: Option<[u8; 32]>| Arc::make_mut(q.fragment.as_mut().unwrap()).library_hash = h;
        let e = change(0, Some(2), &|q| library(q, Some([7; 32])));
        assert!(e.starts_with("own-library: 0707") && e.len() > 64);
        assert!(change(0, Some(2), &|q| library(q, None)).starts_with("own-library"));
        // A file that is not what its name says.
        let d = std::env::temp_dir().join(format!("smelt-own-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let h = p.recs[0].fragment.as_ref().unwrap().library_hash.unwrap();
        std::fs::write(d.join(hex(&h)), b"other").unwrap();
        let mut other = read(Some("1"), d.to_str()).unwrap().unwrap();
        assert!(with(&mut other, 0, Some(2), &p.recs[0]).contains("the file's bytes are"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The command side of a sampling program against learn's captures of the vendor's: the entry's word 2, the DMA code and the DMAs' data words.
    #[test]
    fn data_is_given_as_the_captures_give_it() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let load = |n: &str| -> Option<Vec<(u64, Vec<u32>)>> {
            let d = std::fs::read(format!("{sp}/{n}.va.ta3d")).ok()?;
            let (mut o, mut v) = (0, Vec::new());
            let q = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
            while o + 24 <= d.len() {
                let n = q(o + 8) as usize;
                v.push((q(o), d[o + 24..o + 24 + n].as_chunks::<4>().0.iter().map(|x| u32::from_le_bytes(*x)).collect()));
                o += 24 + n;
            }
            Some(v)
        };
        let i = |dest, offset, comps, perspective, last| varying::Issue { dest, offset, comps, shade: varying::Shade::Gouraud, perspective, last };
        let uv = vec![i(0, 2, 2, false, true)];
        let persp = vec![i(0, 0, 1, false, false), i(1, 2, 2, true, true)];
        let both = vec![i(0, 2, 4, false, false), i(4, 10, 2, false, true)];
        let mut seen = 0;
        // Constants alone: one DMA. (Its data words are those of `smelt_cmd::draws::frag_block`, against k24 to k31 in the compiler's tests.)
        if let Some(b) = load("learn3/out/f_mrt_v") {
            let rd = |a: u64, k: usize| b.iter().find(|(v, w)| *v <= a && a + 4 * k as u64 <= v + 4 * w.len() as u64).map(|(v, w)| w[((a - v) / 4) as usize..][..k].to_vec()).unwrap();
            let (e, one) = (rd(IND + 0xd10, 4), Data { at: 0, block: vec![BlockWord::Bits(0); 4], reg: 0, pair: None });
            assert_eq!(e[2], sizes(&[i(0, 2, 4, false, true)], Some(&one)));
            assert_eq!(rd(PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80, 4), one.code());
            assert_eq!(one.dmas(), [Dma { src: Src::Push(0), reg: 0, words: 4 }]);
        }
        for (n, issues, dmas) in [("f_t2_p0ra_same", &uv, 2), ("f_t3_bl_id", &uv, 2), ("f_t3_xs_bl_id", &persp, 2), ("f_t3_cl_id", &uv, 3), ("f_t3_bl0aaf", &uv, 3), ("f_t3_pc_ra_bl", &both, 3),
            ("x_rrr", &persp, 2)] {
            let Some(b) = load(&if n.starts_with("f_") { format!("learn7/out/{n}") } else { format!("intrdec/captex2/{n}") }) else { println!("SKIP {n}"); continue };
            let rd = |a: u64, k: usize| b.iter().find(|(v, w)| *v <= a && a + 4 * k as u64 <= v + 4 * w.len() as u64).map(|(v, w)| w[((a - v) / 4) as usize..][..k].to_vec()).unwrap();
            let e = rd(IND + 0xd10, 4);
            let some = Data { at: 0, block: vec![], reg: 11, pair: Some((0, Some(0))) };
            assert_eq!(e[2] - ((dmas - 2) << 27), sizes(issues, Some(&some)), "{n}: {:08x}", e[2]);
            if dmas == 2 {
                assert_eq!(rd(PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80, 4), TWO_DMAS, "{n}");
                // Its DMAs: the bias (and, in x_rrr, h, as ours for s.rgba) to its register, then the set to register 0, up to that register.
                let (reg, n_block, controls) = if n == "x_rrr" { (7, 2, [0x1000_e002, 0x9000_0007]) } else { (11, 1, [0x1001_6001, 0x9000_000b]) };
                let d = Data { at: 0, block: vec![BlockWord::Bits(0); n_block], reg, pair: Some((0, Some(0))) }.dmas();
                // Slots: the first address and its control, the second control, the second address.
                let at = (0..0x100).map(|i| 0xda_0002_0000 + 8 * i).find(|&a| rd(a, 4)[2..] == controls).expect(n);
                let w = rd(at, 6);
                let src = |i: usize| w[i] as u64 | (w[i + 1] as u64) << 32;
                let ours: Vec<_> = d.iter().zip([src(0), src(4)]).map(|(d, src)| smelt_cmd::draws::FragDma { src, dst: d.reg, words: d.words }).collect();
                let mut f = smelt_cmd::draws::frag_block(&ours, None);
                f.truncate(6);
                assert_eq!(f, w, "{n}");
                // The set starts with the pair, each word an entry's address in the heap; two zeros follow.
                let set = rd(src(4), 4);
                assert_eq!(set[2..], [0, 0], "{n}");
                println!("OWN {n}: the pair {:08x} {:08x} names {:#x} and {:#x}", set[0], set[1], HEAP + ((set[0] as u64) << 4), HEAP + ((set[1] as u64) << 4));
            }
            seen += 1;
        }
        assert!(seen == 0 || seen == 7);
        // iOS's own programs are given the bases of the arrays in the same form: entry 0 of the images' and of the samplers'.
        if let Some(p) = recorded() {
            let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
            let bases = [IMAGES, SAMPLER_ARRAYS[0]].map(|a| ((a - HEAP) >> 4) as u32);
            let given = |q: &&multi::Pipeline| q.frag_dma.iter().any(|d| matches!(d.src, Src::Va(a) if rd(&p.s, a, d.words as usize).is_some_and(|w| bases.iter().all(|b| w.contains(b)))));
            let n = r.pipes.iter().filter(given).count();
            println!("OWN {n} of {} pipelines are given {bases:08x?}", r.pipes.len());
            assert!(n > 0);
        }
    }

    /// Each shape we take, in the passes of iOS's it was dumped in: the job with our programs passes the check, differs from the vendor's in our draws'
    /// fragment sides and the free part of their push blocks alone, and no changed word of ours passes.
    #[test]
    fn sampling_programs_in_recorded_passes() {
        // Pass, level, draws with a program of ours at that level.
        let passes = [("ui1/smelt-ui/bad-1", "2", 1), ("ui3/smelt-ui/equal-2", "2", 0), ("ui3/smelt-ui/equal-2", "3", 0), ("ui5/smelt-ui/equal-3", "3", 1), ("ui5/smelt-ui/equal-3", "4", 2),
            ("ui7/smelt-ui/equal-3", "4", 0), ("ui7/smelt-ui/equal-3", "5", 0), ("own1/smelt-ui/last", "4", 5), ("step3/smelt-ui/into-1", "2", 4), ("step3/smelt-ui/into-2", "4", 10), ("step4b/smelt-ui/last", "4", 11), ("ui9/smelt-ui/last", "4", 19), ("ui9/smelt-ui/equal-1", "2", 1), ("mips2/smelt-ui/last", "4 premultiplied", 0), ("mips2/smelt-ui/last", "5 premultiplied", 0)];
        let mut wrong = vec![];
        for (name, level, want) in passes {
            let (Some(mut p), Some(own)) = (dumped(name), library(&level[..1])) else { println!("SKIP: no {name} or no library folder"); continue };
            // No recorded pass has iOS's shader that premultiplies by a flag of the draw: here its function constant is turned on in one that has not.
            if level.ends_with("premultiplied") {
                for f in p.recs.iter_mut().filter_map(|r| r.fragment.as_mut()).filter(|f| f.name == "fixed_frag_lph_cph") {
                    for c in Arc::make_mut(f).constants.iter_mut().filter(|c| c.0 == 42) { c.2 = vec![1] }
                }
            }
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let reload = Reload(BTreeMap::from([((80, 0), vec![2; 19]), ((80, 2), vec![2; 18])]));
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let job = |pipes: &Pipes, ui: &Ui| {
                let job = build(&p.base, pipes, ui, Some(&reload)).unwrap_or_else(|e| panic!("{name}: {e}"));
                let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
                (job, desc, s)
            };
            let (vp, vu) = again(&p, None, &order);
            let (_, _, theirs) = job(&vp, &vu);
            let (op, ou) = again(&p, Some(own), &order);
            let (ojob, desc, ours) = job(&op, &ou);
            // Those that are off by at most one are level 5's alone, on top of the others.
            let near = ou.draws.iter().filter(|d| ou.pipes[d.pipe].own.as_ref().is_some_and(|o| o.near)).count();
            // The log's line by pipelines: every draw in it once, those of our programs as ours, no id twice.
            let line = by_pipeline(&ou);
            let told: Vec<(&str, &str, usize)> = line.split(", ").map(|x| { let (w, n) = x.rsplit_once(" x").unwrap(); let (id, whose) = w.split_once(' ').unwrap(); (id, whose, n.parse().unwrap()) }).collect();
            assert_eq!(told.iter().map(|t| t.2).sum::<usize>(), ou.draws.len(), "{line}");
            assert_eq!(told.iter().filter(|t| t.1 == "ours").map(|t| t.2).sum::<usize>(), draws(&ou), "{line}");
            assert!(told.iter().all(|t| t.0.len() == ID && (t.1 == "ours" || t.1.starts_with("vendor's:own-"))) && told.iter().map(|t| t.0).collect::<BTreeSet<_>>().len() == told.len(), "{line}");
            println!("OWN {name}: {line}");
            println!("OWN {name} at {level}: {} draws ours, {} with a factor other than 0 and 1, {near} in f32", draws(&ou), factors(&ou));
            // Colour x sample and iOS's factor only where the vendor's live program was read (uiown-seen.txt); others are level 5's alone, or refused.
            // ui3's is refused since then: it reads a constant of the draw, and its function was never drawn by us.
            if (draws(&ou) - near, near > 0) != (want, level.starts_with('5')) { wrong.push(format!("{name} at {level}: {} equal and {near} near ones, {want} equal ones expected", draws(&ou) - near)) }
            let hidden = crate::pvrexec::reserved(&desc);
            let run = |s: &Snapshot| pass_check(&p.base, s, &ojob, &ou, &op, &desc, &hidden).map(|_| ());
            run(&ours).unwrap_or_else(|e| panic!("{name}: {e}"));
            // Draw by draw, as the two streams read back: the same but for our push words, the pipeline's state but for the entry.
            let read = |s: &Snapshot| multi::read(&|a, n| rd(s, a, n), STREAM).unwrap().pass;
            let (a, b) = (read(&theirs), read(&ours));
            assert_eq!(a.draws.len(), b.draws.len());
            for (k, (x, y)) in a.draws.iter().zip(&b.draws).enumerate() {
                let q = &ou.pipes[ou.draws[k].pipe];
                let (mut u, mut v) = (x.clone(), y.clone());
                (u.pipe, v.pipe) = (0, 0);
                let (from, to) = q.own.as_ref().and_then(|o| o.data.as_ref()).map_or((64, 64), |d| (d.0.at, d.0.end()));
                assert!(4 * from >= q.push.len as usize);
                v.push.as_mut().unwrap()[from..to].fill(0);
                assert_eq!(u, v, "{name}: draw {k}");
                let state = |q: &multi::Pipeline| { let mut t = q.state.clone(); t.ed &= !0xfff; t };
                assert_eq!(state(&a.pipes[x.pipe]), state(&b.pipes[y.pipe]), "{name}: draw {k}");
            }
            // What the draws would show: the constants, the texture's levels, and the corners' coordinates and colours.
            let mut said = std::collections::BTreeSet::new();
            for (k, d) in b.draws.iter().enumerate() {
                let Some((data, _)) = ou.pipes[ou.draws[k].pipe].own.as_ref().and_then(|o| o.data.as_ref()) else { continue };
                let Some(pair) = data.pair else { println!("SHOWS {name} draw {k}: no texture, {:?}", data.block); continue };
                let q = d.push.as_ref().unwrap();
                let of = |a: u64, n: usize| rd(&p.s, a, n).unwrap();
                // displayPresent makes its corners itself: no buffer to show
                let (Some(v), Some(i)) = (a.draws[k].buffers.first(), a.draws[k].index) else { println!("SHOWS {name} draw {k}: a sampler of the shader's own, {:?}", data.block); continue };
                let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
                let (v, i) = (r.draws[k].buffers.first().unwrap_or(v), r.draws[k].index.unwrap_or(i));
                let corners: std::collections::BTreeSet<Vec<u32>> = (0..d.count as u64).map(|j| of(i.va + 2 * j & !3, 1)[0] >> (8 * (i.va + 2 * j & 2)) & 0xffff).map(|x| of(v.va + 48 * x as u64 + 16, 6)).collect();
                let t = &ou.textures[ou.draws[k].textures[&(Stage::Fragment, pair.0)]];
                let word = rd(&p.s, IMAGES + 0x20 * r.draws[k].push.as_ref().unwrap()[ou.pipes[ou.draws[k].pipe].push.fields.iter().find(|f| matches!(f.kind, Kind::Texture { .. })).unwrap().offset as usize / 4] as u64, 8).unwrap();
                let f = |x: u32| f32::from_bits(x);
                let half = |x: u32| f(smelt_cmd::draws::half_to_f32(x as u16));
                let uv = |n: usize| corners.iter().map(|c| f(c[n])).fold((f32::MAX, f32::MIN), |a, b| (a.0.min(b), a.1.max(b)));
                let colours: std::collections::BTreeSet<String> = corners.iter().map(|c| format!("{:?}", [half(c[4]), half(c[4] >> 16), half(c[5]), half(c[5] >> 16)])).collect();
                let line = format!("constants {:?}, {}x{} texture, levels - 1 = {}, u {:?} v {:?}, vertex colours {:?}, sampler {:?}", q[data.at..data.at + data.block.len()].iter().map(|&x| f(x)).collect::<Vec<_>>(), t.width, t.height, word[4] >> 10 & 15,
                    uv(0), uv(1), colours.iter().take(3).collect::<Vec<_>>(), pair.1.map(|s| ou.samplers[ou.draws[k].samplers[&(Stage::Fragment, s)]].word));
                if said.insert(line.clone()) && said.len() <= 6 { println!("SHOWS {name} draw {k}: {line}") }
            }
            // Every word of ours: the blocks, and all of the push block behind the described bytes, of the first and the last draw.
            let mut places: BTreeMap<u64, u32> = BTreeMap::new();
            for o in ou.pipes.iter().filter_map(|p| p.own.as_ref()) {
                for (a, w) in [&o.entry, &o.start, &o.iterators, &o.program].into_iter().chain(o.data.as_ref().map(|d| &d.1)) { places.extend((0..w.len()).map(|i| (a + 4 * i as u64, w[i]))) }
            }
            let mine: Vec<usize> = (0..ou.draws.len()).filter(|&k| ou.pipes[ou.draws[k].pipe].own.as_ref().is_some_and(|o| o.data.is_some())).collect();
            for &k in mine.first().into_iter().chain(mine.last()) {
                let block = ojob.built.blocks.iter().find(|b| b.part == multi::Part::Push && b.draw == k).expect("a push block");
                places.extend(block.words.iter().enumerate().skip((ou.pipes[ou.draws[k].pipe].push.len as usize).div_ceil(4)).filter_map(|(i, w)| w.map(|w| (block.va + 4 * i as u64, w.0))));
            }
            let mut t = ours.clone();
            let bits: Vec<u32> = if ou.draws.len() > 20 { vec![0, 13, 26] } else { (0..32).collect() };
            for (&va, &w) in &places {
                let (k, i) = t.find(va, 1).unwrap();
                assert_eq!(t.bufs[k].words[i], w);
                for b in &bits {
                    t.bufs[k].words[i] ^= 1 << b;
                    assert!(run(&t).is_err(), "{name}: {va:#x} bit {b}");
                    t.bufs[k].words[i] ^= 1 << b;
                }
            }
            println!("OWN {name} at {level}: {} of {} draws, {} words of ours, {} changed bits refused", draws(&ou), ou.draws.len(), places.len(), places.len() * bits.len());

            // What the draw must not be: each refused when the job is built.
            let Some(&k) = mine.first() else { continue };
            let refused = |what: &str, change: &dyn Fn(&mut Ui)| {
                let mut u = ou.clone();
                change(&mut u);
                let e = build(&p.base, &op, &u, Some(&reload)).err().unwrap_or_else(|| panic!("{name}: {what}"));
                println!("OWN {what}: {e}");
            };
            let data = &ou.pipes[ou.draws[k].pipe].own.as_ref().unwrap().data.as_ref().unwrap().0;
            let Some(pair) = data.pair else { continue };
            let tex = ou.draws[k].textures[&(Stage::Fragment, pair.0)];
            refused("a texture word of another format", &|u| u.textures[tex].word = 554 << 16);
            let Some(smp) = pair.1.map(|s| ou.draws[k].samplers[&(Stage::Fragment, s)]) else { continue };
            refused("a sampler in pixels", &|u| u.samplers[smp].word |= 1);
            refused("a sampler that repeats", &|u| u.samplers[smp].word |= 2 << 5);
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// How much of ui9's last pass, the home screen, our programs would draw: draws, and the pixels they touch and are the last to touch.
    #[test]
    fn the_home_screens_share() {
        let (Some(p), Some(own)) = (dumped("ui9/smelt-ui/last"), library("4")) else { return println!("SKIP: no ui9 dump or no library folder") };
        let order: Vec<usize> = (0..p.recs.len()).collect();
        let (_, ui) = again(&p, Some(own), &order);
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let half = |a: u64| rd(&p.s, a & !3, 1).unwrap()[0] >> (8 * (a & 2)) & 0xffff;
        let floats = |a: u64, n: usize| -> Vec<f32> { rd(&p.s, a, n).unwrap().iter().map(|&x| f32::from_bits(x)).collect() };
        let (w, h) = (780usize, 1740usize);
        let mut last = vec![usize::MAX; w * h];
        let mut any = vec![false; w * h];
        let mut per = BTreeMap::<usize, (usize, usize)>::new();
        for (k, d) in r.draws.iter().enumerate() {
            let q = d.push.as_ref().unwrap();
            let m = floats((q[0] as u64 | (q[1] as u64) << 32) + (1 << 31), 16);
            let one = |j: u64| -> i64 {
                let v = match d.index {
                    None => return d.first as i64 + j as i64,
                    Some(i) if i.bits == 16 => half(i.va + 2 * (d.first as u64 + j)),
                    Some(i) => rd(&p.s, i.va + 4 * (d.first as u64 + j), 1).unwrap()[0],
                };
                v as i64 + d.base_vertex as i64
            };
            let mut index: Vec<i64> = (0..d.count as u64).map(one).collect();
            if d.topology == Topology::Strip { index = index.windows(3).flatten().copied().collect() }
            let mut hit = vec![false; w * h];
            for t in index.chunks_exact(3) {
                let v: Vec<(f32, f32)> = t.iter().map(|&x| {
                    let q = floats(d.buffers[0].va + d.buffers[0].stride as u64 * x as u64, 4);
                    let c: Vec<f32> = (0..4).map(|r| (0..4).map(|k| m[4 * k + r] * q[k]).sum()).collect();
                    ((c[0] / c[3] + 1.0) / 2.0 * w as f32, (1.0 - c[1] / c[3]) / 2.0 * h as f32)
                }).collect();
                let edge = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
                let area = edge(v[0], v[1], v[2]);
                if area == 0.0 { continue }
                let span = |c: [f32; 3], s: u32, n: u32| (c.iter().fold(f32::MAX, |a, b| a.min(*b)).max(s as f32) as usize, c.iter().fold(0f32, |a, b| a.max(*b)).min((s + n) as f32).ceil() as usize);
                let (xs, ys) = (span([v[0].0, v[1].0, v[2].0], d.scissor.x, d.scissor.w), span([v[0].1, v[1].1, v[2].1], d.scissor.y, d.scissor.h));
                for y in ys.0..ys.1.min(h) {
                    for x in xs.0..xs.1.min(w) {
                        let q = (x as f32 + 0.5, y as f32 + 0.5);
                        if [edge(v[0], v[1], q), edge(v[1], v[2], q), edge(v[2], v[0], q)].iter().all(|x| x * area.signum() >= 0.0) { hit[y * w + x] = true }
                    }
                }
            }
            let ours = ui.pipes[ui.draws[k].pipe].own.is_some();
            let t = per.entry(ui.draws[k].pipe).or_default();
            (t.0, t.1) = (t.0 + 1, t.1 + hit.iter().filter(|x| **x).count());
            for (i, _) in hit.iter().enumerate().filter(|x| *x.1) { last[i] = k; any[i] |= ours }
        }
        for (i, (n, px)) in &per { println!("OWN home pipeline {i}: {n} draws, {px} pixels{}", if ui.pipes[*i].own.is_some() { ", OURS" } else { "" }) }
        let drawn: Vec<usize> = last.iter().copied().filter(|&k| k != usize::MAX).collect();
        println!("OWN home: {} pixels drawn, {} touched by ours, {} last touched by ours", drawn.len(), any.iter().filter(|x| **x).count(), drawn.iter().filter(|&&k| ui.pipes[ui.draws[k].pipe].own.is_some()).count());
        assert_eq!((draws(&ui), ui.draws.len()), (19, 81));
    }
}
