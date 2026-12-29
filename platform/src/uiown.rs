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
use smelt_shaderc::isel::{Blend, BlockWord, ColourState, CLAMP_BLOCK_REG, FIN_BLOCK_REG, PREMUL_BLOCK_REG, ROUNDED_PRODUCT_BLOCK_REG};
use smelt_shaderc::lower::Condition;
use smelt_shaderc::{blurfrag, captured, dither, edrfrag, inplacefrag, lower, lumafrag, matrixfrag, passes, pathfrag, rimfrag, varying};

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
/// Texture formats our programs may sample: BGRA8Unorm, A8Unorm, RGBA8Unorm and RGBA16Float. metal2vulkan's program asks the word for the formats whose texels it
/// makes itself (BGR10_XR, BGRA10_XR, two planes, 4:2:2: `lower::texture::{extended_unorm, planes, chroma}`) and keeps the sampler's value for every other, so these
/// are one to it, and ours has no such test. iOS's lists in Settings sample 70 alone (86b6e6: own9 lost 663 passes to its refusal), 8ff2dc 115.
const FORMATS: [u32; 4] = [80, 1, 70, 115];
/// Sampler words our programs may sample with: normalized coordinates, clamped to the edge, isotropic, no comparison or reduction, all levels; nearest (0) or
/// linear (6). metal2vulkan's program reads the word for samplers in pixels alone; the rest of the state is the entry's.
const SAMPLER_WORDS: [u32; 2] = [0, 6];
/// A compile that would fit no worker's stack must not take the process with it.
const STACK: usize = 64 << 20;

/// The path shapes whose programs are our own, not the vendor's words: the level of `SMELT_UI_OWN_PATHS` that takes each, its pipeline's id in the log, the vendor's program and ours (sha256).
/// Nothing else is ever taken there, so neither a change of the compiler nor another driver slips through. **For shadow runs without turns alone** ([`paths`]): their proof is a picture.
const PATHS: [(u32, &str, &str, &str); 3] = [
    // path_cubic_frag_lph
    (1, "02d2606d", "5c754337d7b0836e8222c9a951ced159f53a307f08e6f76dbe3d7766dbb50de7", "165c5afb2a89c559528a9726b35e8df146da209a914485c60508e4490b9a4917"),
    // path_blit_frag_lph over colour 0, and over colour 1
    (2, "b39b0aaa", "010b74b1ac25298d506996b2f033ca8149225b07ecafd742d1b3b47f32233793", "5e4a070b2d72ad97d9bcffe127f553f80706d16aecec91dde7442e484d4e2c0e"),
    (2, "17c776ee", "76253fccc894b7c46d17da4d192b371e5b055a80b2c7def07ccd8818511d0d82", "4fb6a01d071b8277c171ed1084b8766af1fc0d6f1d5bc5a76579dc260d457a7b"),
];

/// The same for iOS's colour matrix (89802d, 9 % of the fragment binds): by a switch of its own, `SMELT_UI_OWN_MATRIX=1`, so that a difference names its program.
const MATRIX: (&str, &str, &str) = ("cdf10832", "54d50fc2a51ee314bb42195645e57abf5d840bffddc90d7e81234751931eea6b", "d4550f2ee99ebb62644249fc5b22a093076642e72d0ae28e62dd6299deddb90b");
/// All three of its ways to limit colours drew the vendor's picture of the captured form, 1,357,200 pixels each (matpic2, 2026-12-24), and that form computes what iOS's program does
/// (`pvr/sh/symmatrix.py`). **Before it may go beyond shadow runs:** a draw whose limit (the half at byte 136 of buffer 1) is not 0 must be refused there by name until iOS itself has shown such
/// draws EQUAL; its recorded passes have limit 0 alone. Today no such step exists: with turns the switch is off ([`matrix`]).
/// First register and words of its block (`matrixfrag`). One transfer of 25 words: learn9 `e9_matrix`.
const MATRIX_BLOCK: (u32, usize) = (2, 25);

/// The two that work in place (`inplacefrag`, 4 % of the fragment binds): iOS copies the picture into colour 1, and a shape reads it there. By one switch of their own, `SMELT_UI_OWN_INPLACE=1`,
/// for the copy shows in a picture only by the shape. Each is iOS's function only while bits of byte 153 of buffer 1 are clear: that comes with it as conditions ([`Placed::conditions`]).
const INPLACE: [(&str, &str, &str); 2] = [
    ("946180d1", "54ad290191cd508425d1d415b536009304319f345454232db96890fd679f0cb5", "ebceb9e19137c2f335c8593da4965bf4c00a99b5c0141e11e3a3b0a140e4f440"),
    ("5c9fbe73", "1813f480ef874fe3eddd3a5fdc31a7e6d9e42208e7e7a4032a3c12c60e1c0144", "3006c86aed4e612e51076dc249a518f3f4d86ca9e9d31c665e6768df31e4a643"),
];

/// The same for iOS's blur step (`blurfrag`: 13 texels at a level it states), by a switch of its own, `SMELT_UI_OWN_BLUR=1`. **No compiler made this program.** One picture has shown it: a pass of 112x56 out of a BGRA8 of 224x112, bit for bit beside iOS's (blurpic2); other sizes and more levels not yet, so it has no way into a turn. It never decodes
/// an XR texel, which iOS's program does by a word of each draw: [`FORMATS`] has no such format, and that is asked of every draw ([`Data::misfit`]).
const BLUR: (&str, &str, &str) = ("66842937", "3541f89d2cfeac554530efc26bab191d2454f302e669b8837fc5eb1f4325c234", "6327bb34b7c6f7fd0aa67e2eaa2e3ee295aa8651f54ed60dae7e258e58d91b56");
/// iOS's four rims of light, along a box and along its rounded corner (`rimfrag`, 1.46 and 1.47 % of the fragment binds): by a switch of their own, `SMELT_UI_OWN_RIMS=1`. Right only under conditions of each draw, which
/// come with them ([`Placed::conditions`]). **They leave out the discard that iOS's have**, and still drew iOS's picture bit for bit: a recorded pass of iOS's and 16 draws over noise (rimpic3, 2026-12-25), in the state [`PLAIN`].
const RIMS: [(&str, &str, &str); 2] = [
    ("a36a4177", "953003421f184d4a4dfdce7bd5995be64aa9af136374d57b62079f1026a90c42", "806e7426a8e26f564d2a58421550761ba09097d737870d781d58ff29ca080c96"),
    ("7ce1a09a", "d7ebecb31becf8f2fde5dd275fd1f29534fb6992720e17b8421309ec68beeb28", "d5ce73e65ea60cafb6b7ebb14a1c31f147d5a7a81857cd47af3d082451b90174"),
];
/// The group by which a program says which of its pixels stay, and the bit of the state's item 1 that goes with it: of the 822 pipelines in the phone's cache 115 have the bit, and just those programs the group, once each.
/// (Two captures of ours with a discard have the group and not the bit, so what the bit alone does is **not decoded**; our rims without group and bit draw as iOS's do.) So a program of ours without the group gets
/// the state the vendor gives programs without it: [`PLAIN`].
const FEEDBACK: (u32, u32) = (0x8000_41dc, 1 << 26);
/// Item 1 of the state of every such program that works in place: 693 pipelines of the cache, and the captures of our two rims themselves (caprims3 `b_s`, `c_s`). Item 1 of iOS's rims is [`HELD`], the rest of the state is the same.
const PLAIN: u32 = 0x022e_0f00;
const HELD: u32 = 0x042e_0f00;

/// Item 1 of the state for `ours` in a pipeline whose vendor's program has `ispa`.
fn state_for(ours: &[u32], ispa: u32) -> Result<u32, String> {
    match (ours.contains(&FEEDBACK.0), ispa & FEEDBACK.1 != 0) {
        (false, false) => Ok(ispa),
        (false, true) if ispa == HELD => Ok(PLAIN),
        (group, _) => Err(format!("own-feedback: state {ispa:08x} for a program {} the group that says which pixels stay", if group { "with" } else { "without" })),
    }
}

/// The lengths of the blocks of iOS's rims (`rimfrag`): the box's and the corner's, their own numbers at the end.
const RIM_BLOCKS: [usize; 2] = [38, 52];

/// iOS's luma_boost (`lumafrag`, 1.38 % of the fragment binds), which looks the picture's luma up in a curve and writes every pixel again: by a switch of its own, `SMELT_UI_OWN_LUMA=1`. It drew iOS's picture bit for bit in 16 draws (lumapic, 2026-12-25).
const LUMA: (&str, &str, &str) = ("ee0ec3ac", "5e9727b03e68a4e8ec1b03bfe5004a4915606a028fc105e78a38f35b3099681c", "0421109296dcfc60a74e5b567c9ce8774bc9d5b06695687cc0fcdfeff990a4bc");
/// Its curve is R8Unorm (Metal's 10) in every recorded pass. For this program alone: no other program of ours was seen with that format, and this one is wrong for an XR curve, which iOS's reads otherwise.
const CURVE_FORMAT: u32 = 10;

/// iOS's edr_scale (`edrfrag`, 1.38 % of the fragment binds), which looks every colour up in two tables in memory and writes every pixel again: by a switch of its own, `SMELT_UI_OWN_EDR=1`. Our compiler does not lower
/// the function, so it is known by its pipeline, as the rims are. It drew iOS's picture bit for bit in 16 draws with three pairs of tables (edrpic, 2026-12-25).
const EDR: (&str, &str, &str) = ("e24709f7", "8e048bce1cb95508115a2739f6fb7cd1ca321f498ead5eda44cced1c238d234e", "7f3e23b2c2f3bfc6f97b2137db0803682f93fe6eaa3174229d69b2607d347ea1");

/// A texel at a coordinate that is kept inside of a rectangle, handed on as it is, in a pass of two colours (`fixed_frag` 571d28, 1.02 % of the fragment binds): by a switch of its own, `SMELT_UI_OWN_CLAMP=1`. The words are the
/// ones our compiler makes, and all sixteen are the vendor's own for the same function in a pass of two colours (learn7 `f_t2_cl_id`). In iOS's live program one thing is not to be seen: out of which bytes it has the rectangle and
/// the bias. So a picture must show that, and until one has it is not on the list of [`SEEN`].
const CLAMP: (&str, &str, &str) = ("1bbbfbe2", "fbe554393cd072975f9c032fa66799ee8d4e2373a6ec3de36d8e16b824446f31", "145dead06207956c0945a45d4d1cdf0fb2f90af359d6fe67b4c36a4b4225e153");

/// What colour 0 holds before a pass whose first draw must cover all of it (BGRA8, no colour of iOS's boot).
pub const MARK: u32 = 0xff35_c2e7;

/// The libraries, and what came of each pipeline's function.
pub struct Own {
    /// `SMELT_UI_OWN`.
    level: u32,
    /// `SMELT_UI_OWN_PATHS`, see [`PATHS`].
    paths: u32,
    /// `SMELT_UI_OWN_MATRIX`, see [`MATRIX`].
    matrix: bool,
    /// `SMELT_UI_OWN_INPLACE`, see [`INPLACE`].
    inplace: bool,
    /// `SMELT_UI_OWN_BLUR`, see [`BLUR`].
    blur: bool,
    /// `SMELT_UI_OWN_RIMS`, see [`RIMS`].
    rims: bool,
    /// `SMELT_UI_OWN_LUMA`, see [`LUMA`].
    luma: bool,
    /// `SMELT_UI_OWN_EDR`, see [`EDR`].
    edr: bool,
    /// `SMELT_UI_OWN_CLAMP`, see [`CLAMP`].
    clamp: bool,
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
    /// The vendor's fragment side as it was, for passes with a draw that ours does not fit ([`settle`]).
    theirs: Theirs,
    /// Where the vendor's blocks are: nothing of the pipeline's fragment side may name them.
    pub vendors: Vec<u64>,
    /// The colour is written over what was there: no blending, all channels.
    pub opaque: bool,
    /// It leaves out roundings to half that iOS's shader has: off by up to one step. Level 5 alone.
    pub near: bool,
    /// The tile word it writes, if that is another colour's than colour 0 (the path shapes').
    pub other: Option<u32>,
    /// What each draw's buffers must hold for the program to be iOS's function (`lower::lower_when`): asked of every draw ([`unmet`]) and once more of the finished job ([`check`]).
    pub conditions: Vec<Condition>,
    /// It leaves out a discard of iOS's: each draw's scales must bring every value of the picture back (`rimfrag::returns`). Asked where the conditions are.
    pub returns: bool,
    /// The vertex shader's position: Metal buffer index, byte offset, stride (four floats), where the pipeline says so.
    position: Option<(u32, u64, u64)>,
}

/// What of a compiled pipeline is its fragment program's: the 0xed entry, its DMAs and program, and all literal blocks as those DMAs number them. The blocks stay where they were placed.
#[derive(Clone, Debug, PartialEq)]
struct Theirs {
    ed: u32,
    ispa: u32,
    dmas: Vec<Dma>,
    usc: Option<[u32; 2]>,
    lits: Vec<Vec<u32>>,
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
    /// The same of a second texture (the dither's noise), in the two registers behind the pair's.
    noise: Option<(u32, Option<u32>)>,
    /// It samples nothing but takes derivatives itself: the entry says so as it does for a sample's level.
    derives: bool,
    /// Its texels are at a level it states: the entry says that nothing takes derivatives.
    stated: bool,
    /// The program's own numbers, the same for every draw, in the registers behind the block's: a literal of the pipeline with a DMA of its own, where the push block has no room for them. Never with a texture.
    numbers: Vec<u32>,
    /// The one format its texture must have; None: any of [`FORMATS`].
    format: Option<u32>,
}

impl Data {
    /// Why this texture is not for our program.
    fn unfit(&self, tex: &crate::uipass::Texture) -> Option<String> {
        let known = self.format.map_or_else(|| FORMATS.contains(&tex.format), |f| f == tex.format);
        (!known || tex.word >> 16 != tex.format).then(|| format!("own-texture: format {} (word {:#x})", tex.format, tex.word))
    }

    /// The PDS code that starts them.
    fn code(&self) -> [u32; 4] {
        if self.pair.is_some() || !self.numbers.is_empty() { TWO_DMAS } else { ONE_DMA }
    }

    /// The two DMAs, in the captured order: the block, then the pair; or the block's, and behind it the numbers' if there are any: literal `lit` of the pipeline.
    fn dmas(&self, lit: usize) -> Vec<Dma> {
        let n = self.block.len();
        if self.pair.is_none() {
            let numbers = Dma { src: Src::Lit(lit), reg: self.reg + n as u32, words: self.numbers.len() as u32 };
            return [Dma { src: Src::Push(4 * self.at as u32), reg: self.reg, words: n as u32 }].into_iter().chain((!self.numbers.is_empty()).then_some(numbers)).collect();
        }
        vec![Dma { src: Src::Push(4 * self.at as u32), reg: self.reg, words: n as u32 }, Dma { src: Src::Push(4 * (self.at + n) as u32), reg: 0, words: self.reg }]
    }

    fn end(&self) -> usize {
        self.at + self.block.len() + self.reg as usize
    }

    /// Whether these DMAs of a pipeline with these literals are ours. A literal goes by what it holds: its number is the pipeline's affair.
    fn given_by(&self, dmas: &[Dma], lits: &[Vec<u32>]) -> bool {
        let want = self.dmas(0);
        dmas.len() == want.len() && dmas.iter().zip(&want).all(|(d, w)| (d.reg, d.words) == (w.reg, w.words) && match (d.src, w.src) { (Src::Lit(i), Src::Lit(_)) => lits.get(i) == Some(&self.numbers), (d, w) => d == w })
    }

    /// Why draw `d`'s textures or samplers are not for our program, or a buffer that it loads from by itself is too short.
    fn misfit(&self, d: &Draw, ui: &Ui) -> Option<String> {
        if let Some(why) = self.block.iter().find_map(|&b| short(b, d, ui)) { return Some(why) }
        for (texture, sampler) in self.pairs() {
            let Some(tex) = d.textures.get(&(Stage::Fragment, texture)).and_then(|t| ui.textures.get(*t)) else { return Some("own-texture: none bound".into()) };
            if let Some(why) = self.unfit(tex) { return Some(why) }
            let word = sampler.map(|slot| d.samplers.get(&(Stage::Fragment, slot)).and_then(|s| ui.samplers.get(*s)).map(|s| s.word));
            if word.is_some_and(|w| w.is_none_or(|w| !SAMPLER_WORDS.contains(&w))) { return Some(format!("own-sampler: word {:x?}", word.flatten())) }
        }
        None
    }

    fn pairs(&self) -> impl Iterator<Item = (u32, Option<u32>)> {
        self.pair.into_iter().chain(self.noise)
    }

    /// The words for draw `d` with the described push block `push` of pipeline `p`: the constants out of its buffers, then the pair.
    fn words(&self, d: &Draw, ui: &Ui, p: &Push, push: &[u32]) -> Result<Vec<u32>, String> {
        let bound = |b: u32| {
            let b = d.buffers.get(&(Stage::Fragment, b))?;
            // Our copy, taken when the commit had completed: what the vendor's program reads too.
            Some(BoundBuf { bytes: ui.buffers.get(b.buffer)?.get(b.offset as usize..)?, gpu_writable: false })
        };
        // In pieces: that function goes by a job of another layout, whose DMA was seen with 7 words at most. This one's length is a field of the DMA's control word, seen with 17 values
        // from 1 to 22 in captures of ours, those of every block here among them (15, 17, 21).
        let mut w = vec![];
        let is_address = |b: &BlockWord| matches!(b, BlockWord::Address { .. });
        for part in self.block.chunk_by(|a, b| is_address(a) == is_address(b)).flat_map(|x| x.chunks(smelt_cmd::draws::FRAG_JOB_MAX_UBO)) {
            if is_address(&part[0]) {
                for &b in part { w.push(address(b, d, ui, p, push)?) }
                continue;
            }
            w.extend(smelt_cmd::draws::commit_const_block(&crate::pvrtex::const_block(part), &bound).map_err(|e| format!("refused: own-block: {}", e.trim_start_matches("refused: ")))?);
        }
        if self.pair.is_none() { return Ok(w) }
        for (texture, sampler) in self.pairs() {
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
        if let Some(why) = self.unfit(tex) { return Err(format!("refused: {why}")) }
        w.extend([image_entry(t), sampler].map(|a| ((a - HEAP) >> 4) as u32));
        }
        w.resize(self.end() - self.at, 0);
        Ok(w)
    }
}

/// The place in the push block of the fragment side's buffer `slot`: its address, less 2 GiB, which the vendor's program is given there.
fn described(p: &Push, slot: u32) -> Option<usize> {
    p.fields.iter().find(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: s, .. } if s == slot)).map(|f| f.offset as usize / 4)
}

/// Why the buffer behind an address is not enough for what the program may load from there; None: it is, or this is no address.
fn short(b: BlockWord, d: &Draw, ui: &Ui) -> Option<String> {
    let BlockWord::Address { binding, byte, len, .. } = b else { return None };
    let Some(bound) = d.buffers.get(&(Stage::Fragment, binding)) else { return Some("own-address: nothing bound".into()) };
    let there = (ui.buffers.get(bound.buffer).map_or(0, |x| x.len() as u64)).saturating_sub(bound.offset);
    let end = byte as u64 + len as u64;
    (end > there).then(|| format!("own-address: bytes {byte} to {end} of fragment buffer {binding}, which has {there}"))
}

/// The word of an address ([`BlockWord::Address`]), out of the finished push block. Refused where the buffer ends before what the program may load.
fn address(b: BlockWord, d: &Draw, ui: &Ui, p: &Push, push: &[u32]) -> Result<u32, String> {
    let BlockWord::Address { binding, byte, high, .. } = b else { return Err("refused: own-address: no address".into()) };
    if let Some(why) = short(b, d, ui) { return Err(format!("refused: {why}")) }
    let Some([lo, hi]) = described(p, binding).and_then(|i| push.get(i..i + 2)?.first_chunk::<2>()) else { return Err(format!("refused: own-address: fragment buffer {binding} is not in the push block")) };
    let a = (*lo as u64 | (*hi as u64) << 32).wrapping_add(1 << 31).wrapping_add(byte as u64);
    Ok(if high { a >> 32 } else { a & 0xffff_ffff } as u32)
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
    /// See [`Data::noise`].
    noise: Option<(u32, Option<u32>)>,
    /// See [`Placed::near`].
    near: bool,
    /// See [`Placed::other`].
    other: Option<u32>,
    /// See [`Placed::conditions`].
    conditions: Vec<Condition>,
    /// See [`Placed::returns`].
    returns: bool,
    /// See [`Data::format`].
    format: Option<u32>,
    /// Its words are our own and no list of the judge's vouches for them: only as [`PATHS`], [`MATRIX`], [`INPLACE`], [`BLUR`], [`RIMS`] and [`LUMA`] say.
    path: bool,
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
        Ok(Some(mut o)) => {
            say!("on: level {}, libraries from {}", o.level, o.dir.display());
            // Programs whose words are kept outside of git; each is refused by name if its file is missing.
            let have = captured::read(&o.dir);
            say!("captured programs: {} of {} in that folder: {}", have.len(), captured::PROGRAMS.len(), have.join(", "));
            let var = |k: &str| std::env::var(k).ok();
            let turns = [var("SMELT_UI_TURN"), var("SMELT_SHARED_TURN")].iter().flatten().any(|v| !matches!(v.trim(), "" | "0"));
            for (key, what, on) in [("SMELT_UI_OWN_MATRIX", "the colour matrix with a program of our own", &mut o.matrix), ("SMELT_UI_OWN_INPLACE", "the copy and the shape that work in place with programs of our own", &mut o.inplace),
                ("SMELT_UI_OWN_BLUR", "the blur step with a program of our own", &mut o.blur),
                ("SMELT_UI_OWN_RIMS", "iOS's four rims with programs of our own", &mut o.rims),
                ("SMELT_UI_OWN_LUMA", "iOS's luma_boost with a program of our own", &mut o.luma),
                ("SMELT_UI_OWN_EDR", "iOS's edr_scale with a program of our own", &mut o.edr),
                ("SMELT_UI_OWN_CLAMP", "the texel out of a rectangle with a program of our own", &mut o.clamp)] {
                match switch(key, var(key).as_deref(), turns) {
                    Ok(yes) => {
                        *on = yes;
                        if yes { say!("{what}: on, in shadow mode alone") }
                    }
                    Err(e) => say!("{what}: off: {e}"),
                }
            }
            match paths(var("SMELT_UI_OWN_PATHS").as_deref(), turns) {
                Ok(0) => {}
                Ok(n) => {
                    o.paths = n;
                    say!("path shapes with programs of our own: level {n}, in shadow mode alone");
                }
                Err(e) => say!("path shapes with programs of our own: off: {e}"),
            }
            Some(o)
        }
        Err(e) => {
            say!("off: {e}");
            None
        }
    }
}

/// `SMELT_UI_OWN_PATHS`: 1 path_cubic, 2 path_blit too. `turns`: the run has turns, or may have. Then never: a program that no picture has proved must have no way into iOS's image.
fn paths(v: Option<&str>, turns: bool) -> Result<u32, String> {
    match v.map(str::trim) {
        None | Some("" | "0") => Ok(0),
        Some(_) if turns => Err("SMELT_UI_TURN or SMELT_SHARED_TURN is set".into()),
        Some("1") => Ok(1),
        Some("2") => Ok(2),
        Some(x) => Err(format!("SMELT_UI_OWN_PATHS={x} is not known (1 or 2)")),
    }
}

/// A switch of 0 or 1 with the same bar against turns.
fn switch(key: &str, v: Option<&str>, turns: bool) -> Result<bool, String> {
    match v.map(str::trim) {
        None | Some("" | "0") => Ok(false),
        Some(_) if turns => Err("SMELT_UI_TURN or SMELT_SHARED_TURN is set".into()),
        Some("1") => Ok(true),
        Some(x) => Err(format!("{key}={x} is not known (1)")),
    }
}

pub(crate) fn read(own: Option<&str>, air: Option<&str>) -> Result<Option<Own>, String> {
    let level = match own {
        None | Some("" | "0") => return Ok(None),
        Some(x) => x.parse().ok().filter(|l| (1..=5).contains(l)).ok_or_else(|| format!("SMELT_UI_OWN={x} is not known (1 to 5)"))?,
    };
    match air {
        Some(d) if !d.is_empty() => Ok(Some(Own { level, paths: 0, matrix: false, inplace: false, blur: false, rims: false, luma: false, edr: false, clamp: false, dir: d.into(), libraries: BTreeMap::new() })),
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
    /// `writes`: the tile word the vendor's program writes, which is not colour 0's where a pass has several colours.
    fn compile(&mut self, p: &RecPipeline, tile_word: Option<u32>, writes: Option<u32>) -> Result<Program, String> {
        let tile_word = tile_word.and_then(|t| u8::try_from(t).ok()).ok_or("own-tile: the compile does not show where colour 0 lies")?;
        let f = p.fragment.as_ref().ok_or("own-function: none")?;
        let b = self.library(&f.library_hash.ok_or("own-library: made before the hook was on")?)?;
        // The path shapes draw into the colours behind colour 0: into red of colour 2, or nothing into colour 0.
        if p.colors.len() > 1 && p.write_masks.iter().any(|m| matches!((m.0, m.1), (0, 0) | (2, 8))) {
            return path(&b, p, tile_word, writes, self.paths, self.inplace);
        }
        let format = match p.colors.first() {
            Some((0, 80)) => "BGRA8Unorm",
            Some((0, 70)) => "RGBA8Unorm",
            c => return Err(format!("own-colour: colour 0 is {c:?}")),
        };
        let (blend, write_mask) = blending(p, 0)?;
        // iOS's colour matrix has the three colours, colour 0 where they put it.
        let (three, on) = (targets(p).ok().filter(|t| t.len() == 3 && tile_word == 2), (self.matrix, self.inplace, self.luma));
        // iOS's rims, by the pipeline: our compiler refuses their functions, which discard. `put` asks for the vendor's program as well.
        if let Some(of) = RIMS.iter().zip([rimfrag::Outline::Box, rimfrag::Outline::Corner]).find(|(x, _)| side(p).starts_with(x.0)).map(|x| x.1) {
            if !self.rims { return Err("own-rims: a program of our own that no picture has proved: SMELT_UI_OWN_RIMS=1 takes it".into()) }
            // Ours leaves out the discard. That no state of the draw waits for one was seen without depth alone (SOLVER-NOTES), and iOS draws them so.
            if p.depth_pixel_format != 0 || p.stencil_pixel_format != 0 { return Err("own-rims: a pass with depth or stencil".into()) }
            let (pixel, conditions) = rimfrag::select(of, &three.ok_or("own-rims: other colours")?).map_err(|e| format!("own-rims: {e}"))?;
            return Ok(Program { pixel, slots: None, noise: None, near: false, other: None, conditions, returns: true, format: None, path: true });
        }
        // The blur's two: into colour 1 nothing is written.
        let (two, blur) = (targets(p).ok().filter(|t| t.len() == 2 && tile_word == 2), self.blur);
        // iOS's edr_scale, by the pipeline as well: a half's bits taken as a number are not lowered.
        if side(p).starts_with(EDR.0) {
            if !self.edr { return Err("own-edr: a program of our own that no picture has proved: SMELT_UI_OWN_EDR=1 takes it".into()) }
            let pixel = edrfrag::select(&three.ok_or("own-edr: other colours")?).map_err(|e| format!("own-edr: {e}"))?;
            return Ok(Program { pixel, slots: Some((edrfrag::NOISE, None)), noise: None, near: false, other: None, conditions: vec![], returns: false, format: Some(edrfrag::NOISE_FORMAT), path: true });
        }
        // Without its switch it goes the way of any program that was not read (own-unseen).
        let clamp = self.clamp && side(p).starts_with(CLAMP.0);
        // A fault of the compiler must not end the thread that owns the GPU's work, nor a deep shader overrun its stack: one of its own.
        let job = || -> Result<Program, smelt_shaderc::Error> {
            let e = lower::specialize_with(&b, &f.name, &f.constants)?;
            let g = match (lower::lower(&e), &three) {
                (Ok(g), _) => passes::optimise(&g)?,
                (Err(no), Some(t)) => return inplace(&e, t, None, on.1).unwrap_or(Err(no)),
                (Err(no), None) => return Err(no),
            };
            let c = ColourState { format, blend, write_mask, tile_word };
            if let Some(pixel) = three.as_ref().and_then(|t| matrixfrag::select(&g, t).ok()) {
                if !on.0 { return Err(smelt_shaderc::Error::Unsupported("own-matrix: a program of our own that no picture has proved: SMELT_UI_OWN_MATRIX=1 takes it".into())) }
                return Ok(Program { pixel, slots: lower::sample_slots(&e, &g)?, noise: None, near: false, other: None, conditions: vec![], returns: false, format: None, path: true });
            }
            if let Some(pixel) = three.as_ref().and_then(|t| lumafrag::select(&g, t).ok()) {
                if !on.2 { return Err(smelt_shaderc::Error::Unsupported("own-luma: a program of our own that no picture has proved: SMELT_UI_OWN_LUMA=1 takes it".into())) }
                return Ok(Program { pixel, slots: lower::sample_slots(&e, &g)?, noise: None, near: false, other: None, conditions: vec![], returns: false, format: Some(CURVE_FORMAT), path: true });
            }
            if let Some(pixel) = two.as_ref().and_then(|t| blurfrag::select(&g, t).ok()) {
                if !blur { return Err(smelt_shaderc::Error::Unsupported("own-blur: a program of our own that one picture alone has proved: SMELT_UI_OWN_BLUR=1 takes it".into())) }
                return Ok(Program { pixel, slots: lower::sample_slots(&e, &g)?, noise: None, near: false, other: None, conditions: vec![], returns: false, format: None, path: true });
            }
            // It leaves roundings out too, as the live programs do.
            if let Some(r) = dither::select(&g, &c) {
                let d = r?;
                let [texel, noise] = d.pairs.map(|(t, s)| lower::slots_of(&e, t, s));
                return Ok(Program { pixel: d.pixel, slots: Some(texel?), noise: Some(noise?), near: true, other: None, conditions: vec![], returns: false, format: None, path: false });
            }
            // One that leaves out roundings to half: `put` takes it only where the vendor's own program leaves them out too, or at level 5.
            let (pixel, near) = match varying::select_pixel_for(&g, &c) {
                Err(e) if e.to_string().contains("half-rounding") => (varying::select_pixel_near(&g, &c)?, true),
                r => (r?, false),
            };
            Ok(Program { pixel, slots: lower::sample_slots(&e, &g)?, noise: None, near, other: None, conditions: vec![], returns: false, format: None, path: clamp })
        };
        on_a_thread(job)
    }
}

/// Blending (None: off) and write mask of colour `k`.
fn blending(p: &RecPipeline, k: u64) -> Result<(Option<Blend>, u8), String> {
    let n = |x: u64| u8::try_from(x).map_err(|_| format!("own-colour: blend value {x}"));
    let blend = match p.blends.iter().find(|b| b.0 as u64 == k) {
        Some((_, b)) => Some(Blend { src_rgb: n(b[0])?, dst_rgb: n(b[1])?, op_rgb: n(b[2])?, src_a: n(b[3])?, dst_a: n(b[4])?, op_a: n(b[5])? }),
        None => None,
    };
    Ok((blend, n(p.write_masks.iter().find(|m| m.0 as u64 == k).ok_or("own-colour: no write mask")?.1)?))
}

/// The states of the colours of iOS's layout of three.
fn targets(p: &RecPipeline) -> Result<Vec<(u32, ColourState<'static>)>, String> {
    p.colors.iter().map(|&(k, format)| {
        // Where the three lie: every live program of this layout writes them there.
        let (format, tile_word) = match (k, format) {
            (0, 80) => ("BGRA8Unorm", 2),
            (1, 115) => ("RGBA16Float", 0),
            (2, 55) => ("R32Float", 3),
            (_, f) => return Err(format!("own-colour: colour {k} is of format {f}")),
        };
        let (blend, write_mask) = blending(p, k)?;
        Ok((k as u32, ColourState { format, blend, write_mask, tile_word }))
    }).collect()
}

/// The copy into colour 1 or the shape that reads it, for a function that is one of them while its conditions hold. None: another function.
fn inplace(e: &lower::Entry, t: &[(u32, ColourState)], other: Option<u32>, on: bool) -> Option<Result<Program, smelt_shaderc::Error>> {
    let (conditions, g) = lower::lower_when(e).ok()?.and_then(|f| passes::optimise(&f)).ok()?.parts();
    let pixel = inplacefrag::select(&g, t).ok()?;
    if !on { return Some(Err(smelt_shaderc::Error::Unsupported("own-inplace: a program of our own that no picture has proved: SMELT_UI_OWN_INPLACE=1 takes it".into()))) }
    Some(Ok(Program { pixel, slots: None, noise: None, near: false, other, conditions, returns: false, format: None, path: true }))
}

/// The program of a path shape. Of one that writes colour 1 or 2 alone and nothing of colour 0, `put` takes the vendor's words alone: so it may leave out the rounding that the
/// vendor's leaves out (`pathfrag::PathProgram::unrounded`) and is not `near`. Those of our own go by [`PATHS`] up to level `paths`.
fn path(b: &[u8], p: &RecPipeline, colour0: u8, writes: Option<u32>, paths: u32, copies: bool) -> Result<Program, String> {
    let f = p.fragment.as_ref().ok_or("own-function: none")?;
    let to = writes.filter(|&w| w != colour0 as u32).ok_or("own-tile: a program without colour 0 writes its tile word")?;
    let targets = targets(p)?;
    // The last write is of the last colour that is written.
    let last = targets.iter().filter(|t| t.1.write_mask != 0).map(|t| t.1.tile_word as u32).next_back();
    if colour0 != 2 || last != Some(to) {
        return Err(format!("own-tile: colour 0 lies at {colour0}, and the vendor's last write goes to {to}, not {last:?}"));
    }
    let job = || -> Result<Program, smelt_shaderc::Error> {
        let e = lower::specialize_with(b, &f.name, &f.constants)?;
        let g = match lower::lower(&e) {
            Ok(g) => passes::optimise(&g)?,
            Err(no) => return inplace(&e, &targets, Some(to), copies).unwrap_or(Err(no)),
        };
        let o = pathfrag::select(&g, &targets)?;
        let level = match o.shape {
            pathfrag::Shape::Cubic => 1,
            pathfrag::Shape::Blit => 2,
            pathfrag::Shape::Clear | pathfrag::Shape::Rect => 0,
        };
        if level > paths {
            return Err(smelt_shaderc::Error::Unsupported(format!("path-fragment: a program of our own that no picture has proved: SMELT_UI_OWN_PATHS={level} takes it")));
        }
        Ok(Program { pixel: o.pixel, slots: None, noise: None, near: false, other: Some(to), conditions: vec![], returns: false, format: None, path: level > 0 })
    };
    on_a_thread(job)
}

fn on_a_thread(job: impl FnOnce() -> Result<Program, smelt_shaderc::Error> + Send) -> Result<Program, String> {
    std::thread::scope(|s| std::thread::Builder::new().name("smelt-own".into()).stack_size(STACK).spawn_scoped(s, job).map(|t| t.join()))
            .map_err(|e| format!("own-compile: no thread: {e}"))?.map_err(|_| "own-compile: the compiler failed".to_string())?.map_err(|e| {
            // Without the piece of iOS's shader some refusals quote.
            format!("own-compile: {}", e.to_string().split('`').next().unwrap_or_default().trim_end_matches([':', ' ']))
        })
}

/// The program the vendor made for `made`, from where it was placed.
fn theirs<'a>(programs: &'a Programs, made: &Pipe) -> Option<&'a [u32]> {
    let e = block(programs, IND + 16 * (made.compiled.pipeline.state.ed & 0xfff) as u64)?;
    let s = block(programs, PDS + (((*e.first()? & !(1 << 31)) as u64) << 4))?;
    block(programs, USC + ((*s.first()? as u64) << 2))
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
    let made_one = if level < 2 { dataless(&pipes.programs, made) } else { Ok(()) }.and_then(|()| own.compile(p, made.colour0, theirs(&pipes.programs, made).and_then(tile_word))).and_then(|o| put(&mut pipes.programs, made, p, &o, level));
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
pub(crate) fn side(p: &RecPipeline) -> String {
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

/// Word 2 of the 0xed entry (`varying::indirect_entry`, whose bit 8 is bit 9 in every program that samples with a bias or takes derivatives), data or none.
fn sizes(issues: &[varying::Issue], data: Option<&Data>) -> u32 {
    let w = varying::indirect_entry(0, None, 0, None, issues)[2];
    match data.map(|d| d.pair) {
        None => w,
        // Two DMAs, the second of numbers: eight, and the bits 8 and 9 as with one.
        Some(None) if data.is_some_and(|d| !d.numbers.is_empty()) => w ^ if data.is_some_and(|d| d.derives) { 3 << 8 } else { 0 } | 1 | 2 << 27,
        // One DMA: four words of PDS data, and derivatives where the program itself takes them (iOS's shape as captured: capkeep rr_k1, rr_k1_g).
        Some(None) => varying::indirect_entry(0, Some(0), 3, None, issues)[2] ^ if data.is_some_and(|d| d.derives) { 3 << 8 } else { 0 },
        // Two DMAs: eight. A program whose samples state their level has the bit of one that takes no derivatives.
        Some(Some(_)) if data.is_some_and(|d| d.stated) => w | 1 | 2 << 27,
        Some(Some(_)) => w & !(1 << 8) | 1 << 9 | 1 | 2 << 27,
    }
}

/// The data `o` is given, if `push` leaves room for it and describes its slots.
fn data(push: &Push, o: &Program) -> Result<Option<Data>, String> {
    // The entry says that its DMAs fill no more than 64 shared registers (`varying::indirect_entry`).
    let fits = |d: Data| if d.reg as usize + d.block.len() + d.numbers.len() >= 64 { Err(format!("own-data: {} constants from register {} on: more shared registers than the entry says", d.block.len() + d.numbers.len(), d.reg)) } else if d.end() > WINDOW as usize / 4 { Err(format!("own-data: no room behind the push block's {} bytes", push.len)) } else { Ok(Some(d)) };
    let at = (push.len as usize).next_multiple_of(16) / 4;
    let Some((texture, sampler)) = o.slots else {
        return match (&o.pixel.uniform, o.pixel.block.len(), o.pixel.block_reg) {
            (None, 0, _) => Ok(None),
            // iOS's words come at 0 to 3 for path_blit, 2 and 18 for the two in place, of which the shape takes the derivatives of its distance.
            (None, n @ (2 | 18), 0) if o.path => fits(Data { at, block: o.pixel.block.clone(), reg: 0, pair: None, noise: None, derives: n == 18, numbers: vec![], format: None, stated: false }),
            (None, 4, 0) => fits(Data { at, block: o.pixel.block.clone(), reg: 0, pair: None, noise: None, derives: false, numbers: vec![], format: None, stated: false }),
            // iOS's rims: a block too long for the push block's free part, so its numbers go another way. Both take derivatives of their distance.
            (None, n, 0) if o.path && RIM_BLOCKS.contains(&n) => {
                let own = o.pixel.block.iter().rev().take_while(|w| matches!(w, BlockWord::Bits(_))).count();
                let (block, numbers) = o.pixel.block.split_at(n - own);
                fits(Data { at, block: block.to_vec(), reg: 0, pair: None, noise: None, derives: true, numbers: numbers.iter().filter_map(|w| if let BlockWord::Bits(x) = w { Some(*x) } else { None }).collect(), format: None, stated: false })
            }
            (u, n, r) => Err(format!("own-data: {n} constants at register {r} without a texture{}: not built", if u.is_some() { ", or a plain run" } else { "" })),
        };
    };
    let stated = o.path && (o.pixel.block_reg, o.pixel.block.len()) == (blurfrag::BLOCK_REG, blurfrag::LENGTH);
    // The program reads its block's registers and the pair's two, none else: known for these blocks (first register, words).
    if o.pixel.uniform.is_some() || ![(FIN_BLOCK_REG, 2), (CLAMP_BLOCK_REG, 5), (CLAMP_BLOCK_REG, 6), (PREMUL_BLOCK_REG, 4), (ROUNDED_PRODUCT_BLOCK_REG, 15)].contains(&(o.pixel.block_reg, o.pixel.block.len()))
        && !(o.path && ((o.pixel.block_reg, o.pixel.block.len()) == MATRIX_BLOCK || [(lumafrag::BLOCK_REG, lumafrag::LENGTH), (edrfrag::BLOCK_REG, edrfrag::LENGTH)].contains(&(o.pixel.block_reg, o.pixel.block.len())))) && !stated
        && !(o.noise.is_some() && o.pixel.block_reg == dither::BLOCK_REG && dither::BLOCK_LEN.contains(&o.pixel.block.len())) {
        return Err(format!("own-data: a block of {} constants at register {}", o.pixel.block.len(), o.pixel.block_reg));
    }
    let has = |k: Kind| push.fields.iter().filter(|f| f.stage == Stage::Fragment && f.kind == k).count() == 1;
    if let Some((t, s)) = o.noise.filter(|&(t, s)| t == texture || !has(Kind::Texture { slot: t }) || !has(s.map_or(Kind::ConstexprSampler, |slot| Kind::Sampler { slot }))) {
        return Err(format!("own-slots: the noise's texture {t} and sampler {s:?} are not in the push block"));
    }
    if !has(Kind::Texture { slot: texture }) || !has(sampler.map_or(Kind::ConstexprSampler, |slot| Kind::Sampler { slot })) {
        return Err(format!("own-slots: texture {texture} and sampler {sampler:?} are not in the push block"));
    }
    fits(Data { at, block: o.pixel.block.clone(), reg: o.pixel.block_reg, pair: Some((texture, sampler)), noise: o.noise, derives: false, numbers: vec![], format: o.format, stated })
}

fn put(programs: &mut Programs, made: &mut Pipe, p: &RecPipeline, o: &Program, level: u32) -> Result<Placed, String> {
    // Not one that leaves colour 0 alone: `laid` would mark what iOS has there.
    // Nor the matrix, which reads what is there.
    let opaque = o.other.is_none() && !o.path && p.blends.iter().all(|b| b.0 != 0);
    // What it takes if the vendor's program is one of the list.
    if o.level(!opaque, true) > level {
        return Err(format!("own-level: SMELT_UI_OWN={} takes it", o.level(!opaque, true)));
    }
    let data = data(&made.push, o)?;
    if data.is_none() && !o.path {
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
    if data.is_some() && !seen && !o.path && level < 5 {
        return Err(format!("own-unseen: the vendor's program ({} words) is not one that was read and rounds where ours does", until_end(theirs).len()));
    }
    let ispa = state_for(&program, pl.state.ispa)?;
    let sizes = sizes(&o.pixel.state.issues, data.as_ref());
    // Whether a program takes derivatives, itself or for a sample's level, is the shader's: ours says of it what the vendor's says.
    if (sizes ^ e[2]) >> 8 & 3 != 0 {
        return Err(format!("own-derivatives: our entry word {sizes:08x}, the vendor's {:08x}", e[2]));
    }
    if o.path {
        let (id, theirs, ours) = (side(p), sha(until_end(theirs)), sha(&program));
        if !PATHS.iter().map(|x| (x.1, x.2, x.3)).chain([MATRIX, BLUR]).chain(INPLACE).chain(RIMS).chain([LUMA, EDR, CLAMP]).any(|x| id.starts_with(x.0) && x.1 == theirs && x.2 == ours) {
            return Err(format!("own-path: pipeline {}, the vendor's program {} and ours {} are not the three that were read", &id[..ID], theirs, ours));
        }
    } else if data.is_none() {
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
    // Neither iterates anything: no block, and the entry names none.
    let none = o.pixel.state.issues.is_empty() && e[3] == 0;
    let mut iterators = if none { vec![] } else {
        (e[3] != 0).then(|| block(programs, iter)).flatten().and_then(|w| iterators(&o.pixel.state.issues, w)).ok_or("own-iterators: the vendor iterates other varyings")?
    };
    let position = p.vertex_layout.as_ref().and_then(|(layouts, attributes)| {
        let a = attributes.iter().find(|a| a.0 == 0 && a.1 == 31)?; // MTLVertexFormatFloat4
        Some((a.3 as u32, a.2, layouts.iter().find(|l| l.0 == a.3)?.1))
    });
    iterators.resize(iterators.len().next_multiple_of(4), 0);
    // Each at the vendor's low address bits. All of it or nothing.
    let saved = programs.clone();
    let mut all = || -> Result<Placed, String> {
        let u = programs.place(usc, program.clone())?;
        let i = if none { PDS } else { programs.place(iter, iterators.clone())? };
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
        let mut vendors = vec![at, start];
        vendors.extend((!none).then_some(iter));
        vendors.push(usc);
        vendors.extend((e[1] != 0).then_some(code));
        let pl = &made.compiled.pipeline;
        let theirs = Theirs { ed: pl.state.ed, ispa: pl.state.ispa, dmas: pl.frag_dma.clone(), usc: pl.frag_usc, lits: pl.lits.clone() };
        Ok(Placed { theirs, entry: (programs.place_entry(en.clone().try_into().unwrap())?, en), start: (d, st), iterators: (i, iterators.clone()), program: (u, program.clone()), data, vendors, opaque, near: o.near && !seen, other: o.other, conditions: o.conditions.clone(), returns: o.returns, position })
    };
    let r = all().inspect_err(|_| *programs = saved)?;
    let pl = &mut made.compiled.pipeline;
    pl.state.ed = pl.state.ed & !0xfff | ((r.entry.0 - IND) / 16) as u32;
    pl.state.ispa = ispa;
    // A program without data takes the place of one with: nothing of the vendor's may stay.
    if r.data.is_some() || o.path {
        // The literals of the vendor's fragment side go with it.
        let kept: Vec<usize> = (0..pl.lits.len()).filter(|i| pl.shared_dma.iter().any(|d| d.src == Src::Lit(*i))).collect();
        for d in &mut pl.shared_dma {
            if let Src::Lit(i) = &mut d.src { *i = kept.iter().position(|k| k == i).unwrap() }
        }
        pl.lits = kept.iter().map(|&i| pl.lits[i].clone()).collect();
        (pl.frag_dma, pl.frag_usc) = (r.data.as_ref().map_or(vec![], |d| d.0.dmas(pl.lits.len())), None);
        pl.lits.extend(r.data.as_ref().map(|d| d.0.numbers.clone()).filter(|n| !n.is_empty()));
    }
    Ok(r)
}

/// `rimfrag::returns` of the three halves of a draw's constants. A half that is not there: no.
fn returns(half: impl Fn(u32) -> Option<u16>) -> bool {
    let f = |byte| half(byte).map(|h| f32::from_bits(smelt_cmd::draws::half_to_f32(h)));
    matches!((f(rimfrag::LIMIT), f(rimfrag::LAST_SCALE), f(rimfrag::FIRST_SCALE)), (Some(limit), Some(last), Some(first)) if rimfrag::returns(limit, last, first))
}

/// The first of a program's conditions that draw `d` does not keep. A buffer that is not there or ends too early keeps none.
fn unmet(o: &Placed, d: &Draw, ui: &Ui) -> Option<String> {
    let from = |binding: u32| d.buffers.get(&(Stage::Fragment, binding)).and_then(|b| ui.buffers.get(b.buffer)?.get(b.offset as usize..));
    let half = |byte: u32| from(rimfrag::BUFFER)?.get(byte as usize..)?.first_chunk::<2>().map(|b| u16::from_le_bytes(*b));
    if o.returns && !returns(half) { return Some("own-condition: its two scales do not bring every value of the picture back".into()) }
    o.conditions.iter().find(|c| from(c.binding).and_then(|b| c.holds(b)) != Some(true)).map(|c| format!("own-condition: bits {:#x} at byte {} of buffer {} are not {:#x}", c.mask, c.byte, c.binding, c.value))
}

/// In a pass with a draw whose texture or sampler ours does not fit, or that breaks a condition of our program, its pipeline has the vendor's program back, for all of the pass: else the whole pass were refused (own9 lost 663 that way,
/// own20 others). Which pipelines: what the picture says of them it does not say of our programs. For passes by copies alone; in a turn such a pass stays refused.
pub fn settle(ui: &mut Ui) -> Vec<usize> {
    let mut back: BTreeMap<usize, String> = BTreeMap::new();
    for d in &ui.draws {
        let Some(o) = ui.pipes[d.pipe].own.as_ref() else { continue };
        if let Some(why) = unmet(o, d, ui).or_else(|| o.data.as_ref()?.0.misfit(d, ui)) { back.entry(d.pipe).or_insert(why); }
    }
    for (&k, why) in &back {
        let p = &mut ui.pipes[k];
        let Some(o) = p.own.take() else { continue };
        let pl = &mut p.compiled.pipeline;
        pl.state.ed = pl.state.ed & !0xfff | o.theirs.ed & 0xfff;
        pl.state.ispa = o.theirs.ispa;
        (pl.frag_dma, pl.frag_usc) = (o.theirs.dmas.clone(), o.theirs.usc);
        // Its literal blocks went with it, and what is left is numbered anew. A literal of ours, which none but our DMA named, goes.
        let kept: Vec<usize> = (0..pl.lits.len()).filter(|i| pl.shared_dma.iter().any(|d| d.src == Src::Lit(*i))).collect();
        for d in &mut pl.shared_dma {
            if let Src::Lit(i) = &mut d.src { *i = kept.iter().position(|k| k == i).unwrap() }
        }
        pl.lits = kept.iter().map(|&i| pl.lits[i].clone()).collect();
        let mut at: BTreeMap<usize, usize> = BTreeMap::new();
        for d in &mut pl.frag_dma {
            if let Src::Lit(i) = &mut d.src {
                *i = *at.entry(*i).or_insert_with(|| { pl.lits.push(o.theirs.lits[*i].clone()); pl.lits.len() - 1 });
            }
        }
        p.told = p.told.as_ref().map(|t| format!("{} vendor's:{}", t.split(' ').next().unwrap_or("?"), why.split(':').next().unwrap_or("own")));
    }
    back.into_keys().collect()
}

/// Puts the data of our program, if the draw's pipeline has one, into its finished push block.
pub fn fill(p: &Pipe, d: &Draw, ui: &Ui, push: &mut [u32]) -> Result<(), String> {
    // Not `settle`d: a turn. Such a pass is Vulkan's.
    if let Some(why) = p.own.as_ref().and_then(|o| unmet(o, d, ui)) { return Err(format!("refused: {why}")) }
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
        if !o.data.as_ref().map_or(p.frag_dma.is_empty(), |d| d.0.given_by(&p.frag_dma, &p.lits)) || p.frag_usc.is_some() { return no("the vendor's data or per-draw program is still there") }
        let words = |(a, w): &(u64, Vec<u32>)| if w.is_empty() { Some(vec![]) } else { rd(*a, w.len()).filter(|x| x == w) };
        let Some(e) = words(&o.entry) else { return no("its entry is not as placed") };
        let code = (e[1] != 0).then(|| PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80);
        let at = [entry, PDS + (((e[0] & !(1 << 31)) as u64) << 4), PDS + e[3] as u64];
        if code != o.data.as_ref().map(|d| d.1.0) || code.is_none() && e[0] >> 31 != 0 || at[1] != o.start.0 || at[2] != o.iterators.0 { return no("its entry names another block") }
        let (Some(s), Some(i)) = (words(&o.start), words(&o.iterators)) else { return no("its start or iterators are not as placed") };
        let usc = USC + ((s[0] as u64) << 2);
        if usc != o.program.0 || s[2..] != START { return no("its start names another program") }
        let Some(w) = words(&o.program) else { return no("the program is not as placed") };
        if w.iter().position(|&x| x == END) != Some(w.len() - 1) { return no("no end word at its end") }
        if w.contains(&FEEDBACK.0) || p.state.ispa & FEEDBACK.1 != 0 { return no("its state or the program has to do with a discard") }
        // One write, of the tile word the end-of-tile program stores; or of another colour's, and then not of that one.
        if o.other == Some(colour0) || tile_word(&w) != Some(o.other.unwrap_or(colour0)) { return no("it writes another tile word than the pass stores") }
        // The iterators the entry counts are those that are there.
        let issues = i.iter().step_by(2).zip(i.iter().skip(1).step_by(2)).position(|(_, hi)| hi >> 31 == 1).map(|n| n + 1);
        // None: then the entry names no block either.
        let issues = if i.is_empty() && e[3] == 0 { Some(0) } else { issues };
        if issues.map(|n| (2 * n as u32).div_ceil(4)) != Some(e[2] >> 22 & 0x1f) { return no("its iterators are not as many as its entry says") }
        if [at[0], at[1], at[2], usc].iter().chain(&code).any(|a| o.vendors.contains(a)) { return no("a part of the vendor's is still named") }
        // Two DMAs are eight words of data, whether for a pair or for the program's own numbers, and the level of a sample comes from derivatives, unless the program states it.
        if (e[2] & 1, e[2] >> 27, e[2] >> 8 & 3) != match o.data.as_ref().map(|d| (d.0.pair, d.0.derives, d.0.numbers.is_empty(), d.0.stated)) { Some((Some(_), _, _, stated)) => (1, 2, 2 - stated as u32), Some((None, d, one, _)) => (1, 1 + !one as u32, 1 + d as u32), None => (0, 0, 1) } { return no("its entry counts other data") }
        // Its conditions, out of the memory the GPU will read, by the address the push block has for the buffer.
        for c in &o.conditions {
            let at = ui.pipes[u.pipe].push.fields.iter().find(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot, .. } if slot == c.binding)).map(|f| f.offset as usize / 4);
            let Some([lo, hi]) = at.and_then(|i| d.push.as_deref()?.get(i..i + 2)?.first_chunk::<2>()) else { return no("a condition's buffer is not described") };
            let a = (*lo as u64 | (*hi as u64) << 32).wrapping_add(1 << 31) + c.byte as u64;
            let there = rd(a & !3, 1).map(|w| w[0] >> (8 * (a & 3)) & u32::MAX.checked_shr(32 - c.bits as u32).unwrap_or(0));
            if a % (c.bits as u64 / 8) != 0 || there.map(|v| v & c.mask) != Some(c.value) { return no("a condition of its function does not hold") }
        }
        if o.returns {
            let at = ui.pipes[u.pipe].push.fields.iter().find(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot, .. } if slot == rimfrag::BUFFER)).map(|f| f.offset as usize / 4);
            let Some([lo, hi]) = at.and_then(|i| d.push.as_deref()?.get(i..i + 2)?.first_chunk::<2>()) else { return no("the buffer of its scales is not described") };
            let a = (*lo as u64 | (*hi as u64) << 32).wrapping_add(1 << 31);
            if !returns(|byte| { let a = a + byte as u64; rd(a & !3, 1).map(|w| (w[0] >> (8 * (a & 2))) as u16) }) { return no("its scales do not bring every value back") }
        }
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
        for (pair, (texture, sampler)) in pair.chunks(2).zip(data.pairs()) {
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
                BlockWord::Made { binding, made } => {
                    let Some(i) = field(&|k| matches!(k, Kind::Buffer { slot, .. } if slot == binding)) else { return no("the buffer of a constant that is worked out is not described") };
                    let a = (push[i] as u64 | (push[i + 1] as u64) << 32).wrapping_add(1 << 31);
                    let word = |byte: u32| rd((a + byte as u64) & !3, 1).map(|w| w[0]).ok_or(());
                    let there = crate::pvrtex::made_of(made).of(&|b| word(b).map(|w| f32::from_bits(smelt_cmd::draws::half_to_f32((w >> (8 * ((a + b as u64) & 2))) as u16))), &|b| word(b).map(f32::from_bits));
                    if there.ok().flatten().map(f32::to_bits) != Some(*x) { return no("a constant is not what its buffer's make") }
                    continue;
                }
                BlockWord::Address { binding, byte, len, high } => {
                    // The buffer's own bytes must lie there, the first and the last that the program may load.
                    let Some(i) = field(&|k| matches!(k, Kind::Buffer { slot, .. } if slot == binding)) else { return no("the buffer of an address is not described") };
                    let a = (push[i] as u64 | (push[i + 1] as u64) << 32).wrapping_add(1 << 31) + byte as u64;
                    if *x != if high { (a >> 32) as u32 } else { a as u32 } { return no("an address is not its buffer's") }
                    let b = u.buffers[&(Stage::Fragment, binding)];
                    let holds = |at: u32| { let from = (b.offset + (byte + at) as u64) as usize; rd(a + at as u64, 1).is_some_and(|w| ui.buffers[b.buffer].get(from..from + 4) == Some(&w[0].to_le_bytes()[..])) };
                    if len < 4 || a % 4 != 0 || len % 4 != 0 || !holds(0) || !holds(len - 4) { return no("an address does not lead to its buffer") }
                    continue;
                }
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
        if pair.len() != data.reg as usize || pair.len() < 2 * data.pairs().count() || pair.iter().skip(2 * data.pairs().count()).any(|&x| x != 0) { return no("its pair is not as long as the registers before its constants") }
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

/// What tells the draws of iOS's colour matrix apart, ours or the vendor's program alike: the halves at bytes 136 and 138 of buffer 1 (the limit, and which of two ways it is kept to: above 0)
/// and a hash of the matrix, bytes 96 to 135. None: the pass has none.
fn matrices(ui: &Ui) -> Option<String> {
    let mut n: Vec<(String, usize)> = Vec::new();
    for d in ui.draws.iter().filter(|d| ui.pipes[d.pipe].told.as_deref().is_some_and(|t| t.starts_with(MATRIX.0))) {
        let b = d.buffers.get(&(Stage::Fragment, 1)).and_then(|b| ui.buffers.get(b.buffer)?.get(b.offset as usize + 96..)?.get(..44));
        let line = b.map_or("not readable".into(), |b| {
            let half = |i: usize| f32::from_bits(smelt_cmd::draws::half_to_f32(u16::from_le_bytes([b[i], b[i + 1]])));
            format!("limit {} way {} matrix {}", half(40), half(42), &hex(&Sha256::digest(&b[..40]).into())[..ID])
        });
        match n.iter_mut().find(|x| x.0 == line) { Some(x) => x.1 += 1, None => n.push((line, 1)) }
    }
    (!n.is_empty()).then(|| n.iter().map(|(l, k)| format!("{l} x{k}")).collect::<Vec<_>>().join("; "))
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
    if let Some(m) = matrices(ui) { say!("submit {n}: colour matrix {}: {m}", MATRIX.0) }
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
    /// Every pipeline of the kept cache ($PVRSP/uicache2 or uicache, vendor code: never in git) again: the list names what our compiler makes today beside the vendor's
    /// program, and nothing else. `SMELT_SEEN_OUT=file`: what `judge.py` reads to make the list.
    #[cfg(feature = "ui")] // `uicache` is
    #[test]
    fn the_list_of_seen_programs_is_of_the_cache_and_of_our_compiler() {
        let (Some(mut own), Ok(d)) = (library("5"), std::env::var("PVRSP")) else { return println!("SKIP: no PVRSP") };
        // The newest copy there is; each holds all of the one before.
        let Some(files) = ["uicache3", "uicache2", "uicache"].iter().map(|c| crate::uicache::kept_files(&std::path::Path::new(&d).join(c))).find(|f| !f.is_empty()) else { return println!("SKIP: no uicache") };
        let (mut out, mut all, mut taken) = (String::new(), BTreeSet::new(), BTreeSet::new());
        let mut ids = BTreeSet::new();
        for (key, vendor, colour0) in &files {
            let Some((p, push)) = pipelines(&format!("pipelines {key}\ntextures ")).pop() else { panic!("{key}") };
            let f = p.fragment.as_ref().unwrap();
            ids.insert(format!("{} {} {:?} {:?} {:?} {:?}\n", &side(&p)[..ID], f.name, f.constants, p.colors, p.blends, p.write_masks));
            let Ok(o) = own.compile(&p, *colour0, tile_word(until_end(vendor))) else { continue };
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
        captured::for_tests();
        let d = std::env::var("PVRSP").ok()? + "/hybrid/own/air";
        std::path::Path::new(&d).is_dir().then(|| read(Some(level), Some(&d)).unwrap().unwrap())
    }

    /// The pass again from the recorded one, with our programs where they fit (`own`) or as it was. The pipelines are placed in `order`.
    pub(crate) fn again(p: &Pass, own: Option<Own>, order: &[usize]) -> (Pipes, Ui) {
        again_as(p, own, None, order, true)
    }
    /// What the phone's cache has of a pipeline ($PVRSP/uicache3).
    #[cfg(feature = "ui")]
    fn kept_compile(p: &RecPipeline) -> Option<crate::vcown::VendorFound> {
        static KEPT: std::sync::LazyLock<BTreeMap<String, crate::vcown::VendorFound>> = std::sync::LazyLock::new(|| {
            let Ok(d) = std::env::var("PVRSP") else { return BTreeMap::new() };
            crate::uicache::kept_compiles(&std::path::Path::new(&d).join("uicache3")).into_iter().map(|(key, f)| (side(&pipelines(&format!("pipelines {key}\ntextures ")).pop().unwrap().0), f)).collect()
        });
        KEPT.get(&side(p)).cloned()
    }
    #[cfg(not(feature = "ui"))]
    fn kept_compile(_: &RecPipeline) -> Option<crate::vcown::VendorFound> { None }

    /// The same with our vertex programs, for comparisons with the vendor's: a pass recorded with ours has draws in our form, so it is no vendor's side and panics here.
    pub(crate) fn again_with(p: &Pass, own: Option<Own>, vert: Option<crate::uivert::Vert>, order: &[usize]) -> (Pipes, Ui) {
        again_as(p, own, vert, order, false)
    }

    /// `cached`: a pipeline whose vendor's vertex program is not in the pass comes from the phone's cache. Its draws stay as they were recorded.
    fn again_as(p: &Pass, own: Option<Own>, vert: Option<crate::uivert::Vert>, order: &[usize], cached: bool) -> (Pipes, Ui) {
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
            let compile = |block: &[u32]| -> Result<crate::vcown::VendorFound, String> {
                let mut f = vcown::find_programs(&as_compile(&p.s, theirs, block)).map_err(|e| e.to_string())?;
                f.colour0 = Some(if p.recs[i].colors.len() > 1 { 2 } else { 0 });
                // Our job maps only the arrays' pages it needs: the rest is zero here.
                f.samplers = vcown::SAMPLER_ARRAYS.map(|va| Buf { va, flags: 0, words: (0..0x4000).step_by(0x400).flat_map(|i| rd(&p.s, va + 4 * i, 0x400).unwrap_or(vec![0; 0x400])).collect() }).to_vec();
                Ok(f)
            };
            let mut add = |block: &[u32]| compile(block).and_then(|f| pipes.add(&f, p.pushes[i].clone()));
            // A program that leaves out its first field is known by the scratch draw's block alone.
            let scratch = p.pushes[i].fields.iter().all(|f| matches!(f.kind, Kind::Buffer { .. } | Kind::Texture { .. } | Kind::Sampler { .. }));
            let taken = add(d.push.as_ref().unwrap()).or_else(|e| if scratch { add(&crate::pushbind::grabs::scratch_words(&p.pushes[i])) } else { Err(e) });
            // A run with our vertex programs left none of the vendor's in its job: then the pipeline is the one the phone keeps, and `translate` finds it by what the dump has in its place.
            let (mut pipe, dumped_as) = match taken {
                Ok(pipe) => (pipe, None),
                Err(e) => {
                    let f = cached.then(|| kept_compile(&p.recs[i])).flatten().unwrap_or_else(|| panic!("{e}, and the cache has not, or is not asked for, {}", &side(&p.recs[i])[..ID]));
                    (pipes.add(&f, p.pushes[i].clone()).unwrap(), Some(theirs.clone()))
                }
            };
            // `translate` knows a pipeline by the vendor's programs; ours goes in after it.
            let mut vendors = Kept { pipe: pipe.clone(), usc: usc(&|a, k| rd(&p.s, a, k), theirs).unwrap() };
            if let Some(q) = dumped_as { vendors.pipe.compiled.pipeline = q }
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
            let writes = theirs(&pipes.programs, &made).and_then(tile_word);
            let e = own.compile(rec, c0, writes).and_then(|o| put(&mut pipes.programs, &mut made, rec, &o, level)).unwrap_err();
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

    /// The programs of our own for path shapes are off unless asked for, and never on in a run with turns; each line names one pipeline and two whole programs.
    #[cfg(feature = "ui")] // `uicache` is
    #[test]
    fn the_path_shapes_of_our_own_are_for_shadow_runs_alone() {
        assert_eq!([None, Some(""), Some("0"), Some("1"), Some(" 2 ")].map(|v| paths(v, false)), [Ok(0), Ok(0), Ok(0), Ok(1), Ok(2)]);
        assert_eq!([None, Some("0")].map(|v| paths(v, true)), [Ok(0), Ok(0)]);
        assert_eq!([(None, true), (Some("0"), true), (Some("1"), false)].map(|(v, t)| switch("K", v, t)), [Ok(false), Ok(false), Ok(true)]);
        assert!(switch("K", Some("1"), true).is_err() && switch("K", Some("2"), false).is_err_and(|e| e.contains("K=2")));
        assert!(["1", "2", "3"].iter().all(|v| paths(Some(v), true).is_err()) && ["3", "x", "-1"].iter().all(|v| paths(Some(v), false).is_err()));
        assert!(read(Some("5"), Some("/x")).unwrap().is_some_and(|o| o.paths == 0 && !o.matrix && !o.inplace && !o.blur && !o.rims && !o.luma && !o.edr && !o.clamp), "no other level turns them on");
        let hex = |x: &str, n: usize| x.len() == n && x.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
        assert!(PATHS.iter().all(|x| hex(x.1, ID) && hex(x.2, 64) && hex(x.3, 64) && x.2 != x.3));
        // Each line is one pipeline of the cache, with the vendor's live program and what our compiler gives; at the level below there is none.
        let (Some(mut own), Ok(d)) = (library("4"), std::env::var("PVRSP")) else { return println!("SKIP: no PVRSP") };
        let files = crate::uicache::kept_files(&std::path::Path::new(&d).join("uicache3"));
        if files.is_empty() { return println!("SKIP: no uicache3") }
        let mut found = BTreeSet::new();
        for (key, vendor, colour0) in &files {
            let Some((p, _)) = pipelines(&format!("pipelines {key}\ntextures ")).pop() else { panic!("{key}") };
            if !p.fragment.as_ref().is_some_and(|f| f.name.starts_with("path_")) { continue }
            let writes = tile_word(until_end(vendor));
            for (level, id, theirs, ours) in PATHS {
                if !side(&p).starts_with(id) { continue }
                own.paths = level - 1;
                assert!(own.compile(&p, *colour0, writes).err().is_some_and(|e| e.contains("SMELT_UI_OWN_PATHS")), "{id}");
                own.paths = level;
                let o = own.compile(&p, *colour0, writes).unwrap();
                assert_eq!((o.path, sha(until_end(vendor)), sha(&o.pixel.words)), (true, theirs.into(), ours.into()), "{id}");
                assert!(o.slots.is_none() && !o.near && o.other == writes);
                found.insert(id);
            }
        }
        assert_eq!(found.len(), PATHS.len(), "{found:?}");
    }

    /// iOS's blur step in every recorded pass that has it: with its switch one draw with our program, without it none; the entry says as the vendor's does that no level is worked out from derivatives. A
    /// texture of an XR format, which our program would not decode, brings the vendor's program back, and a job that was not settled is refused.
    #[test]
    fn the_blur_step_is_ours_only_for_a_texture_that_is_not_xr() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no PVRSP") };
        let out = PathBuf::from(d).join("hybrid/shadow1/out");
        let mut n = 0;
        for run in ["all4", "fen2", "fen4", "mips2", "sess5", "sess12", "sess13", "step3", "step3h", "step3i", "step3j", "step4b", "step4c", "step4d", "step4e", "turn5", "turn6", "turn8"] {
            let Ok(dirs) = std::fs::read_dir(out.join(run).join("smelt-ui")) else { continue };
            for d in dirs.flatten().map(|e| e.path()) {
                if !std::fs::read_to_string(d.join("pass.txt")).is_ok_and(|t| t.contains("variable_blur_downsample_frag_lph")) { continue }
                let name = format!("{run}/smelt-ui/{}", d.file_name().unwrap().to_string_lossy());
                let p = dumped(&name).unwrap();
                let made = |on: bool| { let mut own = library("4").unwrap(); own.blur = on; again(&p, Some(own), &(0..p.recs.len()).collect::<Vec<_>>()) };
                let blur = |ui: &Ui| ui.pipes.iter().position(|q| q.told.as_deref().is_some_and(|t| t.starts_with(BLUR.0))).unwrap();
                let (_, off) = made(false);
                assert_eq!(off.pipes[blur(&off)].told.as_deref(), Some("66842937 vendor's:own-compile"), "{name}");
                let (pipes, ui) = made(true);
                let k = blur(&ui);
                assert_eq!(ui.pipes[k].told.as_deref(), Some("66842937 ours"), "{name}");
                let o = ui.pipes[k].own.clone().unwrap();
                assert_eq!((o.entry.1[2] >> 8 & 3, o.opaque, o.data.as_ref().unwrap().0.block.len()), (1, false, 14), "{name}");
                assert!(settle(&mut ui.clone()).is_empty(), "{name}");
                n += ui.draws.iter().filter(|d| d.pipe == k).count();
                let (slot, _) = o.data.as_ref().unwrap().0.pair.unwrap();
                // BGRA10_XR, its sRGB form, BGR10_XR, its sRGB form.
                for format in [552u32, 553, 554, 555] {
                    let mut u = ui.clone();
                    let t = u.draws.iter().find(|d| d.pipe == k).unwrap().textures[&(Stage::Fragment, slot)];
                    (u.textures[t].format, u.textures[t].word) = (format, format << 16);
                    let e = build(&p.base, &pipes, &u, None).err().unwrap_or_else(|| panic!("{name}: a job with format {format}"));
                    // By whichever rule comes first: the job takes no picture of most of them, or none with levels.
                    assert!(e.starts_with("refused: "), "{name}: {format}: {e}");
                    assert_eq!(settle(&mut u), [k], "{name}: {format}");
                    assert_eq!(u.pipes[k].told.as_deref(), Some("66842937 vendor's:own-texture"), "{name}: {format}");
                }
            }
        }
        println!("BLUR: {n} draws in recorded passes");
        assert!(n >= 3 || std::fs::metadata(out.join("fen2")).is_err());
    }

    /// A program that is iOS's function only while bits of a buffer are clear: a draw that keeps the condition is ours, one that breaks it has the vendor's program, one that is not settled is
    /// refused, and the finished job is asked again. On 8ff2dc, with conditions made up here.
    #[test]
    fn a_condition_is_asked_of_the_draw_and_of_the_job() {
        let (Some(p), Some(own)) = (dumped("fen2/smelt-ui/last"), library("4")) else { return println!("SKIP: no fen2") };
        let (pipes, ui) = again(&p, Some(own), &(0..p.recs.len()).collect::<Vec<_>>());
        let k = ui.pipes.iter().position(|q| q.told.as_deref() == Some("d41429c4 ours")).unwrap();
        let d = ui.draws.iter().find(|d| d.pipe == k).unwrap();
        let b = d.buffers[&(Stage::Fragment, 1)];
        let bytes = &ui.buffers[b.buffer][b.offset as usize..];
        let with = |c: Vec<Condition>| { let mut u = ui.clone(); let mut o = (**u.pipes[k].own.as_ref().unwrap()).clone(); o.conditions = c; u.pipes[k].own = Some(Arc::new(o)); u };
        // Byte 153, the flags iOS's function asks for; nothing else of the job reads it.
        let c = Condition { binding: 1, byte: 153, bits: 8, mask: 3, value: (bytes[153] & 3) as u32 };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let reload = Reload(BTreeMap::from([((80, 0), vec![2; 19]), ((80, 2), vec![2; 18])]));
        let kept = with(vec![c]);
        assert!(settle(&mut kept.clone()).is_empty());
        let job = build(&p.base, &pipes, &kept, Some(&reload)).unwrap();
        let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
        let hidden = crate::pvrexec::reserved(&desc);
        let run = |s: &Snapshot| pass_check(&p.base, s, &job, &kept, &pipes, &desc, &hidden).map(|_| ());
        run(&s).unwrap();
        // The byte changes between the draw's look at it and the submit.
        let field = kept.pipes[k].push.fields.iter().find(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: 1, .. })).unwrap().offset as usize / 4;
        let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
        let n = kept.draws.iter().position(|d| d.pipe == k).unwrap();
        let push = back.draws[n].push.as_ref().unwrap();
        let a = (push[field] as u64 | (push[field + 1] as u64) << 32).wrapping_add(1 << 31) + 153;
        for bit in 0..8 {
            let mut t = s.clone();
            let (i, w) = t.find(a & !3, 1).unwrap();
            t.bufs[i].words[w] ^= 1 << (8 * (a & 3) + bit);
            let e = run(&t).err();
            assert_eq!(e.as_deref().is_some_and(|e| e.contains("a condition of its function")), bit < 2, "bit {bit}: {e:?}");
        }
        for (what, c) in [("another value", Condition { value: c.value ^ 1, ..c }), ("a buffer that ends before it", Condition { byte: 1 << 24, ..c }), ("a buffer that is not bound", Condition { binding: 9, ..c })] {
            let mut u = with(vec![Condition { value: c.value, ..c }]);
            assert!(build(&p.base, &pipes, &u, Some(&reload)).err().is_some_and(|e| e.contains("own-condition")), "{what}: not settled");
            assert_eq!(settle(&mut u), [k], "{what}");
            assert_eq!(u.pipes[k].told.as_deref(), Some("d41429c4 vendor's:own-condition"), "{what}");
            build(&p.base, &pipes, &u, Some(&reload)).unwrap();
        }
        println!("OWN conditions: kept, broken in three ways, and changed behind the draw's back");
    }

    /// Jobs for the phone, iOS off: one draw of iOS's colour matrix over the whole target with our program, one for each of its three paths, out of a83ae635496fe01cf's table
    /// (`pvr/sh/genmatpic.py`). Made by the functions a run uses, from step3's recorded pass. `SMELT_MATPIC` names the table, `SMELT_MATPIC_OUT` the folder for path0 to path2, each as
    /// `ui_replay --compare` reads it: tri.cmd, tri_va.bin, before.bgra (the earlier picture, which the program reads) and vulkan.bgra (here: the picture expected).
    #[test]
    fn matrix_jobs_for_the_phone() {
        let (Ok(table), Ok(to)) = (std::env::var("SMELT_MATPIC"), std::env::var("SMELT_MATPIC_OUT")) else { return println!("SKIP: no SMELT_MATPIC, SMELT_MATPIC_OUT") };
        let (table, to) = (PathBuf::from(table), PathBuf::from(to));
        let file = |n: String| std::fs::read(table.join(&n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let (p, mut own) = (dumped("step3/smelt-ui/into-2").unwrap(), library("4").unwrap());
        own.matrix = true;
        let (pipes, ui) = again(&p, Some(own), &(0..p.recs.len()).collect::<Vec<_>>());
        let k = ui.pipes.iter().position(|q| q.told.as_deref() == Some(&format!("{} ours", MATRIX.0))).expect("our program");
        let d = ui.draws.iter().find(|d| d.pipe == k).unwrap().clone();
        let old = |b: &crate::uipass::Bind, n: usize| { let v = &ui.buffers[b.buffer][b.offset as usize..]; v[..n.min(v.len())].to_vec() };
        let put = |v: &mut Vec<u8>, at: usize, x: &[f32]| x.iter().enumerate().for_each(|(i, x)| v[at + 4 * i..][..4].copy_from_slice(&x.to_le_bytes()));
        // iOS's own program that loads colour 0 for this layout.
        let reload = Reload::read(&PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/ui-refusals")).expect("reload2.bin");
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let layout = &p.recs[k].vertex_layout.as_ref().unwrap();
        println!("MATPIC vertex layout {layout:?}, sampler words {:?}, texture formats {:?}", ui.samplers.iter().map(|s| s.word).collect::<Vec<_>>(), ui.textures.iter().map(|t| (t.format, t.word)).collect::<BTreeSet<_>>());
        let (_, offset, stride) = ui.pipes[k].own.as_ref().unwrap().position.unwrap();
        let uv = layout.1.iter().find(|a| a.0 == 1).unwrap();
        assert_eq!((offset, stride, uv.1, uv.2), (0, 48, 29, 16), "position four floats at 0, uv two floats at 16, 48 bytes a corner");
        for n in 0..3 {
            let mut u = ui.clone();
            let mut d = d.clone();
            let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
            let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
            for (slot, b) in &mut d.buffers {
                *b = bind(match *slot {
                    // Four corners in clip space: the first pixel is the picture's first, uv 0 there and 1 at the far edges.
                    (Stage::Vertex, 1) => {
                        let mut v = old(b, 4 * 48);
                        assert_eq!(v.len(), 4 * 48);
                        for (c, (x, y)) in [(0f32, 0f32), (1., 0.), (0., 1.), (1., 1.)].into_iter().enumerate() {
                            put(&mut v, 48 * c, &[2. * x - 1., 1. - 2. * y, 0., 1.]);
                            put(&mut v, 48 * c + 16, &[x, y]);
                        }
                        v
                    }
                    (Stage::Vertex, 2) => { let mut v = old(b, 0x100); (0..4).for_each(|c| put(&mut v, 16 * c, &[0, 1, 2, 3].map(|r| (r == c) as u8 as f32))); v }
                    // uv times a scale plus an offset.
                    (Stage::Vertex, 3) => { let mut v = old(b, 0x40); put(&mut v, 0, &[1., 1., 0., 0.]); v }
                    (Stage::Fragment, 1) => { let mut v = old(b, 0x100); v[96..152].copy_from_slice(&file(format!("path{n}.b1"))); v }
                    (Stage::Fragment, 2) => { let mut v = old(b, 0x40); put(&mut v, 0, &[0.]); v }
                    s => panic!("{s:?}"),
                });
            }
            d.index = Some((bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect()), 16));
            assert_eq!((d.count, d.instances, d.first, d.base_vertex, d.viewport, d.scissor), (6, 1, 0, 0, (780, 1740), Rect { x: 0, y: 0, w: 780, h: 1740 }));
            // The mask as an A8 texture of the target's size, a texel for a pixel, by the nearest sampler if the pass has one.
            let like = ui.textures.iter().find(|t| t.format == 1).expect("an A8 texture");
            let mask = file("mask.a8".into());
            assert_eq!(mask.len(), 780 * 1740);
            u.textures = vec![crate::uipass::Texture { width: 780, height: 1740, levels: 1, bytes: Arc::new(mask), ..like.clone() }];
            let nearest = ui.samplers.iter().position(|s| s.word == 0);
            u.samplers = vec![ui.samplers[nearest.unwrap_or(d.samplers[&(Stage::Fragment, 0)])].clone()];
            println!("MATPIC path {n}: sampler {}", if nearest.is_some() { "nearest" } else { "the draw's own, linear: a texel's middle for every pixel" });
            d.textures.values_mut().for_each(|t| *t = 0);
            d.samplers.values_mut().for_each(|t| *t = 0);
            d.pipe = 0;
            (u.pipes, u.draws, u.buffers, u.load) = (vec![ui.pipes[k].clone()], vec![d], buffers, true);
            assert!(settle(&mut u).is_empty());
            assert_eq!(covers(&u, u.pipes[0].own.as_ref().unwrap()), Some(true), "all of the target");
            assert_eq!(laid(&u), None, "no mark under a program that reads what is there");
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // What the program is given, against the words the table expects for it.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let data = &u.pipes[0].own.as_ref().unwrap().data.as_ref().unwrap().0;
            let given = back.draws[0].push.as_ref().unwrap()[data.at..data.at + data.block.len()].to_vec();
            let want: Vec<u32> = String::from_utf8(file(format!("path{n}.words"))).unwrap().split_whitespace().map(|w| u32::from_str_radix(w.trim_start_matches("0x"), 16).unwrap()).collect();
            assert_eq!((given.len(), &given), (25, &want), "path {n}: the 25 words of registers 2 to 26");
            let dir = to.join(format!("path{n}"));
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("before.bgra"), file("before.bgra".into())).unwrap();
            std::fs::write(dir.join("vulkan.bgra"), file(format!("path{n}.bgra"))).unwrap();
            println!("MATPIC path {n}: {} draws, {}; {} buffers", back.draws.len(), matrices(&u).unwrap(), s.bufs.len());
        }
    }

    /// Two jobs for the phone, iOS off, out of a83ae635496fe01cf's table (`pvr/sh/geninplace.py`): one pass of 15 draws, the copy into colour 1 twice, a quad that puts another picture into
    /// colour 0, and twelve shapes that read colour 1. `live` with iOS's own programs throughout, `ours` with ours for the copy and the shape. All pipelines are the phone's (its cache), of iOS's
    /// layout of three colours, the vertex programs the vendor's. `SMELT_INPLACE` names the table, `SMELT_INPLACE_OUT` the folder; each job as `ui_replay --compare` reads it, but for the vendor's
    /// picture, which comes later.
    #[cfg(feature = "ui")]
    #[test]
    fn jobs_of_the_copy_and_the_shape_for_the_phone() {
        let (Ok(table), Ok(to)) = (std::env::var("SMELT_INPLACE"), std::env::var("SMELT_INPLACE_OUT")) else { return println!("SKIP: no SMELT_INPLACE, SMELT_INPLACE_OUT") };
        let (table, to) = (PathBuf::from(table), PathBuf::from(to));
        let file = |n: &str| std::fs::read(table.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let d = PathBuf::from(std::env::var("PVRSP").unwrap());
        // step3's pass lends its base, a draw's form, a nearest sampler and the word of a BGRA8 texture.
        let p = dumped("step3/smelt-ui/into-2").unwrap();
        let (_, from) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
        let like = from.draws.iter().find(|d| d.scissor == Rect { x: 0, y: 0, w: 780, h: 1740 } && d.index.is_some() && d.count == 6).unwrap().clone();
        let nearest = from.samplers.iter().find(|s| s.word == 0).expect("a nearest sampler").clone();
        let bgra = from.textures.iter().find(|t| t.format == 80 && t.levels == 1).expect("a BGRA8 texture").clone();
        let reload = Reload::read(&d.join("hybrid/ui-refusals")).expect("reload2.bin");
        let kept = crate::uicache::kept_compiles(&d.join("uicache3"));
        let (blocks, tables) = (file("blocks.bin"), file("tables.bin"));
        assert_eq!((blocks.len(), tables.len()), (15 * 512, 0x2_0000));
        let lines: Vec<Vec<String>> = String::from_utf8(file("draws.txt")).unwrap().lines().map(|l| l.split_whitespace().map(String::from).collect()).collect();
        assert_eq!(lines.iter().map(|l| l[0].as_str()).collect::<Vec<_>>(), [vec!["copy"; 2], vec!["quad"], vec!["shape"; 12]].concat());
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        for ours in [false, true] {
            let mut pipes = Pipes::default();
            if ours { let mut o = library("4").unwrap(); o.inplace = true; pipes.own = Some(o) }
            // The quad: a texture as it is, opaque, its coordinate held to four limits.
            let kinds = [("copy", INPLACE[0].0), ("quad", "70bf2a68"), ("shape", INPLACE[1].0)];
            let made: Vec<Pipe> = kinds.iter().map(|(kind, id)| {
                let (rec, push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(id).then_some((r, p, f)) }).unwrap_or_else(|| panic!("{kind}: not in the cache"));
                assert_eq!(rec.colors.iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(), [(0, 80), (1, 115), (2, 55)], "{kind}");
                let mut pipe = pipes.add(f, push).unwrap();
                if ours && *kind != "quad" {
                    replace(&mut pipes, &mut pipe, &rec);
                    assert_eq!(pipe.told.as_deref(), Some(&*format!("{id} ours")), "{kind}");
                }
                assert_eq!((pipe.colour0, pipe.own.is_some()), (Some(2), ours && *kind != "quad"), "{kind}");
                pipe
            }).collect();
            let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
            let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
            let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
            let (one, straight) = (bind(floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.], 0x100)), bind(floats(&[1., 1., 0., 0.], 0x40)));
            let (index, bias, all) = (bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect()), bind(floats(&[0.], 0x40)), bind(tables.clone()));
            let list: Vec<Draw> = lines.iter().map(|l| {
                let n = |i: usize| l[i].parse::<u32>().unwrap();
                let uv: Vec<f32> = l[5..9].iter().map(|w| f32::from_bits(u32::from_str_radix(w, 16).unwrap())).collect();
                let mut corners = vec![];
                for c in 0..4usize {
                    let (x, y) = (c & 1, c >> 1);
                    corners.extend(floats(&[[-1., 1.][x], [1., -1.][y], 0., 1., uv[2 * x], uv[1 + 2 * y]], 48));
                }
                let mut block = blocks[512 * n(9) as usize..][..512].to_vec();
                assert_eq!(block[153], 0, "the flags");
                if l[0] == "quad" { block[192..208].copy_from_slice(&floats(&[0., 0., 1., 1.], 16)) }
                let k = kinds.iter().position(|k| k.0 == l[0]).unwrap();
                let mut d = like.clone();
                (d.pipe, d.index, d.scissor) = (k, Some((index, 16)), Rect { x: n(1), y: n(2), w: n(3), h: n(4) });
                d.buffers = BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight), ((Stage::Fragment, 1), bind(block)),
                    ((Stage::Fragment, 2), bias), ((Stage::Fragment, 7), all)]);
                // Of the fragment's only what the pipeline names.
                d.buffers.retain(|&(s, slot), _| s == Stage::Vertex || made[k].push.fields.iter().any(|f| f.stage == s && matches!(f.kind, Kind::Buffer { slot: x, .. } if x == slot)));
                let of = |want: fn(Kind) -> Option<u32>| made[k].push.fields.iter().filter(|f| f.stage == Stage::Fragment).filter_map(|f| want(f.kind)).map(|slot| ((Stage::Fragment, slot), 0)).collect::<BTreeMap<_, _>>();
                d.textures = of(|k| if let Kind::Texture { slot } = k { Some(slot) } else { None });
                d.samplers = of(|k| if let Kind::Sampler { slot } = k { Some(slot) } else { None });
                assert_eq!((d.textures.len(), d.samplers.len()), if l[0] == "quad" { (1, 1) } else { (0, 0) }, "{}", l[0]);
                d
            }).collect();
            let mut u = from.clone();
            (u.pipes, u.draws, u.buffers, u.load) = (made, list, buffers, true);
            u.textures = vec![crate::uipass::Texture { width: 780, height: 1740, levels: 1, bytes: Arc::new(file("between.bgra")), ..bgra.clone() }];
            u.samplers = vec![nearest.clone()];
            assert_eq!((u.width, u.height, u.format, u.undefined, u.textures[0].word >> 16, u.textures[0].bytes.len()), (780, 1740, crate::uipass::BGRA8, false, 80, 4 * 780 * 1740));
            assert!(settle(&mut u).is_empty(), "the flag byte is 0 in every draw");
            assert_eq!(laid(&u), None);
            assert_eq!(draws(&u), if ours { 14 } else { 0 });
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // Whose programs the 15 draws start, read back out of the job.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let started = |q: &multi::Pipeline| {
                let e = rd(&s, IND + 16 * (q.state.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(&s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|i| rd(&s, at + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                sha(&w)
            };
            let who: Vec<String> = back.draws.iter().map(|d| started(&back.pipes[d.pipe])).collect();
            for (l, w) in lines.iter().zip(&who) {
                let want = INPLACE.iter().zip(["copy", "shape"]).find(|x| x.1 == l[0]).map(|(x, _)| if ours { x.2 } else { x.1 });
                assert!(want.is_none_or(|x| x == w), "{}: {w}", l[0]);
            }
            let dir = to.join(if ours { "ours" } else { "live" });
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
            println!("INPLACE {}: {} draws, programs {:?}, {} buffers", if ours { "ours" } else { "live" }, back.draws.len(), who.iter().map(|w| &w[..ID]).collect::<BTreeSet<_>>(), s.bufs.len());
        }
    }

    /// Three jobs for the phone, iOS off, for a83ae635496fe01cf's bar (`pvr/sh/genblurpic.py`): iOS's blur step of mips2 `equal-2`, 112x56 out of level 0 of 224x112, that level given as a picture of
    /// one level, and the shader asking for level 1. `1-ours-recorded` and `3-ours-noise` with our program, `2-live-noise` with iOS's; the noise is the table's. `SMELT_BLURPIC` names the folder, `SMELT_BLURPIC_LIKE` the job with
    /// iOS's program and the recorded picture that came out EQUAL on the phone (lodpic2 `3-asks1`): what is made here with that program and picture must be that job in all that its addresses lead to.
    #[cfg(feature = "ui")] // `uireplay` is
    #[test]
    fn jobs_of_the_blur_step_for_the_phone() {
        let (Ok(to), Ok(like)) = (std::env::var("SMELT_BLURPIC"), std::env::var("SMELT_BLURPIC_LIKE")) else { return println!("SKIP: no SMELT_BLURPIC, SMELT_BLURPIC_LIKE") };
        let (to, like) = (PathBuf::from(to), Snapshot::load_tri(std::path::Path::new(&like)).unwrap());
        let noise = std::fs::read(to.join("noise.bgra")).unwrap();
        let p = dumped("mips2/smelt-ui/equal-2").unwrap();
        let vulkan = std::fs::read(PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/shadow1/out/mips2/smelt-ui/equal-2/vulkan.bgra")).unwrap();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        // iOS's own program that loads colour 0 for its layouts of several colours.
        let reload = Reload::read(&PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/ui-refusals")).expect("reload2.bin");
        // The rows of a job's only picture, by its image entry.
        let source = |s: &Snapshot| -> (u64, Vec<u8>) {
            let e = rd(s, IMAGES + 0x20 * crate::uipass::IMAGE_FIRST as u64, 4).unwrap();
            let at = e[2] as u64 | (e[3] as u64 & 0xff) << 32;
            (at, (0..noise.len() as u64 / 4).flat_map(|i| rd(s, at + 4 * i, 1).unwrap()[0].to_le_bytes()).collect())
        };
        let recorded = source(&like).1;
        for (name, ours, noisy) in [("0-live-recorded", false, false), ("1-ours-recorded", true, false), ("2-live-noise", false, true), ("3-ours-noise", true, true)] {
            let own = ours.then(|| { let mut o = library("4").unwrap(); o.blur = true; o });
            let (pipes, mut u) = again(&p, own, &(0..p.recs.len()).collect::<Vec<_>>());
            assert_eq!((u.draws.len(), u.pipes.len(), u.textures.len(), u.width, u.height), (1, 1, 1, 112, 56));
            assert_eq!(u.pipes[0].told.as_deref(), ours.then_some("66842937 ours"), "{name}");
            let t = &mut u.textures[0];
            assert_eq!((t.format, t.width, t.height, t.levels, noise.len()), (80, 224, 112, 4, 224 * 112 * 4));
            // `again` has made-up texels: those of the recording are in the job that ran, whose only level is this one.
            Arc::make_mut(&mut t.bytes)[..noise.len()].copy_from_slice(if noisy { &noise } else { &recorded });
            let first = t.bytes[..noise.len()].to_vec();
            // The shader asks for level 1, where 0 was recorded, as in the job that ran. Before the job is made: our program is given the level in its block.
            let b = u.draws[0].buffers[&(Stage::Fragment, 1)];
            let asks = &mut Arc::make_mut(&mut u.buffers[b.buffer])[b.offset as usize..][..4];
            assert_eq!(*asks, 0f32.to_le_bytes(), "{name}");
            asks.copy_from_slice(&1f32.to_le_bytes());
            assert!(settle(&mut u).is_empty(), "{name}");
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, mut s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // As the job that ran was made: that level alone in the chain's place. The function takes a job that asks for that level, and writes the 1 again.
            let field = u.pipes[0].push.fields.iter().find(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: 1, .. })).unwrap().offset as usize / 4;
            let push = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass.draws[0].push.clone().unwrap();
            let at = (push[field] as u64 | (push[field + 1] as u64) << 32) + 0x8000_0000;
            let (k, w) = s.find(at, 1).unwrap();
            assert_eq!(std::mem::replace(&mut s.bufs[k].words[w], 0), 1f32.to_bits(), "{name}");
            let s = crate::uireplay::one_level(&s, &crate::uireplay::Chain { width: 224, height: 112, levels: 4, level: 0, at }, 1.0).unwrap();
            let read = |s: &Snapshot| multi::read(&|a, n| rd(s, a, n), STREAM).unwrap().pass;
            let back = read(&s);
            let (at, picture) = source(&s);
            println!("BLURPIC {name}: the source at {at:#x}");
            assert!(picture == first && picture == if noisy { &noise[..] } else { &recorded[..] }, "{name}: another source");
            if let Some((d, _)) = u.pipes[0].own.as_ref().and_then(|o| o.data.as_ref()) {
                let block = &back.draws[0].push.as_ref().unwrap()[d.at..d.at + d.block.len()];
                let level = d.block.iter().position(|w| matches!(w, BlockWord::F32 { binding: 1, byte: 0 })).unwrap();
                assert_eq!(block[level], 1f32.to_bits(), "{name}: the level our program is given");
                println!("BLURPIC {name}: our block {block:08x?}");
            }
            println!("BLURPIC {name}: {} buffers, {} draw", s.bufs.len(), back.draws.len());
            if name.starts_with('0') {
                // The two lie in memory each in its way (today's builder packs closer), so what every address leads to is held against each other, not the address.
                let said = |s: &Snapshot| -> Vec<(String, Vec<u32>)> {
                    let (pass, words) = (read(s), |a: u64, n: usize| (0..n as u64).map(|i| rd(s, a + 4 * i, 1).map_or(0xdead_dead, |w| w[0])).collect::<Vec<u32>>());
                    let (d, q) = (&pass.draws[0], &pass.pipes[0]);
                    let program = |usc: u64| { let mut w = vec![]; while w.last() != Some(&END) && w.len() < 4000 { w.extend(words(usc + 4 * w.len() as u64, 1)) } w };
                    let mut l = vec![
                        ("draw".to_string(), format!("{:?}", (d.topology, d.index.map(|i| i.bits), d.count, d.instances, d.first, d.base_vertex, d.scissor, d.viewport)).bytes().map(u32::from).collect()),
                        ("pass".into(), [vec![pass.pipes.len() as u32, pass.draws.len() as u32, pass.width, pass.height, pass.samples], pass.pass_words.clone()].concat()),
                    ];
                    let i = d.index.unwrap();
                    l.push(("indices".into(), words(i.va, (d.count * i.bits / 8).div_ceil(4) as usize)));
                    for (k, b) in d.buffers.iter().enumerate() { l.push((format!("vertices {k}"), words(b.va, 4 * 12))) }
                    let push = d.push.as_ref().unwrap();
                    let mut plain = push.clone();
                    for f in &u.pipes[0].push.fields {
                        let k = f.offset as usize / 4;
                        match f.kind {
                            Kind::Buffer { slot, .. } => { l.push((format!("{:?} buffer {slot}", f.stage), words((push[k] as u64 | (push[k + 1] as u64) << 32) + 0x8000_0000, 64))); (plain[k], plain[k + 1]) = (0, 0) }
                            Kind::ZeroAddress => { l.push(("the zero bytes".into(), words(push[k] as u64 | (push[k + 1] as u64) << 32, 4))); (plain[k], plain[k + 1]) = (0, 0) }
                            Kind::Texture { slot } => { let mut e = words(IMAGES + 0x20 * push[k] as u64, 8); (e[2], e[3]) = (0, e[3] & !0xff); l.push((format!("image {slot}"), e)); plain[k] = 0 }
                            Kind::Sampler { .. } | Kind::ConstexprSampler => { l.push(("sampler".into(), vcown::SAMPLER_ARRAYS.iter().flat_map(|a| words(a + 0x10 * push[k] as u64, 4)).collect())); plain[k] = 0 }
                            _ => {}
                        }
                    }
                    l.push(("the rest of the push block".into(), plain));
                    let e = words(IND + 16 * (q.state.ed & 0xfff) as u64, 4);
                    let start = words(PDS + (((e[0] & !(1 << 31)) as u64) << 4), 12);
                    l.push(("fragment program".into(), program(USC + ((start[0] as u64) << 2))));
                    l.push(("its start".into(), start[1..].to_vec()));
                    l.push(("its entry".into(), vec![e[2]]));
                    l.push(("its iterators".into(), words(PDS + e[3] as u64, 4 * (e[2] >> 22 & 0x1f) as usize)));
                    l.push(("vertex program".into(), program(USC + ((q.vertex_data[q.vertex_data.len() - 2] as u64) << 2))));
                    l.push(("the picture's texels".into(), source(s).1.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()));
                    let state = multi::State { ed: q.state.ed & !0xfff, ..q.state };
                    l.push(("state and DMAs".into(), format!("{:?}", (state, &q.shared_dma, &q.frag_dma, &q.lits, q.fetch.clone())).bytes().map(u32::from).collect()));
                    l
                };
                let (mine, theirs) = (said(&s), said(&like));
                for ((what, a), (_, b)) in mine.iter().zip(&theirs) { assert!(a == b, "{what}: not the job that ran") }
                println!("BLURPIC   the job that ran, in all {} parts: {}", mine.len(), mine.iter().map(|m| m.0.as_str()).collect::<Vec<_>>().join(", "));
                assert_eq!(mine.len(), theirs.len());
                continue;
            }
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            // Of the two with noise there is no picture of Vulkan's: the reader holds the third against the second.
            if !noisy { std::fs::write(dir.join("vulkan.bgra"), &vulkan).unwrap() }
        }
    }

    /// iOS's four rims in recorded passes: with their switch both pipelines have our programs, without it neither; their numbers come by a literal of the pipeline; the finished job is right by every check, and refused when
    /// a word of that literal is another. A draw that breaks one of the conditions has the vendor's program back, and is refused where that was not done.
    #[cfg(feature = "ui")] // the cache is, which passes recorded with our vertex programs need
    #[test]
    fn the_rims_are_ours_under_their_conditions() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no PVRSP") };
        let Some(reload) = Reload::read(&PathBuf::from(&d).join("hybrid/ui-refusals")) else { return println!("SKIP: no reload2.bin") };
        let (mut passes, mut jobs, mut n) = (0, 0, 0);
        for name in ["step3/smelt-ui/last", "step4c/smelt-ui/last", "tri4dry/smelt-ui/into-1", "tri4dry/smelt-ui/into-2", "own7/smelt-ui/last", "both4/smelt-ui/last", "fen1/smelt-ui/last"] {
            let Some(p) = dumped(name) else { println!("SKIP: no {name}"); continue };
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let made = |on: bool| { let mut own = library("4").unwrap(); own.rims = on; again(&p, Some(own), &order) };
            let of = |ui: &Ui| RIMS.map(|x| ui.pipes.iter().position(|q| q.told.as_deref().is_some_and(|t| t.starts_with(x.0))));
            let (_, off) = made(false);
            for (k, x) in of(&off).into_iter().zip(RIMS) { assert_eq!(k.and_then(|k| off.pipes[k].told.clone()), Some(format!("{} vendor's:own-rims", x.0)), "{name}") }
            let (pipes, mut ui) = made(true);
            let both = of(&ui).map(Option::unwrap);
            for ((k, x), (words, own)) in both.into_iter().zip(RIMS).zip([(34, 4), (39, 13)]) {
                assert_eq!(ui.pipes[k].told.as_deref(), Some(&*format!("{} ours", x.0)), "{name}");
                let o = ui.pipes[k].own.clone().unwrap();
                let (data, pl) = (&o.data.as_ref().unwrap().0, &ui.pipes[k].compiled.pipeline);
                assert_eq!((data.block.len(), data.numbers.len(), data.at, data.derives), (words, own, 24, true), "{name}");
                assert_eq!((o.entry.1[2] & 0xff, o.entry.1[2] >> 8 & 3, o.entry.1[2] >> 27, o.opaque, o.conditions.len()), (1, 2, 2, false, rimfrag::conditions().len()), "{name}");
                assert_eq!((pl.state.ispa, off.pipes[k].compiled.pipeline.state.ispa), (PLAIN, HELD), "{name}: item 1 of the state");
                assert!(matches!(pl.frag_dma[..], [Dma { src: Src::Push(96), reg: 0, words: w }, Dma { src: Src::Lit(i), reg, words: m }] if w as usize == words && reg == w && m as usize == own && pl.lits[i] == data.numbers), "{name}: {:?}", pl.frag_dma);
            }
            // Every recorded draw keeps the conditions.
            let back = settle(&mut ui);
            assert!(both.iter().all(|k| !back.contains(k)), "{name}: {back:?}");
            let mine = ui.draws.iter().filter(|d| both.contains(&d.pipe)).count();
            assert!(mine > 0, "{name}");
            (passes, n) = (passes + 1, n + mine);
            // Each condition broken by itself in the first of them.
            let k = ui.draws.iter().find(|d| both.contains(&d.pipe)).map(|d| (d.pipe, d.buffers[&(Stage::Fragment, 1)])).unwrap();
            for c in rimfrag::conditions() {
                let mut u = ui.clone();
                Arc::make_mut(&mut u.buffers[k.1.buffer])[k.1.offset as usize + c.byte as usize] ^= 1;
                let e = build(&p.base, &pipes, &u, Some(&reload)).err().unwrap_or_else(|| panic!("{name}: a job with byte {} changed", c.byte));
                assert!(e.contains("own-condition"), "{name}: byte {}: {e}", c.byte);
                assert!(settle(&mut u).contains(&k.0) && u.pipes[k.0].told.as_deref().is_some_and(|t| t.ends_with("vendor's:own-condition")), "{name}: byte {}", c.byte);
                assert_eq!(u.pipes[k.0].compiled.pipeline.state, off.pipes[k.0].compiled.pipeline.state, "{name}: the vendor's state is back");
                assert!(!u.pipes[k.0].compiled.pipeline.lits.contains(&ui.pipes[k.0].own.as_ref().unwrap().data.as_ref().unwrap().0.numbers), "{name}: our literal is left");
            }
            // The scales: another pair that brings every value back stays ours, one that does not and a limit of 0 give way.
            let put = |at: u32, v: u16| { let mut u = ui.clone(); Arc::make_mut(&mut u.buffers[k.1.buffer])[k.1.offset as usize + at as usize..][..2].copy_from_slice(&v.to_le_bytes()); u };
            let mut u = put(148, 0x3a6a);
            Arc::make_mut(&mut u.buffers[k.1.buffer])[k.1.offset as usize + 150..][..2].copy_from_slice(&0x3cfdu16.to_le_bytes());
            assert!(!settle(&mut u).contains(&k.0), "{name}: scales of 1.2471 and .80176");
            for (at, v) in [(148, 0x3a6a), (150, 0x3cfd), (136, 0), (136, 0x7e00)] {
                let mut u = put(at, v);
                let e = build(&p.base, &pipes, &u, Some(&reload)).err().unwrap_or_else(|| panic!("{name}: a job with {v:#x} at {at}"));
                assert!(e.contains("own-condition: its two scales"), "{name}: {at}: {e}");
                assert!(settle(&mut u).contains(&k.0), "{name}: {at}");
            }
            // The job, where this pass can be made on the Mac at all.
            let job = match build(&p.base, &pipes, &ui, Some(&reload)) { Ok(j) => j, Err(e) => { println!("RIMS {name}: {mine} draws, no job here: {}", e.chars().take(120).collect::<String>()); continue } };
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let right = |s: &Snapshot| pass_check(&p.base, s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc));
            right(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
            // With iOS's item 1 around our program the job is refused.
            let mut held = ui.clone();
            for k in both { held.pipes[k].compiled.pipeline.state.ispa = HELD }
            let wrong = build(&p.base, &pipes, &held, Some(&reload)).unwrap();
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (d, h) = kicker.finish(&wrong.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let e = pass_check(&p.base, &h, &wrong, &held, &pipes, &d, &crate::pvrexec::reserved(&d)).err().unwrap_or_else(|| panic!("{name}: a job with iOS's state around our program"));
            assert!(e.contains("has to do with a discard"), "{name}: {e}");
            // Their numbers, as the literal has them: one bit of one word.
            for k in both {
                let numbers = ui.pipes[k].own.as_ref().unwrap().data.as_ref().unwrap().0.numbers.clone();
                let at: Vec<(usize, usize)> = s.bufs.iter().enumerate().flat_map(|(b, x)| x.words.windows(numbers.len()).enumerate().filter(|(_, w)| *w == numbers).map(move |(i, _)| (b, i))).collect();
                assert!(!at.is_empty(), "{name}: the numbers are nowhere in the job");
                let mut t = s.clone();
                for (b, i) in at { t.bufs[b].words[i + 1] ^= 1 }
                assert!(right(&t).is_err(), "{name}: another number passes");
            }
            // The rims alone, a corner's first: its words end where the numbers' literal begins, and the stream must read back all the same.
            let mut two = ui.clone();
            two.draws.retain(|d| both.contains(&d.pipe));
            // A pass has the pipelines that its draws use, and no others.
            two.pipes = vec![ui.pipes[both[1]].clone(), ui.pipes[both[0]].clone()];
            for d in &mut two.draws { d.pipe = (d.pipe == both[0]) as usize }
            two.draws.sort_by_key(|d| d.pipe);
            let job = build(&p.base, &pipes, &two, Some(&reload)).unwrap();
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &two, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap_or_else(|e| panic!("{name}: the rims alone: {e}"));
            jobs += 1;
            println!("RIMS {name}: {mine} draws of ours, the job right");
        }
        println!("RIMS: {n} draws in {passes} recorded passes, {jobs} jobs");
        assert!(passes == 0 || jobs > 0, "no pass with rims can be made here");
    }

    /// Which state a program of ours may stand in.
    #[test]
    fn a_program_without_a_discard_has_no_state_of_one() {
        let (plain, says) = ([0x8001_01dc, END], [0x8001_01dc, FEEDBACK.0, END]);
        assert_eq!((state_for(&plain, PLAIN), state_for(&plain, HELD), state_for(&plain, 0x002e_0f00)), (Ok(PLAIN), Ok(PLAIN), Ok(0x002e_0f00)));
        // Another word with the bit was not seen: what it would be without is not known.
        for (w, x) in [(&plain[..], 0x062e_0f00), (&plain, 0x042c_0f00), (&says, HELD), (&says, PLAIN)] { assert!(state_for(w, x).unwrap_err().starts_with("own-feedback: "), "{x:08x}") }
    }

    /// iOS's luma_boost in recorded passes: with its switch the pipeline has our program, without it not; the finished job is right by every check. Its curve is R8 alone: any other format, the XR ones among them, has
    /// the vendor's program back, and is refused where that was not done; and no other program of ours takes R8.
    #[cfg(feature = "ui")] // the cache is, which passes recorded with our vertex programs need
    #[test]
    fn the_luma_boost_is_ours_with_an_r8_curve() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no PVRSP") };
        let Some(reload) = Reload::read(&PathBuf::from(&d).join("hybrid/ui-refusals")) else { return println!("SKIP: no reload2.bin") };
        let (mut passes, mut jobs) = (0, 0);
        for name in ["own10/smelt-ui/last", "all4/smelt-ui/equal-1", "turn7/smelt-ui/last", "vert3/smelt-ui/last", "step3h/smelt-ui/last", "sess1/smelt-ui/last", "mips2/smelt-ui/last"] {
            let Some(p) = dumped(name) else { println!("SKIP: no {name}"); continue };
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let made = |on: bool| { let mut own = library("4").unwrap(); own.luma = on; again(&p, Some(own), &order) };
            let of = |ui: &Ui| ui.pipes.iter().position(|q| q.told.as_deref().is_some_and(|t| t.starts_with(LUMA.0)));
            let (_, off) = made(false);
            assert_eq!(of(&off).and_then(|k| off.pipes[k].told.clone()), Some(format!("{} vendor's:own-compile", LUMA.0)), "{name}");
            let (pipes, mut ui) = made(true);
            let k = of(&ui).unwrap();
            assert_eq!(ui.pipes[k].told.as_deref(), Some(&*format!("{} ours", LUMA.0)), "{name}");
            let o = ui.pipes[k].own.clone().unwrap();
            let data = &o.data.as_ref().unwrap().0;
            assert_eq!((data.block.len(), data.reg, data.pair, data.noise, data.format, data.derives, o.opaque), (lumafrag::LENGTH, lumafrag::BLOCK_REG, Some((3, None)), None, Some(CURVE_FORMAT), false, false), "{name}");
            assert!(!settle(&mut ui).contains(&k), "{name}: every recorded draw fits");
            passes += 1;
            // What the draws give it, for the picture package (`pvr/sh/genlumapic.py`).
            let draws: Vec<usize> = (0..ui.draws.len()).filter(|&i| ui.draws[i].pipe == k).collect();
            for &i in &draws {
                let x = &ui.draws[i];
                let b = x.buffers[&(Stage::Fragment, 1)];
                let half = |at: usize| f32::from_bits(smelt_cmd::draws::half_to_f32(u16::from_le_bytes(*ui.buffers[b.buffer][b.offset as usize + at..].first_chunk().unwrap())));
                let t = &ui.textures[x.textures[&(Stage::Fragment, 3)]];
                println!("LUMA {name}: draw {i} of {}, halves {} {} {}, scissor {:?}, curve {}x{} word {:#x}", ui.draws.len(), half(0), half(2), half(4), x.scissor, t.width, t.height, t.word);
            }
            // Another format of the curve: BGRA8, which others of ours sample; A8, whose bytes lie the same; an XR one.
            let t = ui.draws[draws[0]].textures[&(Stage::Fragment, 3)];
            for format in [80, 1, 552, 554, 25] {
                let mut u = ui.clone();
                (u.textures[t].format, u.textures[t].word) = (format, format << 16);
                let e = build(&p.base, &pipes, &u, Some(&reload)).err().unwrap_or_else(|| panic!("{name}: a job with format {format}"));
                println!("LUMA {name}: format {format}: {}", e.chars().take(100).collect::<String>());
                assert_eq!(settle(&mut u), [k], "{name}: format {format}");
                assert_eq!(u.pipes[k].told.as_deref(), Some(&*format!("{} vendor's:own-texture", LUMA.0)), "{name}");
            }
            for (j, q) in ui.pipes.iter().enumerate().filter(|x| x.0 != k) {
                let Some((other, _)) = q.own.as_ref().and_then(|o| o.data.as_ref()) else { continue };
                assert!(other.pair.is_none() || other.unfit(&ui.textures[t]).is_some(), "{name}: pipeline {j} takes R8");
            }
            // The job, where this pass can be made on the Mac at all.
            let job = match build(&p.base, &pipes, &ui, Some(&reload)) { Ok(j) => j, Err(e) => { println!("LUMA {name}: no job here: {}", e.chars().take(120).collect::<String>()); continue } };
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap_or_else(|e| panic!("{name}: {e}"));
            jobs += 1;
        }
        println!("LUMA: {passes} recorded passes, {jobs} jobs right");
        assert!(passes == 0 || jobs > 0, "no pass with luma_boost can be made here");
    }

    /// Four jobs for the phone, iOS off (`pvr/sh/genrimpic.py`). First a pass that iOS had, as it was recorded, and the same with our rims: over noise, its last two draws alone (`ui_replay --draws 5..7`). Then 16 draws out of
    /// a83ae635496fe01cf's table, 8 along a box and 8 along a corner, with iOS's own programs and with ours: the pipelines are the phone's (its cache), the vertex program the vendor's. `SMELT_RIMPIC` names the folder.
    #[cfg(feature = "ui")]
    #[test]
    fn jobs_of_the_rims_for_the_phone() {
        let Ok(to) = std::env::var("SMELT_RIMPIC") else { return println!("SKIP: no SMELT_RIMPIC") };
        let to = PathBuf::from(to);
        let file = |n: &str| std::fs::read(to.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let d = PathBuf::from(std::env::var("PVRSP").unwrap());
        // step3's pass lends its base and a draw's form.
        let p = dumped("step3/smelt-ui/into-2").unwrap();
        let (_, from) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
        let like = from.draws.iter().find(|d| d.scissor == Rect { x: 0, y: 0, w: 780, h: 1740 } && d.index.is_some() && d.count == 6).unwrap().clone();
        let reload = Reload::read(&d.join("hybrid/ui-refusals")).expect("reload2.bin");
        let kept = crate::uicache::kept_compiles(&d.join("uicache3"));
        let blocks = file("blocks.bin");
        let lines: Vec<Vec<String>> = String::from_utf8(file("draws.txt")).unwrap().lines().map(|l| l.split_whitespace().map(String::from).collect()).collect();
        assert_eq!((blocks.len(), lines.len(), file("before.bgra").len()), (16 * 512, 16, 4 * 780 * 1740));
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        for (name, ours, many) in [("3-live", false, 16), ("4-ours", true, 16)] {
            let mut pipes = Pipes::default();
            if ours { let mut o = library("4").unwrap(); o.rims = true; pipes.own = Some(o) }
            let kinds = [("box", RIMS[0]), ("corner", RIMS[1])];
            let made: Vec<Pipe> = kinds.iter().map(|(kind, (id, ..))| {
                let (rec, push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(id).then_some((r, p, f)) }).unwrap_or_else(|| panic!("{kind}: not in the cache"));
                assert_eq!((rec.colors.clone(), rec.write_masks.clone(), rec.depth_pixel_format, rec.stencil_pixel_format), (vec![(0, 80), (1, 115), (2, 55)], vec![(0, 15), (1, 0), (2, 0)], 0, 0), "{kind}");
                let mut pipe = pipes.add(f, push).unwrap();
                if ours {
                    replace(&mut pipes, &mut pipe, &rec);
                    assert_eq!(pipe.told.as_deref(), Some(&*format!("{id} ours")), "{kind}");
                }
                assert_eq!((pipe.colour0, pipe.own.is_some()), (Some(2), ours), "{kind}");
                pipe
            }).collect();
            let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
            let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
            let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
            // As iOS has it: places in pixels.
            let (one, straight) = (bind(floats(&[2. / 780., 0., 0., 0., 0., -2. / 1740., 0., 0., 0., 0., 0., 0., -1., 1., 0., 1.], 0x100)), bind(floats(&[1., 1., 0., 0.], 0x40)));
            let index = bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect());
            let list: Vec<Draw> = lines[..many].iter().map(|l| {
                let n = |i: usize| l[i].parse::<u32>().unwrap();
                let uv: Vec<f32> = l[5..9].iter().map(|w| f32::from_bits(u32::from_str_radix(w, 16).unwrap())).collect();
                let mut corners = vec![];
                for c in 0..4usize {
                    let (x, y) = (c & 1, c >> 1);
                    // The quad ends where its cell does, and so do its coordinates. (rimpic and rimpic2 had it over the whole target, with the coordinates of the cell: nothing of the rims was in sight.)
                    corners.extend(floats(&[(n(1) + x as u32 * n(3)) as f32, (n(2) + y as u32 * n(4)) as f32, 1., 1., uv[2 * x], uv[1 + 2 * y]], 48));
                }
                let k = kinds.iter().position(|k| k.0 == l[0]).unwrap();
                let mut d = like.clone();
                (d.pipe, d.index, d.scissor) = (k, Some((index, 16)), Rect { x: n(1), y: n(2), w: n(3), h: n(4) });
                d.viewport = (780, 1740);
                d.buffers = BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight), ((Stage::Fragment, 1), bind(blocks[512 * n(9) as usize..][..512].to_vec()))]);
                assert!(made[k].push.fields.iter().all(|f| f.stage != Stage::Fragment || !matches!(f.kind, Kind::Buffer { slot, .. } if slot != 1) && !matches!(f.kind, Kind::Texture { .. } | Kind::Sampler { .. })), "{}: it wants more", l[0]);
                (d.textures, d.samplers) = (BTreeMap::new(), BTreeMap::new());
                d
            }).collect();
            let mut u = from.clone();
            (u.pipes, u.draws, u.buffers, u.load, u.textures, u.samplers) = (made, list, buffers, true, vec![], vec![]);
            if many == 1 { u.pipes.truncate(1) }
            assert_eq!((u.width, u.height, u.format, u.undefined), (780, 1740, crate::uipass::BGRA8, false));
            assert!(settle(&mut u).is_empty(), "{name}: every draw keeps the conditions");
            assert_eq!((laid(&u), draws(&u)), (None, if ours { many } else { 0 }), "{name}");
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // Whose programs the draws start, read back out of the job.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let started = |q: &multi::Pipeline| {
                let e = rd(&s, IND + 16 * (q.state.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(&s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|i| rd(&s, at + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                sha(&w)
            };
            assert_eq!(back.draws.len(), many, "{name}");
            for (l, d) in lines.iter().zip(&back.draws) {
                let x = kinds.iter().find(|k| k.0 == l[0]).unwrap().1;
                assert_eq!(started(&back.pipes[d.pipe]), if ours { x.2 } else { x.1 }, "{name}");
            }
            // Beside the program and its data one word of a draw's state is another, item 1.
            for q in &back.pipes { assert_eq!(q.state.ispa, if ours { PLAIN } else { HELD }, "{name}") }
            for q in &back.pipes { println!("RIMPIC {name}: state {:08x?}", (q.state.ispctl, q.state.ispa, q.state.stencil, q.state.ed & !0xfff, q.state.outputs, q.state.varyings, q.state.item21)) }
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
            assert_eq!(crate::uireplay::only(&s, 0..many).unwrap().1, many, "{name}: what ui_replay asks of a job");
            println!("RIMPIC {name}: {} draws, {} buffers", back.draws.len(), s.bufs.len());
        }
        // And the pass that iOS had itself, step4c's last (submit 569, EQUAL): 7 draws, the last two its rims. The recorded job as it is, and the same pass with our two programs.
        let p = dumped("step4c/smelt-ui/last").unwrap();
        let mut own = library("4").unwrap();
        own.rims = true;
        let (pipes, mut u) = again(&p, Some(own), &(0..p.recs.len()).collect::<Vec<_>>());
        let rims: Vec<usize> = (0..u.draws.len()).filter(|&i| RIMS.iter().any(|x| side(&p.recs[u.draws[i].pipe]).starts_with(x.0))).collect();
        assert_eq!((u.draws.len(), &rims[..], u.width, u.height, u.format), (7, &[5, 6][..], 780, 1740, crate::uipass::BGRA8));
        let back = settle(&mut u);
        assert!(rims.iter().all(|&i| !back.contains(&u.draws[i].pipe) && u.pipes[u.draws[i].pipe].own.is_some()), "both keep the conditions");
        let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
        pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        assert_eq!((crate::uireplay::only(&p.s, 5..7).unwrap().1, crate::uireplay::only(&s, 5..7).unwrap().1), (7, 7), "what ui_replay asks of a job");
        let from = d.join("hybrid/shadow1/out/step4c/smelt-ui/last");
        for name in ["1-live-recorded", "2-ours-recorded"] {
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if name.contains("live") { for f in ["tri.cmd", "tri_va.bin"] { std::fs::copy(from.join(f), dir.join(f)).unwrap(); } } else { s.save_tri(&dir).unwrap() }
            std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
        }
        // Whose programs the two draws start, in either.
        for (s, ours) in [(&p.s, false), (&s, true)] {
            let q = multi::read(&|a, n| rd(s, a, n), STREAM).unwrap().pass;
            for &i in &rims {
                let t = q.pipes[q.draws[i].pipe].state;
                let e = rd(s, IND + 16 * (t.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|k| rd(s, at + 4 * k, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                let x = RIMS.iter().find(|x| side(&p.recs[p.draws[i]]).starts_with(x.0)).unwrap();
                assert_eq!((sha(&w), t.ispa), if ours { (x.2.to_string(), PLAIN) } else { (x.1.to_string(), HELD) }, "draw {i}");
                println!("RIMPIC recorded, {}: draw {i} starts {}, item 1 {:08x}", if ours { "ours" } else { "iOS's" }, &sha(&w)[..ID], t.ispa);
            }
        }
    }

    /// A block with the two addresses that iOS's edr_scale needs, of its tables of 32,768 halves in buffer 7: each word is what the vendor's program is told, the second 64 KiB on; a longer load than the buffer has is refused, and so is
    /// a buffer that the pass does not describe. No program of ours reads such a block yet.
    #[cfg(feature = "ui")] // the cache is, which passes recorded with our vertex programs need
    #[test]
    fn an_address_is_the_buffers_own() {
        let mut n = 0;
        for name in ["own10/smelt-ui/last", "kinds1/smelt-ui/last", "fen3/smelt-ui/last", "joint1/smelt-ui/last"] {
            let Some(p) = dumped(name) else { println!("SKIP: no {name}"); continue };
            let (_, ui) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
            let was = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
            for (d, r) in ui.draws.iter().zip(&was.draws).filter(|(d, _)| p.recs[d.pipe].fragment.as_ref().is_some_and(|f| f.name == "edr_scale_lph")) {
                let (described, push) = (&ui.pipes[d.pipe].push, r.push.as_ref().unwrap());
                let word = |binding, byte, len, high| BlockWord::Address { binding, byte, len, high };
                let two = |byte| [word(7, byte, 65536, false), word(7, byte, 65536, true)];
                let data = |block: Vec<BlockWord>| Data { at: 0, block, reg: 0, pair: None, noise: None, derives: false, numbers: vec![], format: None, stated: false };
                let block = [&[BlockWord::Bits(5)][..], &two(0), &[BlockWord::Bits(6)], &two(65536)].concat();
                let w = data(block).words(d, &ui, described, push).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!((w.len(), w[0], w[3]), (6, 5, 6));
                let b = d.buffers[&(Stage::Fragment, 7)];
                for (at, byte) in [(1, 0), (4, 65536)] {
                    let a = w[at] as u64 | (w[at + 1] as u64) << 32;
                    let there: Vec<u8> = (0..16).flat_map(|k| rd(&p.s, a + 0x1000 * k, 0x400).unwrap()).flat_map(|w| w.to_le_bytes()).collect();
                    assert!(there[..] == ui.buffers[b.buffer][b.offset as usize + byte..][..65536], "{name}: the table at {byte}");
                }
                let end = (ui.buffers[b.buffer].len() as u64 - b.offset) as u32;
                for (block, why) in [(word(7, end - 65532, 65536, false), "own-address: bytes"), (word(6, 0, 4, false), "own-address: nothing bound")] {
                    let e = data(vec![block]).words(d, &ui, described, push).unwrap_err();
                    assert!(e.contains(why), "{name}: {e}");
                }
                assert!(smelt_cmd::draws::commit_const_block(&crate::pvrtex::const_block(&two(0)), &|_| None).unwrap_err().contains("not known here"));
                n += 1;
            }
        }
        println!("ADDRESS: {n} draws");
        assert!(n > 0 || dumped("own10/smelt-ui/last").is_none());
    }

    /// The texel out of a rectangle (571d28) in recorded passes: with its switch the pipeline has our program, without it the vendor's, as one that was not read; its block is the draw's own rectangle and bias; the finished job is right
    /// by every check, and wrong with any word of the block another. No other pipeline is touched by the switch.
    #[cfg(feature = "ui")] // the cache is, which passes recorded with our vertex programs need
    #[test]
    fn the_texel_out_of_a_rectangle_is_ours() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no PVRSP") };
        let Some(reload) = Reload::read(&PathBuf::from(&d).join("hybrid/ui-refusals")) else { return println!("SKIP: no reload2.bin") };
        let (mut passes, mut jobs) = (0, 0);
        for name in ["own5/smelt-ui/equal-3", "sess2/smelt-ui/last", "sess12/smelt-ui/last", "sess15/smelt-ui/equal-4", "planes2/smelt-ui/equal-4", "step3k/smelt-ui/equal-4", "vtimes1/smelt-ui/equal-3", "turn5/smelt-ui/equal-3"] {
            let Some(p) = dumped(name) else { println!("SKIP: no {name}"); continue };
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let made = |on: bool| { let mut own = library("4").unwrap(); own.clamp = on; again(&p, Some(own), &order) };
            let ((_, off), (pipes, mut ui)) = (made(false), made(true));
            let k = (0..p.recs.len()).find(|&k| side(&p.recs[k]).starts_with(CLAMP.0)).unwrap();
            assert_eq!((off.pipes[k].told.clone(), ui.pipes[k].told.clone()), (Some(format!("{} vendor's:own-unseen", CLAMP.0)), Some(format!("{} ours", CLAMP.0))), "{name}");
            assert!(off.pipes.iter().zip(&ui.pipes).enumerate().all(|(i, (a, b))| i == k || a.told == b.told && a.own == b.own), "{name}: another pipeline changed");
            let o = ui.pipes[k].own.clone().unwrap();
            let data = &o.data.as_ref().unwrap().0;
            assert_eq!((data.block.len(), data.reg, data.pair, data.noise, data.derives, o.opaque, tile_word(&o.program.1)), (5, CLAMP_BLOCK_REG, Some((3, Some(0))), None, false, false, Some(2)), "{name}");
            assert!(settle(&mut ui).is_empty(), "{name}: the recorded draw fits");
            passes += 1;
            let i = ui.draws.iter().position(|x| x.pipe == k).unwrap();
            let b = |slot: u32| ui.draws[i].buffers[&(Stage::Fragment, slot)];
            let word = |slot: u32, at: usize| u32::from_le_bytes(*ui.buffers[b(slot).buffer][b(slot).offset as usize + at..].first_chunk().unwrap());
            let want = [word(1, 192), word(1, 196), word(1, 200), word(1, 204), word(2, 0)];
            println!("CLAMP {name}: the rectangle {:?}, the bias {}, of a {}x{} texture, format {}", want[..4].iter().map(|w| f32::from_bits(*w)).collect::<Vec<_>>(), f32::from_bits(want[4]),
                ui.textures[ui.draws[i].textures[&(Stage::Fragment, 3)]].width, ui.textures[ui.draws[i].textures[&(Stage::Fragment, 3)]].height, ui.textures[ui.draws[i].textures[&(Stage::Fragment, 3)]].format);
            let job = match build(&p.base, &pipes, &ui, Some(&reload)) { Ok(j) => j, Err(e) => { println!("CLAMP {name}: no job here: {}", e.chars().take(120).collect::<String>()); continue } };
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let right = |s: &Snapshot| pass_check(&p.base, s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc));
            right(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let words = back.draws[i].push.as_ref().unwrap()[data.at..data.end()].to_vec();
            assert_eq!(words[..5], want, "{name}: the draw's own rectangle and bias");
            for k in 0..words.len() {
                let mut t = s.clone();
                let mut n = 0;
                for b in &mut t.bufs { for i in 0..(b.words.len() + 1).saturating_sub(words.len()) { if b.words[i..i + words.len()] == words[..] { b.words[i + k] ^= 4; n += 1 } } }
                assert!(n > 0 && right(&t).is_err(), "{name}: word {k} another, {n} places");
            }
            jobs += 1;
        }
        println!("CLAMP: {passes} recorded passes, {jobs} jobs right");
        assert!(passes == 0 || jobs > 0, "no pass with it can be made here");
    }

    /// iOS's edr_scale in recorded passes: with its switch the pipeline has our program, without it not; its block has the draw's three numbers and where the two tables lie; the finished job is right by every check, and wrong
    /// with another address or number. A noise of another format, or a buffer that ends before the second table does, has the vendor's program back.
    #[cfg(feature = "ui")] // the cache is, which passes recorded with our vertex programs need
    #[test]
    fn the_edr_scale_is_ours_with_its_tables() {
        let Ok(d) = std::env::var("PVRSP") else { return println!("SKIP: no PVRSP") };
        let Some(reload) = Reload::read(&PathBuf::from(&d).join("hybrid/ui-refusals")) else { return println!("SKIP: no reload2.bin") };
        let (mut passes, mut jobs) = (0, 0);
        for name in ["own10/smelt-ui/last", "cache1/smelt-ui/equal-4", "joint1/smelt-ui/last", "kinds1/smelt-ui/last", "fen3/smelt-ui/last"] {
            let Some(p) = dumped(name) else { println!("SKIP: no {name}"); continue };
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let made = |on: bool| { let mut own = library("4").unwrap(); own.edr = on; again(&p, Some(own), &order) };
            let of = |ui: &Ui| ui.pipes.iter().position(|q| q.told.as_deref().is_some_and(|t| t.starts_with(EDR.0)));
            let (_, off) = made(false);
            let Some(k) = of(&off) else { println!("EDR {name}: none here"); continue };
            assert_eq!(off.pipes[k].told, Some(format!("{} vendor's:own-edr", EDR.0)), "{name}");
            let (pipes, mut ui) = made(true);
            assert_eq!((of(&ui), ui.pipes[k].told.as_deref()), (Some(k), Some(&*format!("{} ours", EDR.0))), "{name}");
            let o = ui.pipes[k].own.clone().unwrap();
            let data = &o.data.as_ref().unwrap().0;
            assert_eq!((data.block.len(), data.reg, data.pair, data.noise, data.format, data.derives, o.opaque, o.entry.1[2]), (8, 2, Some((9, None)), None, Some(80), false, false, 0x1000_0201), "{name}");
            assert!(!settle(&mut ui).contains(&k), "{name}: every recorded draw fits");
            passes += 1;
            let i = ui.draws.iter().position(|x| x.pipe == k).unwrap();
            let (x, b) = (ui.draws[i].clone(), |slot: u32| ui.draws[i].buffers[&(Stage::Fragment, slot)]);
            let half = |slot: u32, at: usize| f32::from_bits(smelt_cmd::draws::half_to_f32(u16::from_le_bytes(*ui.buffers[b(slot).buffer][b(slot).offset as usize + at..].first_chunk().unwrap())));
            println!("EDR {name}: draw {i} of {}, scales {} {}, noise {}, scissor {:?}", ui.draws.len(), half(1, 0), half(1, 2), half(5, 0), x.scissor);
            // For the picture package (`pvr/sh/genedrpic.py`): iOS's numbers, tables and noise, the texels out of the recorded job's memory (here they are made up).
            if let Ok(to) = std::env::var("EDR_OUT") {
                let was = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
                let at = ui.pipes[k].push.fields.iter().find(|f| f.kind == Kind::Texture { slot: 9 }).unwrap().offset as usize / 4;
                let e = rd(&p.s, IMAGES + 0x20 * was.draws[i].push.as_ref().unwrap()[at] as u64, 8).unwrap();
                let noise: Vec<u8> = rd(&p.s, e[2] as u64 | ((e[3] & 0xff) as u64) << 32, 1024).unwrap().iter().flat_map(|w| w.to_le_bytes()).collect();
                let tables = &ui.buffers[b(7).buffer][b(7).offset as usize..][..131072];
                let file = |what: &str| PathBuf::from(&to).join(format!("{}-{what}", name.split('/').next().unwrap()));
                std::fs::write(file("noise.bgra"), noise).unwrap();
                std::fs::write(file("tables.bin"), tables).unwrap();
                std::fs::write(file("numbers.txt"), format!("{} {} {}\nentry {e:08x?}\n", half(1, 0), half(1, 2), half(5, 0))).unwrap();
            }
            // Another format of the noise; tables that end too early.
            let t = x.textures[&(Stage::Fragment, 9)];
            let mut u = ui.clone();
            (u.textures[t].format, u.textures[t].word) = (70, 70 << 16);
            assert!(settle(&mut u).contains(&k) && u.pipes[k].told.as_deref() == Some(&*format!("{} vendor's:own-texture", EDR.0)), "{name}: RGBA8");
            let mut u = ui.clone();
            let end = b(7).offset as usize + 2 * 65536 - 2;
            Arc::make_mut(&mut u.buffers[b(7).buffer]).truncate(end);
            assert!(build(&p.base, &pipes, &u, Some(&reload)).is_err_and(|e| e.contains("own-address")), "{name}: short tables");
            assert!(settle(&mut u).contains(&k) && u.pipes[k].told.as_deref() == Some(&*format!("{} vendor's:own-address", EDR.0)), "{name}: short tables");
            // The job, where this pass can be made on the Mac at all.
            let job = match build(&p.base, &pipes, &ui, Some(&reload)) { Ok(j) => j, Err(e) => { println!("EDR {name}: no job here: {}", e.chars().take(120).collect::<String>()); continue } };
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            let right = |s: &Snapshot| pass_check(&p.base, s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc));
            right(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
            // Its eight words, found in the job by the words themselves, and each of them another.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let words = back.draws[i].push.as_ref().unwrap()[data.at..data.at + 8].to_vec();
            let a = |k: usize| words[k] as u64 | (words[k + 1] as u64) << 32;
            assert_eq!((words[0], words[1], a(4) - a(2), words[6], words[7]), (half(5, 0).to_bits(), 0x38d1_c000, 65536, half(1, 0).to_bits(), half(1, 2).to_bits()), "{name}");
            for k in 0..8 {
                let mut t = s.clone();
                let mut n = 0;
                for b in &mut t.bufs { for i in 0..b.words.len().saturating_sub(7) { if b.words[i..i + 8] == words[..] { b.words[i + k] ^= 4; n += 1 } } }
                assert!(n > 0 && right(&t).is_err(), "{name}: word {k} another, {n} places");
            }
            jobs += 1;
        }
        println!("EDR: {passes} recorded passes, {jobs} jobs right");
        assert!(passes == 0 || jobs > 0, "no pass with edr_scale can be made here");
    }

    /// Four jobs for the phone, iOS off, out of a83ae635496fe01cf's table (`pvr/sh/genlumapic.py`): 16 draws of iOS's luma_boost over noise, each with constants and one of three curves. The first of them alone with iOS's
    /// program and then with ours, then all of them with iOS's and with ours. The pipeline is the phone's (its cache), the vertex program the vendor's. `SMELT_LUMAPIC` names the folder.
    #[cfg(feature = "ui")]
    #[test]
    fn jobs_of_the_luma_boost_for_the_phone() {
        let Ok(to) = std::env::var("SMELT_LUMAPIC") else { return println!("SKIP: no SMELT_LUMAPIC") };
        let to = PathBuf::from(to);
        let file = |n: &str| std::fs::read(to.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let d = PathBuf::from(std::env::var("PVRSP").unwrap());
        // own10's pass lends its base, a draw's form, its samplers and the curve's texture.
        let p = dumped("own10/smelt-ui/last").unwrap();
        let (_, from) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
        let like = from.draws.iter().find(|d| d.textures.get(&(Stage::Fragment, 3)).is_some_and(|t| from.textures[*t].format == CURVE_FORMAT)).unwrap().clone();
        let curve = from.textures[like.textures[&(Stage::Fragment, 3)]].clone();
        assert_eq!((like.count, like.index.is_some(), curve.format, curve.width, curve.height, curve.bytes.len()), (6, true, 10, 128, 1, 128));
        let reload = Reload::read(&d.join("hybrid/ui-refusals")).expect("reload2.bin");
        let kept = crate::uicache::kept_compiles(&d.join("uicache3"));
        let (blocks, curves) = (file("blocks.bin"), file("curves.bin"));
        let lines: Vec<Vec<String>> = String::from_utf8(file("draws.txt")).unwrap().lines().map(|l| l.split_whitespace().map(String::from).collect()).collect();
        assert_eq!((blocks.len(), curves.len(), lines.len(), file("before.bgra").len()), (16 * 256, 3 * 128, 16, 4 * 780 * 1740));
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        for (name, ours, many) in [("1-live-one", false, 1), ("2-ours-one", true, 1), ("3-live", false, 16), ("4-ours", true, 16)] {
            let mut pipes = Pipes::default();
            if ours { let mut o = library("4").unwrap(); o.luma = true; pipes.own = Some(o) }
            let (rec, push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(LUMA.0).then_some((r, p, f)) }).expect("not in the cache");
            assert_eq!((rec.colors.clone(), rec.write_masks.clone(), rec.depth_pixel_format, rec.stencil_pixel_format), (vec![(0, 80), (1, 115), (2, 55)], vec![(0, 15), (1, 0), (2, 0)], 0, 0));
            let mut pipe = pipes.add(f, push).unwrap();
            if ours { replace(&mut pipes, &mut pipe, &rec) }
            assert_eq!((pipe.colour0, pipe.own.is_some(), pipe.told.as_deref()), (Some(2), ours, ours.then_some(&*format!("{} ours", LUMA.0))));
            let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
            let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
            let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
            let (one, straight) = (bind(floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.], 0x100)), bind(floats(&[1., 1., 0., 0.], 0x40)));
            let index = bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect());
            let list: Vec<Draw> = lines[..many].iter().map(|l| {
                let n = |i: usize| l[i].parse::<u32>().unwrap();
                let mut corners = vec![];
                for c in 0..4usize {
                    let (x, y) = (c & 1, c >> 1);
                    corners.extend(floats(&[[-1., 1.][x], [1., -1.][y], 0., 1., x as f32, y as f32], 48));
                }
                let mut d = like.clone();
                (d.pipe, d.index, d.scissor) = (0, Some((index, 16)), Rect { x: n(0), y: n(1), w: n(2), h: n(3) });
                d.viewport = (780, 1740);
                d.buffers = BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight), ((Stage::Fragment, 1), bind(blocks[256 * n(5) as usize..][..256].to_vec()))]);
                assert!(pipe.push.fields.iter().all(|f| match f.kind { Kind::Buffer { slot, .. } => f.stage != Stage::Fragment || slot == 1, Kind::Texture { slot } => slot == 3, Kind::Sampler { .. } => false, _ => true }), "it wants more");
                (d.textures, d.samplers) = (BTreeMap::from([((Stage::Fragment, 3), n(4) as usize)]), BTreeMap::new());
                d
            }).collect();
            let mut u = from.clone();
            (u.pipes, u.draws, u.buffers, u.load, u.textures) = (vec![pipe], list, buffers, true, curves.chunks(128).map(|c| crate::uipass::Texture { bytes: Arc::new(c.to_vec()), ..curve.clone() }).collect());
            assert_eq!((u.width, u.height, u.format, u.undefined), (780, 1740, crate::uipass::BGRA8, false));
            assert!(settle(&mut u).is_empty(), "{name}: every curve fits");
            assert_eq!((laid(&u), draws(&u)), (None, if ours { many } else { 0 }), "{name}");
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // Whose programs the draws start, read back out of the job.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let started = |q: &multi::Pipeline| {
                let e = rd(&s, IND + 16 * (q.state.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(&s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|i| rd(&s, at + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                sha(&w)
            };
            assert_eq!(back.draws.len(), many, "{name}");
            for d in &back.draws { assert_eq!(started(&back.pipes[d.pipe]), if ours { LUMA.2 } else { LUMA.1 }, "{name}") }
            // Beside the program and its data nothing of a draw's state is another: the state is the vendor's with both programs, that of programs without a discard.
            assert!(back.pipes.iter().all(|q| q.state.ispa == PLAIN), "{name}");
            for q in &back.pipes { println!("LUMAPIC {name}: state {:08x?}", (q.state.ispctl, q.state.ispa, q.state.stencil, q.state.ed & !0xfff, q.state.outputs, q.state.varyings, q.state.item21)) }
            // The curve's own sampler, made in the shader, is the one that iOS's recorded pass had.
            let was = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
            let nth = from.draws.iter().position(|d| d.textures == like.textures && d.pipe == like.pipe).unwrap();
            let want = made_sampler(&from.pipes[like.pipe].push, was.draws[nth].push.as_ref().unwrap()).and_then(|a| rd(&p.s, a, 4)).unwrap();
            let has: Vec<Vec<u32>> = back.draws.iter().filter_map(|d| made_sampler(&u.pipes[0].push, d.push.as_ref()?)).map(|a| rd(&s, a, 4).unwrap()).collect();
            assert!(has.len() == many && has.iter().all(|w| *w == want), "{name}: samplers {has:08x?}, iOS's {want:08x?}");
            println!("LUMAPIC {name}: the curve's sampler {want:08x?}");
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
            assert_eq!(crate::uireplay::only(&s, 0..many).unwrap().1, many, "{name}: what ui_replay asks of a job");
            println!("LUMAPIC {name}: {} draws, {} buffers", back.draws.len(), s.bufs.len());
        }
    }

    /// The same for iOS's edr_scale (`pvr/sh/genedrpic.py`): each draw with numbers, tables and a noise of its own. `SMELT_EDRPIC` names the folder.
    #[cfg(feature = "ui")]
    #[test]
    fn jobs_of_the_edr_scale_for_the_phone() {
        let Ok(to) = std::env::var("SMELT_EDRPIC") else { return println!("SKIP: no SMELT_EDRPIC") };
        let to = PathBuf::from(to);
        let file = |n: &str| std::fs::read(to.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let d = PathBuf::from(std::env::var("PVRSP").unwrap());
        // own10's pass lends its base, a draw's form, its sampler and the noise's texture.
        let p = dumped("own10/smelt-ui/last").unwrap();
        let (_, from) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
        let like = from.draws.iter().find(|d| d.textures.contains_key(&(Stage::Fragment, 9)) && d.buffers.contains_key(&(Stage::Fragment, 7))).unwrap().clone();
        let noise = from.textures[like.textures[&(Stage::Fragment, 9)]].clone();
        assert_eq!((like.count, like.index.is_some(), noise.format, noise.width, noise.height, noise.bytes.len()), (6, true, 80, 32, 32, 4096));
        let reload = Reload::read(&d.join("hybrid/ui-refusals")).expect("reload2.bin");
        let kept = crate::uicache::kept_compiles(&d.join("uicache3"));
        let (blocks, tables, noises) = (file("blocks.bin"), file("tables.bin"), file("noises.bin"));
        let lines: Vec<Vec<String>> = String::from_utf8(file("draws.txt")).unwrap().lines().map(|l| l.split_whitespace().map(String::from).collect()).collect();
        assert_eq!((blocks.len(), tables.len(), noises.len(), lines.len(), file("before.bgra").len()), (16 * 256, 3 * 131072, 2 * 4096, 16, 4 * 780 * 1740));
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        for (name, ours, many) in [("1-live-one", false, 1), ("2-ours-one", true, 1), ("3-live", false, 16), ("4-ours", true, 16)] {
            let mut pipes = Pipes::default();
            if ours { let mut o = library("4").unwrap(); o.edr = true; pipes.own = Some(o) }
            let (rec, push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(EDR.0).then_some((r, p, f)) }).expect("not in the cache");
            assert_eq!((rec.colors.clone(), rec.write_masks.clone(), rec.depth_pixel_format, rec.stencil_pixel_format), (vec![(0, 80), (1, 115), (2, 55)], vec![(0, 15), (1, 0), (2, 0)], 0, 0));
            let mut pipe = pipes.add(f, push).unwrap();
            if ours { replace(&mut pipes, &mut pipe, &rec) }
            assert_eq!((pipe.colour0, pipe.own.is_some(), pipe.told.as_deref()), (Some(2), ours, ours.then_some(&*format!("{} ours", EDR.0))));
            let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
            let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
            let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
            let (one, straight) = (bind(floats(&[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.], 0x100)), bind(floats(&[1., 1., 0., 0.], 0x40)));
            let of: Vec<_> = tables.chunks(131072).map(|t| bind(t.to_vec())).collect();
            let index = bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect());
            let list: Vec<Draw> = lines[..many].iter().map(|l| {
                let n = |i: usize| l[i].parse::<u32>().unwrap();
                let mut corners = vec![];
                for c in 0..4usize {
                    let (x, y) = (c & 1, c >> 1);
                    corners.extend(floats(&[[-1., 1.][x], [1., -1.][y], 0., 1., x as f32, y as f32], 48));
                }
                let mut d = like.clone();
                (d.pipe, d.index, d.scissor) = (0, Some((index, 16)), Rect { x: n(0), y: n(1), w: n(2), h: n(3) });
                d.viewport = (780, 1740);
                d.buffers = BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight), ((Stage::Fragment, 1), bind(blocks[256 * n(6) as usize..][..128].to_vec())), ((Stage::Fragment, 5), bind(blocks[256 * n(6) as usize + 128..][..128].to_vec())), ((Stage::Fragment, 7), of[n(4) as usize])]);
                assert!(pipe.push.fields.iter().all(|f| match f.kind { Kind::Buffer { slot, .. } => f.stage != Stage::Fragment || [1, 5, 7].contains(&slot), Kind::Texture { slot } => slot == 9, Kind::Sampler { .. } => false, _ => true }), "it wants more");
                (d.textures, d.samplers) = (BTreeMap::from([((Stage::Fragment, 9), n(5) as usize)]), BTreeMap::new());
                d
            }).collect();
            let mut u = from.clone();
            (u.pipes, u.draws, u.buffers, u.load, u.textures) = (vec![pipe], list, buffers, true, noises.chunks(4096).map(|c| crate::uipass::Texture { bytes: Arc::new(c.to_vec()), ..noise.clone() }).collect());
            assert_eq!((u.width, u.height, u.format, u.undefined), (780, 1740, crate::uipass::BGRA8, false));
            assert!(settle(&mut u).is_empty(), "{name}: every noise and table fits");
            assert_eq!((laid(&u), draws(&u)), (None, if ours { many } else { 0 }), "{name}");
            let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
            // Whose programs the draws start, read back out of the job.
            let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
            let started = |q: &multi::Pipeline| {
                let e = rd(&s, IND + 16 * (q.state.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(&s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|i| rd(&s, at + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                sha(&w)
            };
            assert_eq!(back.draws.len(), many, "{name}");
            for d in &back.draws { assert_eq!(started(&back.pipes[d.pipe]), if ours { EDR.2 } else { EDR.1 }, "{name}") }
            // Beside the program and its data nothing of a draw's state is another: the state is the vendor's with both programs, that of programs without a discard.
            assert!(back.pipes.iter().all(|q| q.state.ispa == PLAIN), "{name}");
            for q in &back.pipes { println!("EDRPIC {name}: state {:08x?}", (q.state.ispctl, q.state.ispa, q.state.stencil, q.state.ed & !0xfff, q.state.outputs, q.state.varyings, q.state.item21)) }
            // The noise's own sampler, made in the shader, is the one that iOS's recorded pass had.
            let was = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
            let nth = from.draws.iter().position(|d| d.textures == like.textures && d.pipe == like.pipe).unwrap();
            let want = made_sampler(&from.pipes[like.pipe].push, was.draws[nth].push.as_ref().unwrap()).and_then(|a| rd(&p.s, a, 4)).unwrap();
            let has: Vec<Vec<u32>> = back.draws.iter().filter_map(|d| made_sampler(&u.pipes[0].push, d.push.as_ref()?)).map(|a| rd(&s, a, 4).unwrap()).collect();
            assert!(has.len() == many && has.iter().all(|w| *w == want), "{name}: samplers {has:08x?}, iOS's {want:08x?}");
            println!("EDRPIC {name}: the noise's sampler {want:08x?}");
            let dir = to.join("jobs").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            s.save_tri(&dir).unwrap();
            std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
            assert_eq!(crate::uireplay::only(&s, 0..many).unwrap().1, many, "{name}: what ui_replay asks of a job");
            println!("EDRPIC {name}: {} draws, {} buffers", back.draws.len(), s.bufs.len());
        }
    }

    /// Six jobs for the phone, iOS off, out of a83ae635496fe01cf's tables (`pvr/sh/gentwopic.py`): 571d28 (`a`) and 35d78b (`b`), each 16 draws over noise with iOS's own program, the first of them alone with ours, and all with ours.
    /// The pipelines are the phone's (its cache), the vertex program the vendor's; the sampler that goes between a texture's levels is iOS's own, out of a recorded job's arrays. `SMELT_TWOPIC` names the folder.
    #[cfg(feature = "ui")]
    #[test]
    fn jobs_of_two_textures_for_the_phone() {
        let Ok(to) = std::env::var("SMELT_TWOPIC") else { return println!("SKIP: no SMELT_TWOPIC") };
        let to = PathBuf::from(to);
        let file = |n: &str| std::fs::read(to.join(n)).unwrap_or_else(|e| panic!("{n}: {e}"));
        let d = PathBuf::from(std::env::var("PVRSP").unwrap());
        // own10's pass lends its base and size; two recorded passes of 571d28 the textures' words and the sampler without levels.
        let p = dumped("own10/smelt-ui/last").unwrap();
        let (_, from) = again(&p, None, &(0..p.recs.len()).collect::<Vec<_>>());
        let like = from.draws.iter().find(|d| d.scissor == Rect { x: 0, y: 0, w: 780, h: 1740 } && d.index.is_some() && d.count == 6).unwrap().clone();
        let lent = |name: &str, format: u32| {
            let q = dumped(name).unwrap();
            let (_, u) = again(&q, None, &(0..q.recs.len()).collect::<Vec<_>>());
            let t = u.textures[u.draws[0].textures[&(Stage::Fragment, 3)]].clone();
            assert_eq!((t.format, t.word >> 16, t.width, t.height, t.levels), (format, format, 42, 46, 1), "{name}");
            (t, u.samplers[u.draws[0].samplers[&(Stage::Fragment, 0)]].clone())
        };
        let ((bgra, plain), (half, _)) = (lent("own5/smelt-ui/equal-3", 80), lent("planes2/smelt-ui/equal-4", 115));
        let arrays = Snapshot::load_tri(&d.join("hybrid/shadow1/out/all1/smelt-ui/last")).unwrap();
        let entries = SAMPLER_ARRAYS.map(|a| <[u32; 4]>::try_from(rd(&arrays, a + 0x10 * 0xf16, 4).unwrap()).unwrap());
        assert_eq!(entries[0], [0xfe00_0fff, 0x0012_551f, 0, 0]);
        println!("TWOPIC samplers: with levels {entries:08x?}, without {:08x?}", plain.entries);
        let samplers = vec![crate::uipass::Sampler { entries, word: 6 }, plain];
        let reload = Reload::read(&d.join("hybrid/ui-refusals")).expect("reload2.bin");
        let kept = crate::uicache::kept_compiles(&d.join("uicache3"));
        // The textures, all levels' rows one behind the other: `gentwopic.py`'s TEX.
        let (bytes, mut at) = (file("textures.bin"), 0);
        let textures: Vec<crate::uipass::Texture> = [(&bgra, 224, 112, 4, 4), (&bgra, 42, 46, 1, 4), (&half, 42, 46, 1, 8)].into_iter().map(|(t, width, height, levels, bpp)| {
            let n = crate::uimips::rows_bytes(width, height, levels, bpp) as usize;
            at += n;
            crate::uipass::Texture { width, height, levels, bytes: Arc::new(bytes[at - n..at].to_vec()), ..t.clone() }
        }).collect();
        assert_eq!((at, file("before.bgra").len()), (bytes.len(), 4 * 780 * 1740));
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        // 35d78b is on no list and leaves a rounding out as iOS's live program does: level 5 alone takes it.
        for (table, id, theirs, colours, level) in [("a", CLAMP.0, CLAMP.1, 2, "4"), ("b", "f9a369e3", "", 3, "5")] {
            let blocks = file(&format!("{table}.bin"));
            let lines: Vec<Vec<String>> = String::from_utf8(file(&format!("{table}.txt"))).unwrap().lines().map(|l| l.split_whitespace().map(String::from).collect()).collect();
            assert_eq!((blocks.len(), lines.len()), (16 * 512, 16));
            let mut ran = vec![];
            for (name, ours, many) in [("1-live", false, 16), ("2-ours-one", true, 1), ("3-ours", true, 16)] {
                let name = format!("{table}{name}");
                let mut pipes = Pipes::default();
                if ours { let mut o = library(level).unwrap(); o.clamp = true; pipes.own = Some(o) }
                let (rec, push, f) = kept.iter().find_map(|(key, f)| { let (r, p) = pipelines(&format!("pipelines {key}\ntextures ")).pop()?; side(&r).starts_with(id).then_some((r, p, f)) }).expect("not in the cache");
                assert_eq!((rec.colors.len(), rec.colors[0], rec.blends.len(), rec.depth_pixel_format, rec.stencil_pixel_format), (colours, (0, 80), 0, 0, 0), "{name}");
                assert!(rec.write_masks.iter().all(|m| m.1 == if m.0 == 0 { 15 } else { 0 }), "{name}: {:?}", rec.write_masks);
                let mut pipe = pipes.add(f, push).unwrap();
                if ours { replace(&mut pipes, &mut pipe, &rec) }
                assert_eq!((pipe.colour0, pipe.own.is_some(), pipe.told.as_deref()), (Some(2), ours, ours.then_some(&*format!("{id} ours"))), "{name}");
                assert!(pipe.push.fields.iter().all(|f| match f.kind { Kind::Buffer { slot, .. } => f.stage != Stage::Fragment || [1, 2].contains(&slot), Kind::Texture { slot } => slot == 3, Kind::Sampler { slot } => slot == 0, Kind::ConstexprSampler => false, _ => true }), "{name}: it wants more");
                let mut buffers: Vec<Arc<Vec<u8>>> = vec![];
                let mut bind = |v: Vec<u8>| { buffers.push(Arc::new(v)); crate::uipass::Bind { buffer: buffers.len() - 1, offset: 0 } };
                let floats = |x: &[f32], n: usize| { let mut v: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect(); v.resize(n.max(v.len()), 0); v };
                let (one, straight) = (bind(floats(&[2. / 780., 0., 0., 0., 0., -2. / 1740., 0., 0., 0., 0., 0., 0., -1., 1., 0., 1.], 0x100)), bind(floats(&[1., 1., 0., 0.], 0x40)));
                let index = bind([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect());
                let list: Vec<Draw> = lines[..many].iter().map(|l| {
                    let n = |i: usize| l[i].parse::<u32>().unwrap();
                    let uv: Vec<f32> = l[4..8].iter().map(|w| f32::from_bits(u32::from_str_radix(w, 16).unwrap())).collect();
                    let mut corners = vec![];
                    for c in 0..4usize {
                        let (x, y) = (c & 1, c >> 1);
                        // The quad ends where its cell does, and so do its coordinates.
                        corners.extend(floats(&[(n(0) + x as u32 * n(2)) as f32, (n(1) + y as u32 * n(3)) as f32, 1., 1., uv[2 * x], uv[1 + 2 * y]], 48));
                    }
                    let b = 512 * n(10) as usize;
                    let mut d = like.clone();
                    (d.pipe, d.index, d.scissor) = (0, Some((index, 16)), Rect { x: n(0), y: n(1), w: n(2), h: n(3) });
                    d.viewport = (780, 1740);
                    d.buffers = BTreeMap::from([((Stage::Vertex, 1), bind(corners)), ((Stage::Vertex, 2), one), ((Stage::Vertex, 3), straight), ((Stage::Fragment, 1), bind(blocks[b..b + 256].to_vec())), ((Stage::Fragment, 2), bind(blocks[b + 256..b + 512].to_vec()))]);
                    (d.textures, d.samplers) = (BTreeMap::from([((Stage::Fragment, 3), n(8) as usize)]), BTreeMap::from([((Stage::Fragment, 0), n(9) as usize)]));
                    d
                }).collect();
                let mut u = from.clone();
                (u.pipes, u.draws, u.buffers, u.load, u.textures, u.samplers) = (vec![pipe], list, buffers, true, textures.clone(), samplers.clone());
                assert_eq!((u.width, u.height, u.format, u.undefined), (780, 1740, crate::uipass::BGRA8, false));
                assert!(settle(&mut u).is_empty(), "{name}: every texture and sampler fits");
                assert_eq!((laid(&u), draws(&u)), (None, if ours { many } else { 0 }), "{name}");
                let job = build(&p.base, &pipes, &u, Some(&reload)).unwrap();
                let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
                pass_check(&p.base, &s, &job, &u, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
                let back = multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass;
                assert_eq!((back.draws.len(), back.pipes.len(), back.pipes[0].state.ispa), (many, 1, PLAIN), "{name}");
                let e = rd(&s, IND + 16 * (back.pipes[0].state.ed & 0xfff) as u64, 1).unwrap()[0];
                let at = USC + ((rd(&s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0] as u64) << 2);
                let w: Vec<u32> = (0..0x1000).map_while(|i| rd(&s, at + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect();
                if ours { assert_eq!(sha(&w), sha(&u.pipes[0].own.as_ref().unwrap().program.1), "{name}") } else if !theirs.is_empty() { assert_eq!(sha(&w), theirs, "{name}") }
                println!("TWOPIC {name}: {many} draws start {}, {} words, state {:08x?}, {} buffers", &sha(&w)[..16], w.len(), (back.pipes[0].state.ispctl, back.pipes[0].state.ispa, back.pipes[0].state.outputs, back.pipes[0].state.varyings, back.pipes[0].state.item21), s.bufs.len());
                ran.push(sha(&w));
                assert_eq!(crate::uireplay::only(&s, 0..many).unwrap().1, many, "{name}: what ui_replay asks of a job");
                let dir = to.join("jobs").join(&name);
                std::fs::create_dir_all(&dir).unwrap();
                s.save_tri(&dir).unwrap();
                std::fs::write(dir.join("before.bgra"), file("before.bgra")).unwrap();
            }
            assert!(ran[0] != ran[1] && ran[1] == ran[2], "{table}");
        }
    }

    /// A pass with a texture ours is not for keeps the vendor's program for that pipeline, whole: its job is then the vendor's in every draw and every word of state but for where blocks lie.
    #[test]
    fn a_draw_ours_does_not_fit_has_the_vendors_program() {
        for (name, id) in [("fen2/smelt-ui/last", "d41429c4"), ("step3/smelt-ui/into-2", "35249862"), ("step3/smelt-ui/into-2", "8d5831af")] {
            let (Some(p), Some(own)) = (dumped(name), library("4")) else { println!("SKIP: no {name}"); continue };
            let order: Vec<usize> = (0..p.recs.len()).collect();
            let ((vp, vu), (op, ou)) = (again(&p, None, &order), again(&p, Some(own), &order));
            let k = ou.pipes.iter().position(|q| q.told.as_deref() == Some(&format!("{id} ours"))).unwrap();
            let mut u = ou.clone();
            assert!(settle(&mut u).is_empty() && u.pipes.iter().zip(&ou.pipes).all(|(a, b)| a.own == b.own), "{name}: all fit");
            let d = u.draws.iter().rposition(|d| d.pipe == k).unwrap();
            let Some((data, _)) = ou.pipes[k].own.as_ref().unwrap().data.clone() else { panic!("{id}") };
            let Some((slot, _)) = data.pair else {
                println!("OWN {name}: {id} has no texture: nothing can misfit");
                continue;
            };
            let t = u.draws[d].textures[&(Stage::Fragment, slot)];
            let was = (u.textures[t].format, u.textures[t].word);
            (u.textures[t].format, u.textures[t].word) = (542, 542 << 16);
            let left = settle(&mut u);
            assert!(left.contains(&k) && u.pipes[k].own.is_none() && u.pipes[k].told.as_deref() == Some(&format!("{id} vendor's:own-texture")), "{name}: {left:?}");
            assert!(ou.pipes.iter().enumerate().all(|(i, q)| left.contains(&i) || q.own == u.pipes[i].own), "the others keep theirs");
            // With the texture as it was, the job builds and passes the check, and those draws are the vendor's.
            (u.textures[t].format, u.textures[t].word) = was;
            let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
            let reload = Reload(BTreeMap::from([((80, 0), vec![2; 19]), ((80, 2), vec![2; 18])]));
            let job = |pipes: &Pipes, ui: &Ui| {
                let job = build(&p.base, pipes, ui, Some(&reload)).unwrap_or_else(|e| panic!("{name}: {e}"));
                let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
                pass_check(&p.base, &s, &job, ui, pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap_or_else(|e| panic!("{name}: {e}"));
                (multi::read(&|a, n| rd(&s, a, n), STREAM).unwrap().pass, s)
            };
            let ((a, sa), (b, sb)) = (job(&vp, &vu), job(&op, &u));
            // A program from its start on, up to its end word.
            let program = |s: &Snapshot, w: u32| (0..0x1000).map_while(|i| rd(s, USC + ((w as u64) << 2) + 4 * i, 1)).map(|w| w[0]).scan(false, |done, w| { let go = !*done; *done = w == END; go.then_some(w) }).collect::<Vec<_>>();
            for (n, (x, y)) in a.draws.iter().zip(&b.draws).enumerate().filter(|(n, _)| left.contains(&u.draws[*n].pipe)) {
                let whole = |q: &multi::Pipeline| {
                    let mut q = q.clone();
                    let lits: Vec<_> = q.shared_dma.iter().chain(&q.frag_dma).map(|d| if let Src::Lit(i) = d.src { Some(q.lits[i].clone()) } else { None }).collect();
                    for d in q.shared_dma.iter_mut().chain(&mut q.frag_dma) { if let Src::Lit(i) = &mut d.src { *i = 0 } }
                    (q.state.ed, q.shared[0], q.vertex[2]) = (q.state.ed & !0xfff, 0, 0);
                    for u in [&mut q.shared_usc, &mut q.frag_usc].into_iter().flatten() { u[0] = 0 }
                    q.lits.clear();
                    // The vertex program's start ends its data: its address, and a word that says how it runs.
                    let n = q.vertex_data.len();
                    q.vertex_data[n - 2] = 0;
                    (q, lits)
                };
                let vertex = |q: &multi::Pipeline| q.vertex_data[q.vertex_data.len() - 2];
                let (v, w) = (program(&sa, vertex(&a.pipes[x.pipe])), program(&sb, vertex(&b.pipes[y.pipe])));
                assert!(v == w && v.last() == Some(&END) && v.len() > 20, "{name}: draw {n}: another vertex program");
                let fragment = |s: &Snapshot, q: &multi::Pipeline| { let e = rd(s, IND + 16 * (q.state.ed & 0xfff) as u64, 1).unwrap()[0]; program(s, rd(s, PDS + (((e & !(1 << 31)) as u64) << 4), 1).unwrap()[0]) };
                let (v, w) = (fragment(&sa, &a.pipes[x.pipe]), fragment(&sb, &b.pipes[y.pipe]));
                assert!(v == w && v.last() == Some(&END) && v.len() > 20, "{name}: draw {n}: another fragment program");
                assert_eq!((&x.push, whole(&a.pipes[x.pipe])), (&y.push, whole(&b.pipes[y.pipe])), "{name}: draw {n}");
            }
            println!("OWN {name}: {} pipelines of ours give way to the vendor's, {id} among them", left.len());
        }
    }

    /// Every program of ours placed for its live pipeline of the cache, as a run does it. With SMELT_OWN_WORDS each word that depends on the fragment program goes to that file, for
    /// `pvr/tools/learn/wordcheck.py`, which holds them against captures.
    #[cfg(feature = "ui")] // `uicache` is
    #[test]
    fn every_program_of_ours_is_placed_for_its_live_pipeline() {
        let (Some(mut own), Ok(d)) = (library("4"), std::env::var("PVRSP")) else { return println!("SKIP: no PVRSP") };
        let files = crate::uicache::kept_compiles(&std::path::Path::new(&d).join("uicache3"));
        if files.is_empty() { return println!("SKIP: no uicache3") }
        (own.paths, own.matrix, own.inplace, own.blur) = (2, true, true, true);
        let (mut out, mut done, mut left) = (String::new(), BTreeSet::new(), Some(own));
        for (key, found) in &files {
            let Some((p, push)) = pipelines(&format!("pipelines {key}\ntextures ")).pop() else { panic!("{key}") };
            let id = side(&p)[..ID].to_string();
            if done.contains(&id) { continue }
            // Each in memory of its own: a pass has never so many.
            let mut pipes = Pipes::default();
            pipes.own = left.take();
            let made = pipes.add(found, push);
            if let Ok(mut pipe) = made {
                replace(&mut pipes, &mut pipe, &p);
                if let Some(o) = &pipe.own {
                    done.insert(id.clone());
                    let w = |w: &[u32]| w.iter().map(|x| format!("{x:08x}")).collect::<Vec<_>>().join(",");
                    let (t, l) = (&pipe.compiled.pipeline.state, &pipe.compiled.pipeline);
                    assert!(l.frag_usc.is_none() && o.data.as_ref().map_or(l.frag_dma.is_empty(), |d| d.0.given_by(&l.frag_dma, &l.lits)));
                    out += &format!("{id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", p.fragment.as_ref().unwrap().name, w(&o.entry.1), w(&o.start.1), w(&o.iterators.1), w(&o.program.1), o.data.as_ref().map_or(String::new(), |d| w(&d.1.1)),
                        l.frag_dma.iter().map(|d| format!("{}:{}", d.reg, d.words)).collect::<Vec<_>>().join(","), w(&[t.ispctl, t.ispa, t.ed, t.outputs, t.varyings, t.item21]));
                }
            }
            left = pipes.own.take();
        }
        println!("{} pipelines with a program of ours placed", done.len());
        assert!(PATHS.iter().all(|x| done.contains(x.1)) && done.contains(MATRIX.0) && done.contains(BLUR.0) && INPLACE.iter().all(|x| done.contains(x.0)), "{done:?}");
        if let Ok(f) = std::env::var("SMELT_OWN_WORDS") { std::fs::write(f, out).unwrap() }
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
            let (e, one) = (rd(IND + 0xd10, 4), Data { at: 0, block: vec![BlockWord::Bits(0); 4], reg: 0, pair: None, noise: None, derives: false, numbers: vec![], format: None, stated: false });
            assert_eq!(e[2], sizes(&[i(0, 2, 4, false, true)], Some(&one)));
            assert_eq!(rd(PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80, 4), one.code());
            assert_eq!(one.dmas(0), [Dma { src: Src::Push(0), reg: 0, words: 4 }]);
        }
        for (n, issues, dmas) in [("f_t2_p0ra_same", &uv, 2), ("f_t3_bl_id", &uv, 2), ("f_t3_xs_bl_id", &persp, 2), ("f_t3_cl_id", &uv, 3), ("f_t3_bl0aaf", &uv, 3), ("f_t3_pc_ra_bl", &both, 3),
            ("x_rrr", &persp, 2)] {
            let Some(b) = load(&if n.starts_with("f_") { format!("learn7/out/{n}") } else { format!("intrdec/captex2/{n}") }) else { println!("SKIP {n}"); continue };
            let rd = |a: u64, k: usize| b.iter().find(|(v, w)| *v <= a && a + 4 * k as u64 <= v + 4 * w.len() as u64).map(|(v, w)| w[((a - v) / 4) as usize..][..k].to_vec()).unwrap();
            let e = rd(IND + 0xd10, 4);
            let some = Data { at: 0, block: vec![], reg: 11, pair: Some((0, Some(0))), noise: None, derives: false, numbers: vec![], format: None, stated: false };
            assert_eq!(e[2] - ((dmas - 2) << 27), sizes(issues, Some(&some)), "{n}: {:08x}", e[2]);
            if dmas == 2 {
                assert_eq!(rd(PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80, 4), TWO_DMAS, "{n}");
                // Its DMAs: the bias (and, in x_rrr, h, as ours for s.rgba) to its register, then the set to register 0, up to that register.
                let (reg, n_block, controls) = if n == "x_rrr" { (7, 2, [0x1000_e002, 0x9000_0007]) } else { (11, 1, [0x1001_6001, 0x9000_000b]) };
                let d = Data { at: 0, block: vec![BlockWord::Bits(0); n_block], reg, pair: Some((0, Some(0))), noise: None, derives: false, numbers: vec![], format: None, stated: false }.dmas(0);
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
        // set2 and tria3 are of runs with our vertex programs: the vendor's come from the phone's cache there (`kept_compile`). With all switches they have path_cubic, path_blit, the copy
        // and the shape.
        // all3 has the path shapes, two clears and a rectangle (a part of its draws: `fewer`), step4 a clear; step3 and step4b five draws of the dither each, step4c the clamped one; fen2 colour x texel
        // rounded before its factor (own20 refused every pass with that, and no pass here had it).
        let passes = [("ui1/smelt-ui/bad-1", "2", 1), ("all3/smelt-ui/bad-1", "4", 19), ("all3/smelt-ui/bad-1", "4 paths", 20), ("step4/smelt-ui/equal-2", "4", 2), ("fen2/smelt-ui/last", "4", 1), ("step4c/smelt-ui/into-1", "4", 1), ("ui3/smelt-ui/equal-2", "2", 0), ("ui3/smelt-ui/equal-2", "3", 0), ("ui5/smelt-ui/equal-3", "3", 1), ("ui5/smelt-ui/equal-3", "4", 2),
            ("ui7/smelt-ui/equal-3", "4", 0), ("ui7/smelt-ui/equal-3", "5", 0), ("own1/smelt-ui/last", "4", 5), ("fen2/smelt-ui/equal-3", "4", 0), ("fen2/smelt-ui/equal-3", "4 blur", 1), ("turn8/smelt-ui/equal-3", "4 blur", 1), ("step3/smelt-ui/into-1", "2", 4), ("step3/smelt-ui/into-2", "4", 15), ("step4b/smelt-ui/last", "4", 16), ("step3/smelt-ui/into-2", "4 matrix", 20), ("set2/smelt-ui/last", "4", 21), ("set2/smelt-ui/last", "4 all", 29), ("tria3/smelt-ui/equal-2", "4 all", 94), ("step4b/smelt-ui/last", "4 matrix", 28), ("ui9/smelt-ui/last", "4", 19), ("ui9/smelt-ui/equal-1", "2", 1), ("mips2/smelt-ui/last", "4 premultiplied", 0), ("mips2/smelt-ui/last", "5 premultiplied", 0)];
        let mut wrong = vec![];
        for (name, level, want) in passes {
            if cfg!(not(feature = "ui")) && (name.starts_with("set2") || name.starts_with("tria3")) { println!("SKIP: {name}: the vendor's vertex programs are in the phone's cache, which is read with the feature ui"); continue }
            let (Some(mut p), Some(mut own)) = (dumped(name), library(&level[..1])) else { println!("SKIP: no {name} or no library folder"); continue };
            // One draw more: path_blit over colour 1, whose program is our own and stands in the place of one with data.
            if level.ends_with("paths") { own.paths = 2 }
            if level.ends_with("matrix") { own.matrix = true }
            // All that has a switch: path_cubic and path_blit over colour 0, the copy and the shape, the matrix.
            if level.ends_with("blur") { own.blur = true }
            if level.ends_with("all") { (own.paths, own.matrix, own.inplace, own.blur) = (2, true, true, true) }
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
            // Read back, equal textures are many: more than a job takes.
            let fewer = |mut ui: Ui| {
                if !name.starts_with("all3") { return ui }
                let path = |d: &Draw| p.recs[d.pipe].fragment.as_ref().is_some_and(|f| f.name.starts_with("path_") || f.name.starts_with("attachment_clear"));
                let mut n = 0;
                ui.draws.retain(|d| { n += 1; n <= 60 || path(d) });
                let used = |of: &dyn Fn(&Draw) -> Vec<usize>| ui.draws.iter().flat_map(of).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
                let (t, s) = (used(&|d| d.textures.values().copied().collect()), used(&|d| d.samplers.values().copied().collect()));
                for d in &mut ui.draws {
                    d.textures.values_mut().for_each(|x| *x = t.binary_search(x).unwrap());
                    d.samplers.values_mut().for_each(|x| *x = s.binary_search(x).unwrap());
                }
                // The stream, read back, numbers its pipelines by their first draw: one without any must not be there.
                let q = ui.draws.iter().map(|d| d.pipe).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
                ui.draws.iter_mut().for_each(|d| d.pipe = q.binary_search(&d.pipe).unwrap());
                ui.pipes = q.iter().map(|&i| ui.pipes[i].clone()).collect();
                (ui.textures, ui.samplers) = (t.iter().map(|&i| ui.textures[i].clone()).collect(), s.iter().map(|&i| ui.samplers[i].clone()).collect());
                ui
            };
            let (vp, vu) = again(&p, None, &order);
            let vu = fewer(vu);
            let (_, _, theirs) = job(&vp, &vu);
            let (op, ou) = again(&p, Some(own), &order);
            let ou = fewer(ou);
            let (ojob, desc, ours) = job(&op, &ou);
            // Those that are off by at most one are level 5's alone, on top of the others.
            let near = ou.draws.iter().filter(|d| ou.pipes[d.pipe].own.as_ref().is_some_and(|o| o.near)).count();
            // The matrix reads colour 0: no mark may be laid under it.
            assert!(ou.pipes.iter().filter(|q| q.told.as_deref() == Some(&format!("{} ours", MATRIX.0))).all(|q| !q.own.as_ref().unwrap().opaque), "{name}");
            if let Some(m) = matrices(&ou) { println!("MATRIX {name}: {m}"); assert!(!m.contains("not readable")) }
            // One whose last write is of another colour never counts as covering colour 0. Constants have three of them alone: path_blit over colour 0 (which writes that one first), the copy, the shape.
            let constants = |id: &str| [(PATHS[1].1, 4), (INPLACE[0].0, 2), (INPLACE[1].0, 18)].iter().find(|x| id.starts_with(x.0)).map(|x| x.1);
            for (o, told) in ou.pipes.iter().filter_map(|q| Some((q.own.as_ref()?, q.told.as_deref()?))).filter(|(o, _)| o.other.is_some()) { assert!(!o.opaque && !o.near && o.data.as_ref().map(|d| d.0.block.len()) == constants(told), "{name}: {told}"); println!("PATH {name}: {} words at tile word {:?}, {} iterator words", o.program.1.len(), o.other, o.iterators.1.len()) }
            // The log's line by pipelines: every draw in it once, those of our programs as ours, no id twice.
            let line = by_pipeline(&ou);
            let told: Vec<(&str, &str, usize)> = line.split(", ").map(|x| { let (w, n) = x.rsplit_once(" x").unwrap(); let (id, whose) = w.split_once(' ').unwrap(); (id, whose, n.parse().unwrap()) }).collect();
            assert_eq!(told.iter().map(|t| t.2).sum::<usize>(), ou.draws.len(), "{line}");
            assert_eq!(told.iter().filter(|t| t.1 == "ours").map(|t| t.2).sum::<usize>(), draws(&ou), "{line}");
            assert!(told.iter().all(|t| t.0.len() == ID && (t.1 == "ours" || t.1.starts_with("vendor's:own-"))) && told.iter().map(|t| t.0).collect::<BTreeSet<_>>().len() == told.len(), "{line}");
            println!("OWN {name}: {line}");
            // A program that works in place comes with its conditions, and the draws that were recorded keep them.
            let asked: Vec<_> = ou.pipes.iter().filter_map(|q| q.own.as_ref().filter(|o| !o.conditions.is_empty()).map(|o| (q.told.clone().unwrap(), o.conditions.clone()))).collect();
            assert!(asked.iter().all(|(t, _)| INPLACE.iter().any(|x| t.starts_with(x.0))) && settle(&mut ou.clone()).is_empty(), "{name}: {asked:?}");
            if !asked.is_empty() { println!("OWN {name}: conditions {asked:?}") }
            println!("OWN {name} at {level}: {} draws ours, {} with a factor other than 0 and 1, {near} in f32", draws(&ou), factors(&ou));
            // Colour x sample and iOS's factor only where the vendor's live program was read (uiown-seen.txt); others are level 5's alone, or refused.
            // ui3's is refused since then: it reads a constant of the draw, and its function was never drawn by us.
            if (draws(&ou) - near, near > 0) != (want, level.starts_with('5')) { wrong.push(format!("{name} at {level}: {} equal and {near} near ones, {want} equal ones expected", draws(&ou) - near)) }
            let hidden = crate::pvrexec::reserved(&desc);
            let run = |s: &Snapshot| pass_check(&p.base, s, &ojob, &ou, &op, &desc, &hidden).map(|_| ());
            run(&ours).unwrap_or_else(|e| {
                let back = multi::read(&|a, n| rd(&ours, a, n), STREAM).unwrap().pass;
                for (k, (a, b)) in back.draws.iter().zip(&ojob.pass.draws).enumerate().filter(|(_, (a, b))| a != b).take(2) { println!("DRAW {name} {k}: read back {a:?}\nDRAW {name} {k}: written {b:?}") }
                panic!("{name}: {e}")
            });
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
