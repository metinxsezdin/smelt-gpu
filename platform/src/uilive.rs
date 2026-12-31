//! iOS's own UI passes on Smelt beside Vulkan (`SMELT_UI=1`, shadow mode only): Vulkan draws every pass as always; of some, Smelt draws
//! the same into its own memory after Vulkan is done, and the two pictures are compared. Nothing of iOS's is written.
//!
//! Three threads. The guest's, at `endEncoding` ([`Ui::after`]): is this a pass we can draw, are its pipelines compiled, is it our turn?
//! If so, its command buffer copies the textures and colour 0 right behind the pass. The hook's ([`UiExec::try_pass`]): takes the pass,
//! answers "not mine", so nothing ever waits for us, and leaves a thread that reads the pass's buffers as its command buffer completes.
//! Ours, "smelt-ui": compiles pipelines, waits for the copies, builds (`uipass::build`), checks (`uipass::check`), submits, compares, writes the log and the dumps. One pass at a time.
//!
//! Switches (all read once, at the start):
//! - `SMELT_UI=1`: on. Anything else: this file does nothing.
//! - `SMELT_UI_MAX` (40): submits in this run; then quiet. `SMELT_UI_EACH` (3): submits of one shape (its functions, load, attachments). A few more for a pipeline that no equal picture has shown yet.
//! - `SMELT_UI_LOAD=1`: also passes that load colour 0, once a pass that clears it came out equal; needs `reload2.bin` beside pm4's files
//!   (colour 0 with others behind it: all of iOS's), `reload3.bin` for colour 0 alone.
//! - `SMELT_UI_TRIANGLES` (4000, which is also the most it can be): the most triangles of a pass. In iOS's own image: `SMELT_UI_INTO_TRIANGLES` ([`crate::turn`]). `1500-2000`: besides, once a clearing pass came out equal, only
//!   passes with more than 1500 are drawn, so a short run reaches them (UI-PASSES-PLAN, "Over 1000 triangles").
//! - `SMELT_UI_FROM` (0): no pass is drawn before this many were seen. The first ones are the boot logo's, all grey.
//! - `SMELT_UI_MIPS=1`: once a clearing pass came out equal, only passes whose samplers read a texture's levels are drawn (`uimips`). They are drawn
//!   without it too, among all others. Needs iDroid's hook to copy every level (`$PVRSP/hybrid/mips`); else the first is refused and no other asked for.
//! - `SMELT_UI_CHAIN=1`: a pass into a level that reads the level before of the same texture gets that level alone, as a plain picture (`uichain`). With `SMELT_UI_MIPS=1` these count as
//!   passes that read levels.
//! - `SMELT_UI_ASTC=1` (feature `astc`): also passes that sample an ASTC 4x4 texture (204), compared by copies only.
//! - `SMELT_UI_FIRST=1`: passes with depth, ASTC, 554, a part or nothing drawn go before all others until each kind had its first submits (kinds1: none of them had one).
//! - `SMELT_UI_EMPTY=1`: also passes that clear and draw nothing, compared by copies only (capempty). One that loads needs nothing (`ui-nothing`).
//! - `SMELT_UI_XR=1`: also passes that sample a texture of ten bits a channel (`MTLPixelFormatBGR10_XR`, 554), compared by copies only. Needs iDroid's hook to copy it
//!   (`$PVRSP/hybrid/xr`).
//! - `SMELT_UI_LINES=1`: also passes with lists of lines and points, by the one function iOS draws them with, compared by copies only. A pass is cut where lines begin or
//!   end ([`uipass::parts`]), and each part is a submit.
//! - `SMELT_UI_DEPTH=1` (feature `depth`): also passes with a depth and stencil buffer that is cleared and not stored, compared by copies only.
//! - `SMELT_UI_HALF=1` (feature `half`): also passes into RGBA16F, and once a clearing pass came out equal only those. One that loads waits for an
//!   equal one that clears, and needs `reload0_rgba16f.bin` beside pm4's files. Compared bit for bit ([`difference_half`]). `also`: beside all others, not only those.
//! - `SMELT_UI_PART=1` (feature `turn`): also passes that state a size smaller than their target's ([`PassRecord::part`]), compared by copies only.
//! - `SMELT_UI_SHARED=1`: a pass that came out equal once more with iOS's own textures in place (`uishared`).
//! - `SMELT_UI_TURN=beside|into` (feature `turn`, with `SMELT_SHARED_TURN=1|instead`): a pass whose shape came out equal by copies gets a turn
//!   with iOS's own pictures while Vulkan waits (`turn`): compared in memory of ours; `into`: once that was equal too, drawn into iOS's image,
//!   in Vulkan's stead (`instead` alone; never over Vulkan's picture); `dry` (with `instead`): drawn there, compared by the CPU, and drawn again by
//!   Vulkan, for as many passes as come. With `into` and `instead` each shape goes dry until it was equal there and changed something. A shape that loads needs `SMELT_UI_LOAD=1` for its comparison. With
//!   `SMELT_SHARED_SOURCES=1` a turn after a pass brings copies of the textures that are not in shared memory.
//! - `SMELT_UI_INTO` (5): with `into`, how many passes of the process are really left out of Vulkan's work; after them they go dry again.
//! - `SMELT_UI_FENCES=1` (with `SMELT_UI_SESSION=1`, `SMELT_UI_SLIM=1` and two slots or more): where an equal pass samples or loads the picture of another equal one, both are drawn once more
//!   as a chain, the GPU waiting for the first (`uisession::chain`). `SMELT_UI_BURST` then also draws each pass in a row.
//! - `SMELT_UI_DUMP=dir`: `last` (each job, before its submit), `first`, up to three `bad-N` and four `equal-N` with both pictures.
//!
//! A hang, a fault, or a poisoned device ends it for the process: no further submit, and the hook turns itself off.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

#[cfg(feature = "depth")]
use reims_vgpu_vulkan::offload::RecDepthState;
use reims_vgpu_vulkan::offload::{self, Late, OffloadExecutor, PassRecord, PassView, Pixels, RecCmd, RecFn, RecPipeline, RecSampler, RecTexture};
use smelt_cmd::draws::Rect;
use smelt_cmd::mtlstate::{self, MtlSampler};
use smelt_cmd::multi::Topology;
use smelt_cmd::snap::Snapshot;
use smelt_cmd::texstate;

use crate::hybrid::Step;
use crate::iosgpu::{IosBase, ReplayKicker};
use crate::pushbind::{Kind, Push, Stage};
use crate::sync::FenceWait;
use crate::{uichain, uimips};
use crate::uisession::{self, lap};
use crate::uiqueue;
use crate::uipass::{self, Bind, Pipe, Pipes, Reload, Sampler, Texture, BGRA8, RGBA16F, RGBA8, TARGET, WIDE};
use crate::vcown::{VendorFound, SAMPLER_ARRAYS};
use crate::vendorgrab::RETRY;

/// Why a pass is not ours: a class for the count, and the first detail seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct No(pub String, pub String);

fn no<T>(class: &str, detail: impl Into<String>) -> Result<T, No> {
    Err(No(class.into(), detail.into()))
}

/// "refused: class: detail" of `uipass` and below.
pub(crate) fn no_of(e: &str) -> No {
    let e = e.strip_prefix("refused: ").unwrap_or(e);
    match e.split_once(": ") {
        Some((c, d)) if !c.contains(' ') => No(c.into(), d.into()),
        _ => No("build".into(), e.into()),
    }
}

/// A recorded pass as `uipass::Ui` without any bytes: its objects by the record's numbers.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The pass's size: that of the level it draws.
    pub width: u32,
    pub height: u32,
    /// The mip level of colour 0's texture it draws.
    pub level: u32,
    /// Colour 0's: `BGRA8` or `RGBA8`.
    pub format: u64,
    pub load: bool,
    /// Colour 0's load action is dontCare.
    pub undefined: bool,
    /// What it is cleared to otherwise (`uipass::clear_words`).
    pub clear: [u32; 2],
    pub pipelines: Vec<Arc<RecPipeline>>,
    pub draws: Vec<uipass::Draw>,
    /// The depth and stencil buffer, and then what each draw asks of it.
    pub depth: Option<uipass::Depth>,
    pub tests: Vec<uipass::Test>,
    /// It samples an ASTC texture.
    pub astc: bool,
    /// It samples one of ten bits a channel.
    pub ten: bool,
    /// It renders this much of its target alone, from the first pixel on. One that loads is planned at the target's size, its draws cut to the part: the rest is
    /// loaded and stored as it was. One that clears is planned at the part's size, for its clear reaches no further.
    pub part: Option<(u32, u32)>,
    pub buffers: Vec<u64>,
    /// The texture, its word, its swizzle.
    pub textures: Vec<(u64, u32, [u32; 4])>,
    /// The levels of each that the pass's samplers may read: 1, or all it has.
    pub levels: Vec<u32>,
    /// What it reads of its own texture is one level, given to it as a plain picture (`uichain`).
    pub one: Option<uichain::One>,
    pub samplers: Vec<(RecSampler, [u64; 3])>,
    /// What the run counts as the same pass again.
    pub shape: String,
}

/// metal2vulkan's word and swizzle of a texture ([`RecTexture::sampled`]; a test has none).
pub type Sampled = fn(&RecTexture) -> Option<(u32, [u32; 4])>;

const LOAD: u64 = 1;
const CLEAR: u64 = 2;
#[cfg(feature = "depth")]
const DONTCARE: u64 = 0;

/// The pipeline `p` as the runtime runs it with a texture of two planes at `slots`, (1 fragment, slot): its functions are lowered once more for them, so it
/// is another pipeline, with a compile of its own. One for each `p` that lives.
#[cfg(feature = "planes")]
fn with_planes(p: &Arc<RecPipeline>, slots: &[(u32, u32)]) -> Arc<RecPipeline> {
    type Made = (std::sync::Weak<RecPipeline>, Arc<RecPipeline>);
    static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    made.retain(|m| m.0.strong_count() > 0);
    if let Some(m) = made.iter().find(|m| std::ptr::eq(m.0.as_ptr(), Arc::as_ptr(p)) && m.1.planes == slots) { return Arc::clone(&m.1) }
    let v = Arc::new(RecPipeline { planes: slots.to_vec(), ..(**p).clone() });
    made.push((Arc::downgrade(p), Arc::clone(&v)));
    v
}

/// The pass's depth and stencil buffer; None: it has none. Only one that is cleared and not stored, in one texture of the format that was captured.
#[cfg(feature = "depth")]
fn depth(rec: &PassRecord, size: (u64, u64)) -> Result<Option<uipass::Depth>, No> {
    let (z, s) = match (&rec.depth, &rec.stencil) {
        (None, None) => return Ok(None),
        (Some(z), Some(s)) => (z, s),
        (z, s) => return no("ui-depth", format!("depth {z:?}, stencil {s:?}")),
    };
    let t = rec.textures.get(&z.texture);
    let format = t.map_or(0, |t| t.pixel_format);
    if z.texture != s.texture || format != uipass::DEPTH_STENCIL || t.is_none_or(|t| t.texture_type != 2 || t.sample_count > 1 || t.width < size.0 || t.height < size.1) || (z.level, z.slice, s.level, s.slice) != (0, 0, 0, 0) {
        return no("ui-depth", format!("format {format}, {z:?}, {s:?}, {:?}", t.map(|t| (t.texture_type, t.sample_count, t.width, t.height))));
    }
    // iOS leaves the stencil undefined in every depth pass into BGRA8 of run1 (360) and clears it in those into 542 alone. An undefined one is cleared to 0 by us, as good as any other
    // content; `plan` refuses a draw that would look at it.
    if (z.load, z.store, s.store) != (CLEAR, 0, 0) || ![CLEAR, DONTCARE].contains(&s.load) {
        return no("ui-depth-store", format!("depth load {} store {}, stencil load {} store {}", z.load, z.store, s.load, s.store));
    }
    let clear = f64::from_bits(z.clear) as f32;
    let stencil = if s.load == CLEAR { s.clear } else { 0 };
    if !(0.0..=1.0).contains(&clear) || stencil > 255 {
        return no("ui-depth", format!("cleared to {clear} and {stencil}"));
    }
    Ok(Some(uipass::Depth { clear: clear.to_bits(), stencil: stencil as u8 }))
}

/// What a draw asks of depth and stencil with state `d` and the reference values `reference`.
#[cfg(feature = "depth")]
fn test(d: Option<&RecDepthState>, reference: [u32; 2]) -> Result<uipass::Test, No> {
    let Some(d) = d else { return Ok(uipass::Test::NONE) };
    let idle = |f: &[u32; 6]| f[0] == 7 && f[3] == 0 && f[2] == 0;
    let stencil = !d.faces.iter().all(idle);
    // Which side of a triangle item 2 is, and which item 4, was not captured with two that differ.
    if stencil && (d.faces[0] != d.faces[1] || reference[0] != reference[1]) {
        return no("ui-stencil-faces", format!("front {:?} back {:?}, references {reference:?}", d.faces[0], d.faces[1]));
    }
    uipass::Test::new(d.compare as u32, d.write, stencil.then_some(d.faces[0]), reference[0]).ok_or_else(|| No("ui-depth".into(), format!("{d:?}")))
}

fn pipeline(p: &RecPipeline, colors: &[(u64, u64)], depth: bool) -> Result<Push, No> {
    let name = || format!("{}+{}", p.vertex.name, p.fragment.as_ref().map_or("-", |f| f.name.as_str()));
    if p.fragment.is_none() {
        return no("ui-pipeline", format!("{}: no fragment function", name()));
    }
    if [p.depth_pixel_format, p.stencil_pixel_format] != [if depth { uipass::DEPTH_STENCIL } else { 0 }; 2] {
        return no("ui-depth", format!("{}: depth format {}, stencil format {}", name(), p.depth_pixel_format, p.stencil_pixel_format));
    }
    if p.raster_sample_count > 1 {
        return no("ui-samples", format!("{}: {} samples", name(), p.raster_sample_count));
    }
    if p.colors != colors {
        return no("ui-attachments", format!("{}: made for {:?}, the pass has {colors:?}", name(), p.colors));
    }
    if let Some(s) = p.steps.iter().find(|s| (s.1, s.2) != (1, 1)) {
        return no("ui-vertex-step", format!("{}: buffer {} steps by function {}, rate {}", name(), s.0, s.1, s.2));
    }
    let Some(f) = &p.push else { return no("ui-push", format!("{}: no push block", name())) };
    let push = crate::bridge::push(f);
    if push.blocks.iter().any(Option::is_some) {
        return no("ui-push", format!("{}: fields in a parameter block", name()));
    }
    if push.bindings.iter().any(|b| b.stride.is_none()) {
        return no("ui-vertex", format!("{}: a stride set at each bind", name()));
    }
    for f in &push.fields {
        match f.kind {
            Kind::Other(n) => return no("ui-push", format!("{}: a field {n}", name())),
            Kind::Texture { .. } | Kind::Sampler { .. } if f.stage == Stage::Vertex => return no("ui-vertex-texture", name()),
            _ => {}
        }
    }
    Ok(push)
}

fn whole(x: u64) -> Option<u32> {
    let x = f64::from_bits(x);
    (x.fract() == 0.0 && (0.0..=16384.0).contains(&x)).then_some(x as u32)
}

/// The mip level of colour 0 a pass draws. Only iDroid with `$PVRSP/hybrid/mips`'s second change offers others than 0 (feature `levels`).
fn target_level(rec: &PassRecord) -> u32 {
    #[cfg(feature = "levels")]
    return rec.level;
    #[cfg(not(feature = "levels"))]
    { let _ = rec; 0 }
}

/// Whether we can draw `rec`, and as what. No bytes are read.
pub fn plan(rec: &PassRecord, sampled: Sampled) -> Result<Plan, No> { plan_with(rec, sampled, uichain::wanted()) }

/// `chain`: of its own texture a pass into a level gets the level before alone (`uichain`).
fn plan_with(rec: &PassRecord, sampled: Sampled, chain: bool) -> Result<Plan, No> {
    let mut colors = rec.colors.clone();
    colors.sort_by_key(|c| c.index);
    let formats: Vec<(u64, u64)> = colors.iter().map(|c| (c.index, rec.textures.get(&c.texture).map_or(0, |t| t.pixel_format))).collect();
    let Some(c0) = colors.first().filter(|c| c.index == 0) else { return no("ui-attachments", "no colour 0") };
    let Some(t0) = rec.textures.get(&c0.texture) else { return no("ui-attachments", "colour 0 is not recorded") };
    let taken = match t0.pixel_format {
        BGRA8 => true,
        // As it ran: the display's pass, alone and of undefined contents.
        RGBA8 => formats.len() == 1 && c0.load != LOAD && c0.load != CLEAR,
        // As it was captured; alone it is the same job, whose other tile words nobody reads.
        RGBA16F => matches!(formats[1..], [] | [(1, 115)]),
        _ => false,
    };
    if !taken {
        return no(&format!("ui-target-format:{}", t0.pixel_format), format!("{}x{} load {} store {} with {formats:?}, {} samples", t0.width, t0.height, c0.load, c0.store, t0.sample_count));
    }
    // What the 3-target layout holds behind colour 0 (`passes::ios_attachments`), none of it ever stored.
    // RG32F takes the tile words of the RGBA16F and BGRA8 the R32F's: the vendor's end-of-tile program and 3D command are the same (capui1 `z_*`, 3 sizes).
    if !matches!(formats[1..], [] | [(1, 115)] | [(1, 115), (2, 55)]) && !(cfg!(feature = "depth") && t0.pixel_format == BGRA8 && formats[1..] == [(1, 105), (2, 80)]) {
        return no("ui-attachments", format!("{formats:?}"));
    }
    if t0.texture_type != 2 || t0.sample_count > 1 {
        return no("ui-samples", format!("colour 0 of type {}, {} samples, {}x{} load {} store {} with {formats:?}", t0.texture_type, t0.sample_count, t0.width, t0.height, c0.load, c0.store));
    }
    let level = target_level(rec);
    if level > 0 && (level as u64 >= t0.mipmap_level_count || c0.load == LOAD) {
        return no("ui-target-level", format!("level {level} of {}, load action {}", t0.mipmap_level_count, c0.load));
    }
    // A level is drawn as a target of its own, into rows of ours: nothing of the layout of iOS's image is needed.
    let of = |side: u64| if level > 0 { (side >> level).max(1) } else { side };
    let (width, height) = (of(t0.width), of(t0.height));
    if width == 0 || height == 0 || width > WIDE.0 as u64 || height > WIDE.1 as u64 {
        return no("ui-size", format!("{width}x{height}"));
    }
    let (mut width, mut height) = (width as u32, height as u32);
    // It neither clears nor draws outside that. Told by iDroid with the changes the feature `turn` stands for.
    #[cfg(feature = "turn")]
    let part = rec.part.map(|(w, h)| (u32::try_from(w).unwrap_or(u32::MAX), u32::try_from(h).unwrap_or(u32::MAX)));
    #[cfg(not(feature = "turn"))]
    let part: Option<(u32, u32)> = None;
    if let Some((w, h)) = part {
        let what = format!("renders {w}x{h} of {width}x{height}, load action {}", c0.load);
        if w == 0 || h == 0 || w > width || h > height { return no("ui-part", what) }
        if level > 0 { return no("ui-part", format!("{what}, of a level")) }
        #[cfg(feature = "depth")]
        if rec.depth.is_some() || rec.stencil.is_some() { return no("ui-part", format!("{what}, with a depth buffer")) }
        if c0.load != LOAD { (width, height) = (w, h) }
    }
    // What a draw can reach.
    let (right, bottom) = part.unwrap_or((width, height));
    if c0.store != 1 || colors[1..].iter().any(|c| c.store != 0) {
        return no("ui-store", format!("store actions {:?}", colors.iter().map(|c| c.store).collect::<Vec<_>>()));
    }
    if colors[1..].iter().any(|c| c.load == LOAD) {
        return no("ui-load", "colour 1 or 2 is loaded");
    }
    let clear = uipass::clear_words(t0.pixel_format, if c0.load == CLEAR { c0.clear.map(f64::from_bits) } else { [0.0; 4] });
    let (Some(clear), false) = (clear, colors[1..].iter().any(|c| c.load == CLEAR && c.clear.iter().any(|&x| f64::from_bits(x) != 0.0))) else {
        return no("ui-clear-colour", format!("{:?}", colors.iter().map(|c| c.clear.map(f64::from_bits)).collect::<Vec<_>>()));
    };

    let mut out = Plan { width, height, level, format: t0.pixel_format, load: c0.load == LOAD, undefined: c0.load != LOAD && c0.load != CLEAR, clear, pipelines: vec![], draws: vec![], depth: None, tests: vec![], astc: false, ten: false, part, buffers: vec![], textures: vec![], levels: vec![], one: None, samplers: vec![], shape: String::new() };
    #[cfg(feature = "depth")]
    { out.depth = depth(rec, (width as u64, height as u64))?; }
    #[cfg(feature = "depth")]
    let (mut state, mut reference) = (None, [0; 2]);
    let mut pushes: Vec<Push> = Vec::new();
    let mut pipe: Option<usize> = None;
    let mut buffers: HashMap<(Stage, u64), (u64, u64)> = HashMap::new();
    let mut textures: HashMap<u64, u64> = HashMap::new();
    let mut samplers: HashMap<u64, (RecSampler, [u64; 3])> = HashMap::new();
    let mut scissor = Rect { x: 0, y: 0, w: right, h: bottom };
    let mut viewport = Ok((width, height));
    let target = uipass::target_for(width, height);
    let (mut cull, mut front) = (0, 0);
    for (at, c) in rec.cmds.iter().enumerate() {
        #[cfg(not(feature = "depth"))]
        let _ = at;
        #[cfg(feature = "depth")]
        if let Some(r) = rec.stencil_references.get(&at) {
            reference = *r;
            continue;
        }
        // (primitive, count, index buffer / type / offset, first vertex, instances)
        let (primitive, count, index, first, instances) = match c {
            RecCmd::Pipeline(None) => return no("ui-pipeline", "nil, or made before the hook was on"),
            RecCmd::Pipeline(Some(id)) => {
                let Some(p) = rec.pipelines.get(id) else { return no("ui-pipeline", "not recorded") };
                pipe = Some(match out.pipelines.iter().position(|q| Arc::ptr_eq(p, q) || p == q) {
                    Some(i) => i,
                    None => {
                        pushes.push(pipeline(p, &formats, out.depth.is_some())?);
                        out.pipelines.push(Arc::clone(p));
                        pushes.len() - 1
                    }
                });
                continue;
            }
            RecCmd::VertexBuffer { buffer, offset, index } => { buffers.insert((Stage::Vertex, *index), (*buffer, *offset)); continue }
            RecCmd::FragmentBuffer { buffer, offset, index } => { buffers.insert((Stage::Fragment, *index), (*buffer, *offset)); continue }
            RecCmd::VertexBufferOffset { offset, index } | RecCmd::FragmentBufferOffset { offset, index } => {
                let stage = if matches!(c, RecCmd::VertexBufferOffset { .. }) { Stage::Vertex } else { Stage::Fragment };
                let Some(b) = buffers.get_mut(&(stage, *index)) else { return no("ui-buffer", format!("an offset for {stage:?} buffer {index}, which is not bound")) };
                b.1 = *offset;
                continue;
            }
            RecCmd::FragmentTexture { texture, index } => {
                match texture { Some(t) => textures.insert(*index, *t), None => textures.remove(index) };
                continue;
            }
            RecCmd::FragmentSampler { filters, index, sampler } => {
                match (filters, sampler) { (Some(f), Some(s)) => samplers.insert(*index, (*s, *f)), _ => samplers.remove(index) };
                continue;
            }
            RecCmd::Viewport(v) => {
                let [x, y, w, h, near, far] = v.map(f64::from_bits);
                viewport = match (whole(v[2]), whole(v[3])) {
                    (Some(w), Some(h)) if (x, y, near, far) == (0.0, 0.0, 0.0, 1.0) && w > 0 && h > 0 && w <= target.0 && h <= target.1 => Ok((w, h)),
                    _ => Err(format!("{x} {y} {w} {h} depth {near} {far}")),
                };
                continue;
            }
            RecCmd::Scissor([x, y, w, h]) => {
                let (x, y) = ((*x).min(right as u64), (*y).min(bottom as u64));
                scissor = Rect { x: x as u32, y: y as u32, w: (*w).min(right as u64 - x) as u32, h: (*h).min(bottom as u64 - y) as u32 };
                continue;
            }
            RecCmd::CullMode(m) => { cull = *m; continue }
            RecCmd::FrontFacing(w) => { front = *w; continue }
            // Without a depth or stencil attachment (`pipeline` holds that) it does nothing.
            RecCmd::DepthStencil { .. } => {
                #[cfg(feature = "depth")]
                { state = rec.depth_states.get(&at); }
                continue;
            }
            RecCmd::Other(s) if crate::bridge::FENCES.contains(s) => continue,
            RecCmd::Other(s) => return no(&format!("ui-command:{s}"), *s),
            RecCmd::Draw { primitive, start, count } => (primitive, count, None, *start, 1),
            RecCmd::DrawInstanced { primitive, start, count, instances } => (primitive, count, None, *start, *instances),
            RecCmd::DrawIndexed { primitive, count, index_type, buffer, offset } => (primitive, count, Some((*buffer, *index_type, *offset)), 0, 1),
            RecCmd::DrawIndexedInstanced { primitive, count, index_type, buffer, offset, instances } => (primitive, count, Some((*buffer, *index_type, *offset)), 0, *instances),
        };
        // Each of the others has a count of its own.
        let Some(&(_, topology, _)) = PRIMITIVES.iter().find(|p| p.0 == *primitive) else {
            return no(&format!("ui-primitive:{primitive}"), format!("{count} vertices, {instances} times"));
        };
        if cull != 0 || front != 0 {
            return no("ui-cull", format!("cull mode {cull}, front facing {front}"));
        }
        // A vertex over is left out, as Metal does.
        let count = if topology == Topology::Lines { count & !1 } else { *count };
        if count < match topology { Topology::Points => 1, Topology::Lines => 2, _ => 3 } || instances == 0 || scissor.w == 0 || scissor.h == 0 {
            continue; // draws nothing
        }
        let viewport = match &viewport { Ok(v) => *v, Err(v) => return no("ui-viewport", v.clone()) };
        let (Ok(count), Ok(first), Ok(instances)) = (u32::try_from(count), u32::try_from(first), u32::try_from(instances)) else {
            return no("ui-size", format!("{count} vertices from {first}, {instances} times"));
        };
        let Some(pi) = pipe else { return no("ui-pipeline", "a draw without one") };
        if matches!(topology, Topology::Lines | Topology::Points) && !lines_and_points(&out.pipelines[pi].vertex) {
            let f = &out.pipelines[pi].vertex;
            return no(if topology == Topology::Lines { "ui-lines" } else { "ui-points" }, format!("{} with constants {:?} is not the function iOS draws them with", f.name, f.constants));
        }
        let mut bind = |id: u64, offset: u64| -> Result<Bind, No> {
            let Some(b) = rec.buffers.get(&id) else { return no("ui-buffer", "not recorded") };
            if offset >= b.len {
                return no("ui-buffer", format!("offset {offset} in {} bytes", b.len));
            }
            let buffer = out.buffers.iter().position(|&x| x == id).unwrap_or_else(|| { out.buffers.push(id); out.buffers.len() - 1 });
            Ok(Bind { buffer, offset })
        };
        // Only what the pipeline reads: iOS leaves other things bound.
        let mut d = uipass::Draw { pipe: pi, buffers: BTreeMap::new(), textures: BTreeMap::new(), samplers: BTreeMap::new(), topology, index: None, count, instances, first,
            base_vertex: 0, scissor, viewport };
        let mut buffer = |stage: Stage, slot: u32| -> Result<(), No> {
            let Some(&(id, offset)) = buffers.get(&(stage, slot as u64)) else { return no("ui-buffer", format!("{stage:?} buffer {slot} is not bound")) };
            d.buffers.insert((stage, slot), bind(id, offset)?);
            Ok(())
        };
        for b in &pushes[pi].bindings {
            buffer(Stage::Vertex, b.slot)?;
        }
        let (mut mips, mut mipmapped, mut own) = (vec![], false, false);
        let mut planes: Vec<(u32, u32)> = Vec::new();
        for f in &pushes[pi].fields {
            match f.kind {
                Kind::Buffer { slot, .. } | Kind::Bounds { slot } => buffer(f.stage, slot)?,
                Kind::Texture { slot } => {
                    let Some(&id) = textures.get(&(slot as u64)) else { return no("ui-texture", format!("texture {slot} is not bound")) };
                    let Some(t) = rec.textures.get(&id) else { return no("ui-texture", "not recorded") };
                    if t.texture_type != 2 || t.sample_count > 1 || t.depth > 1 || t.array_length > 1 {
                        return no("ui-texture-type", format!("type {}, {} samples, depth {}, {} slices", t.texture_type, t.sample_count, t.depth, t.array_length));
                    }
                    let two = t.pixel_format == uipass::TWO_PLANES as u64;
                    if two && cfg!(feature = "planes") {
                        if f.stage != Stage::Fragment || t.mipmap_level_count > 1 { return no("ui-planes", format!("{:?} texture {slot}, {} levels", f.stage, t.mipmap_level_count)) }
                        planes.push((1, slot));
                    } else if t.pixel_format == uipass::ASTC as u64 && cfg!(feature = "astc") {
                        if f.stage != Stage::Fragment { return no("ui-astc", format!("{:?} texture {slot}", f.stage)) }
                    } else if u32::try_from(t.pixel_format).ok().and_then(uipass::texel_bytes).is_none() {
                        return no(&format!("ui-texture-format:{}", t.pixel_format), format!("{}x{}", t.width, t.height));
                    }
                    // Another level of the target's own texture may be read: iOS's blur draws each level from the one before.
                    if colors.iter().any(|c| c.texture == id && (c.index != 0 || t.mipmap_level_count < 2)) {
                        return no("ui-texture", "the pass samples its own target");
                    }
                    own |= id == c0.texture;
                    let i = match out.textures.iter().position(|x| x.0 == id) {
                        Some(i) => i,
                        None => {
                            let Some((word, swizzle)) = sampled(t) else { return no("ui-texture", "no word of it") };
                            out.textures.push((id, word, swizzle));
                            out.levels.push(1);
                            out.textures.len() - 1
                        }
                    };
                    d.textures.insert((f.stage, slot), i);
                    if t.mipmap_level_count > 1 { mips.push(i) }
                }
                Kind::Sampler { slot } => {
                    let Some(s) = samplers.get(&(slot as u64)) else { return no("ui-sampler", format!("sampler {slot} is not bound, or without its state")) };
                    mipmapped |= s.1[2] != 0;
                    let i = out.samplers.iter().position(|x| x == s).unwrap_or_else(|| { out.samplers.push(*s); out.samplers.len() - 1 });
                    d.samplers.insert((f.stage, slot), i);
                }
                Kind::ConstexprSampler => mipmapped = true, // its state is not recorded
                _ => {}
            }
        }
        // A sampler that stays at the first level reads what is drawn, where that is the first.
        if own && !mipmapped && level == 0 {
            return no("ui-texture", "the pass samples its own target's level");
        }
        // Which sampler goes with which texture the description does not say.
        for i in mips.into_iter().filter(|_| mipmapped) {
            if chain && level > 0 && out.textures[i].0 == c0.texture { continue }
            let t = &rec.textures[&out.textures[i].0];
            let n = |x: u64| u32::try_from(x).unwrap_or(u32::MAX);
            if let Some(why) = uimips::refusal(n(t.pixel_format), n(t.width), n(t.height), n(t.mipmap_level_count)) {
                return no("ui-mipmaps", why);
            }
            out.levels[i] = t.mipmap_level_count as u32;
        }
        if let Some((id, ty, offset)) = index {
            let bits = match ty { 0 if topology != Topology::Points => 16, 1 if !matches!(topology, Topology::Lines | Topology::Points) => 32, t => return no("ui-index", format!("index type {t}, primitive {primitive}")) };
            d.index = Some((bind(id, offset)?, bits));
        }
        #[cfg(feature = "planes")]
        if !planes.is_empty() {
            planes.sort();
            planes.dedup();
            let v = with_planes(&out.pipelines[pi], &planes);
            d.pipe = match out.pipelines.iter().position(|q| Arc::ptr_eq(&v, q) || v == *q) {
                Some(i) => i,
                None => {
                    pushes.push(pushes[pi].clone());
                    out.pipelines.push(v);
                    pushes.len() - 1
                }
            };
        }
        #[cfg(feature = "depth")]
        if out.depth.is_some() {
            let t = test(state, reference)?;
            if t.stencil.is_some() && rec.stencil.as_ref().is_some_and(|s| s.load != CLEAR) { return no("ui-stencil-undefined", "a draw tests or writes a stencil that was not cleared") }
            out.tests.push(t);
        }
        out.draws.push(d);
    }
    if out.draws.is_empty() {
        // Its picture stays as it is, or stays undefined: there is nothing to do, for Vulkan neither.
        if c0.load != CLEAR { return no("ui-nothing", "neither a draw nor a clear") }
        // A clear alone. What was bound for no draw is nobody's; a depth buffer is not kept (`depth`).
        (out.pipelines, out.buffers, out.textures, out.levels, out.samplers, out.depth) = (vec![], vec![], vec![], vec![], vec![], None);
        pushes.clear();
    }
    // A pipeline of which only the other lowering draws is not asked for.
    if cfg!(feature = "planes") && !(0..out.pipelines.len()).all(|i| out.draws.iter().any(|d| d.pipe == i)) {
        let kept: Vec<usize> = (0..out.pipelines.len()).filter(|i| out.draws.iter().any(|d| d.pipe == *i)).collect();
        out.pipelines = kept.iter().map(|&i| Arc::clone(&out.pipelines[i])).collect();
        for d in &mut out.draws { d.pipe = kept.iter().position(|&i| i == d.pipe).unwrap_or(d.pipe) }
    }
    if chain && level > 0 && let Some(i) = out.textures.iter().position(|t| t.0 == c0.texture) {
        if uipass::split(&out.draws) { return no("ui-chain-parts", "a pass of the chain in several parts") }
        out.one = Some(uichain::one(level, i, &out.draws, |p| fragment(&out.pipelines[p]))?);
    }
    let mut names: Vec<String> = out.pipelines.iter().map(|p| format!("{}+{}", p.vertex.name, p.fragment.as_ref().map_or("", |f| f.name.as_str()))).collect();
    names.sort();
    names.dedup();
    let levels = if out.levels.iter().any(|&l| l > 1) { " levels" } else {
        // Level 0 of the chain is what any picture without levels is asked for. A further one is asked of a picture that has only one: that is proved by a pass of its own.
        match out.one { None => "", Some(one) if one.level == 0 => " one level", Some(_) => " one level further on" }
    };
    let drawn = if level > 0 { " into a level" } else { "" };
    let half = if t0.pixel_format == RGBA16F { " half" } else { "" };
    let wide = if target == WIDE { " wide" } else { "" };
    let two = if out.textures.iter().any(|t| rec.textures[&t.0].pixel_format == uipass::TWO_PLANES as u64) { " planes" } else { "" };
    // A picture of triangles proves nothing of the lines and points a pipeline draws: they have states of their own.
    let kind = |t: Topology, name: &'static str| if out.draws.iter().any(|d| d.topology == t) { name } else { "" };
    let (lines, points) = (kind(Topology::Lines, " lines"), kind(Topology::Points, " points"));
    let deep = if out.depth.is_some() { " depth" } else { "" };
    let some = if out.part.is_some() { " part" } else { "" };
    out.astc = out.textures.iter().any(|t| rec.textures[&t.0].pixel_format == uipass::ASTC as u64);
    let blocks = if out.astc { " astc" } else { "" };
    out.ten = out.textures.iter().any(|t| rec.textures[&t.0].pixel_format == uipass::TEN_BITS as u64);
    let xr = if out.ten { " xr" } else { "" };
    out.shape = format!("{} {} atts={}{levels}{two}{lines}{points}{drawn}{half}{wide}{deep}{blocks}{xr}{some}", if names.is_empty() { "nothing".into() } else { names.join(",") }, ["dontcare", "load", "clear"].get(c0.load as usize).unwrap_or(&"?"), colors.len());
    // The read comes at once, so its size is limited before it. A single level counts as the first, which is larger.
    let texels = |t: &RecTexture, levels: u32| if t.pixel_format == uipass::ASTC as u64 { 16 * t.width.div_ceil(4).next_power_of_two() * t.height.div_ceil(4).next_power_of_two() } else if levels > 1 { uimips::offsets(t.width as u32, t.height as u32, levels, bytes_of(t.pixel_format) as u32)[levels as usize] } else { t.width * t.height * bytes_of(t.pixel_format) };
    let bytes: u64 = out.buffers.iter().map(|b| rec.buffers[b].len).sum::<u64>() + out.textures.iter().zip(&out.levels).map(|(t, l)| texels(&rec.textures[&t.0], *l)).sum::<u64>();
    if bytes > uipass::DATA_MOST {
        return no("ui-size", format!("the pass reads {bytes:#x} bytes"));
    }
    Ok(out)
}

fn fragment(p: &RecPipeline) -> &str { p.fragment.as_ref().map_or("", |f| f.name.as_str()) }

/// Whether this is the function iOS draws lines and points with: all 249 line lists and 235 point draws of the recording, none of its triangles (`ui_census`).
/// It states a point's size, 1.0. That is asked by name and constants, because nothing the GPU is given tells: metal2vulkan writes a size of 1.0 for a function
/// without one too, whose points Metal does not draw; and the size is in no word of the state or the stream (capui7, 1 to 511 pixels).
fn lines_and_points(f: &RecFn) -> bool {
    const CONSTANTS: [(u32, u32, u8); 5] = [(0, 53, 0), (3, 49, 1), (46, 53, 0), (53, 49, 0), (54, 49, 0)];
    let mut have: Vec<_> = f.constants.iter().collect();
    have.sort();
    f.name == "fixed_vert_lph_spc" && have.iter().map(|c| (c.0, c.1, &c.2[..])).eq(CONSTANTS.iter().map(|c| (c.0, c.1, std::slice::from_ref(&c.2))))
}

/// What is drawn, by `MTLPrimitiveType`, with the names the run's first line says: so the log, and the library's own bytes, tell what a library draws.
/// Not line strips (2): iOS draws none, and capui7's words of them are in no code.
const PRIMITIVES: &[(u64, Topology, &str)] = &[(0, Topology::Points, "point lists"), (1, Topology::Lines, "line lists"), (3, Topology::Triangles, "triangle lists"), (4, Topology::Strip, "triangle strips")];

/// Bytes a texel of the sampled formats.
fn bytes_of(format: u64) -> u64 {
    if format == uipass::TWO_PLANES as u64 { return 3 }
    if format == uipass::ASTC as u64 { return 1 } // 16 for 16 texels
    u32::try_from(format).ok().and_then(uipass::texel_bytes).unwrap_or(4) as u64
}

/// What an equal turn proves: the pass's shape at its size, whose words are its own, with these pipelines (their blending and write masks, too), whose
/// programs lie in memory as they did then (`prints`, [`State::prints_of`]), clear colour, and formats and levels of textures.
#[cfg(feature = "turn")]
fn in_place(p: &Plan, rec: &PassRecord, prints: &[uipass::Print]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    let mut pipes: Vec<String> = p.pipelines.iter().map(|q| format!("{q:?}")).collect();
    pipes.sort();
    pipes.hash(&mut h);
    let prints: String = prints.iter().flatten().map(|b| format!("{b:02x}")).collect();
    // The kinds, not how many of each: a pass with one icon more has the same words.
    let textures: std::collections::BTreeSet<_> = p.textures.iter().zip(&p.levels).map(|(t, l)| (rec.textures.get(&t.0).map_or(0, |t| t.pixel_format), *l)).collect();
    format!("{} {}x{} format {} clear {:x?} textures {textures:?} pipelines {:016x} {prints}", p.shape, p.width, p.height, p.format, p.clear, h.finish())
}

/// Submits of a shape in a run with turns once something of it came out different, if `SMELT_UI_EACH` is more.
const BARRED_EACH: u32 = 10;
/// Submits beyond `SMELT_UI_EACH` that a pipeline gets which no equal picture has shown yet: many passes have one shape's name, and others may have used it up.
const UNPROVED_EXTRA: u32 = 3;
/// For how many passes the same pipelines rest after an equal picture by copies that proved none of them anew, in a run with turns: twice as many each time, and at most so
/// many. Never for good: a screen of one colour says nothing, and the next picture may.
const REST: (u64, u64) = (8, 512);
/// So many passes without a submit though some wait: said by name, and again after as many.
const STANDS: u64 = 2000;

/// Whether an equal turn proves its pass for iOS's own image: not one that is barred by its shape or a pipeline, not one where Vulkan changed nothing of what it loaded (a dropped job comes out equal there, too: all3), and
/// not one with a vertex program of ours, which never goes there (`uishared::into`).
#[cfg(feature = "turn")]
fn proves(barred: bool, changed: Option<u64>, vert: bool) -> bool {
    !barred && !vert && changed.is_none_or(|c| c > 0)
}

/// `SMELT_UI_ASTC=1`.
static ASTC_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `SMELT_UI_EMPTY=1`.
static EMPTY_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// So many submits show such a kind, and for so many passes after its first the others make way at most. (Runs joint1, joint3c, home then Settings: all 236 and 587 passes with depth and all
/// 104 and 134 with an ASTC texture came among the first 20,000 of 290,000.)
const FIRST: (u32, u64) = (5, 20_000);
/// A picture of at most so many pixels is copied before a pass that loads it, without being asked for, while such a kind is to be shown: passes with depth come in bursts (iOS's recording:
/// 416 in 26 of 3,000 frames, none larger than this), and the first of a burst would only ask.
const FIRST_COPY: u64 = 512 * 512;

/// Whether a pass is of a kind that gets no turn yet, whatever its copies proved.
#[cfg(feature = "turn")]
fn copies_only(p: &Plan) -> bool {
    p.depth.is_some() || p.astc || p.ten || p.draws.is_empty() || p.draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points))
}

/// The kind of which a run sees few that a pass is of, by the name in its shape.
fn rare(p: &Plan) -> Option<&'static str> {
    if p.depth.is_some() { Some("depth") } else if p.astc { Some("astc") } else if p.ten { Some("xr") } else if p.draws.is_empty() { Some("empty") } else if p.part.is_some() { Some("part") } else { None }
}

/// What became of the passes of one kind that came as far as asking for a turn.
#[derive(Debug, Default)]
struct OfKind {
    /// The number of the first.
    met: u64,
    sent: u32,
    /// Those that waited: for a compile, behind another pass, for a copy of what they load.
    waited: [u64; 3],
}
/// `SMELT_UI_XR=1`.
static TEN_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `SMELT_UI_PART=1`.
static PART_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Not `SMELT_UI_HALF=also`: once a clearing pass into RGBA16F came out equal, the run is for those alone.
static HALF_ALONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether a run does without this pass once a clearing pass came out equal: it is for passes with levels (`mips`) or into RGBA16F (`half`) alone, and this is neither.
fn beside_the_run(levels: bool, half: bool, mips: bool, halves: bool) -> bool {
    (mips || halves) && !(mips && levels || halves && half)
}

/// Why a pass into a part of its target is not drawn while they are off.
fn without_parts(p: &Plan, on: bool) -> Result<(), No> {
    p.part.filter(|_| !on).map_or(Ok(()), |(w, h)| no("ui-part", format!("renders {w}x{h} of its target, and SMELT_UI_PART is not 1")))
}
/// `SMELT_UI_LINES=1`.
static LINES_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn lines_on() -> bool { LINES_ON.load(std::sync::atomic::Ordering::Relaxed) }

/// Why a pass with lines or points is not drawn while they are off, under the names they have always had.
fn without_lines(p: &Plan, on: bool) -> Result<(), No> {
    let first = p.draws.iter().find(|d| matches!(d.topology, Topology::Lines | Topology::Points)).filter(|_| !on);
    first.map_or(Ok(()), |d| no(if d.topology == Topology::Lines { "ui-primitive:1" } else { "ui-primitive:0" }, "SMELT_UI_LINES is not 1"))
}

/// The run's switches.
#[derive(Clone, Debug)]
pub struct Settings {
    pub most: u32,
    pub each: u32,
    pub load: bool,
    pub dump: Option<PathBuf>,
    /// The fewest (not included) and the most triangles of a pass.
    pub triangles: (u64, u64),
    /// Passes seen before the first is drawn.
    pub from: u64,
    /// Only passes that read levels, after the first equal one.
    pub mips: bool,
    /// `SMELT_UI_TURN`: Some(true) draws into iOS's own image.
    pub turn: Option<bool>,
    /// `SMELT_UI_TURN=dry`: into it, and Vulkan draws the pass all the same.
    pub dry: bool,
    /// `SMELT_UI_INTO` (5): the most passes of this process that are really left to us; after them every one goes dry again.
    pub into: u32,
    /// Passes into RGBA16F, and only those after the first equal one.
    pub half: bool,
}

/// "2000" or "1500-2000"; anything else is the usual limit.
fn triangle_range(v: Option<&str>) -> (u64, u64) {
    let usual = (0, uipass::TRIANGLES_MOST);
    let Some(v) = v else { return usual };
    let (from, to) = v.split_once('-').unwrap_or(("0", v));
    match (from.trim().parse(), to.trim().parse()) {
        (Ok(a), Ok(b)) if a < b && b <= uipass::TRIANGLES_MOST => (a, b),
        _ => usual,
    }
}

impl Settings {
    fn from_env() -> Settings {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let n = |k: &str, d: u32| var(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Settings { most: n("SMELT_UI_MAX", 40), each: n("SMELT_UI_EACH", 3), load: var("SMELT_UI_LOAD").as_deref() == Some("1"), dump: var("SMELT_UI_DUMP").map(PathBuf::from),
            triangles: triangle_range(var("SMELT_UI_TRIANGLES").as_deref()),
            from: var("SMELT_UI_FROM").and_then(|v| v.parse().ok()).unwrap_or(0), mips: var("SMELT_UI_MIPS").as_deref() == Some("1"),
            turn: match var("SMELT_UI_TURN").as_deref() { Some("beside") => Some(false), Some("into" | "dry") => Some(true), _ => None }, dry: var("SMELT_UI_TURN").as_deref() == Some("dry"), into: n("SMELT_UI_INTO", 5),
            half: cfg!(feature = "half") && var("SMELT_UI_HALF").is_some_and(|v| v == "1" || v == "also") }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Compile {
    /// Asked for, after this many rounds of tries that failed.
    Asked(u32),
    /// The worker's pipeline of this number.
    Done(usize),
    Refused(No),
    /// Every try of these many rounds gave a snapshot without the draw, the last then: asked for again after [`GRAB_AGAIN`].
    /// Why, how many rounds it had, and how many passes were seen then.
    Later(No, u32, u64),
}

/// The class of a compile whose tries all failed for a reason that passes (`vendorgrab::may_pass`).
const BUSY: &str = "ui-grab";
/// For how many passes such a pipeline rests, and how many rounds of grabs it gets. Each try costs iOS about 0.7 s where all of a round are lost: six
/// rounds one after the other took ui8 from 45 to 14 frames a second. So a round after the first is one try.
const GRAB_AGAIN: u64 = 300;
const GRAB_ROUNDS: u32 = 4;
/// This many pipelines lost in a row: then one try of one pipeline in [`GRAB_AGAIN`] passes, for all of them together, until one works; this many at most.
const GRAB_LOST: u32 = 3;
const GRAB_PROBES: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Idle,
    /// The pass of this number was told to copy; it has not reached `try_pass` yet.
    Given(u64, Instant),
    /// A row whose last pass has this number was promised to be ours. Its passes reach `try_pass` one by one, as those of any row, and none of them is what we wait for: the row is ([`Ui::row_given`]).
    #[cfg(feature = "rows")]
    Row(u64, Instant),
    Taken,
}

/// A turn whose pass never came to our thread is taken back after this long: the hook drops a pass where the executor's queue is full, and tells nobody. If it comes after all,
/// it is let go, and Vulkan with it.
const GIVEN_FOR: Duration = Duration::from_secs(1);
/// So long a request for what a pass loads stands.
const ASKED_FOR: Duration = Duration::from_secs(2);
/// The longest wait for a pass's copies.
const COPY_FOR: Duration = Duration::from_secs(2);
/// Dry jobs into iOS's own image that are dumped before they go.
#[cfg(feature = "turn")]
const INTO_DUMPS: u32 = 3;
/// Pictures that came out equal kept in the dump.
const EQUAL_DUMPS: u32 = 4;

#[derive(Debug)]
struct Counts {
    seen: u64,
    submitted: u32,
    equal: u32,
    different: u32,
    worst: (u64, u32),
    waiting: u64,
    enough: u64,
    refused: BTreeMap<String, (u64, String)>,
}

/// How long Vulkan waited in the turns, in microseconds, and what the ones into iOS's image did.
#[derive(Default)]
struct TurnSums {
    /// Of the passes whose buffers are read where iOS wrote them, by size and shape: what came of the first ones, which are held against copies.
    #[cfg(feature = "turn")]
    against: BTreeMap<String, against::Against>,
    /// One of them differed and nobody knows why: no buffer is read in place any more in this process.
    #[cfg(feature = "turn")]
    rings_off: bool,
    /// "real": left out of Vulkan's work, or meant to be; "dry": into iOS's image, and Vulkan drew; "beside".
    waits: BTreeMap<&'static str, Vec<u64>>,
    drawn: BTreeMap<String, u32>,
    /// Nothing had changed at the places looked at.
    unchanged: BTreeMap<&'static str, u32>,
    /// Passes that nothing but a missing proof kept from being ours, by the first that is missing: "by copies" (others of its
    /// name were equal, not its own pipelines; a name never seen equal is not counted), "in a turn", "dry".
    unproved: BTreeMap<&'static str, u64>,
    /// How often all proofs were forgotten.
    forgotten: u32,
}

impl TurnSums {
    /// None: there was no turn.
    fn line(&self) -> Option<String> {
        let of = |v: &Vec<u64>| {
            let mut v = v.clone();
            v.sort_unstable();
            let at = |p: usize| v[(v.len() * p / 100).min(v.len() - 1)];
            format!("{} (median {}, 95 % {}, most {})", v.len(), at(50), at(95), v[v.len() - 1])
        };
        let waits: Vec<String> = self.waits.iter().map(|(k, v)| format!("{k} {}", of(v))).collect();
        (!waits.is_empty() || !self.unproved.is_empty()).then(|| format!("turns, and how many us Vulkan waited: {}; nothing changed {:?}; turn-unproved, waited for a proof {:?}, all proofs forgotten {} times; DRAWN by shape {:?}",
            waits.join(", "), self.unchanged, self.unproved, self.forgotten, self.drawn))
    }
}

/// The passes drawn into landing buffers in this process (SHARED-TARGETS.md, "The first dry run").
#[derive(Debug, Default)]
struct Landings {
    /// Jobs sent into one.
    sent: u32,
    last: Option<Instant>,
    /// Pictures compared with Vulkan's: all, those that were equal and in which our job changed the buffer, and those that say nothing.
    compared: u32,
    good: u32,
    nothing: u32,
    different: u32,
}

/// What decides whether a pass writes every pixel of its target, as far as its record says without its vertices: the shape, the size and what each draw counts. (In the logs of all
/// runs to land4, sizes 126x126, 164x164, 174x174 and 212x212, one draw each: all 727 passes of 8 triangles wrote every pixel, and of 43 with 2 or 4 none did but one that came out different.)
#[cfg(feature = "landing")]
fn outline(p: &Plan) -> String {
    format!("{} {}x{} {:?}", p.shape, p.width, p.height, p.draws.iter().map(|d| (d.count, d.instances, d.scissor)).collect::<Vec<_>>())
}

/// So many equal copies may show that such a pass leaves pixels out; then it is not looked at again.
#[cfg(feature = "landing")]
const WHOLE_TRIES: u32 = 3;

/// Turns with a landing in a run, and the time between two.
const LANDINGS: (u32, Duration) = (40, Duration::from_millis(250));

/// `SMELT_UI_LANDING_SIZE=126x126`: passes of that size alone are drawn into landing buffers. Without it all are.
#[cfg(feature = "landing")]
fn landing_size(w: u32, h: u32) -> bool {
    static SIZE: OnceLock<Option<String>> = OnceLock::new();
    SIZE.get_or_init(|| std::env::var("SMELT_UI_LANDING_SIZE").ok().filter(|v| !v.trim().is_empty())).as_ref().is_none_or(|v| v.trim() == format!("{w}x{h}"))
}

struct State {
    turn: Turn,
    landings: Landings,
    #[cfg(feature = "rows")]
    rows: row::Rows,
    /// Of passes with undefined contents, by [`outline`]: whether the last equal copy had every pixel written, and how many were looked at.
    #[cfg(feature = "landing")]
    whole: BTreeMap<String, (bool, u32)>,
    /// The pass that got no landing for want of such a copy: it is copied although its shape is proved.
    #[cfg(feature = "landing")]
    look: Option<u64>,
    /// `SMELT_UI_FIRST=1`: while a kind of which a run sees few is still to be shown ([`State::due`]), other passes make way for it.
    first: bool,
    /// By [`rare`]; "other": the rest.
    kinds: BTreeMap<&'static str, OfKind>,
    /// Passes that made way for a rare kind.
    made_way: u64,
    compiles: Vec<(Arc<RecPipeline>, Compile)>,
    /// Those asked for, and what waits for them. A [`Message::Compile`] is a turn of whichever is next.
    queue: uiqueue::Queue,
    shapes: BTreeMap<String, u32>,
    counts: Counts,
    /// The pass whose turn it is (not [`Turn::Idle`]) is one Vulkan waits behind: our thread gets nothing else to do before it.
    vulkan_waits: bool,
    /// The shapes that came out equal by copies.
    equal_shapes: std::collections::BTreeSet<String>,
    /// Those that came out equal from iOS's own memory in a turn, with their size ([`in_place`]): what may be drawn into iOS's image.
    equal_in_place: std::collections::BTreeSet<String>,
    /// Those of them whose job into iOS's image left there what it left in our memory ([`crate::uishared::End::Dry`]), and changed something: what may be
    /// drawn in Vulkan's stead.
    equal_dry: std::collections::BTreeSet<String>,
    /// Of each pipeline the worker made: what was placed of it ([`Pipes::print`]).
    prints: Vec<Option<uipass::Print>>,
    /// Those of the pipelines that were in an equal picture by copies.
    equal_prints: std::collections::BTreeSet<uipass::Print>,
    /// Submits beyond `SMELT_UI_EACH` with a pipeline that was not among `equal_prints` then ([`UNPROVED_EXTRA`]).
    extra: BTreeMap<uipass::Print, u32>,
    /// Those of them that had a changed pixel no other pipeline's draws could reach ([`shown`]): proved by a pixel of their own, not by the whole picture alone.
    own_pixels: std::collections::BTreeSet<uipass::Print>,
    /// Equal pictures by copies in a row that proved nothing new, for each set of pipelines, and the pass from which they are drawn again ([`REST`]).
    vain: BTreeMap<Vec<uipass::Print>, (u32, u64)>,
    /// Those of the pipelines that were in a picture that came out different, whichever of them it was: never proved again in this process. One that is
    /// covered, or draws nothing, in some other shape would be "equal" there.
    barred_prints: std::collections::BTreeSet<uipass::Print>,
    /// What came of the turns ([`TurnSums`]).
    turns: TurnSums,
    /// Shapes of which any picture came out different, by copies or in a turn: no turn into iOS's image, for the whole process.
    barred: std::collections::BTreeSet<String>,
    /// The worker's pipelines with a program of ours (`uiown::ours`).
    ours: Option<std::collections::BTreeSet<usize>>,
    /// Clearing passes that came out equal: into 8-bit formats, and into RGBA16F.
    equal_clears: [u32; 2],
    /// Colour 0's width, height and format of the passes that load and lacked nothing but their earlier contents, and when one first and last asked: the next such ones are
    /// copied before they begin. A place for each: with a single one, two passes of different sizes in every frame took it from each other for good (step3i).
    before: BTreeMap<(u64, u64, u64), (Instant, Instant)>,
    /// The counts at the last submit: submits, passes seen, passes that waited; and from which pass on a standstill is named ([`State::stands`]).
    since: (u32, u64, u64, u64),
    /// Turns nobody took ([`Ui::state`]).
    taken_back: u64,
    /// Why there is no submit any more; the first wins.
    over: Option<String>,
    /// It was a hang or a fault: the hook is to turn itself off.
    fault: bool,
    /// A copy came with level 0 alone ([`ONE_LEVEL`]).
    one_level: bool,
    said: Option<(Instant, String)>,
}

enum Message {
    Compile(Arc<RecPipeline>),
    Pass(Box<Taken>),
    #[cfg(feature = "rows")]
    Row(Box<row::Taken>),
    /// Slots for a row that was not asked for, for want of them.
    #[cfg(feature = "rows")]
    Room(Box<row::Room>),
}

impl Message {
    /// Vulkan may be waiting for it: it goes before compiles.
    fn urgent(&self) -> bool { !matches!(self, Message::Compile(_)) }
}

/// A pass in our hands: what `plan` made of it, and its buffers' bytes as its commit left them ([`Ui::take`]).
struct Taken {
    seq: u64,
    record: Arc<PassRecord>,
    plan: Plan,
    pipes: Vec<usize>,
    buffers: Result<Vec<Arc<Vec<u8>>>, No>,
}

/// What the hook's threads share with ours.
pub struct Ui {
    settings: Settings,
    sampled: Sampled,
    state: Mutex<State>,
    worker: Mutex<Sender<Message>>,
}

macro_rules! say { ($($t:tt)*) => { eprintln!("smelt-hybrid: ui: {}", format_args!($($t)*)) } }

#[cfg(feature = "rows")]
mod row;
#[cfg(feature = "timing")]
mod picture;
#[cfg(feature = "turn")]
mod against;

impl Ui {
    fn new(settings: Settings, sampled: Sampled, worker: Sender<Message>) -> Ui {
        let counts = Counts { seen: 0, submitted: 0, equal: 0, different: 0, worst: (0, 0), waiting: 0, enough: 0, refused: BTreeMap::new() };
        let state = State { turn: Turn::Idle, #[cfg(feature = "rows")] rows: Default::default(), first: std::env::var("SMELT_UI_FIRST").is_ok_and(|v| v == "1"), kinds: Default::default(), made_way: 0, landings: Default::default(), #[cfg(feature = "landing")] whole: Default::default(), #[cfg(feature = "landing")] look: None, compiles: vec![], queue: Default::default(), shapes: BTreeMap::new(), counts, equal_clears: [0; 2], before: BTreeMap::new(), since: (0, 0, 0, STANDS), taken_back: 0, ours: None, vulkan_waits: false, equal_shapes: Default::default(), equal_in_place: Default::default(), equal_dry: Default::default(), prints: vec![], equal_prints: Default::default(), extra: Default::default(), own_pixels: Default::default(), vain: Default::default(), barred_prints: Default::default(), turns: Default::default(), barred: Default::default(), over: None, fault: false, one_level: false, said: None };
        Ui { settings, sampled, state: Mutex::new(state), worker: Mutex::new(worker) }
    }

    /// Our state. A turn that was given and that nobody took within [`GIVEN_FOR`] is taken back here, where whoever wants to know anything comes by.
    fn state(&self) -> MutexGuard<'_, State> {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let given = match s.turn {
            Turn::Given(seq, at) => Some((seq, at)),
            #[cfg(feature = "rows")]
            Turn::Row(seq, at) => Some((seq, at)),
            _ => None,
        };
        if let Some((seq, at)) = given && at.elapsed() > GIVEN_FOR {
            (s.turn, s.vulkan_waits) = (Turn::Idle, false);
            s.taken_back += 1;
            say!("the turn of pass {seq} is taken back: nothing of it came to our thread for {:.1} s ({} times)", at.elapsed().as_secs_f32(), s.taken_back);
        }
        s
    }

    fn send(&self, m: Message) -> bool {
        self.worker.lock().unwrap_or_else(|p| p.into_inner()).send(m).is_ok()
    }

    /// The end of a recorded pass, on the guest's thread: true makes its command buffer copy what we need.
    pub fn after(&self, seq: u64, rec: &PassRecord) -> bool {
        if self.state().over.is_some() {
            return false;
        }
        let plan = uisession::planned(|| plan(rec, self.sampled));
        let mut s = self.state();
        s.counts.seen += 1;
        // Asked for a turn, and the hook gave none (its sources were not kept yet, say): the next pass may have one.
        #[cfg(feature = "turn")]
        if rec.turn.is_none() && matches!(s.turn, Turn::Given(n, _) if n == seq) {
            (s.turn, s.vulkan_waits) = (Turn::Idle, false);
        }
        // Its landing lacks a copy of just these draws.
        #[cfg(feature = "landing")]
        let look = s.look.take() == Some(seq);
        #[cfg(not(feature = "landing"))]
        let look = false;
        #[cfg(feature = "timing")]
        if let Some(copies) = picture::offered(self, &mut s, seq, rec, &plan) { return copies }
        // A row lacked one, of a pass like this.
        #[cfg(feature = "rows")]
        let (row, look) = { let row = s.rows.look.is_some() && plan.as_ref().is_ok_and(|p| s.rows.look.as_ref() == Some(&outline(p))); (row, look || row) };
        let ours = match plan {
            Err(why) => {
                s.refuse(why);
                false
            }
            // Equal by copies already: the submits left are for its turns.
            Ok(p) if !look && self.settings.turn.is_some() && (s.proved_by_copies(&p) || s.rests(&p)) => {
                s.counts.enough += 1;
                false
            }
            Ok(p) => self.turn(&mut s, seq, &p, rec.before.is_some()),
        };
        // Kept until one of them is copied.
        #[cfg(feature = "rows")]
        if row && ours { s.rows.look = None }
        if let Some(l) = s.stands() { say!("{l}") }
        s.summary(false);
        ours
    }

    fn turn(&self, s: &mut State, seq: u64, p: &Plan, before: bool) -> bool {
        if s.over.is_some() {
            return false;
        }
        let half = p.format == RGBA16F;
        if let Err(why) = without_lines(p, lines_on()).and_then(|()| without_parts(p, PART_ON.load(std::sync::atomic::Ordering::Relaxed))) {
            s.refuse(why);
            return false;
        }
        if p.draws.is_empty() && !EMPTY_ON.load(std::sync::atomic::Ordering::Relaxed) {
            s.refuse(No("ui-empty".into(), "a clear without a draw, and SMELT_UI_EMPTY is not 1".into()));
            return false;
        }
        if p.ten && !TEN_ON.load(std::sync::atomic::Ordering::Relaxed) {
            s.refuse(No(format!("ui-texture-format:{}", uipass::TEN_BITS), "SMELT_UI_XR is not 1".into()));
            return false;
        }
        if p.astc && !ASTC_ON.load(std::sync::atomic::Ordering::Relaxed) {
            s.refuse(No(format!("ui-texture-format:{}", uipass::ASTC), "SMELT_UI_ASTC is not 1".into()));
            return false;
        }
        if p.depth.is_some() && crate::pvrexec::depth_buffer().is_none() {
            s.refuse(No("ui-depth".into(), "SMELT_UI_DEPTH is not 1".into()));
            return false;
        }
        if half && !self.settings.half {
            s.refuse(No(format!("ui-target-format:{RGBA16F}"), "SMELT_UI_HALF is not 1".into()));
            return false;
        }
        if (p.load || uipass::split(&p.draws)) && !self.settings.load {
            s.refuse(No("ui-load".into(), "colour 0 is loaded, and SMELT_UI_LOAD is not 1".into()));
            return false;
        }
        let (n, (from, most)) = (uipass::triangles(&p.draws), self.settings.triangles);
        if n > most {
            s.refuse(No("ui-limit".into(), format!("{n} triangles in one pass (at most {most})")));
            return false;
        }
        if let Some((class, why)) = uipass::over(&p.draws, uipass::scissors_most(uipass::target_for(p.width, p.height), p.format)) {
            s.refuse(No(class.into(), why));
            return false;
        }
        let levels = p.levels.iter().any(|&l| l > 1) || p.one.is_some();
        if (levels || p.level > 0) && s.one_level {
            s.refuse(No("ui-mipmaps".into(), ONE_LEVEL.into()));
            return false;
        }
        if s.counts.seen < self.settings.from {
            s.counts.waiting += 1;
            return false;
        }
        // Some clearing pass has to come out equal before those that load are drawn; then only what the run is for.
        let halves = self.settings.half && HALF_ALONE.load(std::sync::atomic::Ordering::Relaxed);
        if s.equal_clears != [0; 2] && (from > 0 && n <= from || beside_the_run(levels, half, self.settings.mips, halves)) {
            s.counts.enough += 1;
            return false;
        }
        let kind = rare(p);
        let seen = s.counts.seen;
        s.kinds.entry(kind.unwrap_or("other")).or_insert_with(|| OfKind { met: seen, ..OfKind::default() });
        // The first equal picture is anybody's: without one nothing that loads is drawn.
        if kind.is_none() && s.equal_clears[0] > 0 && s.due() {
            s.made_way += 1;
            return false;
        }
        // Of what came out different a few more pictures, to see how: nothing proves it any more, and it would use up the run.
        let each = if self.settings.turn.is_some() && s.barred(p) { self.settings.each.min(BARRED_EACH) } else { self.settings.each };
        if s.shapes.get(&p.shape).is_some_and(|&n| n >= each) && !s.wanted_beyond(p) {
            s.counts.enough += 1;
            return false;
        }
        let mut ready = true;
        let free = s.turn == Turn::Idle;
        // Our thread would compile first, with draws of Vulkan's own, while Vulkan waits for our thread.
        let later = s.vulkan_waits && !free;
        for q in &p.pipelines {
            match s.compiles.iter().find(|(x, _)| Arc::ptr_eq(x, q) || x == q).map(|x| x.1.clone()) {
                Some(Compile::Done(_)) => {}
                Some(Compile::Asked(_)) => ready = false,
                Some(Compile::Later(why, rounds, at)) => {
                    if s.counts.seen < at + GRAB_AGAIN {
                        s.refuse(why);
                        return false;
                    }
                    ready = false;
                    if later { continue }
                    if let Some(x) = s.compiles.iter_mut().find(|(x, _)| Arc::ptr_eq(x, q) || x == q) {
                        x.1 = Compile::Asked(rounds);
                        let q = Arc::clone(&x.0);
                        s.queue.ask(&q);
                        self.send(Message::Compile(q));
                    }
                }
                Some(Compile::Refused(why)) => {
                    s.refuse(why);
                    return false;
                }
                None => {
                    ready = false;
                    if later { continue }
                    s.compiles.push((Arc::clone(q), Compile::Asked(0)));
                    s.queue.ask(q);
                    self.send(Message::Compile(Arc::clone(q)));
                }
            }
        }
        // With `SMELT_UI_OWN=1` the turns are for passes with a program of ours, once loading passes may be drawn: they get few.
        if ready && s.equal_clears[0] > 0 && s.ours.as_ref().is_some_and(|o| !s.compiles.iter().any(|(x, c)| matches!(c, Compile::Done(i) if o.contains(i)) && p.pipelines.iter().any(|q| Arc::ptr_eq(x, q) || x == q))) {
            s.counts.enough += 1;
            return false;
        }
        if !ready {
            s.queue.waits(&p.pipelines);
        }
        // Without the earlier contents: no equal clearing pass yet, or it was not our turn as the pass began.
        if !ready || !free || (p.load && !before) {
            s.counts.waiting += 1;
            s.kinds.entry(kind.unwrap_or("other")).or_default().waited[if !ready { 0 } else if !free { 1 } else { 2 }] += 1;
            // The runtime copies level 0 alone.
            if ready && free && p.level == 0 {
                s.before.retain(|_, (_, last)| last.elapsed() < ASKED_FOR);
                let now = Instant::now();
                s.before.entry((p.width as u64, p.height as u64, p.format)).or_insert((now, now)).1 = now;
            }
            return false;
        }
        s.before.remove(&(p.width as u64, p.height as u64, p.format));
        s.turn = Turn::Given(seq, Instant::now());
        s.vulkan_waits = false;
        true
    }

    /// Whether a pass whose target is Vulkan's alone gets a turn to be drawn into a landing buffer: of a shape and pipelines proved by copies, not too often, and none after one that differed.
    #[cfg(feature = "landing")]
    fn lands(&self, s: &mut State, seq: u64, rec: &PassRecord, p: &Plan, aside: bool) -> offload::Asked {
        let l = &s.landings;
        if !aside || s.over.is_some() || l.different > 0 || l.sent >= LANDINGS.0 || l.last.is_some_and(|at| at.elapsed() < LANDINGS.1) || !landing_size(p.width, p.height) || copies_only(p) { return None }
        if !s.proved_by_copies(p) {
            s.unproved("by copies");
            return None;
        }
        if let Err(why) = crate::turn::wanted_landing(rec, p) {
            s.refuse(why);
            return None;
        }
        // What the draws leave out of contents nobody defined is anything in Vulkan's picture and zero in ours: a difference that says nothing, and would end the landings.
        if p.undefined {
            let (whole, tries) = s.whole.get(&outline(p)).copied().unwrap_or_default();
            if !whole {
                if tries < WHOLE_TRIES { s.look = Some(seq) }
                s.unproved("every pixel written");
                return None;
            }
        }
        // Our thread has another pass in hand, or compiles.
        if s.turn != Turn::Idle || s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))) { return None }
        s.landings.last = Some(Instant::now());
        (s.turn, s.vulkan_waits) = (Turn::Given(seq, Instant::now()), true);
        Some(offload::TurnKind::Instead)
    }

    /// Whether the pass gets a turn instead of copies, and where, on the guest's thread, before [`after`](Self::after) is asked. `aside`: it may
    /// go before the pass.
    #[cfg(feature = "turn")]
    pub fn turned(&self, seq: u64, rec: &PassRecord, aside: bool) -> offload::Asked {
        use crate::turn::Use;
        use offload::TurnKind;
        let writes = self.settings.turn?;
        let p = plan(rec, self.sampled).ok()?; // `after` counts why
        let mut s = self.state();
        #[cfg(feature = "landing")]
        if rec.landing.is_some() { return self.lands(&mut s, seq, rec, &p, aside) }
        if !s.equal_shapes.contains(&p.shape) || copies_only(&p) {
            return None;
        }
        // Whether nothing but a proof keeps this pass from being ours, for the sums.
        let could = writes && aside && !s.barred(&p) && crate::turn::wanted(rec, &p, Use::Instead, crate::turn::copies()).is_ok();
        // A sibling of the same name was equal: that says nothing of this one's programs. `after` asks for its copies.
        if !s.proved_by_copies(&p) {
            if could {
                s.unproved("by copies");
            }
            return None;
        }
        let proved = s.prints_of(&p).is_some_and(|x| s.equal_in_place.contains(&in_place(&p, rec, &x)));
        if could && !proved {
            s.unproved("in a turn");
        }
        let (kind, what) = match writes && !s.barred(&p) && proved {
            true if aside => (TurnKind::Instead, Use::Instead),
            // Over Vulkan's finished picture nothing would repair a job that breaks off, and nothing looks at what it left.
            true => return None,
            false => (TurnKind::After, Use::Compare),
        };
        let asked = crate::turn::wanted(rec, &p, what, crate::turn::copies());
        // To compare a pass that loads, what it loaded must have been copied as it began. `turn` asks for that at the next pass of its size
        // and format (`before`), if nothing else is in this one's way.
        let load = what == Use::Compare && matches!(&asked, Err(No(c, _)) if c == "turn-load");
        if let Err(why) = asked && !load {
            s.refuse(why);
            return None;
        }
        if s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))) {
            return None;
        }
        if load {
            self.turn(&mut s, seq, &p, false);
            return None;
        }
        let ours = self.turn(&mut s, seq, &p, true);
        s.vulkan_waits |= ours;
        ours.then_some(kind)
    }

    /// A pass that loads its colour 0 begins: true copies that first. Only where a pass of this size and format was passed over for want of it a
    /// moment ago: a copy of every loaded picture is a whole screen each time (mips2, ui9).
    pub fn before(&self, width: u64, height: u64, format: u64) -> bool {
        let s = self.state();
        self.settings.load && s.over.is_none() && s.equal_clears[(format == RGBA16F) as usize] > 0 && s.turn == Turn::Idle
            && (s.before.get(&(width, height, format)).is_some_and(|(_, last)| last.elapsed() < ASKED_FOR) || width * height <= FIRST_COPY && s.due())
    }

    fn take(&self, pass: &PassView) -> Result<(), No> {
        let Some(record) = pass.record.clone() else { return Ok(()) };
        let pipes = {
            let mut s = self.state();
            if !matches!(s.turn, Turn::Given(n, _) if n == pass.seq) {
                return Ok(());
            }
            s.turn = Turn::Taken;
            let plan = plan(&record, self.sampled)?;
            let pipes = made_of(&s, &plan)?;
            (plan, pipes)
        };
        let (plan, pipes) = pipes;
        // With a turn our thread reads them, once Vulkan came to it: it holds the command buffer, whose end never comes before.
        #[cfg(feature = "turn")]
        if record.turn.is_some() {
            let t = Taken { seq: pass.seq, record, plan, pipes, buffers: Ok(vec![]) };
            return if self.send(Message::Pass(Box::new(t))) { Ok(()) } else { no("ui-worker", "its thread ended") };
        }
        // What the record reads is the runtime's copy of iOS's pages, and only a commit that uses it brings it up to date. This pass is not
        // committed yet: its indices, vertices and uniforms may still be an older frame's, or zeros (ui2, submit 1). So they are read the moment
        // its command buffer completed, before iOS hears of it, by a thread that waits for nothing else: ours may be compiling.
        let (seq, to) = (pass.seq, self.worker.lock().unwrap_or_else(|p| p.into_inner()).clone());
        let read = move || {
            let done = record.after.as_ref().map_or_else(|| Err("none asked for".to_string()), |l| l.wait(COPY_FOR).map(drop));
            let buffers = match done {
                Err(e) => no("ui-copy", format!("colour 0 after the pass: {e}")),
                Ok(()) => plan.buffers.iter().map(|id| match rec_bytes(&record, *id) {
                    Some(b) => Ok(Arc::new(b)),
                    None => no("ui-buffer", "the CPU cannot read it"),
                }).collect(),
            };
            // With our thread gone nobody waits for the answer.
            let _ = to.send(Message::Pass(Box::new(Taken { seq, record, plan, pipes, buffers })));
        };
        match std::thread::Builder::new().name("smelt-ui-bytes".into()).spawn(read) {
            Ok(_) => Ok(()),
            Err(e) => no("ui-worker", format!("no thread: {e}")),
        }
    }
}

impl Ui {
    /// Our thread is done with what it had in hand.
    fn finished(&self, what: &str, r: std::thread::Result<Result<(), No>>) {
        let mut s = self.state();
        (s.turn, s.vulkan_waits) = (Turn::Idle, false);
        match r {
            Ok(Ok(())) => {}
            Ok(Err(why)) => {
                say!("{what} not drawn: {}: {}", why.0, why.1);
                s.refuse(why);
            }
            Err(_) => s.end(format!("{what}: a panic"), true),
        }
        if s.counts.submitted >= self.settings.most {
            s.end(format!("SMELT_UI_MAX={} reached", self.settings.most), false);
        }
        s.summary(false);
    }
}

/// The worker's pipelines of a pass.
fn made_of(s: &State, plan: &Plan) -> Result<Vec<usize>, No> {
    plan.pipelines.iter().map(|q| match s.compiles.iter().find(|(x, _)| Arc::ptr_eq(x, q) || x == q) {
        Some((_, Compile::Done(i))) => Ok(*i),
        _ => no("ui-pipeline", "not compiled"),
    }).collect()
}

fn rec_bytes(rec: &PassRecord, id: u64) -> Option<Vec<u8>> {
    let b = rec.buffers.get(&id)?;
    b.bytes().filter(|x| x.len() as u64 == b.len)
}

impl State {
    fn refuse(&mut self, No(class, detail): No) {
        let e = self.counts.refused.entry(class).or_insert((0, detail));
        e.0 += 1;
    }

    /// What was placed of the pass's pipelines, each once. None: one of them is not made yet, or made room for others, or a block of it is not where it was
    /// placed.
    fn prints_of(&self, p: &Plan) -> Option<Vec<uipass::Print>> {
        let v = p.pipelines.iter().map(|q| match self.compiles.iter().find(|(x, _)| Arc::ptr_eq(x, q) || x == q) {
            Some((_, Compile::Done(i))) => self.prints.get(*i).copied().flatten(),
            _ => None,
        }).collect::<Option<std::collections::BTreeSet<_>>>()?;
        Some(v.into_iter().collect())
    }

    /// Whether a pass of this shape, and each of the pass's very pipelines, was in an equal picture by copies.
    fn proved_by_copies(&self, p: &Plan) -> bool {
        self.equal_shapes.contains(&p.shape) && self.prints_of(p).is_some_and(|v| v.iter().all(|x| self.equal_prints.contains(x) && !self.barred_prints.contains(x)))
    }

    /// Whether a pass of this shape, or with one of these pipelines, came out different before.
    fn barred(&self, p: &Plan) -> bool {
        self.barred.contains(&p.shape) || self.prints_of(p).is_some_and(|v| v.iter().any(|x| self.barred_prints.contains(x)))
    }

    /// Whether a pass of a shape that had its submits is still compared, by copies: for a pipeline that no equal picture has shown yet (one with a program of
    /// ours, if `SMELT_UI_OWN` is on). Not one that is barred or rests, nor beyond [`UNPROVED_EXTRA`]. One that is not made yet is to be made; that leads to no
    /// submit, so it needs no count.
    fn wanted_beyond(&self, p: &Plan) -> bool {
        !self.barred(p) && !self.rests(p) && p.pipelines.iter().any(|q| match self.compiles.iter().find(|(x, _)| Arc::ptr_eq(x, q) || x == q) {
            None | Some((_, Compile::Asked(_) | Compile::Later(..))) => true,
            Some((_, Compile::Refused(_))) => false,
            Some((_, Compile::Done(i))) => self.ours.as_ref().is_none_or(|o| o.contains(i))
                && self.prints.get(*i).copied().flatten().is_some_and(|x| !self.equal_prints.contains(&x) && self.extra.get(&x).is_none_or(|&n| n < UNPROVED_EXTRA)),
        })
    }

    /// Whether a kind of which a run sees few was met and is not shown yet.
    fn due(&self) -> bool {
        self.first && self.kinds.iter().any(|(k, x)| *k != "other" && x.sent < FIRST.0 && self.counts.seen < x.met + FIRST.1)
    }

    /// The passes by kind, for the summary: what did not become of a pass without a refusal, a summary's sums do not say.
    fn by_kind(&self) -> String {
        let one = |(k, x): (&&str, &OfKind)| format!("{k} {} sent, {} waited for a compile, {} behind another pass, {} for a copy of what they load (first: pass {})", x.sent, x.waited[0], x.waited[1], x.waited[2], x.met);
        format!("by kind: {}; {} others made way", self.kinds.iter().map(one).collect::<Vec<_>>().join("; "), self.made_way)
    }

    /// Counts a submit by copies: its number, and whether it is one beyond `each`.
    fn submitted(&mut self, shape: &str, pipes: &[usize], each: u32) -> (u32, bool) {
        let n = self.shapes.entry(shape.to_owned()).or_default();
        *n += 1;
        let beyond = *n > each;
        if beyond {
            for x in self.each(pipes) {
                if !self.equal_prints.contains(&x) { *self.extra.entry(x).or_default() += 1 }
            }
        }
        self.counts.submitted += 1;
        (self.counts.submitted, beyond)
    }

    /// Of how many pipelines the proof by copies stands, and of how many of them by a pixel of their own.
    fn proofs(&self) -> String {
        let good = |s: &std::collections::BTreeSet<uipass::Print>| s.difference(&self.barred_prints).count();
        format!("pipelines proved by copies {}, {} of them by a pixel no other's draws reach; barred {}", good(&self.equal_prints), good(&self.own_pixels), self.barred_prints.len())
    }

    #[cfg(feature = "turn")]
    fn unproved(&mut self, what: &'static str) {
        *self.turns.unproved.entry(what).or_default() += 1;
    }

    /// Pipelines made room for others, and are placed again when they come back: nothing proved before counts any more, and each shape
    /// gets its submits again. What came out different stays so.
    fn forget(&mut self) {
        self.equal_shapes.clear();
        self.equal_prints.clear();
        self.extra.clear();
        self.own_pixels.clear();
        self.vain.clear();
        self.equal_in_place.clear();
        self.equal_dry.clear();
        self.shapes.clear();
        self.turns.forgotten += 1;
    }

    /// What was placed of the worker's pipelines `pipes`, where anything can be said of it.
    fn placed(&self, pipes: &[usize]) -> Vec<uipass::Print> {
        pipes.iter().filter_map(|&i| self.prints.get(i).copied().flatten()).collect()
    }

    /// A picture of this shape with these pipelines came out equal by copies, and its pass had changed pixels, in reach of each pipeline as [`shown`] says. One that
    /// had none in its reach is not proved.
    fn equal(&mut self, shape: &str, pipes: &[usize], shown: &[(bool, bool)]) {
        self.equal_shapes.insert(shape.to_owned());
        let those = |of: fn(&(bool, bool)) -> bool| pipes.iter().zip(shown).filter(|x| of(x.1)).map(|x| *x.0).collect::<Vec<_>>();
        let (n, reached, own) = (self.equal_prints.len(), self.placed(&those(|x| x.0)), self.placed(&those(|x| x.1)));
        self.equal_prints.extend(reached);
        self.own_pixels.extend(own);
        if self.equal_prints.len() > n { self.vain.remove(&self.each(pipes)); } else { self.nothing_new(pipes) }
    }

    /// What was placed of `pipes`, each once and in order, as [`State::prints_of`] gives it.
    fn each(&self, pipes: &[usize]) -> Vec<uipass::Print> {
        let mut all = self.placed(pipes);
        all.sort_unstable();
        all.dedup();
        all
    }

    /// An equal picture by copies with these pipelines proved none of them anew: they rest, longer each time.
    fn nothing_new(&mut self, pipes: &[usize]) {
        let (all, seen) = (self.each(pipes), self.counts.seen);
        let v = self.vain.entry(all).or_default();
        v.0 += 1;
        v.1 = seen + (REST.0 << (v.0 - 1).min(16)).min(REST.1);
    }

    /// Whether the pass's pipelines rest now.
    fn rests(&self, p: &Plan) -> bool {
        self.prints_of(p).is_some_and(|v| self.vain.get(&v).is_some_and(|x| self.counts.seen < x.1))
    }

    /// The copies asked for, by size, and since when.
    fn requests(&self) -> String {
        let mut v: Vec<_> = self.before.iter().map(|((w, h, f), (first, _))| (first.elapsed(), format!("{w}x{h} format {f}"))).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        format!("copies asked for {}{}", v.len(), v.iter().map(|(t, what)| format!(", {what} for {:.1} s", t.as_secs_f32())).collect::<String>())
    }

    /// At every pass: the line that names a standstill, if this is one. Whatever the cause, a run that draws nothing more says so.
    fn stands(&mut self) -> Option<String> {
        let c = &self.counts;
        if c.submitted != self.since.0 {
            self.since = (c.submitted, c.seen, c.waiting, c.seen + STANDS);
        }
        if self.over.is_some() || c.seen < self.since.3 || c.waiting == self.since.2 { return None }
        self.since.3 = c.seen + STANDS;
        Some(format!("STANDSTILL: no submit for {} passes, {} of them waited; {}; turn {:?}, {} pipelines asked for, {} sets of pipelines rest", c.seen - self.since.1, c.waiting - self.since.2, self.requests(), self.turn,
            self.compiles.iter().filter(|(_, x)| matches!(x, Compile::Asked(_))).count(), self.vain.values().filter(|x| c.seen < x.1).count()))
    }

    /// A picture of this shape came out different: what others of it proved counts no more, and its pipelines are proved in no shape from now on.
    fn bar(&mut self, shape: &str, pipes: &[usize]) {
        self.equal_shapes.remove(shape);
        self.barred_prints.extend(self.placed(pipes));
        let other = |x: &String| !x.strip_prefix(shape).is_some_and(|x| x.starts_with(' '));
        self.equal_in_place.retain(other);
        self.equal_dry.retain(other);
        if self.barred.insert(shape.to_owned()) {
            say!("{shape}: never into iOS's image in this process");
        }
    }

    fn end(&mut self, why: String, fault: bool) {
        self.fault |= fault;
        if self.over.is_none() {
            say!("{}no more submits in this process: {why}", if fault { "STOP: " } else { "" });
            self.over = Some(why);
            self.summary(true);
        }
    }

    /// The summary line: when what it says of our own work changed, at most every 5 s, and at the end.
    fn summary(&mut self, now: bool) {
        let c = &self.counts;
        let done = |f: fn(&Compile) -> bool| self.compiles.iter().filter(|(_, x)| f(x)).count();
        let compiled = (done(|x| matches!(x, Compile::Done(_))), done(|x| matches!(x, Compile::Refused(_) | Compile::Later(..))), done(|x| matches!(x, Compile::Asked(_))));
        let key = format!("{} {} {} {compiled:?} {} {}", c.submitted, c.equal, c.different, c.refused.len(), c.seen / 2000);
        if !now && self.said.as_ref().is_some_and(|(at, k)| *k == key || at.elapsed() < Duration::from_secs(5)) {
            return;
        }
        let mut refused: Vec<_> = c.refused.iter().collect();
        refused.sort_by_key(|(_, x)| std::cmp::Reverse(x.0));
        say!("summary: seen {} submitted {} equal {} different {} (worst {} pixels, off by {}); waiting {} enough {}; pipelines {} compiled {} refused {} asked; refused {}",
            c.seen, c.submitted, c.equal, c.different, c.worst.0, c.worst.1, c.waiting, c.enough, compiled.0, compiled.1, compiled.2,
            refused.iter().map(|(k, (n, d))| format!("{k} {n} [{}]", d.chars().take(100).collect::<String>())).collect::<Vec<_>>().join(", "));
        say!("{}; {} passes waited since the last submit, {} passes ago; turns taken back {}", self.requests(), c.waiting - self.since.2.min(c.waiting), c.seen - self.since.1.min(c.seen), self.taken_back);
        if !self.kinds.is_empty() { say!("{}", self.by_kind()) }
        if let Some(l) = self.turns.line() { say!("{l}") }
        #[cfg(feature = "turn")]
        if !self.turns.against.is_empty() { say!("in place against copies, by shape: {:?}{}", self.turns.against, if self.turns.rings_off { "; off since one differed and nobody knows why" } else { "" }) }
        if self.landings.sent > 0 { say!("landings: {:?}", self.landings) }
        #[cfg(feature = "rows")]
        if self.rows.sent > 0 || self.rows.any.is_some() { say!("rows: {}", self.rows.line()) }
        if !self.equal_prints.is_empty() { say!("{}", self.proofs()) }
        self.said = Some((Instant::now(), key));
    }
}

/// The hook's executor: takes a pass whose turn it is and answers "not mine" for every one.
struct UiExec(Arc<Ui>);

impl OffloadExecutor for UiExec {
    fn try_pass(&mut self, pass: &PassView) -> Result<Option<Pixels>, String> {
        {
            let s = self.0.state();
            if s.fault {
                return Err(format!("ui: {}", s.over.as_deref().unwrap_or("fault")));
            }
        }
        if let Err(why) = self.0.take(pass) {
            let mut s = self.0.state();
            (s.turn, s.vulkan_waits) = (Turn::Idle, false);
            s.refuse(why);
        }
        Ok(None)
    }
}

type Grab = Box<dyn FnMut(&Arc<RecPipeline>) -> Result<VendorFound, String> + Send>;
type Words = fn(u64, usize) -> Option<Vec<u32>>;

/// Our thread's own.
struct Worker {
    ui: Arc<Ui>,
    base: IosBase,
    kicker: ReplayKicker,
    reload: Option<Reload>,
    pipes: Pipes,
    made: Vec<Pipe>,
    /// By the number of a pipeline in `made`: when it was last used, or None: it made room for others.
    used: Vec<Option<Instant>>,
    grab: Grab,
    /// The vendor driver's memory now ([`crate::vgrab_phone::read_words`]).
    words: Words,
    /// iOS's shared memory as the CPU sees it ([`crate::uishared::look`]).
    #[cfg_attr(not(feature = "turn"), allow(dead_code))]
    look: fn(i32, u64) -> Option<Vec<u8>>,
    #[cfg(feature = "turn")]
    cpu: &'static (dyn crate::uishared::Cpu + Sync),
    /// The pipelines found as they were placed, with this stamp of the placed programs ([`Programs::stamp`](crate::manydraws::Programs::stamp)): it is another whenever a
    /// block comes or goes, and none is ever written again, so until then they are.
    #[cfg(feature = "turn")]
    as_placed: (u64, std::collections::BTreeSet<usize>),
    /// Passes drawn in Vulkan's stead, or that may have been.
    #[cfg(feature = "turn")]
    drawn: std::cell::Cell<u32>,
    /// Jobs into iOS's own image that were dumped.
    #[cfg(feature = "turn")]
    intos: std::cell::Cell<u32>,
    /// How the passes drawn are like the ones before.
    likes: crate::uilike::Likes,
    likes_said: Option<Instant>,
    /// Pipelines in a row whose every grab was lost.
    lost: u32,
    /// Since then: grabs asked for all the same, and the pass from which the next may be. `grabbed`: the compile asked for last had a grab.
    probes: u32,
    probe_at: u64,
    grabbed: bool,
    bad_dumps: u32,
    good_dumps: u32,
    /// With `SMELT_UI_FENCES=1`: passes that came out equal, for one that samples the picture of another, and the pairs drawn so.
    equals: std::collections::VecDeque<uisession::Drawn>,
    chains: std::collections::BTreeSet<(String, String)>,
}
/// Passes kept so and their bytes; pairs of a run, and how often each is drawn by each way of waiting.
const DRAWN_MOST: (usize, usize) = (12, 96 << 20);
const CHAINS_MOST: usize = 16;
const CHAIN_TIMES: usize = 6;

/// Whether every pixel's first three bytes are the same.
pub fn grey(picture: &[u8]) -> bool {
    picture.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2])
}

/// How many colours a picture has, and how many pixels that are not zero.
pub fn content(picture: &[u8], bytes: usize) -> (usize, usize) {
    let p = || picture.chunks_exact(bytes);
    (p().collect::<std::collections::HashSet<_>>().len(), p().filter(|p| p.iter().any(|&b| b != 0)).count())
}

/// How many pixels of `bytes` bytes each differ between two pictures of one size.
pub fn changed(before: &[u8], after: &[u8], bytes: usize) -> usize {
    before.chunks_exact(bytes).zip(after.chunks_exact(bytes)).filter(|(a, b)| a != b).count()
}

/// What a picture shows of each pipeline of the pass, by the pixels the pass changed (`changed`, by their number): whether one lies in a scissor of its draws, and whether
/// one lies there that no other pipeline's scissors reach. Only the second is certainly its own; most scissors of iOS's are the whole target.
fn shown(p: &Plan, changed: &dyn Fn(usize) -> bool) -> Vec<(bool, bool)> {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut out = vec![(false, false); p.pipelines.len()];
    let mut spans: Vec<(usize, [usize; 4])> = p.draws.iter().filter(|d| d.count > 0 && d.instances > 0).map(|d| {
        let (s, end) = (d.scissor, |at: u32, len: u32, most: usize| (at as usize + len as usize).min(most));
        (d.pipe, [s.x as usize, end(s.x, s.w, w), s.y as usize, end(s.y, s.h, h)])
    }).collect();
    spans.sort_unstable();
    spans.dedup();
    for y in 0..h {
        let row: Vec<_> = spans.iter().filter(|(_, r)| (r[2]..r[3]).contains(&y)).collect();
        if row.iter().all(|(k, _)| out[*k] == (true, true)) { continue }
        for x in (0..w).filter(|x| changed(y * w + x)) {
            // Sorted by pipeline, so the first and the last that reach the pixel tell whether there are two.
            let mut here = row.iter().filter(|(_, r)| (r[0]..r[1]).contains(&x)).map(|(k, _)| *k);
            let Some(first) = here.next() else { continue };
            out[first].0 = true;
            let last = here.inspect(|k| out[*k].0 = true).last();
            if last.is_none_or(|k| k == first) { out[first].1 = true }
        }
    }
    out
}

/// Two pictures of `w` pixels a row, tight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub pixels: u64,
    /// Pixels off by one in some channel and no more.
    pub by_one: u64,
    /// The most a channel is off: a byte's value, or steps from one half to the next.
    pub most: u32,
    /// Halves: pixels with a NaN on one side or two unlike ones, which no number of steps describes.
    pub nans: u64,
    /// Halves: pixels where nothing differs but the sign of a zero.
    pub zeros: u64,
    pub first: Option<(u32, u32)>,
    /// x0, y0, x1, y1 of all of them, the ends included.
    pub rect: [u32; 4],
}

pub fn difference(a: &[u8], b: &[u8], w: u32) -> Difference {
    let mut d = Difference { rect: [u32::MAX, u32::MAX, 0, 0], ..Default::default() };
    for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        let off = p.iter().zip(q).map(|(x, y)| x.abs_diff(*y) as u32).max().unwrap_or(0);
        if off == 0 {
            continue;
        }
        let (x, y) = (i as u32 % w, i as u32 / w);
        d.pixels += 1;
        d.by_one += (off == 1) as u64;
        d.most = d.most.max(off);
        d.first.get_or_insert((x, y));
        d.rect = [d.rect[0].min(x), d.rect[1].min(y), d.rect[2].max(x), d.rect[3].max(y)];
    }
    if d.pixels == 0 {
        d.rect = [0; 4];
    }
    d
}

/// [`difference`] for RGBA16F: two pixels are the same if all their bits are. For the others, how many halves lie between them.
///
/// Nothing is let through as rounding. The pixel program blends, in the shader, and it is the one Vulkan drew with; clearing to zero, loading and
/// storing convert nothing. So a step of one is a fault to look for like any other.
pub fn difference_half(a: &[u8], b: &[u8], w: u32) -> Difference {
    let mut d = Difference { rect: [u32::MAX, u32::MAX, 0, 0], ..Default::default() };
    let half = |p: &[u8], c: usize| u16::from_le_bytes([p[2 * c], p[2 * c + 1]]);
    let nan = |h: u16| h & 0x7fff > 0x7c00;
    let at = |h: u16| if h & 0x8000 != 0 { -((h & 0x7fff) as i32) } else { h as i32 };
    for (i, (p, q)) in a.chunks_exact(8).zip(b.chunks_exact(8)).enumerate().filter(|(_, (p, q))| p != q) {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let unlike: Vec<(u16, u16)> = (0..4).map(|c| (half(p, c), half(q, c))).filter(|(x, y)| x != y).collect();
        let off = unlike.iter().filter(|(x, y)| !nan(*x) && !nan(*y)).map(|(x, y)| at(*x).abs_diff(at(*y))).max().unwrap_or(0);
        let nans = unlike.iter().any(|(x, y)| nan(*x) || nan(*y));
        d.pixels += 1;
        d.nans += nans as u64;
        d.zeros += (off == 0 && !nans) as u64;
        d.by_one += (off == 1 && !nans) as u64;
        d.most = d.most.max(off);
        d.first.get_or_insert((x, y));
        d.rect = [d.rect[0].min(x), d.rect[1].min(y), d.rect[2].max(x), d.rect[3].max(y)];
    }
    if d.pixels == 0 {
        d.rect = [0; 4];
    }
    d
}

/// A half as a number, for the log.
fn number(h: u16) -> f32 {
    let (s, e, m) = (if h >> 15 == 1 { -1.0 } else { 1.0 }, (h >> 10 & 31) as i32, (h & 0x3ff) as f32);
    s * match e { 0 => m * 2f32.powi(-24), 31 if m == 0.0 => f32::INFINITY, 31 => f32::NAN, _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
}

/// The two planes of a texture of [`uipass::TWO_PLANES`], without gaps, one behind the other: a byte a texel, then two.
#[cfg(feature = "planes")]
fn wait_planes(late: &Late, width: usize, height: usize, until: Instant) -> Result<Vec<u8>, String> {
    let b = late.wait(until.saturating_duration_since(Instant::now()))?;
    let Some(planes) = b.planes else { return Err("a copy without planes".into()) };
    let mut out = Vec::with_capacity(3 * width * height);
    for (k, (at, apart)) in planes.into_iter().enumerate() {
        let row = width * (k + 1);
        if height == 0 || apart < row || at + apart * (height - 1) + row > b.len { return Err(format!("{} bytes, plane {k} at {at}, rows of {apart}, for {height} of {row}", b.len)) }
        // SAFETY: `len` bytes from `address`, valid and not written while `b` lives (`LateBytes`).
        let all = unsafe { std::slice::from_raw_parts(b.address as *const u8, b.len) };
        for y in 0..height { out.extend_from_slice(&all[at + y * apart..][..row]) }
    }
    Ok(out)
}

/// A copy's bytes, rows without gaps.
fn wait(late: &Late, row: usize, rows: usize, until: Instant) -> Result<Vec<u8>, String> {
    let b = late.wait(until.saturating_duration_since(Instant::now()))?;
    if b.bytes_per_row < row || b.len < b.bytes_per_row * (rows - 1) + row {
        return Err(format!("{} bytes, rows of {}, for {rows} rows of {row}", b.len, b.bytes_per_row));
    }
    // SAFETY: `len` bytes from `address`, valid and not written while `b` lives (`LateBytes`).
    let all = unsafe { std::slice::from_raw_parts(b.address as *const u8, b.len) };
    Ok((0..rows).flat_map(|y| &all[y * b.bytes_per_row..][..row]).copied().collect())
}

/// Why a copy lacks the levels a pass reads: iDroid's hook without `$PVRSP/hybrid/mips`'s change copies level 0 alone.
const ONE_LEVEL: &str = "the hook copies level 0 only";

/// [`wait`] for every level of a texture: the copy has them one behind the other, rows without gaps.
pub(crate) fn wait_levels(late: &Late, (w, h, levels, bpp): (u32, u32, u32, u32), until: Instant) -> Result<Vec<u8>, String> {
    let b = late.wait(until.saturating_duration_since(Instant::now()))?;
    let need = uimips::rows_bytes(w, h, levels, bpp) as usize;
    let first = (w * bpp) as usize;
    if b.bytes_per_row == first && b.len == first * h as usize {
        return Err(ONE_LEVEL.into());
    }
    if b.bytes_per_row != first || b.len != need {
        return Err(format!("{} bytes, rows of {}, for {levels} levels of {w}x{h}: {need} bytes", b.len, b.bytes_per_row));
    }
    // SAFETY: as in `wait`.
    Ok(unsafe { std::slice::from_raw_parts(b.address as *const u8, b.len) }.to_vec())
}

/// A sampler's entries in the process's three arrays, and word 1 checked against our own rule where that has the sampler's state.
fn sampler(words: Words, s: &RecSampler, filters: [u64; 3]) -> Result<Sampler, No> {
    let mut entries = [[0; 4]; 3];
    for (e, a) in entries.iter_mut().zip(SAMPLER_ARRAYS) {
        let w = words(a + 0x10 * s.element as u64, 4).and_then(|w| <[u32; 4]>::try_from(w).ok());
        let Some(w) = w else { return no("ui-sampler", format!("element {} of the array {a:#x} cannot be read", s.element)) };
        *e = w;
    }
    let m = MtlSampler { min_filter: filters[0] as u32, mag_filter: filters[1] as u32, mip_filter: filters[2] as u32, s: s.address[0] as u32, t: s.address[1] as u32, r: s.address[2] as u32,
        max_anisotropy: s.max_anisotropy, normalized: s.normalized, compare: s.compare as u32, lod_average: s.lod_average, reduction: s.reduction as u32,
        lod_min: f32::from_bits(s.lod[0]), lod_max: f32::from_bits(s.lod[1]), lod_bias: f32::from_bits(s.lod[2]), border: s.border_color as u32 };
    if let Ok(ours) = mtlstate::sampler_from_metal(&m).and_then(|s| texstate::sampler(&s))
        && ours[1] != entries[0][1]
    {
        return no("ui-sampler", format!("element {} holds {:08x?}, its state gives {ours:08x?}", s.element, entries[0]));
    }
    let out = Sampler { entries, word: s.word };
    #[cfg(feature = "rows")]
    if crate::uishared::row::gpu_levels_on() && out.word == 0 && out.entries[0][1] & 0xffff == 0x4000 {
        crate::uishared::row::note_gpu_levels_sampler(out);
    }
    Ok(out)
}

/// The most of a job written to disk: larger ones are not.
const DUMP_MOST: usize = 32 << 20;

impl Worker {
    fn run(mut self, from: Receiver<Message>) {
        let mut held = Default::default();
        let exec = Arc::clone(&self.kicker.exec);
        let idle = || exec.ui_idle();
        let idle = crate::uirings::ever().then_some((Duration::from_secs(1), &idle as &dyn Fn()));
        while let Some(m) = uiqueue::next_or(&from, &mut held, Message::urgent, idle) {
            let ui = Arc::clone(&self.ui);
            match m {
                Message::Compile(p) => {
                    if ui.state().over.is_some() {
                        continue;
                    }
                    let unknown = ui.state().queue.unknown();
                    let known = unknown.into_iter().map(|p| { let k = crate::uicache::has(&p); (p, k) }).collect();
                    let p = { let mut s = ui.state(); s.queue.known(known); s.queue.next().unwrap_or(p) };
                    let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.compile(&p))).unwrap_or_else(|_| no("ui-compile", "panicked"));
                    // A pipeline that only waits for its turn at the grab is in the summary alone.
                    if let Err(No(class, why)) = &got && (self.grabbed || class != BUSY) {
                        // Each in full: the summary has the first of a class, cut short.
                        say!("not compiled {}+{} {:?}: {class}: {why}", p.vertex.name, p.fragment.as_ref().map_or("", |f| f.name.as_str()), p.colors);
                    }
                    let grabbed = std::mem::take(&mut self.grabbed);
                    let mut s = ui.state();
                    s.ours = crate::uivert::ours(&self.pipes, &self.made);
                    let seen = s.counts.seen;
                    if let Some(x) = s.compiles.iter_mut().find(|(x, _)| Arc::ptr_eq(x, &p)) {
                        // A round counts only if it had a grab.
                        let rounds = match x.1 { Compile::Asked(n) => n, _ => 0 } + grabbed as u32;
                        x.1 = match got {
                            Ok(i) => Compile::Done(i),
                            Err(e) if e.0 == BUSY && rounds < GRAB_ROUNDS => Compile::Later(e, rounds, seen),
                            Err(e) => Compile::Refused(e),
                        };
                    }
                }
                #[cfg(feature = "rows")]
                Message::Row(t) => { let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.row(&t))); self.room_kept(); ui.finished(&t.name(), r) }
                #[cfg(feature = "rows")]
                Message::Room(r) => { let (name, r) = (r.name(), std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.room(*r)))); self.room_kept(); ui.finished(&name, r) }
                Message::Pass(t) => {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.pass(&t)));
                    // Before the next row is asked for, which is as soon as nobody has the turn.
                    #[cfg(feature = "rows")]
                    self.room_kept();
                    ui.finished(&format!("pass {}", t.seq), r);
                }
            }
        }
    }

    fn compile(&mut self, p: &Arc<RecPipeline>) -> Result<usize, No> {
        let name = format!("{}+{}", p.vertex.name, p.fragment.as_ref().map_or("", |f| f.name.as_str()));
        let mut tries = crate::vendorgrab::MAX_RETRIES;
        if crate::uicache::has(p) != Some(true) {
            let (seen, rounds) = { let s = self.ui.state(); (s.counts.seen, s.compiles.iter().find(|(x, _)| Arc::ptr_eq(x, p)).map_or(0, |x| match x.1 { Compile::Asked(n) => n, _ => 0 })) };
            if self.lost >= GRAB_LOST {
                if self.probes >= GRAB_PROBES {
                    return no(BUSY, format!("{name}: no more grabs in this process, {} in a row were lost", self.lost));
                }
                if seen < self.probe_at {
                    return no(BUSY, format!("{name}: the last {} grabs were lost, one more at pass {}", self.lost, self.probe_at));
                }
                self.probes += 1;
                self.probe_at = seen + GRAB_AGAIN;
            }
            if rounds > 0 || self.lost >= GRAB_LOST { tries = 1 }
            self.grabbed = true;
        }
        let mut last = String::new();
        for t in 0..tries {
            if t > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            match (self.grab)(p) {
                Ok(f) => {
                    let Some(push) = &p.push else { return no("ui-push", name) };
                    let mut made = self.pipes.add(&f, crate::bridge::push(push));
                    if made.as_ref().is_err_and(|e| e.starts_with(crate::manydraws::FULL)) {
                        self.make_room();
                        made = self.pipes.add(&f, crate::bridge::push(push));
                    }
                    let mut made = made.map_err(|e| No("ui-compile".into(), format!("{name}: {e}")))?;
                    if made.colour0.is_none() && t + 1 < tries {
                        last = "its pass's end-of-tile program is not in the dump".into();
                        continue;
                    }
                    say!("compiled {name} {:?} (try {}), colour 0 at tile word {:?}", p.colors, t + 1, made.colour0);
                    self.lost = 0;
                    // Our own programs know no second plane.
                    #[cfg(feature = "planes")]
                    let plain = p.planes.is_empty();
                    #[cfg(not(feature = "planes"))]
                    let plain = true;
                    // Nor are they tried with lines and points: with those on, the function that draws them keeps the vendor's.
                    let thin = lines_on() && lines_and_points(&p.vertex);
                    if plain && !thin {
                        crate::uiown::replace(&mut self.pipes, &mut made, p);
                        crate::uivert::replace(&mut self.pipes, &mut made, p);
                    }
                    if thin && let Err(e) = self.pipes.lines(&mut made) { say!("{name}: no lines: {e}") }
                    let print = self.pipes.print(&made);
                    self.ui.state().prints.push(print);
                    #[cfg(feature = "rows")]
                    if crate::uishared::row::gpu_levels_on() && crate::uiown::side(p).starts_with(crate::uilevels::CARRIER) {
                        crate::uishared::row::note_gpu_levels_pipe(made.clone());
                    }
                    self.made.push(made);
                    self.used.push(Some(Instant::now()));
                    return Ok(self.made.len() - 1);
                }
                Err(e) if e.starts_with(RETRY) || crate::vendorgrab::may_pass(&e) => last = e,
                Err(e) => return no("ui-compile", format!("{name}: {e}")),
            }
        }
        self.lost += 1;
        if self.lost == GRAB_LOST { self.probe_at = self.ui.state().counts.seen + GRAB_AGAIN }
        no(BUSY, format!("{name}: {last}"))
    }

    /// The pipelines not used for longest make room for others, many at once: each new use of an old address costs every slot of the session. They are
    /// asked for again when a pass comes that has them (from the kept compiles, where there are such).
    fn make_room(&mut self) {
        let mut old: Vec<(Instant, usize)> = self.used.iter().enumerate().filter_map(|(i, at)| Some(((*at)?, i))).collect();
        old.sort();
        old.truncate((old.len() / 4).clamp(1, 32));
        for &(_, i) in &old {
            self.pipes.drop(&self.made[i]);
            self.used[i] = None;
        }
        // Their programs may be gone.
        self.equals.clear();
        say!("the program areas are full: {} of {} pipelines make room", old.len(), self.made.len());
        let mut s = self.ui.state();
        s.compiles.retain(|(_, c)| !matches!(c, Compile::Done(i) if old.iter().any(|o| o.1 == *i)));
        old.iter().for_each(|o| s.prints[o.1] = None);
        s.forget();
    }

    /// Counts how the pass is like the ones before, and says so now and then.
    fn like(&mut self, p: &Plan, buffers: &[Arc<Vec<u8>>]) {
        self.likes.see(p, buffers);
        if self.likes_said.is_none_or(|at| at.elapsed() > Duration::from_secs(10)) {
            self.likes_said = Some(Instant::now());
            for l in self.likes.lines() { say!("{l}") }
        }
    }

    /// [`wait_levels`], and what a copy of level 0 alone tells of the hook: no pass with levels is asked for again.
    fn levels(&self, late: &Late, of: (u32, u32, u32, u32), until: Instant) -> Result<Vec<u8>, No> {
        wait_levels(late, of, until).map_err(|e| {
            self.ui.state().one_level |= e == ONE_LEVEL;
            No(if e == ONE_LEVEL { "ui-mipmaps" } else { "ui-copy" }.into(), e)
        })
    }

    /// Draws `t` and compares. Whatever goes wrong before the submit is a refusal; after it, the end of the run.
    fn pass(&mut self, t: &Taken) -> Result<(), No> {
        let p = &t.plan;
        let ui = Arc::clone(&self.ui);
        if let Some(why) = ui.state().over.clone() {
            return no("ui-over", why);
        }
        for &i in &t.pipes {
            let Some(at) = &mut self.used[i] else { return no("ui-room", "one of its pipelines made room for others since") };
            *at = Instant::now();
        }
        #[cfg(feature = "turn")]
        if let Some(turn) = t.record.turn.clone() {
            return self.in_turn(t, &turn);
        }
        uisession::begin();
        crate::cpu::place_as("smelt-ui", crate::ways::CPU.on());
        let buffers = t.buffers.clone()?;
        if let Some(one) = p.one { uichain::check(one, &p.draws, |i| fragment(&p.pipelines[i]), &buffers)? }
        let until = Instant::now() + COPY_FOR;
        let copy = |l: Option<&Late>, row: usize, rows: usize, what: &str| -> Result<Vec<u8>, No> {
            let Some(l) = l else { return no("ui-copy", format!("{what}: none asked for")) };
            wait(l, row, rows, until).map_err(|e| No("ui-copy".into(), format!("{what}: {e}")))
        };
        let half = p.format == RGBA16F;
        let pixel = bytes_of(p.format) as usize;
        let row = pixel * p.width as usize;
        // The pass's own picture first: once it is there the GPU is done with the pass.
        let theirs = self.theirs(t, until)?;
        let before = if p.load { Some(copy(t.record.before.as_ref(), row, p.height as usize, "colour 0 before the pass")?) } else { None };
        let mut textures = Vec::new();
        for (i, (&(id, word, swizzle), &levels)) in p.textures.iter().zip(&p.levels).enumerate() {
            let r = &t.record.textures[&id];
            if let Some(one) = p.one.filter(|o| o.texture == i) {
                let (Some(l), w, h, bpp) = (r.late.as_ref(), r.width as u32, r.height as u32, bytes_of(r.pixel_format) as u32) else { return no("ui-copy", "its own texture: none asked for") };
                let all = self.levels(l, (w, h, r.mipmap_level_count as u32, bpp), until)?;
                let bytes = uimips::level_rows(&all, w, h, one.level, bpp).ok_or_else(|| No("ui-copy".into(), "no such level in the copy".into()))?.to_vec();
                textures.push(Texture { format: r.pixel_format as u32, swizzle, width: uimips::extent(w, one.level), height: uimips::extent(h, one.level), word, levels, bytes: Arc::new(bytes) });
                continue;
            }
            #[cfg(feature = "planes")]
            if r.pixel_format == uipass::TWO_PLANES as u64 {
                let Some(l) = r.late.as_ref() else { return no("ui-copy", "a texture of two planes: none asked for") };
                let bytes = wait_planes(l, r.width as usize, r.height as usize, until).map_err(|e| No("ui-copy".into(), format!("a texture of two planes: {e}")))?;
                textures.push(Texture { format: uipass::TWO_PLANES, swizzle, width: r.width as u32, height: r.height as u32, word, levels, bytes: Arc::new(bytes) });
                continue;
            }
            let bytes = if levels > 1 {
                let Some(l) = r.late.as_ref() else { return no("ui-copy", "a texture: none asked for") };
                self.levels(l, (r.width as u32, r.height as u32, levels, bytes_of(r.pixel_format) as u32), until)?
            } else if r.pixel_format == uipass::ASTC as u64 {
                copy(r.late.as_ref(), 16 * r.width.div_ceil(4) as usize, r.height.div_ceil(4) as usize, "an ASTC texture")?
            } else { copy(r.late.as_ref(), r.width as usize * bytes_of(r.pixel_format) as usize, r.height as usize, "a texture")? };
            textures.push(Texture { format: r.pixel_format as u32, swizzle, width: r.width as u32, height: r.height as u32, word, levels, bytes: Arc::new(bytes) });
        }
        lap("copies");
        let samplers = p.samplers.iter().map(|(s, f)| sampler(self.words, s, *f)).collect::<Result<Vec<_>, _>>()?;
        let mut pass = uipass::Ui { depth: p.depth, width: p.width, height: p.height, format: p.format, load: p.load, undefined: p.undefined, clear: p.clear, pipes: t.pipes.iter().map(|&i| self.made[i].clone()).collect(), draws: p.draws.clone(),
            buffers: buffers.clone(), textures, samplers };
        // These have a program of the vendor's back in this pass, the fragment's or the vertices': its picture says nothing of ours.
        let mut gave_way = crate::uiown::settle(&mut pass);
        for (k, why) in crate::uivert::settle(&mut pass) {
            say!("ui: vert: {}: the vendor's vertex program in this pass: {why}", p.pipelines[k].vertex.name);
            gave_way.push(k);
        }
        // After that: it gives each state a pipeline of its own, and what gave way goes by its number in the pass.
        let pass = uipass::with_tests(pass, &p.tests).map_err(|e| no_of(&e))?;
        if crate::uivert::idle(&self.pipes, &pass, ui.state().equal_clears[0]) {
            return no("ui-own-none", "no program of ours in the pass");
        }
        let laid = crate::uiown::laid(&pass);
        lap("samplers");
        uisession::mark();
        let size = uipass::target_for(p.width, p.height);
        let format = uipass::target_format(p.format).ok_or_else(|| No(format!("ui-target-format:{}", p.format), "no such target".into()))?;
        let mut kicker = self.kicker.on(size, format);
        // More than one job only for a pass with lines and others. Each loads the picture the one before it left.
        let cut = uipass::parts(&pass).map_err(|e| no_of(&e))?;
        let parts: Vec<&uipass::Ui> = cut.as_ref().map_or_else(|| vec![&pass], |v| v.iter().collect());
        if cut.is_some() && ui.state().counts.submitted as usize + parts.len() > ui.settings.most as usize {
            return no("ui-lines", format!("{} parts, and the run has not as many submits left", parts.len()));
        }
        let (mut n, mut stride, mut ours, mut last) = (0, 0, Vec::new(), None);
        for (k, &part) in parts.iter().enumerate() {
            let (desc, finished, checked) = if uisession::slim() {
                let m = uisession::make(&self.base, &kicker, &self.pipes, part, self.reload.as_ref()).map_err(|e| no_of(&e))?;
                (m.desc, m.job.snap, m.checked)
            } else {
                let job = uipass::build(&self.base, &self.pipes, part, self.reload.as_ref()).map_err(|e| no_of(&e))?;
                lap("build");
                let (desc, finished) = match kicker.finish_as(size, &job.snap, part.load) {
                    Ok(x) => x,
                    Err(Step::Refuse(e) | Step::Fault(e)) => return Err(no_of(&e)),
                };
                lap("finish");
                let checked = uipass::check(&self.base, &finished, &job, part, &self.pipes, &desc, &crate::pvrexec::reserved(&desc)).inspect_err(|_| {
                    self.dump("refused", t, Some(&finished), &[]);
                }).map_err(|e| no_of(&e))?;
                lap("check");
                (desc, finished, checked)
            };
            uisession::mark_end();
            self.dump("last", t, Some(&finished), &[]);
            lap("dump");

            let beyond;
            (n, beyond) = {
                let mut s = ui.state();
                if let Some(why) = s.over.clone() {
                    return no("ui-over", why);
                }
                // The shape's count is of passes, the run's of submits.
                if k == 0 { s.kinds.entry(rare(p).unwrap_or("other")).or_default().sent += 1 }
                if k == 0 { s.submitted(&p.shape, &t.pipes, ui.settings.each) } else {
                    s.counts.submitted += 1;
                    (s.counts.submitted, false)
                }
            };
            if beyond { say!("submit {n}: beyond SMELT_UI_EACH, for a pipeline that no equal picture has shown yet") }
            let asks = uipass::Load::of(&part.pipes, &part.draws).unwrap_or_default();
            if parts.len() > 1 { say!("submit {n}: part {} of {} of the pass, cut where lines begin and end", k + 1, parts.len()) }
            say!("submit {n}: pass {} {}x{} {}; {} draws, {} triangles, {} corners (at most {} of {} bytes, {} tiles), {} of {} scissors, {} addresses checked, {} of {} pipelines kept from an earlier run", t.seq, p.width, p.height, p.shape, checked.draws, uipass::triangles(&part.draws),
                part.draws.iter().map(|d| d.count as u64 * d.instances as u64).sum::<u64>(), asks.corners, uipass::CORNERS_MOST, asks.tiles, uipass::scissors(&part.draws), uipass::scissors_most(size, p.format), checked.addresses,
                p.pipelines.iter().filter(|p| crate::uicache::has(p) == Some(true)).count(), p.pipelines.len());
            let kicked = kicker.kick_finished(&desc, &finished, match k { 0 => laid.as_deref().or(before.as_deref()), _ => Some(&ours[..]) }.map(|b| (b, row)));
            let kicked = match kicked {
                Ok(k) => k,
                Err(Step::Refuse(e) | Step::Fault(e)) => {
                    ui.state().end(format!("submit {n} (pass {}, {}): {e}", t.seq, p.shape), true);
                    return Ok(());
                }
            };
            let end = kicked.fence.wait(Duration::ZERO);
            if end != FenceWait::Signalled {
                ui.state().end(format!("submit {n} (pass {}, {}): the GPU's fence {end:?}", t.seq, p.shape), true);
                return Ok(());
            }
            stride = desc.target.row_pitch() as usize;
            ours = match kicker.picture(stride * p.height as usize) {
                Ok(b) => b.chunks_exact(stride).flat_map(|r| &r[..row]).copied().collect::<Vec<u8>>(),
                Err(e) => {
                    ui.state().end(format!("submit {n}: no picture: {e}"), true);
                    return Ok(());
                }
            };
            if let Some(before) = last.replace(finished) { uisession::done(before) }
        }
        let finished = last.expect("a pass has a part");
        lap("picture");
        crate::uiown::report(&self.pipes, n, &pass, laid.is_some(), &ours);
        crate::uivert::report(&self.pipes, n, &pass);
        let mut seen = ours.clone();
        let bare = if p.undefined { uipass::unmark(&theirs, &mut seen, pixel) } else { 0 };
        let d = if half { difference_half(&theirs, &seen, p.width) } else { difference(&theirs, &seen, p.width) };
        let (colours, filled) = content(&theirs, pixel);
        let count = theirs.len() / pixel;
        lap("compare");
        if bare > 0 { say!("submit {n}: {bare} of {count} pixels of a pass with undefined contents are covered by no draw: not compared") }
        #[cfg(feature = "rows")]
        ui.state().rows.times.job(&p.shape, row::took());
        if let Some(l) = uisession::line() { say!("submit {n}: {l}") }
        // What the pass changed. A pass that loads and changed nothing comes out equal although the GPU drew nothing.
        let earlier = before.as_deref().filter(|b| laid.is_none() && b.len() == theirs.len());
        let touched = earlier.map(|b| changed(b, &theirs, pixel));
        let moved = if d.pixels == 0 { 0 } else {
            // Buffers written between the end of the pass on the GPU and now.
            p.buffers.iter().zip(&buffers).filter(|(id, b)| rec_bytes(&t.record, **id).as_ref() != Some(&***b)).count()
        };
        // What each pipeline had to do with it.
        let mut shown = if d.pixels > 0 { vec![(false, false); p.pipelines.len()] } else {
            let [r, g, b, a] = p.clear[0].to_le_bytes();
            // Four halves are given as they lie in the picture (`uipass::clear_words`), four bytes as RGBA.
            let clear: Vec<u8> = if half { p.clear.iter().flat_map(|w| w.to_le_bytes()).collect() } else { vec![b, g, r, a] };
            let none: Vec<u8> = uipass::UNDRAWN.to_le_bytes().repeat(pixel / 4);
            let at = |x: &[u8], i: usize| -> Vec<u8> { x.get(i * pixel..(i + 1) * pixel).unwrap_or(&[]).to_vec() };
            match earlier {
                _ if p.undefined => shown(p, &|i| at(&ours, i) != none),
                Some(e) if p.load => shown(p, &|i| at(e, i) != at(&theirs, i)),
                None if p.load => vec![(false, false); p.pipelines.len()],
                _ => shown(p, &|i| at(&theirs, i) != clear),
            }
        };
        gave_way.iter().for_each(|&k| shown[k] = (false, false));
        let mut large = false;
        {
            let mut s = ui.state();
            if d.pixels == 0 {
                s.counts.equal += 1;
                #[cfg(feature = "landing")]
                if p.undefined {
                    let w = s.whole.entry(outline(p)).or_default();
                    *w = (bare == 0, w.1 + 1);
                }
                // A picture of one colour does not show that we draw.
                s.equal_clears[half as usize] += (!p.load && colours > 1) as u32;
                if colours > 1 && touched != Some(0) { // RGBA16F too: a landing compares eight bytes a pixel, a turn in iOS's image refuses it
                    s.equal(&p.shape, &t.pipes, &shown);
                } else {
                    // It says nothing, as a black screen does. The next one may.
                    s.nothing_new(&t.pipes);
                }
            } else {
                s.bar(&p.shape, &t.pipes.iter().enumerate().filter(|(k, _)| !gave_way.contains(k)).map(|(_, &i)| i).collect::<Vec<_>>());
                s.counts.different += 1;
                s.counts.worst = (s.counts.worst.0.max(d.pixels), s.counts.worst.1.max(d.most));
                // A run with a rising limit: what is over its lower bound was never drawn before.
                let (from, n) = (ui.settings.triangles.0, uipass::triangles(&p.draws));
                large = from > 0 && n > from;
            }
        }
        self.like(p, &buffers);
        if d.pixels > 0 && earlier.is_some_and(|b| changed(b, &ours, pixel) == 0) {
            say!("submit {n}: DROPPED: smelt's picture is the earlier one in every pixel, though the fence came: the GPU drew nothing (REVIEW-INTO.md, A1)");
        }
        if let Some(t) = touched.filter(|_| d.pixels == 0) {
            say!("submit {n}: the pass changed {t} pixels{}", if t == 0 { ": equal says nothing" } else { "" });
        }
        if d.pixels == 0 {
            say!("submit {n}: EQUAL, {} pixels: {colours} colours, {filled} pixels not zero{}", count, if p.draws.is_empty() { " (a clear alone)" } else if colours < 2 { " (says nothing)" } else if !half && grey(&theirs) { " (all grey: red and blue may be exchanged)" } else { "" });
        } else {
            let at = d.first.map_or(0, |(x, y)| (y as usize * p.width as usize + x as usize) * pixel);
            say!("submit {n}: DIFFERENT, {} of {} pixels ({} by one), at most by {}, first {:?} vulkan {:02x?} smelt {:02x?}, within {:?}; {moved} of {} buffers written since",
                d.pixels, count, d.by_one, d.most, d.first, &theirs[at..at + pixel], &ours[at..at + pixel], d.rect, p.buffers.len());
            if half {
                let four = |b: &[u8]| b[at..at + 8].as_chunks::<2>().0.iter().map(|h| number(u16::from_le_bytes(*h))).collect::<Vec<_>>();
                say!("submit {n}: in halves, off by steps: {} pixels with a NaN on one side or unlike ones, {} by the sign of a zero alone; first: vulkan {:?} smelt {:?}", d.nans, d.zeros,
                    four(&theirs), four(&ours));
            }
            let of = |x: u32| ours.chunks_exact(pixel).filter(|p| p.as_chunks::<4>().0.iter().all(|w| u32::from_le_bytes(*w) == x)).count();
            say!("submit {n}: smelt's pixels: {} never written, {} cleared and not drawn, {} zero", of(crate::iosgpu::UNWRITTEN_PIXEL), of(uipass::UNDRAWN), of(0));
        }
        let pictures: Vec<(&str, &[u8])> = if half { [("vulkan.rgba16f", &theirs[..]), ("smelt.rgba16f", &ours[..])] } else { [("vulkan.bgra", &theirs[..]), ("smelt.bgra", &ours[..])] }.into_iter()
            .chain(before.as_deref().map(|b| (if half { "before.rgba16f" } else { "before.bgra" }, b))).collect();
        if n == 1 {
            self.dump("first", t, Some(&finished), &pictures);
        }
        if d.pixels == 0 && self.good_dumps < EQUAL_DUMPS {
            self.good_dumps += 1;
            self.dump(&format!("equal-{}", self.good_dumps), t, Some(&finished), &pictures);
        }
        if d.pixels > 0 && self.bad_dumps < 3 {
            self.bad_dumps += 1;
            self.dump(&format!("bad-{}", self.bad_dumps), t, Some(&finished), &pictures);
        }
        #[cfg(feature = "timing")]
        if d.pixels == 0 && cut.is_none() && gave_way.is_empty() { picture::equal(self, t, &pass, before.as_deref(), &ours, n) }
        if large {
            ui.state().end(format!("submit {n} (pass {}) is DIFFERENT, and larger than any pass drawn before this run", t.seq), true);
            return Ok(());
        }
        if d.pixels == 0 && cut.is_none() && uisession::bursts() > 0 && ui.state().shapes.get(&p.shape) == Some(&1) {
            let all = kicker.picture(stride * p.height as usize).map_err(|e| No("ui-burst".into(), e))?;
            let rows = laid.as_deref().or(before.as_deref()).map(|b| (b, row, stride));
            match uisession::burst(uisession::bursts(), &self.base, &kicker, &self.pipes, &pass, self.reload.as_ref(), crate::iosgpu::UNWRITTEN, rows, &all) {
                Ok(l) => say!("submit {n}: {l}"),
                Err(e) => {
                    ui.state().end(format!("submit {n} (pass {}, {}), drawn again: {e}", t.seq, p.shape), true);
                    return Ok(());
                }
            }
        }
        if d.pixels == 0 && cut.is_none() && uisession::fences() {
            let new = uisession::Drawn { submit: n, kicker: self.kicker.on(size, format), ui: pass.clone(), before: laid.clone().or(before.clone()), picture: ours.clone() };
            if let Err(e) = self.chain(new) {
                ui.state().end(format!("submit {n} (pass {}, {}), drawn in a chain: {e}", t.seq, p.shape), true);
                return Ok(());
            }
        }
        if d.pixels == 0 && cut.is_none() && p.part.is_none() && crate::uishared::wanted() && size == TARGET && !half {
            if let Err(Step::Refuse(e) | Step::Fault(e)) = crate::iosgpu::Kicker::set_format(&mut self.kicker, p.format) {
                return Err(no_of(&e));
            }
            self.shared(t, &pass, &theirs, before.as_deref());
        }
        uisession::done(finished);
        Ok(())
    }

    /// Draws `new` behind each kept pass whose picture it samples or loads, and before each that has its own ([`uisession::chain`]), then keeps it. An error: the kernel
    /// said no, or a fence came late.
    fn chain(&mut self, new: uisession::Drawn) -> Result<(), String> {
        for k in 0..self.equals.len() {
            let old = &self.equals[k];
            for (a, b) in [(old, &new), (&new, old)] {
                for link in b.links(a) {
                    if self.chains.len() >= CHAINS_MOST { continue }
                    let shape = |d: &uisession::Drawn| format!("{}x{} {} {} {}", d.ui.width, d.ui.height, d.ui.format, d.ui.pipes.len(), d.ui.draws.len());
                    if !self.chains.insert((shape(a), format!("{} {link:?}", shape(b)))) { continue }
                    match uisession::chain(CHAIN_TIMES, &self.base, &self.pipes, a, b, link, self.reload.as_ref(), crate::iosgpu::UNWRITTEN) {
                        Ok(l) => say!("submit {}: {l}", new.submit),
                        Err(e) if e.starts_with("refused") => say!("submit {}: no chain of {} and {}: {e}", new.submit, a.submit, b.submit),
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        self.equals.push_back(new);
        while self.equals.len() > DRAWN_MOST.0 || self.equals.iter().map(|d| d.bytes()).sum::<usize>() > DRAWN_MOST.1 { self.equals.pop_front(); }
        Ok(())
    }

    /// Whether pipeline `i` lies in our list as when it got this print. Once found so it is asked again only when a program was placed or went: nothing else writes a
    /// block. Vulkan may be waiting already, and a few hundred microseconds for each pipeline are much of a turn (step4d).
    #[cfg(feature = "turn")]
    fn still_placed(&mut self, i: usize, placed: uipass::Print) -> bool {
        let stamp = self.pipes.programs.stamp;
        if self.as_placed.0 != stamp { self.as_placed = (stamp, Default::default()) }
        let good = self.as_placed.1.contains(&i) || self.pipes.print(&self.made[i]) == Some(placed);
        if good { self.as_placed.1.insert(i); }
        good
    }

    /// A pass with a turn: Vulkan waits behind it, or before it, so nothing of it is copied.
    #[cfg(feature = "turn")]
    fn in_turn(&mut self, t: &Taken, turn: &offload::SharedTurn) -> Result<(), No> {
        use crate::uishared::{End, Maker, Pictures, Prepared};
        // What is asked of a way below, before the job's line begins, is this job's.
        crate::ways::ahead();
        let (p, ui, mut n) = (&t.plan, Arc::clone(&self.ui), 0);
        // Into a landing buffer it goes as by copies, with a kicker of the pass's own format (RGBA16F too), made below.
        #[cfg(feature = "landing")]
        let landing = t.record.landing.is_some();
        #[cfg(not(feature = "landing"))]
        let landing = false;
        if !landing && let Err(Step::Refuse(e) | Step::Fault(e)) = crate::iosgpu::Kicker::set_format(&mut self.kicker, p.format) {
            return Err(no_of(&e));
        }
        // What the proofs are of must still be in our list, word for word (not: in the slots' memory). Asked before Vulkan comes.
        let mut prints = std::collections::BTreeSet::new();
        for (k, &i) in t.pipes.iter().enumerate() {
            let Some(placed) = ui.state().prints.get(i).copied().flatten() else { return no("turn-unproved", format!("pipeline {k} is not where it was placed")) };
            if !self.still_placed(i, placed) {
                ui.state().end(format!("pass {} {}: the programs of its pipeline {k} are not as they were placed", t.seq, p.shape), true);
                return no("turn-changed", "a placed program changed");
            }
            prints.insert(placed);
        }
        let key = in_place(p, &t.record, &prints.into_iter().collect::<Vec<_>>());
        let samplers = p.samplers.iter().map(|(s, f)| sampler(self.words, s, *f)).collect::<Result<Vec<_>, _>>()?;
        let made = &self.made;
        // A vertex program of ours draws beside Vulkan's picture only, never into iOS's own image.
        let vert = t.pipes.iter().any(|&i| self.made[i].vert.is_some());
        let equal = !vert && { let s = ui.state(); !s.barred(p) && s.proved_by_copies(p) && s.equal_in_place.contains(&key) };
        let instead = !landing && ui.settings.turn == Some(true) && equal && !turn.vulkan_drew();
        // Of a job into iOS's own image alone, dry or not: what is held beside Vulkan's picture is the pass as it always was.
        // And only where iDroid said at the commit that nothing under way writes a buffer: what the GPU writes reaches iOS's own pages late, and `buffers` reads iDroid's copy.
        // Why not, by name: said once the job's line has begun.
        #[cfg(feature = "rings")]
        let not = if !instead || !crate::uirings::on() { Some("") } else if ui.state().turns.rings_off { Some("rings-off") } else if !crate::turn::apart(&t.record, p) { Some("rings-maybe-picture") } else {
            match crate::turn::commits::wait(turn.seq(), Duration::from_millis(100)) { Some(true) => None, Some(false) => Some("rings-not-final"), None => Some("rings-no-word") }
        };
        #[cfg(not(feature = "rings"))]
        let not = Some("");
        let rings = not.is_none();
        // Read as Vulkan waits: the commit has brought the buffers up to date.
        let read = std::cell::RefCell::new(None);
        let bytes = || {
            if let Some(why) = not.filter(|w| !w.is_empty()) { uisession::say(why, 1) }
            crate::turn::buffers(&t.record, p, rings).inspect(|b| { read.replace(Some(b.clone())); })
        };
        // `copies` of old, in three: the buffers' bytes, the textures, and what is left, the pipelines and draws.
        let describe = || {
            let buffers = bytes()?;
            crate::turn::lap("buffers");
            let textures = crate::turn::textures(&t.record, p)?;
            crate::turn::lap("textures");
            Ok(uipass::Ui { depth: p.depth, width: p.width, height: p.height, format: p.format, load: p.load, undefined: p.undefined, clear: p.clear, pipes: t.pipes.iter().map(|&i| made[i].clone()).collect(),
                draws: p.draws.clone(), buffers, textures, samplers: samplers.clone() })
        };
        let m = Maker { kicker: &self.kicker, base: &self.base, pipes: &self.pipes, reload: self.reload.as_ref(), rings };
        let mut count = |what: &str| {
            let mut s = ui.state();
            if s.over.is_some() || s.counts.submitted >= ui.settings.most {
                return no("shared-over", "no submit left");
            }
            *s.shapes.entry(p.shape.clone()).or_default() += 1;
            s.counts.submitted += 1;
            n = s.counts.submitted;
            say!("submit {n}: turn: pass {} {}x{} {}: {what}; {} draws, {} triangles, {} scissor changes", t.seq, p.width, p.height, p.shape, p.draws.len(), uipass::triangles(&p.draws), uipass::scissors(&p.draws));
            uisession::lap("counted");
            Ok(())
        };
        #[cfg(feature = "landing")]
        if let Some(l) = &t.record.landing {
            let format = uipass::target_format(p.format).ok_or_else(|| No(format!("ui-target-format:{}", p.format), "no such target".into()))?;
            let kicker = self.kicker.on(uipass::target_for(p.width, p.height), format);
            let m = Maker { kicker: &kicker, ..m };
            let at = crate::uishared::Buffer { fd: l.memory.fd, offset: l.memory.offset, size: l.memory.size, bytes_per_row: l.bytes_per_row, rows: l.rows, loaded: l.loaded };
            // Of this pass alone: iDroid gives the buffer again when nobody holds `keep`, which the job does until it is done.
            let mut buffer = uisession::LandingBuffer::made(at.fd, Arc::clone(&l.keep));
            let Some(landing) = buffer.next() else { return no("landing-held", "the buffer is another job's") };
            let end = crate::turn::land(&m, &t.record, p, &mut || describe(), &at, &landing, turn, self.cpu, &mut |_: &Prepared| count("into a landing buffer, dry"));
            let (steps, waited) = crate::turn::steps();
            if n > 0 { say!("submit {n}: turn: {steps}") }
            return self.landed(t, n, end, waited);
        }
        let mut kind = "beside";
        let of = format!("{}x{} {}", p.width, p.height, p.shape);
        let end = if instead {
            // In Vulkan's stead only what was right in iOS's image while Vulkan drew behind it.
            let dry = ui.settings.dry || self.drawn.get() >= ui.settings.into || !ui.state().equal_dry.contains(&key);
            if dry && !ui.settings.dry && self.drawn.get() < ui.settings.into {
                ui.state().unproved("dry");
            }
            kind = if dry { "dry" } else { "real" };
            let what = format!("into iOS's own image, {:?} Vulkan's pass{}", turn.kind(), if dry { ", dry" } else { "" });
            let intos = &self.intos;
            // The first dry ones of each shape whose buffers are read in place are held against copies: else such a job is held against itself (`against`).
            let copies: crate::uishared::Copies<'_> = &|| crate::turn::buffers(&t.record, p, false);
            let first = rings && dry && against::Against::due(ui.state().turns.against.get(&of));
            crate::turn::into_against(&m, &t.record, p, &mut || describe(), equal, turn, self.cpu, dry, &mut |job: &Prepared| {
                count(&what)?;
                if !dry {
                    self.drawn.set(self.drawn.get() + 1);
                }
                // On disk before the first ones go: a hang may take the phone down. Whether there is time left is asked once more after it. Dry ones alone: Vulkan waits for the
                // disk, some 25 ms, and what is drawn in its stead was drawn dry before.
                if dry && intos.get() < INTO_DUMPS {
                    intos.set(intos.get() + 1);
                    self.dump(&format!("into-{}", intos.get()), t, Some(&job.whole()), &[]);
                }
                Ok(())
            }, first.then_some(copies))
        } else {
            crate::turn::beside(&m, &t.record, p, &mut || describe(), &self.look, turn, &mut |_: &Prepared, pics: &Pictures| count(&format!("beside, {} textures in place", pics.textures.len())))
        };
        let (steps, waited) = crate::turn::steps();
        crate::cpu::hint::took(waited);
        // Vulkan has gone on: nobody waits for this.
        if let Some(b) = read.take().filter(|_| n > 0 && !rings) { self.like(p, &b) }
        if n > 0 {
            say!("submit {n}: turn: {steps}");
        }
        let mut s = ui.state();
        if n > 0 {
            s.turns.waits.entry(kind).or_default().push(waited);
        }
        match end {
            End::NotDrawn(why) => {
                if n == 0 {
                    say!("pass {}: turn: {steps}", t.seq);
                }
                // Vulkan waited for nothing: `each` of these, too, and no more.
                if n == 0 {
                    *s.shapes.entry(p.shape.clone()).or_default() += 1;
                }
                if n > 0 {
                    say!("submit {n}: turn: NOT DRAWN: {kind}: {}: {}", why.0, why.1);
                    if why.0 == crate::uishared::UNCHANGED {
                        *s.turns.unchanged.entry(kind).or_default() += 1;
                    }
                }
                return Err(why);
            }
            End::Compared(d, _, loaded) if d.pixels == 0 => {
                s.counts.equal += 1;
                let changed = match loaded { Some(l) => format!("the pass changed {} pixels of what it loaded{}", l.changed, if l.changed == 0 { " (says nothing)" } else { "" }), None => "a clearing pass".into() };
                if proves(s.barred(p), loaded.map(|l| l.changed), vert) {
                    s.equal_in_place.insert(key);
                }
                say!("submit {n}: turn: EQUAL, {} pixels; {changed}", p.width * p.height);
            }
            End::Compared(d, _, loaded) => {
                s.counts.different += 1;
                s.bar(&p.shape, &t.pipes);
                match loaded {
                    Some(l) if l.dropped => say!("submit {n}: turn: DROPPED: the fence came, and our picture is what the pass loaded; Vulkan changed {} pixels", l.changed),
                    _ => say!("submit {n}: turn: DIFFERENT, {d:?}, {loaded:?}"),
                }
            }
            End::Dry(d, loaded) if d.pixels == 0 => {
                s.counts.equal += 1;
                if proves(s.barred(p), loaded.map(|l| l.changed), vert) {
                    s.equal_dry.insert(key);
                }
                let changed = loaded.map_or("a clearing pass".into(), |l| format!("the job changed {} pixels of what it loaded", l.changed));
                say!("submit {n}: turn: DRY: iOS's image held what our own memory did, EQUAL, {} pixels; {changed}; Vulkan draws the pass", p.width * p.height);
            }
            End::Against(d, loaded, bytes) => {
                let said = against::judged(&d, loaded, &bytes);
                let line = s.turns.against.entry(of.clone()).or_default().add(&said, &d, &bytes, &of);
                say!("submit {n}: turn: {line}");
                match said {
                    against::Said::Equal | against::Said::Nothing(_) => {
                        s.counts.equal += 1;
                        if said == against::Said::Equal && proves(s.barred(p), loaded.map(|l| l.changed), vert) { s.equal_dry.insert(key); }
                    }
                    // Not surely ours, and not harmless either: nothing is read in place any more.
                    against::Said::Undecided(_) => {
                        s.turns.rings_off = true;
                        if bytes.ahead { crate::turn::no_more_early() }
                        say!("rings: off for the rest of this process{}: a picture read in place was another than out of copies, and why is not known", if bytes.ahead { ", and no job is made at the commit any more" } else { "" });
                    }
                    against::Said::Different => {
                        s.counts.different += 1;
                        s.bar(&p.shape, &t.pipes);
                        s.end(format!("submit {n} (pass {}, turn), dry: DIFFERENT: read in place the pass is another than out of copies: {d:?}", t.seq), true);
                    }
                }
            }
            End::Dry(d, Some(l)) if l.dropped => {
                s.counts.different += 1;
                s.bar(&p.shape, &t.pipes);
                say!("submit {n}: turn: DRY: DROPPED: the fence came, and iOS's image is what the pass loaded; in our own memory the same job changed {} pixels ({} differ); Vulkan draws the pass", l.changed, d.pixels);
            }
            End::Dry(d, _) => {
                s.counts.different += 1;
                s.bar(&p.shape, &t.pipes);
                s.end(format!("submit {n} (pass {}, turn), dry: DIFFERENT: iOS's image did not hold what our own memory did: {d:?}", t.seq), true);
            }
            End::Drawn => {
                *s.turns.drawn.entry(p.shape.clone()).or_default() += 1;
                say!("submit {n}: turn: DRAWN into iOS's image, {:?}", turn.kind());
            }
            End::Over(why) => s.end(format!("submit {n} (pass {}, turn): {why}", t.seq), true),
        }
        Ok(())
    }

    /// What Vulkan left in the pass's target, or in the level of it, without gaps.
    fn theirs(&self, t: &Taken, until: Instant) -> Result<Vec<u8>, No> {
        let p = &t.plan;
        let pixel = bytes_of(p.format) as usize;
        let Some(l) = t.record.after.as_ref() else { return no("ui-copy", "colour 0 after the pass: none asked for") };
        if p.level == 0 { return wait(l, pixel * p.width as usize, p.height as usize, until).map_err(|e| No("ui-copy".into(), format!("colour 0 after the pass: {e}"))) }
        let t0 = t.record.colors.iter().find(|c| c.index == 0).and_then(|c| t.record.textures.get(&c.texture)).ok_or_else(|| No("ui-copy".into(), "colour 0 is not recorded".into()))?;
        let (w, h) = (t0.width as u32, t0.height as u32);
        let all = self.levels(l, (w, h, t0.mipmap_level_count as u32, pixel as u32), until)?;
        Ok(uimips::level_rows(&all, w, h, p.level, pixel as u32).ok_or_else(|| No("ui-copy".into(), "no such level in the copy".into()))?.to_vec())
    }

    /// The end of a turn with a landing: Vulkan has gone on, and draws the pass; its picture is compared with ours when it is there.
    #[cfg(feature = "landing")]
    fn landed(&self, t: &Taken, n: u32, end: crate::uishared::Landed, waited: u64) -> Result<(), No> {
        use crate::uishared::Landed;
        let (p, ui) = (&t.plan, Arc::clone(&self.ui));
        if n > 0 {
            let mut s = ui.state();
            s.landings.sent += 1;
            s.turns.waits.entry("landing").or_default().push(waited);
        }
        let (ours, before) = match end {
            Landed::NotDrawn(why) => {
                say!("pass {}: turn: NOT LANDED: {}: {}", t.seq, why.0, why.1);
                return Err(why);
            }
            Landed::Over(why) => {
                ui.state().end(format!("submit {n} (pass {}, landing): {why}", t.seq), true);
                return Ok(());
            }
            Landed::Drawn { ours, before } => (ours, before),
        };
        let theirs = self.theirs(t, Instant::now() + COPY_FOR)?;
        let pixel = bytes_of(p.format) as usize;
        let d = if p.format == RGBA16F { difference_half(&theirs, &ours, p.width) } else { difference(&theirs, &ours, p.width) };
        let (colours, _) = content(&theirs, pixel);
        // The buffer as it was: the GPU dropped the job, or the pass changes nothing.
        let same = match &before { Some(b) => *b == ours, None => ours.iter().all(|&b| b == crate::iosgpu::UNWRITTEN) };
        let mut s = ui.state();
        s.landings.compared += 1;
        let what = format!("submit {n}: turn: LANDING of {}x{} level {}, {} pixels", p.width, p.height, p.level, ours.len() / pixel);
        let how = if p.undefined { " (DontCare, drawn as a clear)" } else { "" };
        if same && d.pixels > 0 {
            s.landings.nothing += 1;
            say!("{what}: DROPPED: the fence came, and the buffer is as it was; Vulkan's picture is another in {}{how}", d.pixels);
        } else if d.pixels > 0 {
            s.landings.different += 1;
            s.counts.different += 1;
            s.bar(&p.shape, &t.pipes);
            say!("{what}: DIFFERENT, {d:?}; no landing any more{how}");
        } else if same || colours < 2 {
            s.landings.nothing += 1;
            s.counts.equal += 1;
            say!("{what}: EQUAL and says nothing: {}{how}", if same { "the buffer is as it was" } else { "one colour" });
        } else {
            s.landings.good += 1;
            s.counts.equal += 1;
            say!("{what}: EQUAL, {colours} colours{how}");
        }
        Ok(())
    }

    /// The pass that just came out equal, again with iOS's own pictures in place (`uishared::beside`).
    fn shared(&mut self, t: &Taken, pass: &uipass::Ui, theirs: &[u8], before: Option<&[u8]>) {
        use crate::uishared::{beside, look, End, Maker, Sources};
        let (ui, mut n) = (Arc::clone(&self.ui), 0);
        let m = Maker { kicker: &self.kicker, base: &self.base, pipes: &self.pipes, reload: self.reload.as_ref(), rings: false };
        let end = beside(&m, &t.record, &t.plan, pass, theirs, before, &look, &mut |job, pics| {
            self.dump("shared", t, Some(&job.snap), &[]);
            let mut s = ui.state();
            if s.over.is_some() || s.counts.submitted >= ui.settings.most {
                return no("shared-over", "no submit left");
            }
            s.counts.submitted += 1;
            n = s.counts.submitted;
            say!("submit {n}: shared: pass {} with {} of {} textures in place {:?}, target {:?}; {} addresses checked", t.seq, pics.textures.len(),
                pass.textures.len(), pics.textures.values().map(|p| (p.id, p.width, p.height, p.row)).collect::<Vec<_>>(), pics.target, job.checked.addresses);
            Ok(())
        }, None, &mut || ());
        let mut s = ui.state();
        match end {
            End::NotDrawn(why) => {
                say!("pass {} not drawn from shared memory: {}: {}", t.seq, why.0, why.1);
                s.refuse(why);
            }
            End::Compared(d, ..) if d.pixels == 0 => say!("submit {n}: shared: EQUAL, {} pixels", theirs.len() / 4),
            End::Compared(d, moved, _) => say!("submit {n}: shared: DIFFERENT, {d:?}; {}", match moved {
                Sources::Same => "the textures are as they were",
                Sources::Moved => "a texture's memory holds something else now, so this says nothing",
                Sources::Unknown => "the CPU cannot read the textures: perhaps written since",
            }),
            End::Drawn | End::Dry(..) | End::Against(..) => {}
            End::Over(why) => s.end(format!("submit {n} (pass {}, shared): {why}", t.seq), true),
        }
    }

    /// Writes a pass to `SMELT_UI_DUMP`/`name`, over what is there. On disk when this returns: a hang may take the phone down.
    fn dump(&self, name: &str, t: &Taken, job: Option<&Snapshot>, pictures: &[(&str, &[u8])]) {
        let Some(dir) = &self.ui.settings.dump else { return };
        let d = dir.join(name);
        let write = || -> Result<(), String> {
            let e = |e: std::io::Error| e.to_string();
            std::fs::create_dir_all(&d).map_err(e)?;
            for f in std::fs::read_dir(&d).map_err(e)?.flatten() {
                std::fs::remove_file(f.path()).map_err(e)?;
            }
            let p = &t.plan;
            let pipes: Vec<String> = p.pipelines.iter().map(|p| format!("{p:?}")).collect();
            let text = format!("pass {} {}x{} {}\npipelines {}\ntextures {:?}\nsamplers {:x?}\ndraws {:#?}\n", t.seq, p.width, p.height, p.shape, pipes.join("\n  "),
                p.textures.iter().map(|(id, w, s)| (&t.record.textures[id], w, s)).collect::<Vec<_>>(), p.samplers, p.draws);
            std::fs::write(d.join("pass.txt"), text).map_err(e)?;
            if let Some(j) = job.map(uisession::whole).filter(|j| j.bufs.iter().map(|b| 4 * b.words.len()).sum::<usize>() <= DUMP_MOST) {
                j.save_tri(&d)?;
            }
            for (n, b) in pictures {
                std::fs::write(d.join(n), b).map_err(e)?;
            }
            for f in std::fs::read_dir(&d).map_err(e)?.flatten() {
                std::fs::File::open(f.path()).and_then(|f| f.sync_all()).map_err(e)?;
            }
            Ok(())
        };
        if let Err(e) = write() {
            say!("dump {}: {e}", d.display());
        }
    }
}

static UI: OnceLock<Arc<Ui>> = OnceLock::new();

/// Whether this run draws iOS's UI passes. The switch alone turns nothing on in replace mode.
pub fn wanted(mode: offload::Mode) -> bool {
    let on = std::env::var("SMELT_UI").is_ok_and(|v| v == "1");
    if on && mode != offload::Mode::Shadow {
        say!("SMELT_UI=1 without shadow mode: ignored");
    }
    on && mode == offload::Mode::Shadow
}

/// Installs it in place of every other executor of the hook. Whatever is missing leaves the hook off: Vulkan alone.
pub fn install() {
    crate::uiclock::report();
    let settings = Settings::from_env();
    EMPTY_ON.store(std::env::var("SMELT_UI_EMPTY").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    TEN_ON.store(std::env::var("SMELT_UI_XR").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    PART_ON.store(std::env::var("SMELT_UI_PART").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    HALF_ALONE.store(std::env::var("SMELT_UI_HALF").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    LINES_ON.store(std::env::var("SMELT_UI_LINES").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    ASTC_ON.store(cfg!(feature = "astc") && std::env::var("SMELT_UI_ASTC").is_ok_and(|v| v == "1"), std::sync::atomic::Ordering::Relaxed);
    // Only a kept session maps the depth buffer; without one the passes stay refused.
    if cfg!(feature = "depth") && ["SMELT_UI_DEPTH", "SMELT_UI_SESSION"].iter().all(|k| std::env::var(k).is_ok_and(|v| v == "1")) {
        crate::pvrexec::map_depth();
    }
    let made = (|| -> Result<(IosBase, ReplayKicker, Option<Reload>), String> {
        let dir = std::env::var("SMELT_HYBRID_BASE").map_err(|_| "SMELT_HYBRID_BASE is not set")?;
        let dir = Path::new(&dir);
        let mut base = IosBase::load_pm4(dir)?;
        base.size = TARGET;
        let mut kicker = ReplayKicker::for_pm4(dir, &base)?;
        Arc::get_mut(&mut kicker.exec).ok_or("the executor has another owner")?.beside_vulkan();
        Ok((base, kicker, Reload::read(dir)))
    })();
    let (base, kicker, reload) = match made {
        Ok(x) => x,
        Err(e) => return say!("off: {e}"),
    };
    let mut settings = settings;
    if settings.load && reload.is_none() {
        say!("SMELT_UI_LOAD=1 without a good reload2.bin or reload3.bin beside pm4's files: passes that load are refused");
        settings.load = false;
    }
    say!("draws {}", PRIMITIVES.iter().filter(|p| lines_on() || !matches!(p.1, Topology::Lines | Topology::Points)).map(|p| p.2).collect::<Vec<_>>().join(", "));
    say!("on: {settings:?}; loading programs for (format, tile word) {:?}", reload.iter().flat_map(|r| r.0.keys()).collect::<Vec<_>>());
    offload::set_before_device(crate::vgrab_phone::install_interposer);
    let (to, from) = std::sync::mpsc::channel();
    let ui = Arc::new(Ui::new(settings, RecTexture::sampled, to));
    let grab: Grab = Box::new(|p| {
        let name = format!("{}-{}", p.vertex.name, p.fragment.as_ref().map_or("", |f| f.name.as_str()));
        let find = crate::vcown::find_programs;
        #[cfg(feature = "planes")]
        if !p.planes.is_empty() {
            let plain = RecPipeline { planes: vec![], ..(**p).clone() };
            return find(&crate::vendorgrab::grab_planes(find, &format!("{name}-planes"), &|q| *q == plain, &p.planes)?);
        }
        // This very pipeline: two that differ in a write mask alone are compiled differently.
        find(&crate::vendorgrab::grab(find, &name, &|q| std::ptr::eq(q, &**p) || q == &**p)?)
    });
    let grab = crate::uicache::before(grab);
    let mut pipes = Pipes::default();
    pipes.triangles = ui.settings.triangles.1;
    pipes.own = crate::uiown::from_env();
    pipes.vert = crate::uivert::from_env();
    let worker = Worker { ui: Arc::clone(&ui), base, kicker, reload, pipes, made: vec![], used: vec![], grab, words: crate::vgrab_phone::read_words, look: crate::uishared::look, #[cfg(feature = "turn")] cpu: &crate::uishared::Phone, #[cfg(feature = "turn")] as_placed: Default::default(), #[cfg(feature = "turn")] drawn: Default::default(), #[cfg(feature = "turn")] intos: Default::default(), likes: Default::default(), likes_said: None, lost: 0, probes: 0, probe_at: 0, grabbed: false, bad_dumps: 0, good_dumps: 0, equals: Default::default(), chains: Default::default() };
    if let Err(e) = std::thread::Builder::new().name("smelt-ui".into()).spawn(move || worker.run(from)) {
        return say!("off: no thread ({e})");
    }
    if UI.set(Arc::clone(&ui)).is_err() {
        return say!("off: installed twice");
    }
    #[cfg(feature = "turn")]
    offload::set_turns(|n, r, aside| UI.get().and_then(|u| u.turned(n, r, aside)));
    #[cfg(feature = "commit")]
    if crate::ways::EARLY.ever() || crate::ways::ROW_AHEAD.ever() || crate::uirings::ever() { crate::turn::commits::hear() }
    #[cfg(feature = "rows")]
    if std::env::var("SMELT_UI_ROW").is_ok_and(|v| v == "1") {
        if !uichain::wanted() || !uisession::on() { say!("rows: off: SMELT_UI_ROW needs SMELT_UI_CHAIN=1 and SMELT_UI_SESSION=1") } else {
            let takes = |loads, formats, screen, levels| Some(crate::uirow::Takes { loads, screen, formats, levels });
            if let Some(any) = std::env::var("SMELT_UI_ROW_ANY").ok().and_then(|v| match v.as_str() { "1" => takes(false, false, false, false), "2" => takes(true, false, false, false), "3" => takes(true, true, false, false), "4" => takes(true, true, true, false), "5" => takes(true, true, true, true), _ => None }) && let Some(u) = UI.get() {
                let most = std::env::var("SMELT_UI_ROW_MOST_US").ok().and_then(|v| v.trim().parse().ok());
                { let mut s = u.state(); (s.rows.any, s.rows.most_us) = (Some(any), most); }
                match most {
                    Some(us) => say!("rows: such a row may hold Vulkan for {us} us, by this run's times of its passes (SMELT_UI_ROW_MOST_US)"),
                    None => say!("rows: none of any pictures is asked for: nobody said how long one may hold Vulkan (SMELT_UI_ROW_MOST_US)"),
                }
                say!("rows: of any pictures that land, one buffer for each{}{}{}{} (SMELT_UI_ROW_ANY)", if any.loads { ", passes that load too" } else { "" }, if any.formats { ", BGRA8 and RGBA16F in one row" } else { "" }, if any.screen { ", the screen into a buffer like the others" } else { "" }, if any.levels { ", and readers of several levels, each in a group of its own" } else { "" });
            }
            if let Ok(v) = std::env::var("SMELT_UI_ROW_RUNS") && let Some(u) = UI.get() {
                let n = row::runs(Some(&v));
                u.state().rows.runs = Some(n);
                say!("rows: at most {n} in this run (SMELT_UI_ROW_RUNS={v})");
            }
            if std::env::var("SMELT_UI_ROW_DONTCARE").is_ok_and(|v| v == "1") && let Some(u) = UI.get() {
                u.state().rows.dontcare = true;
                say!("rows: passes of undefined contents too, once an equal copy had every pixel written (SMELT_UI_ROW_DONTCARE=1)");
            }
            offload::set_rows(|r| UI.get().is_some_and(|u| u.row_asked(r)), |r, t| if let Some(u) = UI.get() { u.row_given(r, t) });
        }
    }
    #[cfg(feature = "levels")]
    offload::offer_levels();
    #[cfg(feature = "half")]
    if UI.get().is_some_and(|u| u.settings.half) {
        offload::offer_halves();
    }
    offload::set_pass_copies(|n, r| UI.get().is_some_and(|u| u.after(n, r)), |w, h, f| UI.get().is_some_and(|u| u.before(w, h, f)));
    offload::install(Box::new(UiExec(ui)));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::manydraws::Programs;
    use crate::pushbind::Binding;
    use crate::uipass::tests::{base, grabs, region};
    use offload::{LateBytes, PushFieldAt, PushFields, PushValue as V, RecAttachment, RecBuffer, RecFn};

    /// The rt side of a description: `bridge::push` the other way.
    fn fields(p: &Push) -> PushFields {
        let value = |k| match k {
            Kind::Buffer { slot, mask } => V::Buffer { slot, mask },
            Kind::Bounds { slot } => V::Bounds { slot },
            Kind::Texture { slot } => V::Texture { slot },
            Kind::Sampler { slot } => V::Sampler { slot },
            Kind::ZeroAddress => V::ZeroAddress,
            Kind::ConstexprSampler => V::ConstexprSampler,
            Kind::FetchedColor { color } => V::FetchedColor { color },
            Kind::Other(n) => V::Other(n),
        };
        PushFields { len: p.len, ranges: p.ranges, blocks: [None; 2], bindings: p.bindings.iter().map(|b| (b.binding, b.slot, b.stride)).collect(),
            fields: p.fields.iter().map(|f| PushFieldAt { stage: (f.stage == Stage::Fragment) as usize, offset: f.offset, in_block: false, value: value(f.kind) }).collect() }
    }

    fn late(bytes: Vec<u8>, row: usize) -> Late {
        let keep = Arc::new(bytes);
        let l = Late::default();
        l.recorded(LateBytes::new(keep.as_ptr() as usize, keep.len(), row, keep.clone()));
        l.ready();
        l
    }

    pub(crate) fn texture(format: u64, width: u64, height: u64) -> RecTexture {
        let mut t = RecTexture::default();
        (t.texture_type, t.pixel_format, t.width, t.height) = (2, format, width, height);
        (t.depth, t.mipmap_level_count, t.sample_count, t.array_length) = (1, 1, 1, 1);
        t.late = Some(late((0..width * height * bytes_of(format)).map(|i| i as u8).collect(), (width * bytes_of(format)) as usize));
        t
    }

    const SAMPLER: RecSampler = RecSampler { address: [0; 3], border_color: 0, normalized: true, lod: [0, 0x7f7f_ffff, 0], lod_average: false, max_anisotropy: 1, compare: 0, reduction: 0,
        element: 7, word: 0x55 };

    /// The function iOS draws lines and points with, its constants in another order.
    fn thin() -> Arc<RecFn> {
        Arc::new(RecFn { name: "fixed_vert_lph_spc".into(), constants: vec![(3, 49, vec![1]), (0, 53, vec![0]), (54, 49, vec![0]), (46, 53, vec![0]), (53, 49, vec![0])], ..Default::default() })
    }

    /// The fixed pair as iOS uses it, twice, into `w` x `h` with a half float attachment behind: everything its description names is bound.
    pub(crate) fn record(p: &Arc<RecPipeline>, w: u64, h: u64, after: Vec<u8>) -> PassRecord {
        let mut r = PassRecord::default();
        let a = |index, texture, load, store| RecAttachment { index, texture, load, store, clear: [0; 4] };
        r.colors = vec![a(0, 1, 2, 1), a(1, 2, 0, 0)];
        r.textures.insert(1, texture(80, w, h));
        r.textures.insert(2, texture(115, w, h));
        r.textures.insert(3, texture(115, 40, 20));
        r.pipelines.insert(9, Arc::clone(p));
        r.buffers.insert(20, RecBuffer::new(0x3000, || Some(vec![1; 0x3000])));
        r.buffers.insert(21, RecBuffer::new(12, || Some([0u16, 1, 2, 2, 1, 3].iter().flat_map(|i| i.to_le_bytes()).collect())));
        r.after = Some(late(after, 4 * w as usize));
        r.cmds = vec![RecCmd::Other("waitForFence:beforeStages:"), RecCmd::Pipeline(Some(9)), RecCmd::Viewport([0.0, 0.0, w as f64, h as f64, 0.0, 1.0].map(f64::to_bits))];
        for index in 0..8 {
            r.cmds.push(RecCmd::VertexBuffer { buffer: 20, offset: 0x1000, index });
            r.cmds.push(RecCmd::FragmentBuffer { buffer: 20, offset: 0x800, index });
            r.cmds.push(RecCmd::FragmentTexture { texture: Some(3), index });
            r.cmds.push(RecCmd::FragmentSampler { filters: Some([1, 1, 0]), index, sampler: Some(SAMPLER) });
        }
        for x in [0, 8] {
            r.cmds.push(RecCmd::Scissor([x, 0, 16, 16]));
            r.cmds.push(RecCmd::DrawIndexed { primitive: 3, count: 6, index_type: 0, buffer: 21, offset: 0 });
        }
        r
    }

    pub(crate) fn sampled(t: &RecTexture) -> Option<(u32, [u32; 4])> {
        Some(((t.pixel_format as u32) << 16 | 1, [2, 3, 4, 5]))
    }

    /// A pipeline of the fixed pair, and what a scratch draw of it gave on the phone.
    pub(crate) fn fixed() -> Option<(Arc<RecPipeline>, VendorFound)> { fixed_with(true) }

    /// [`fixed`], or one without a texture.
    fn fixed_with(texture: bool) -> Option<(Arc<RecPipeline>, VendorFound)> { fixed_which(texture, |_| true) }

    /// The first whose fields are `right`.
    fn fixed_which(texture: bool, right: impl Fn(&Push) -> bool) -> Option<(Arc<RecPipeline>, VendorFound)> {
        let f = grabs().iter().filter(|(n, _)| n.contains("fixed_vert_lph_spc")).find_map(|(_, s)| {
            let f = crate::vcown::find_programs(s).ok()?;
            let mut push = crate::pushbind::grabs::describe(&Programs::new(uipass::ARENA).add(&f).ok()?)?;
            // One with a texture, and one fetched buffer: the most of the path.
            push.bindings = vec![Binding { binding: 0, slot: 1, stride: Some(48) }];
            let textured = push.fields.iter().any(|x| matches!(x.kind, Kind::Texture { .. }));
            (textured == texture && right(&push) && Pipes::default().add(&f, push.clone()).is_ok()).then_some((push, f))
        })?;
        let name = |n: &str| Arc::new(RecFn { name: n.into(), ..Default::default() });
        let p = RecPipeline { vertex: name("fixed_vert_lph_spc"), fragment: Some(name("fixed_frag_lph_cph")), colors: vec![(0, 80), (1, 115)], push: Some(fields(&f.0)),
            steps: vec![(1, 1, 1)], raster_sample_count: 1, ..Default::default() };
        Some((Arc::new(p), f.1))
    }

    /// Everything of ours arrives in iOS's image.
    /// The first landing buffer of the two tests that have any, and the bytes "the GPU" wrote into each. (Such a test is alone in its process.)
    #[cfg(feature = "turn")]
    const LANDING_FD: i32 = 70;
    /// What the phone would say of its memory, if a test says it.
    #[cfg(feature = "rows")]
    pub(super) static FREE_MB: Mutex<Option<Box<dyn Fn() -> u64 + Send>>> = Mutex::new(None);
    #[cfg(feature = "turn")]
    static LANDED: Mutex<Vec<(usize, u8)>> = Mutex::new(Vec::new());
    /// How often a buffer was filled, which a landing does before it waits for its turn.
    #[cfg(feature = "turn")]
    static FILLED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// What "the GPU" filled whole buffers with, by descriptor.
    #[cfg(feature = "turn")]
    static SHADES: Mutex<BTreeMap<i32, u8>> = Mutex::new(BTreeMap::new());

    /// The same for a buffer of RGBA16F: its pixels, all alike.
    #[cfg(feature = "turn")]
    static HALVES: Mutex<BTreeMap<i32, [u8; 8]>> = Mutex::new(BTreeMap::new());

    /// What landing buffers held before a row, by descriptor: one byte everywhere, or (None) just what they hold behind it.
    #[cfg(feature = "turn")]
    static BEFORE: Mutex<BTreeMap<i32, Option<u8>>> = Mutex::new(BTreeMap::new());

    #[cfg(feature = "turn")]
    struct Sees;
    #[cfg(feature = "turn")]
    impl crate::uishared::Cpu for Sees {
        /// As our own memory, which the fake GPU leaves as it was filled.
        fn look(&self, fd: i32, n: u64) -> Option<Vec<u8>> {
            let mut all = vec![crate::iosgpu::UNWRITTEN; n as usize];
            if (LANDING_FD..LANDING_FD + 3).contains(&fd) { LANDED.lock().unwrap().iter().for_each(|&(at, v)| all[at] = v) }
            if let Some(shade) = SHADES.lock().unwrap().get(&fd) { all.fill(*shade) }
            if let Some(pixel) = HALVES.lock().unwrap().get(&fd) { all.chunks_exact_mut(8).for_each(|p| p.copy_from_slice(pixel)) }
            Some(all)
        }
        fn mark(&self, _: i32, _: u64, _: &[u64]) -> bool { true }
        fn fill(&self, _: i32, _: u64, _: u8) -> bool { FILLED.fetch_add(1, std::sync::atomic::Ordering::SeqCst); true }
        fn words(&self, fd: i32, n: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> {
            match BEFORE.lock().unwrap().get(&fd).copied().unwrap_or(Some(0)) {
                Some(byte) => Some(vec![[byte; 4]; at.len()]),
                None => self.look(fd, n).map(|b| at.iter().map(|&a| b[a as usize..][..4].try_into().unwrap()).collect()),
            }
        }
    }

    fn start(kicker: ReplayKicker, base: IosBase, found: VendorFound, settings: Settings) -> (UiExec, Arc<Ui>) {
        start_with(kicker, base, found, settings, Pipes::default(), None)
    }

    /// What a picture says of a pipeline whose own pixels changed.
    const SHOWN: (bool, bool) = (true, true);

    pub(super) fn start_with(kicker: ReplayKicker, base: IosBase, found: VendorFound, settings: Settings, pipes: Pipes, reload: Option<Reload>) -> (UiExec, Arc<Ui>) {
        start_grabbing(kicker, base, settings, pipes, reload, Box::new(move |_| Ok(found.clone())))
    }

    fn start_grabbing(kicker: ReplayKicker, base: IosBase, settings: Settings, pipes: Pipes, reload: Option<Reload>, grab: Grab) -> (UiExec, Arc<Ui>) {
        let (w, ui, from) = worker(kicker, base, settings, pipes, reload, grab);
        std::thread::spawn(move || w.run(from));
        (UiExec(ui.clone()), ui)
    }

    fn worker(kicker: ReplayKicker, base: IosBase, settings: Settings, pipes: Pipes, reload: Option<Reload>, grab: Grab) -> (Worker, Arc<Ui>, Receiver<Message>) {
        let (to, from) = std::sync::mpsc::channel();
        let ui = Arc::new(Ui::new(settings, sampled, to));
        let w = Worker { ui: ui.clone(), base, kicker, reload, pipes, made: vec![], used: vec![], grab,
            words: |_, n| Some(vec![0x8000_0fff, 0x0012_4500, 0, 0][..n].to_vec()),
            look: |fd, n| (fd == 30 || fd == 40).then(|| {
                let mut b = vec![if fd == 30 { 0x5a } else { 7 }; n as usize];
                // Not of one colour, which would say nothing: so not ours, either.
                if fd == 30 { b[0] = 0x5b }
                b
            }),
            #[cfg(feature = "turn")]
            cpu: &Sees,
            #[cfg(feature = "turn")]
            as_placed: Default::default(),
            #[cfg(feature = "turn")]
            drawn: Default::default(),
            #[cfg(feature = "turn")]
            intos: Default::default(),
            likes: Default::default(), likes_said: None, lost: 0, probes: 0, probe_at: 0, grabbed: false, bad_dumps: 0, good_dumps: 0, equals: Default::default(), chains: Default::default() };
        (w, ui, from)
    }

    /// What a library has built in is not on by itself: passes with an ASTC texture and with depth stay refused by name until their switch says otherwise.
    #[cfg(all(feature = "astc", feature = "depth"))]
    #[test]
    fn astc_and_depth_have_a_switch_each() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let mut r = record(&p, 100, 36, vec![]);
        r.textures.get_mut(&3).unwrap().pixel_format = 204;
        let plan = plan(&r, sampled).unwrap();
        assert!(plan.astc && plan.shape.ends_with(" astc") && plan.depth.is_none(), "{}", plan.shape);
        r.textures.get_mut(&3).unwrap().pixel_format = 554;
        let ten = super::plan(&r, sampled).unwrap();
        assert!(ten.ten && !ten.astc && ten.shape.ends_with(" xr"), "{}", ten.shape);
        let deep = Plan { astc: false, depth: Some(uipass::Depth { clear: 0, stencil: 0 }), ..plan.clone() };
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false }, sampled, to);
        let mut s = ui.state();
        assert!(!ui.turn(&mut s, 1, &plan, true) && !ui.turn(&mut s, 2, &deep, true) && !ui.turn(&mut s, 3, &ten, true));
        assert_eq!(["ui-texture-format:204", "ui-depth", "ui-texture-format:554"].map(|k| s.counts.refused[k].1.clone()), ["SMELT_UI_ASTC is not 1", "SMELT_UI_DEPTH is not 1", "SMELT_UI_XR is not 1"]);
        assert!(s.compiles.is_empty(), "nothing is asked for");
    }

    /// A pass with depth is planned with what each of its draws asks for, built with a pipeline for each such state and read back from the stream; what was
    /// not captured is refused by name.
    #[cfg(feature = "depth")]
    #[test]
    fn passes_with_depth_are_planned() {
        use reims_vgpu_vulkan::offload::RecDepth;
        let (Some((_, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let p = Arc::new(RecPipeline { colors: vec![(0, 80), (1, 105), (2, 80)], depth_pixel_format: 260, stencil_pixel_format: 260, ..(*p).clone() });
        let mut r = record(&p, 100, 36, vec![]);
        r.textures.get_mut(&2).unwrap().pixel_format = 105;
        r.textures.insert(4, texture(80, 100, 36));
        r.colors.push(RecAttachment { index: 2, texture: 4, load: 0, store: 0, clear: [0; 4] });
        let without = plan(&r, sampled).map_err(|n| n.0).err();
        assert_eq!(without.as_deref(), Some("ui-depth"), "the pipelines have depth, the pass none");
        r.textures.insert(5, texture(260, 100, 36));
        let of = |clear| Some(RecDepth { texture: 5, level: 0, slice: 0, load: CLEAR, store: 0, clear });
        (r.depth, r.stencil) = (of(1.0f64.to_bits()), of(3));
        // The two draws the record has, the second with a test; then one more without.
        let keep = [7, 0, 0, 0, !0, !0];
        let last = r.cmds.len() - 2;
        let face = [3, 0, 0, 2, 0xff, 0x0f];
        r.stencil_references.insert(last, [5; 2]);
        r.cmds.insert(last, RecCmd::Other("setStencilFrontReferenceValue:backReferenceValue:"));
        r.depth_states.insert(last + 1, RecDepthState { compare: 3, write: true, faces: [face; 2] });
        r.cmds.insert(last + 1, RecCmd::DepthStencil { disabled: false });
        r.depth_states.insert(r.cmds.len(), RecDepthState { compare: 7, write: false, faces: [keep; 2] });
        r.cmds.push(RecCmd::DepthStencil { disabled: true });
        r.cmds.push(RecCmd::DrawIndexed { primitive: 3, count: 6, index_type: 0, buffer: 21, offset: 0 });
        let plan = plan(&r, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1));
        assert_eq!(plan.depth, Some(uipass::Depth { clear: 0x3f80_0000, stencil: 3 }));
        let tested = uipass::Test::new(3, true, Some(face), 5).unwrap();
        assert_eq!(plan.tests, [uipass::Test::NONE, tested, uipass::Test::NONE]);
        assert!(plan.shape.ends_with(" depth"), "{}", plan.shape);

        let mut pipes = Pipes::default();
        let pipe = pipes.add(&found, crate::bridge::push(p.push.as_ref().unwrap())).unwrap();
        let buffers = plan.buffers.iter().map(|b| Arc::new(r.buffers[b].bytes().unwrap().to_vec())).collect();
        let textures = plan.textures.iter().map(|&(_, word, swizzle)| Texture { format: 115, swizzle, width: 40, height: 20, word, levels: 1, bytes: Arc::new(vec![0; 40 * 20 * 8]) }).collect();
        let samplers = plan.samplers.iter().map(|(s, f)| super::sampler(|_, n| Some(vec![0x8000_0fff, 0x0012_4500, 0, 0][..n].to_vec()), s, *f).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1))).collect();
        let ui = uipass::Ui { depth: plan.depth, width: 100, height: 36, format: BGRA8, load: false, undefined: true, clear: [0; 2], pipes: vec![pipe], draws: plan.draws.clone(), buffers, textures, samplers };
        let ui = uipass::with_tests(ui, &plan.tests).unwrap();
        // The draw behind the one with a stencil test gets the one that does nothing; the draw before it has none, as the vendor's.
        assert_eq!((ui.pipes.len(), ui.draws.iter().map(|d| d.pipe).collect::<Vec<_>>()), (3, vec![0, 1, 2]));
        let job = uipass::build(&base, &pipes, &ui, None).unwrap();
        let state = |k: usize| job.pass.pipes[job.pass.draws[k].pipe].state;
        assert_eq!([0, 1, 2].map(|k| (state(k).ispctl, state(k).ispa & 0x2e_00ff)), [(0x2011_0000, 0x2e_0000), (0x2015_0000, tested.item1), (0x2015_0000, 0x2e_0000)]);
        assert_eq!(state(1).stencil, Some([tested.stencil.unwrap(); 2]));
        let d3 = &job.snap.parts["3D"];
        assert_eq!([0x34, 0x38, 0x60, 0xb8, 0xe8, 0xec, 0x224].map(|o| d3[o / 4]), [0x3f80_0000, 0x203, 0x46_0000, 0x0e00_0000, 1739, 779, 0x100_0000]);

        let class = |change: &dyn Fn(&mut PassRecord)| { let mut r = r.clone(); change(&mut r); super::plan(&r, sampled).map_err(|n| n.0).err().unwrap_or_default() };
        assert_eq!(class(&|_| ()), "");
        assert_eq!(class(&|r| r.depth.as_mut().unwrap().store = 1), "ui-depth-store");
        assert_eq!(class(&|r| r.stencil.as_mut().unwrap().load = LOAD), "ui-depth-store");
        assert_eq!(class(&|r| r.depth.as_mut().unwrap().load = DONTCARE), "ui-depth-store");
        // As iOS has it: undefined, and no draw looks at it. This record's second draw does.
        assert_eq!(class(&|r| r.stencil.as_mut().unwrap().load = DONTCARE), "ui-stencil-undefined");
        let mut idle = r.clone();
        idle.stencil.as_mut().unwrap().load = DONTCARE;
        idle.depth_states.values_mut().for_each(|s| s.faces = [keep; 2]);
        let idle = super::plan(&idle, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1));
        assert_eq!(idle.depth, Some(uipass::Depth { clear: 0x3f80_0000, stencil: 0 }));
        assert_eq!(class(&|r| r.stencil = None), "ui-depth");
        assert_eq!(class(&|r| r.depth.as_mut().unwrap().level = 1), "ui-depth");
        assert_eq!(class(&|r| r.textures.get_mut(&5).unwrap().pixel_format = 252), "ui-depth");
        assert_eq!(class(&|r| r.depth_states.values_mut().for_each(|s| s.faces[1][0] = 1)), "ui-stencil-faces");
        assert_eq!(class(&|r| r.stencil_references.values_mut().for_each(|s| s[1] = 9)), "ui-stencil-faces");
    }

    /// As the hook does it: the question at the pass's end, again until it is yes, then the pass; and waits for our thread.
    fn offer(exec: &mut UiExec, seq: &mut u64, rec: &PassRecord) -> Result<Option<Pixels>, String> {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            *seq += 1;
            if exec.0.after(*seq, rec) { break }
            assert!(Instant::now() < until, "{:?}", exec.0.state().counts);
            std::thread::sleep(Duration::from_millis(5));
        }
        let c = &rec.textures[&1];
        let r = exec.try_pass(&PassView { record: Some(Arc::new(rec.clone())), seq: *seq, width: c.width as u32, height: c.height as u32, format: 80, bytes_per_pixel: 4 });
        while exec.0.state().turn != Turn::Idle {
            assert!(Instant::now() < until, "our thread");
            std::thread::sleep(Duration::from_millis(5));
        }
        r
    }

    /// The worker itself, with turns as iDroid gives them: of a shape whose buffers are read in place the first 20 dry turns are held against copies, and no more; a picture that differs while other bytes lay in
    /// place ends the reading in place and nothing else; one that differs although the CPU found the right bytes ends our submits.
    #[cfg(feature = "rings")]
    #[test]
    fn the_first_turns_in_place_go_against_copies() {
        use crate::uirings::tests::{block, gpu, in_block, write, Mem, USED};
        use std::sync::atomic::Ordering;
        if !uisession::tests::as_on_the_phone("uilive::tests::the_first_turns_in_place_go_against_copies") { return }
        /// Vulkan draws once it may go on.
        struct Events;
        impl offload::TurnEvents for Events {
            fn wait_done(&self, _: Duration) -> Result<bool, String> { Ok(true) }
            fn leave_out(&self) { panic!("dry: Vulkan's pass is never left out") }
            fn go_on(&self) {}
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        let of = |a: &BTreeMap<String, against::Against>| { assert!(a.len() <= 1); a.values().next().copied().unwrap_or_default() };
        let mut seq = 70_000;
        for case_of in ["right", "wrong bytes in place", "wrong bytes, made at the commit", "stale for the GPU alone"] {
            let early = case_of.ends_with("commit");
            let (Some(mut c), Some((_, found))) = (crate::uishared::tests::case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
            let (k, w) = uisession::tests::kicker(&c.dir, &c.base);
            let mem: &'static Mem = Box::leak(Box::new(Mem::of(&c.sizes(), &w)));
            let (b, _held) = block(11, 0x1_0000);
            in_block(&mut c.rec, &b);
            let settings = Settings { most: 99, each: 99, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
            let (mut worker, ui, from) = worker(k, base().unwrap().1, settings, Pipes::default(), None, Box::new(move |_| Ok(found.clone())));
            worker.cpu = mem;
            std::thread::spawn(move || { crate::uirings::ON.set(true); crate::turn::APART.set(true); crate::turn::EARLY.set(early); worker.run(from) });
            let mut exec = UiExec(ui.clone());
            offer(&mut exec, &mut seq, &c.rec).unwrap();
            // Proved by copies and from iOS's own memory, as after its first turn beside Vulkan's picture.
            let p = plan(&c.rec, sampled).unwrap();
            {
                let mut s = ui.state();
                s.equal(&p.shape, &[0], &[SHOWN]);
                let prints = s.prints_of(&p).unwrap();
                s.equal_in_place.insert(in_place(&p, &c.rec, &prints));
            }
            let stale = gpu(&w);
            let mut rec = c.rec.clone();
            (rec.after, rec.before) = (None, None);
            rec.textures.values_mut().for_each(|t| t.late = None);
            let mut turn = || {
                seq += 1;
                let (turns, id) = (offload::Turns::new(Duration::from_secs(60), true), Arc::new(0u8) as offload::TurnBufferId);
                let turn = turns.give(seq, &rec, (true, true), &id, &|| Ok(Arc::new(Events) as _), &|n, r, a| ui.turned(n, r, a));
                let Some(turn) = turn else { return false };
                assert_eq!(turn.kind(), offload::TurnKind::Instead);
                crate::turn::commits::told(&[seq], true);
                turn.cell().encoded();
                let rec = PassRecord { turn: Some(turn), ..rec.clone() };
                exec.try_pass(&PassView { record: Some(Arc::new(rec)), seq, width: 100, height: 36, format: BGRA8, bytes_per_pixel: 4 }).unwrap();
                let until = Instant::now() + Duration::from_secs(60);
                while ui.state().turn != Turn::Idle { assert!(Instant::now() < until, "{case_of}: our thread"); std::thread::sleep(Duration::from_millis(2)) }
                true
            };
            match case_of {
                "right" => {
                    let before = ui.state().counts.equal;
                    for n in 1..=23 {
                        assert!(turn(), "{n}: {:?}", ui.state().counts);
                        let s = ui.state();
                        let a = of(&s.turns.against);
                        assert_eq!((a.sent, a.equal, a.undecided + a.different + a.nothing), (n.min(against::FIRST), n.min(against::FIRST), 0), "{n}: {:?}", s.counts);
                        assert!(s.counts.equal == before + n && s.over.is_none() && !s.turns.rings_off, "{n}");
                    }
                    // After them a job is held against itself again, and wrong bytes are not seen: what the count is there for.
                    write(&b, USED, &[9; 4]);
                    assert!(turn());
                    assert!(ui.state().counts.different == 0 && ui.state().over.is_none());
                }
                "wrong bytes in place" => {
                    write(&b, USED, &[9; 4]);
                    assert!(turn());
                    { let s = ui.state(); assert!(s.turns.rings_off && of(&s.turns.against).undecided == 1 && s.counts.different == 0 && s.over.is_none(), "{:?}", s.turns.against) }
                    // From now on out of copies: right, whatever lies in place.
                    for _ in 0..2 { assert!(turn()) }
                    let s = ui.state();
                    assert!(of(&s.turns.against).sent == 1 && s.over.is_none() && s.counts.different == 0);
                }
                // Nobody knows whether the early reading or the reading in place is at fault: neither goes on.
                "wrong bytes, made at the commit" => {
                    assert!(turn());
                    { let s = ui.state(); let a = of(&s.turns.against); assert!((a.equal, a.equal_ahead) == (1, 1) && !s.turns.rings_off, "{a:?}") }
                    write(&b, USED, &[9; 4]);
                    assert!(turn());
                    { let s = ui.state(); assert!(s.turns.rings_off && of(&s.turns.against).undecided == 1 && s.over.is_none(), "{:?}", s.turns.against) }
                    let before = crate::turn::EARLY_STOPS.load(Ordering::Relaxed);
                    assert!(turn());
                    assert_eq!(crate::turn::EARLY_STOPS.load(Ordering::Relaxed), before + 1, "the next job is not made at the commit");
                }
                _ => {
                    stale.store(true, Ordering::Relaxed);
                    assert!(turn());
                    { let s = ui.state(); assert!(of(&s.turns.against).different == 1 && s.counts.different == 1 && s.over.is_some() && !s.turns.rings_off, "{:?}", s.turns.against) }
                    assert!(!turn(), "nothing is asked for after that");
                }
            }
            println!("KIND the worker, {case_of}: {:?}", ui.state().turns.against);
        }
    }

    /// Record to compare and dump, on a GPU that draws nothing: its picture is the fill (0x5a), so a Vulkan picture of that is equal.
    #[test]
    fn a_recorded_pass_is_built_checked_submitted_and_compared() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, region());
        let dump = std::env::temp_dir().join(format!("smelt-ui-{}", std::process::id()));
        let settings = Settings { most: 3, each: 2, load: true, dump: Some(dump.clone()), triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
        let (mut exec, ui) = start(kicker, base, found, settings);
        let mut seq = 0;
        assert!(!ui.before(780, 1740, 80), "no equal picture yet");
        assert_eq!(offer(&mut exec, &mut seq, &record(&p, 64, 48, vec![0x5a; 64 * 48 * 4])), Ok(None));
        {
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.equal, s.counts.different), (1, 1, 0), "{:?}", s.counts);
        }
        assert!(!ui.before(780, 1740, 80), "a picture of one colour");
        ui.state().equal_clears = [1, 0];
        // Nor is anything copied unless a pass of that size was passed over for want of it.
        assert!(!ui.before(780, 1740, 80));
        ui.state().before = [((780, 1740, 80), (Instant::now(), Instant::now()))].into();
        assert!(ui.before(780, 1740, 80) && !ui.before(780, 1741, 80));
        ui.state().before = [((64, 64, 115), (Instant::now(), Instant::now()))].into();
        assert!(!ui.before(64, 64, 115), "no equal pass into RGBA16F yet");
        ui.state().equal_clears = [0, 1];
        assert!(ui.before(64, 64, 115) && !ui.before(780, 1740, 80));
        ui.state().equal_clears = [1, 0];
        // The same shape again, one pixel other.
        let mut other = vec![0x5a; 64 * 48 * 4];
        other[(64 * 2 + 5) * 4 + 1] = 0x5c;
        assert_eq!(offer(&mut exec, &mut seq, &record(&p, 64, 48, other.clone())), Ok(None));
        {
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.different, s.counts.worst), (2, 1, (1, 2)), "{:?}", s.counts);
        }
        assert_eq!(std::fs::read(dump.join("bad-1/vulkan.bgra")).unwrap(), other);
        assert_eq!(std::fs::read(dump.join("bad-1/smelt.bgra")).unwrap(), vec![0x5a; other.len()]);
        assert!(dump.join("first/tri_va.bin").exists() && dump.join("last/pass.txt").exists());
        // Its share is used up; a larger one is another pass of the same shape, one attachment less another shape.
        assert!(!ui.after(1000, &record(&p, 100, 48, vec![])));
        assert_eq!(ui.state().counts.enough, 1);
        // The dumped job reads back as the two draws, and is what the kernel got.
        let s = Snapshot::load_tri(&dump.join("first")).unwrap();
        let rd = |a: u64, n: usize| s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec());
        let back = smelt_cmd::multi::read(&rd, 0xeb_0000_2000).unwrap().pass;
        assert_eq!(back.draws.iter().map(|d| (d.count, d.scissor.x, d.index.unwrap().bits)).collect::<Vec<_>>(), [(6, 0, 16), (6, 8, 16)]);
        assert_eq!(kicks.lock().unwrap().len(), 2);
        std::fs::remove_dir_all(&dump).unwrap();
    }

    /// Every kind of pass behind a switch of its own goes the phone's way: from the record to the comparison, through [`uipass::check`], in a session with slim jobs. joint2 (2026-12-24) had ASTC and
    /// depth on, both green in tests of their own, and drew neither: the check knew no ASTC, and iOS's stencil is undefined where the test's was cleared. So here the records are as iOS's.
    /// The session is chosen by the process's environment: this test starts itself again with the phone's.
    #[cfg(all(feature = "astc", feature = "depth", feature = "turn", feature = "half"))]
    #[test]
    fn every_kind_goes_the_whole_way() {
        if !uisession::tests::as_on_the_phone("uilive::tests::every_kind_goes_the_whole_way") { return }
        crate::pvrexec::map_depth();
        assert!(uisession::on() && uisession::slim() && crate::pvrexec::depth_buffer().is_some(), "not the phone's configuration");
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        for x in [&ASTC_ON, &TEN_ON, &PART_ON, &EMPTY_ON] { x.store(true, std::sync::atomic::Ordering::Relaxed) }
        HALF_ALONE.store(false, std::sync::atomic::Ordering::Relaxed);
        let (w, h) = (64u64, 48u64);
        let fill = |bytes: u64| vec![0x5a; (w * h * bytes) as usize];
        let plain = record(&p, w, h, fill(4));
        let loads = |r: &mut PassRecord, bytes: u64| {
            r.colors[0].load = LOAD;
            r.before = Some(late(fill(bytes), (bytes * w) as usize));
        };
        let halves = || {
            let mut r = record(&Arc::new(RecPipeline { colors: vec![(0, 115), (1, 115)], ..(*p).clone() }), w, h, vec![]);
            r.textures.insert(1, texture(115, w, h));
            r.after = Some(late(fill(8), 8 * w as usize));
            r
        };
        let samples = |format: u64, row: usize| {
            let mut r = plain.clone();
            let t = r.textures.get_mut(&3).unwrap();
            *t = texture(format, 40, 20);
            t.late = Some(late((0..40 * 20 * bytes_of(format)).map(|i| i as u8).collect(), row));
            r
        };
        // iOS's into BGRA8: depth cleared to 0, stencil undefined, neither kept; the three states its draws have.
        let deep = || {
            use reims_vgpu_vulkan::offload::RecDepth;
            let mut r = record(&Arc::new(RecPipeline { colors: vec![(0, 80), (1, 105), (2, 80)], depth_pixel_format: 260, stencil_pixel_format: 260, ..(*p).clone() }), w, h, fill(4));
            r.textures.get_mut(&2).unwrap().pixel_format = 105;
            r.textures.insert(4, texture(80, w, h));
            r.textures.insert(5, texture(260, w, h));
            r.colors.push(RecAttachment { index: 2, texture: 4, load: 0, store: 0, clear: [0; 4] });
            let of = |load| Some(RecDepth { texture: 5, level: 0, slice: 0, load, store: 0, clear: 0 });
            (r.depth, r.stencil) = (of(CLEAR), of(DONTCARE));
            for (compare, write) in [(6, false), (6, true), (7, false)] {
                r.depth_states.insert(r.cmds.len(), RecDepthState { compare, write, faces: [[7, 0, 0, 0, !0, !0]; 2] });
                r.cmds.push(RecCmd::DepthStencil { disabled: compare == 7 });
                r.cmds.push(RecCmd::DrawIndexed { primitive: 3, count: 6, index_type: 0, buffer: 21, offset: 0 });
            }
            r
        };
        let with = |mut r: PassRecord, change: &dyn Fn(&mut PassRecord)| { change(&mut r); r };
        let kinds: Vec<(&str, PassRecord)> = vec![
            ("as before", plain.clone()),
            (" astc", samples(204, 160)),
            (" xr", samples(554, 160)),
            (" depth", deep()),
            (" depth", with(deep(), &|r| loads(r, 4))),
            (" part", with(plain.clone(), &|r| r.part = Some((40, 30)))),
            (" part", with(plain.clone(), &|r| { r.part = Some((40, 30)); loads(r, 4) })),
            (" half", halves()),
            (" half", with(halves(), &|r| loads(r, 8))),
            (" half part", with(halves(), &|r| { r.part = Some((40, 30)); loads(r, 8) })),
            ("nothing clear", with(plain.clone(), &|r| r.cmds.truncate(3))),
            ("nothing clear", with(halves(), &|r| r.cmds.truncate(3))),
        ];
        let settings = || Settings { most: 9, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: true };
        for (k, (name, r)) in kinds.iter().enumerate() {
            let shape = plan(r, sampled).unwrap_or_else(|e| panic!("{k}{name}: {}: {}", e.0, e.1)).shape;
            assert!(*name == "as before" || shape.contains(name), "{k}{name}: {shape}");
            // Where the runtime's scratch draw shows colour 0: in the first word where it is RGBA16F.
            let mut found = found.clone();
            if shape.contains(" half") { found.colour0 = Some(0) }
            let (kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, region());
            let reload = Reload(BTreeMap::from([((80, 0), vec![1; 19]), ((80, 2), vec![2; 18]), ((115, 0), vec![3; 15])]));
            let (mut exec, ui) = start_with(kicker, base.clone(), found, settings(), Pipes::default(), Some(reload));
            ui.state().equal_clears = [1; 2];
            let mut seq = 0;
            assert_eq!(offer(&mut exec, &mut seq, r), Ok(None), "{k}{name}");
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.equal, s.counts.different, s.counts.refused.len(), &s.over), (1, 1, 0, 0, &None), "{k}{name}: {:?}", s.counts);
            assert_eq!(kicks.lock().unwrap().len(), 1, "{k}{name}");
            println!("KIND {k} {shape}");
        }
    }

    /// Few passes of a kind between many others, offered as the hook does: what a pass loads is there only if [`Ui::before`] said so as it began. In kinds1 no pass with depth or ASTC was
    /// sent, and nothing said why: `every_kind_goes_the_whole_way` hands every pass its copy and offers it until it is taken. Here each has a size of its own, which is harder than iOS's
    /// bursts of a few sizes. Without `SMELT_UI_FIRST` none is drawn, and the count by kind names the reason; with it they are, and then the others again.
    #[cfg(all(feature = "astc", feature = "depth"))]
    #[test]
    fn a_kind_that_comes_rarely_is_drawn() {
        const NAME: &str = "uilive::tests::a_kind_that_comes_rarely_is_drawn";
        if std::env::var("SMELT_TEST_ALONE").is_err() { // the switches and the depth buffer are the process's
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", NAME, "--nocapture"]).env("SMELT_TEST_ALONE", "1").output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            print!("{}", said.lines().filter(|l| l.starts_with("RARE") || l.starts_with("SKIP")).map(|l| format!("{l}\n")).collect::<String>());
            return assert!(out.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&out.stderr));
        }
        crate::pvrexec::map_depth();
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        for x in [&ASTC_ON, &PART_ON] { x.store(true, std::sync::atomic::Ordering::Relaxed) }
        let deep = Arc::new(RecPipeline { colors: vec![(0, 80), (1, 105), (2, 80)], depth_pixel_format: 260, stencil_pixel_format: 260, ..(*p).clone() });
        let of = |kind: &str, w: u64, h: u64| {
            let mut r = record(if kind == "depth" { &deep } else { &p }, w, h, vec![0x5a; (w * h * 4) as usize]);
            r.colors[0].load = LOAD;
            match kind {
                "depth" => {
                    use reims_vgpu_vulkan::offload::RecDepth;
                    r.textures.get_mut(&2).unwrap().pixel_format = 105;
                    r.textures.insert(4, texture(80, w, h));
                    r.textures.insert(5, texture(260, w, h));
                    r.colors.push(RecAttachment { index: 2, texture: 4, load: 0, store: 0, clear: [0; 4] });
                    let of = |load| Some(RecDepth { texture: 5, level: 0, slice: 0, load, store: 0, clear: 0 });
                    (r.depth, r.stencil) = (of(CLEAR), of(DONTCARE));
                }
                "astc" => {
                    let t = r.textures.get_mut(&3).unwrap();
                    *t = texture(204, 40, 20);
                    t.late = Some(late((0..40 * 20 * bytes_of(204)).map(|i| i as u8).collect(), 160));
                }
                "part" => r.part = Some((w - 4, h - 4)),
                _ => {}
            }
            r
        };
        const RARE: u64 = 8;
        for (kind, first) in ["depth", "astc", "part"].into_iter().flat_map(|k| [(k, false), (k, true)]) {
            let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
            let settings = Settings { most: 200, each: 100, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
            let reload = Reload(BTreeMap::from([((80, 0), vec![1; 19]), ((80, 2), vec![2; 18])]));
            let (mut exec, ui) = start_with(kicker, base.clone(), found.clone(), settings, Pipes::default(), Some(reload));
            {
                let mut s = ui.state();
                (s.equal_clears, s.first) = ([1, 0], first);
            }
            for n in 0..RARE * 5 {
                // Every fifth is of the kind.
                let r = if n % 5 == 4 { of(kind, 40 + n, 30 + n) } else { of("", 64, 48) };
                let (w, h) = (r.textures[&1].width, r.textures[&1].height);
                let mut r = r;
                r.before = ui.before(w, h, 80).then(|| late(vec![0x5a; (w * h * 4) as usize], 4 * w as usize));
                if ui.after(n + 1, &r) { exec.try_pass(&PassView { record: Some(Arc::new(r)), seq: n + 1, width: w as u32, height: h as u32, format: 80, bytes_per_pixel: 4 }).unwrap(); }
                // Our thread is done with everything before the next: what waits then does not wait for it.
                let until = Instant::now() + Duration::from_secs(60);
                while { let s = ui.state(); s.turn != Turn::Idle || s.compiles.iter().any(|(_, c)| matches!(c, Compile::Asked(_))) } {
                    assert!(Instant::now() < until, "our thread");
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            let s = ui.state();
            let (k, o) = (&s.kinds[kind], &s.kinds["other"]);
            println!("RARE first {first}: {}", s.by_kind());
            assert!(s.counts.refused.is_empty() && s.over.is_none() && s.counts.different == 0, "{kind} {first}: {:?}", s.counts);
            // Its first pass asks for the pipeline, if no other pass had it.
            let asks = k.waited[0];
            assert!(asks <= 1 && k.waited[1] == 0);
            if first {
                assert_eq!((k.sent, k.waited[2]), (FIRST.0, RARE - asks - FIRST.0 as u64), "{kind}");
                assert!(s.made_way > 0 && o.sent > 4, "{kind}: the others before and after: {} {}", s.made_way, o.sent);
            } else {
                assert_eq!((k.sent, k.waited[2], s.made_way), (0, RARE - asks, 0), "{kind}");
            }
            let sums = s.counts.submitted as u64 + s.counts.waiting + s.counts.enough + s.made_way;
            assert_eq!(s.counts.seen, sums, "{kind} {first}: every pass is in one of the sums");
        }
    }

    /// iOS's shape with lines (capui8 `j_ios1`): triangles, lines, points and triangles are three jobs, each on the picture of the one before, on a GPU that draws nothing:
    /// what the pass loaded comes out at the end. It is one pass of its shape, three submits of the run, and all three have to fit.
    #[test]
    fn a_pass_with_lines_is_drawn_in_parts() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed_with(false)) else { return println!("SKIP: no pm4 or grabs") };
        LINES_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        let thin = Arc::new(RecPipeline { vertex: thin(), colors: vec![(0, 80), (1, 115), (2, 55)], ..(*p).clone() });
        let (w, h) = (64u64, 48u64);
        let (kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, region());
        let settings = Settings { most: 7, each: 2, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
        let (mut exec, ui) = start_with(kicker, base, found, settings, Pipes::default(), Some(Reload(BTreeMap::from([((80, 2), vec![2; 18])]))));
        ui.state().equal_clears = [1, 0];
        let earlier: Vec<u8> = (0..4 * w * h).map(|i| (i % 251) as u8).collect();
        let mut r = record(&thin, w, h, earlier.clone());
        r.textures.insert(4, texture(55, w, h));
        r.colors = [(0, 1, 1, 1), (1, 2, 0, 0), (2, 4, 0, 0)].map(|(index, texture, load, store)| RecAttachment { index, texture, load, store, clear: [0; 4] }).to_vec();
        r.before = Some(late(earlier.clone(), 4 * w as usize));
        let triangles = r.cmds.last().unwrap().clone();
        r.cmds.extend([RecCmd::Draw { primitive: 1, start: 0, count: 6 }, RecCmd::Draw { primitive: 0, start: 0, count: 5 }, triangles]);
        let mut seq = 0;
        let counts = |ui: &Ui| { let s = ui.state(); (s.counts.submitted, s.counts.equal, s.counts.different, s.over.clone()) };
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        assert_eq!(counts(&ui), (3, 1, 0, None), "{:?}", ui.state().counts);
        {
            let kicks = kicks.lock().unwrap();
            let word = |k: usize, o: usize| u32::from_le_bytes(kicks[k].2[o..o + 4].try_into().unwrap());
            assert_eq!((0..kicks.len()).map(|k| [word(k, 0x44), word(k, 0x48)]).collect::<Vec<_>>(), [[0x78_7000; 2], [0x78_4000; 2], [0x78_7000; 2]]);
        }
        let shape = plan(&r, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1)).shape;
        assert!(shape.ends_with(" lines points"), "{shape}");
        // Without the switch it is refused as before there was one.
        let class = |r: &PassRecord, on: bool| without_lines(&plan(r, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1)), on).map_err(|n| n.0).err().unwrap_or_default();
        assert_eq!((class(&r, false), class(&r, true), class(&record(&p, w, h, vec![]), false)), ("ui-primitive:1".into(), String::new(), String::new()));
        assert_eq!(ui.state().shapes[&shape], 1);
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        assert_eq!(counts(&ui), (6, 2, 0, None));
        // One submit is left: no part is drawn. Nor is one if the lines cannot be.
        ui.state().shapes.clear();
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        assert_eq!((counts(&ui), ui.state().counts.refused.contains_key("ui-lines")), ((6, 2, 0, None), true));
    }

    /// The runtime's copy of a buffer is an older frame's until the pass is committed (ui2, submit 1: a picture of zeros; and two passes whose
    /// indices named vertices far past the buffer). What is drawn is what the commit brought.
    #[test]
    fn buffers_are_read_after_the_commit() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let dump = std::env::temp_dir().join(format!("smelt-ui-late-{}", std::process::id()));
        let (mut exec, ui) = start(kicker, base, found, Settings { most: 9, each: 9, load: false, dump: Some(dump.clone()), triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false });
        let mut r = record(&p, 64, 48, vec![]);
        let to_come = Late::default();
        r.after = Some(to_come.clone());
        // Indices past the end before the commit, the draw's own after it.
        let seen = to_come.clone();
        r.buffers.insert(21, RecBuffer::new(12, move || {
            let i = if seen.wait(Duration::ZERO).is_ok() { [0u16, 1, 2, 2, 1, 3] } else { [0x8000; 6] };
            Some(i.iter().flat_map(|i| i.to_le_bytes()).collect())
        }));
        // The compile first, with a pass that is there.
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &record(&p, 64, 48, vec![0x5a; 64 * 48 * 4])), Ok(None));
        let commit = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let keep = Arc::new(vec![0x5au8; 64 * 48 * 4]);
            to_come.recorded(LateBytes::new(keep.as_ptr() as usize, keep.len(), 64 * 4, keep.clone()));
            to_come.ready();
        });
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        commit.join().unwrap();
        let s = ui.state();
        assert_eq!((s.counts.submitted, s.counts.equal, s.counts.refused.len()), (2, 2, 0), "{:?}", s.counts);
        // Both pictures are kept, and one of a single colour does not open the way for passes that load.
        assert!(dump.join("equal-1/vulkan.bgra").exists() && dump.join("equal-2/smelt.bgra").exists());
        assert_eq!(s.equal_clears, [0, 0]);
        std::fs::remove_dir_all(&dump).unwrap();
    }

    /// `SMELT_UI_OWN=1` through the live path, on a GPU that draws nothing: the pass gets our program, and because its first draw is ours and covers it,
    /// the target holds the mark and not the earlier picture. So a program that writes nothing cannot come out equal.
    #[test]
    fn a_pass_of_ours_begins_with_the_mark() {
        let (Some((dir, base)), Some((mut p, push, found, own))) = (base(), crate::uiown::tests::moved()) else { return println!("SKIP: no pm4, ui5 dump or libraries") };
        (p.vertex, p.push, p.steps, p.raster_sample_count) = (Arc::new(RecFn { name: "fixed_vert_lph_spc".into(), ..Default::default() }), Some(fields(&push)), vec![(1, 1, 1)], 1);
        let (p, w, h) = (Arc::new(p), 64u64, 48u64);
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let mut pipes = Pipes::default();
        pipes.own = Some(own);
        let settings = Settings { most: 9, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
        let (mut exec, ui) = start_with(kicker, base, found, settings, pipes, Some(Reload(BTreeMap::from([((80, 2), vec![2; 18])]))));
        ui.state().equal_clears = [1, 0];
        let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let corner = |x: f32, y: f32| [x, y, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut bytes = floats(&[corner(0.0, 0.0), corner(w as f32, 0.0), corner(0.0, h as f32), corner(w as f32, h as f32)].concat());
        bytes.resize(0x100, 0);
        bytes.extend(floats(&[2.0 / w as f32, 0.0, 0.0, 0.0, 0.0, -2.0 / h as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 1.0, 0.0, 1.0]));
        let pass = |after: u32, wide: u64| {
            let mut r = record(&p, w, h, after.to_le_bytes().repeat((w * h) as usize));
            r.textures.insert(4, texture(55, w, h));
            r.colors = [(0, 1, 1, 1), (1, 2, 0, 0), (2, 4, 0, 0)].map(|(index, texture, load, store)| RecAttachment { index, texture, load, store, clear: [0; 4] }).to_vec();
            r.before = Some(late(vec![0x11; (4 * w * h) as usize], 4 * w as usize));
            let bytes = bytes.clone();
            r.buffers.insert(20, RecBuffer::new(bytes.len() as u64, move || Some(bytes.clone())));
            r.cmds = vec![RecCmd::Pipeline(Some(9)), RecCmd::Viewport([0.0, 0.0, w as f64, h as f64, 0.0, 1.0].map(f64::to_bits)),
                RecCmd::VertexBuffer { buffer: 20, offset: 0, index: 1 }, RecCmd::VertexBuffer { buffer: 20, offset: 0x100, index: 2 }, RecCmd::Scissor([0, 0, wide, h]),
                RecCmd::DrawIndexed { primitive: 3, count: 6, index_type: 0, buffer: 21, offset: 0 }];
            r
        };
        let mut seq = 0;
        let counts = |ui: &Ui| { let s = ui.state(); (s.counts.submitted, s.counts.equal, s.counts.different, s.over.clone()) };
        assert_eq!(offer(&mut exec, &mut seq, &pass(crate::uiown::MARK, w)), Ok(None));
        assert_eq!(counts(&ui), (1, 1, 0, None), "the target held the mark: {:?}", ui.state().counts);
        assert_eq!(offer(&mut exec, &mut seq, &pass(0x1111_1111, w)), Ok(None));
        assert_eq!(counts(&ui), (2, 1, 1, None), "and not the earlier picture");
        // A draw that leaves some of the pass alone: the earlier picture is needed, and is there.
        assert_eq!(offer(&mut exec, &mut seq, &pass(0x1111_1111, w - 1)), Ok(None));
        assert_eq!(counts(&ui), (3, 2, 1, None));
        // A pass without a program of ours gets no turn: ours would wait behind the display's own, which never end.
        let foreign = pass(0, w);
        ui.state().ours = Some(Default::default());
        let enough = ui.state().counts.enough;
        assert!(!exec.0.after(1000, &foreign));
        assert!(ui.state().turn == Turn::Idle && ui.state().counts.enough == enough + 1 && counts(&ui).0 == 3);
        // But the clearing pass that loads wait for does.
        ui.state().equal_clears = [0; 2];
        assert!(exec.0.after(1001, &foreign));
    }

    /// A pass into RGBA16F: only with its switch, compared bit for bit, and one that loads waits for an equal one that clears, then for its copy.
    #[test]
    fn a_pass_into_halves() {
        let (Some((dir, base)), Some((p, mut found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let q = Arc::new({ let mut x = (*p).clone(); x.colors = vec![(0, 115), (1, 115)]; x });
        found.colour0 = Some(0);
        let wants = |half| Settings { most: 9, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half };
        let of = |w: u64, h: u64, after: Vec<u8>| {
            let mut r = record(&q, w, h, vec![]);
            r.textures.insert(1, texture(115, w, h));
            r.after = Some(late(after, 8 * w as usize));
            r
        };
        // What the test's kernel leaves in the target.
        let drawn = |w: usize, h: usize| vec![0x5a; w * h * 8];
        let good = plan(&of(64, 48, vec![]), sampled).unwrap();
        assert_eq!((good.format, good.shape.ends_with(" clear atts=2 half"), good.undefined), (115, true, false));
        assert!(plan(&of(832, 1792, vec![]), sampled).unwrap().shape.ends_with(" half wide"));
        let class = |change: &dyn Fn(&mut PassRecord)| { let mut r = of(64, 48, vec![]); change(&mut r); plan(&r, sampled).map_err(|n| n.0).err().unwrap_or_default() };
        assert_eq!(class(&|r| r.colors[0].load = 0), "");
        assert_eq!(class(&|r| r.textures.get_mut(&2).unwrap().pixel_format = 55), "ui-target-format:115");
        assert_eq!(class(&|r| r.colors[0].clear[3] = 1f64.to_bits()), "");
        assert_eq!(class(&|r| r.colors[0].clear[3] = 0.1f64.to_bits()), "ui-clear-colour");
        assert_eq!(class(&|r| r.textures.get_mut(&1).unwrap().width = 833), "ui-size");

        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let (_, ui) = start(kicker, base.clone(), found.clone(), wants(false));
        assert!(!ui.after(1, &of(64, 48, vec![])));
        assert!(ui.state().counts.refused.contains_key("ui-target-format:115"));

        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let (mut exec, ui) = start(kicker, base, found, wants(true));
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &of(64, 48, drawn(64, 48))), Ok(None));
        assert_eq!(offer(&mut exec, &mut seq, &of(832, 1792, drawn(832, 1792))), Ok(None));
        let mut other = drawn(64, 48);
        other[(64 * 2 + 5) * 8 + 2] = 0x5c;
        assert_eq!(offer(&mut exec, &mut seq, &of(64, 48, other)), Ok(None));
        {
            let mut s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.equal, s.counts.different, s.counts.worst), (3, 2, 1, (1, 2)), "{:?}", s.counts);
            s.equal_clears = [0, 1];
        }
        // Only such passes from now on; and a loaded one is passed over once, then copied before.
        assert!(!ui.after(900, &record(&p, 64, 48, vec![])));
        assert_eq!(ui.state().counts.enough, 1);
        let mut r = of(64, 48, vec![]);
        r.colors[0].load = 1;
        assert!(!ui.before(64, 48, 115) && !ui.after(901, &r));
        assert!(ui.before(64, 48, 115));
        r.before = Some(late(drawn(64, 48), 512));
        assert!(ui.after(902, &r));
    }

    #[test]
    fn halves_are_compared_by_steps() {
        let of = |h: [u16; 4]| h.iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<u8>>();
        let one = |a: [u16; 4], b: [u16; 4]| { let d = difference_half(&of(a), &of(b), 1); (d.pixels, d.most, d.by_one, d.nans, d.zeros) };
        assert_eq!(one([0x3c00, 0, 0x7e00, 0x8000], [0x3c00, 0, 0x7e00, 0x8000]), (0, 0, 0, 0, 0));
        assert_eq!(one([0x3c00, 0, 0, 0], [0x3bff, 0, 0, 0]), (1, 1, 1, 0, 0));
        // From the smallest above zero to the smallest below it there are two steps, and none between the zeros.
        assert_eq!(one([1, 0, 0, 0], [0x8001, 0, 0, 0]), (1, 2, 0, 0, 0));
        assert_eq!(one([0, 0, 0, 0], [0x8000, 0, 0, 0]), (1, 0, 0, 0, 1));
        assert_eq!(one([0x7e00, 0, 0, 0], [0x7e01, 0, 0, 0]), (1, 0, 0, 1, 0));
        assert_eq!(one([0x7e00, 0x3c00, 0, 0], [0x3c00, 0x3c03, 0, 0]), (1, 3, 0, 1, 0));
        assert_eq!([0x3c00, 0xc000, 0x2e66, 1, 0x7c00].map(number), [1.0, -2.0, 0.099975586, 5.9604645e-8, f32::INFINITY]);
        assert!(number(0x7e00).is_nan());
    }

    #[test]
    fn a_pictures_content_is_counted() {
        assert_eq!(content(&[[0; 4]; 6].concat(), 4), (1, 0));
        assert_eq!(content(&[[0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0], [0, 0, 0, 9]].concat(), 4), (3, 3));
        assert_eq!(content(&[[0; 8], [0, 0, 0, 0, 0, 0, 0, 1]].concat(), 8), (2, 1));
        assert_eq!((changed(&[1, 2, 3, 4, 5, 6, 7, 8], &[1, 2, 3, 4, 5, 6, 7, 9], 4), changed(&[1; 16], &[1; 16], 8)), (1, 0));
        assert!(grey(&[[7, 7, 7, 1], [0; 4]].concat()) && !grey(&[[7, 7, 7, 1], [7, 7, 8, 1]].concat()));
    }

    #[test]
    fn the_triangle_switch_is_read_strictly() {
        let usual = (0, 4000);
        for (v, want) in [(None, usual), (Some("1000"), (0, 1000)), (Some("2000"), (0, 2000)), (Some("1500-2000"), (1500, 2000)), (Some(" 1500 - 2000 "), (1500, 2000)), (Some("4000"), (0, 4000)),
            (Some("4001"), usual), (Some("2000-1500"), usual), (Some("many"), usual), (Some(""), usual), (Some("-5"), usual)] {
            assert_eq!(triangle_range(v), want, "{v:?}");
        }
    }

    /// A pipeline whose snapshots never held its draw rests, is asked for again, and is refused for good only after its last round.
    #[test]
    fn a_grab_lost_to_a_busy_gpu_is_tried_again_later() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        for e in ["vendor: 0 streams name the kick's state block 0x8028734170", "1 words at 0x80032de400 not mapped", "128 words at 0xda00020000 not mapped",
            "reach: state block not mapped (stb=0x8002e54160)"] {
            assert!(crate::vendorgrab::may_pass(e), "{e}");
        }
        assert!(!crate::vendorgrab::may_pass("push-other-program: Fragment program loads Some((38, d))"));
        let (to, from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false }, sampled, to);
        let mut s = ui.state();
        let plan = plan(&record(&p, 64, 48, vec![]), sampled).unwrap();
        let busy = No(BUSY.into(), "lost".into());
        s.counts.seen = 1000;
        s.compiles.push((Arc::clone(&p), Compile::Later(busy.clone(), 2, 1000 - GRAB_AGAIN + 1)));
        assert!(!ui.turn(&mut s, 1, &plan, false) && s.counts.refused.contains_key(BUSY) && from.try_recv().is_err());
        s.compiles[0].1 = Compile::Later(busy, 2, 1000 - GRAB_AGAIN);
        assert!(!ui.turn(&mut s, 2, &plan, false));
        assert!(matches!(from.try_recv(), Ok(Message::Compile(_))) && s.compiles[0].1 == Compile::Asked(2));
    }

    /// After three pipelines lost in a row the others wait together for one try in 300 passes; the first that works ends that. No pipeline is asked for
    /// more than four rounds.
    #[test]
    fn lost_grabs_do_not_end_them_for_good() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let (calls, good) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (c, g) = (Arc::clone(&calls), Arc::clone(&good));
        let grab: Grab = Box::new(move |_| { c.fetch_add(1, SeqCst); if g.load(SeqCst) { Ok(found.clone()) } else { Err("1 words at 0x8000123000 not mapped".into()) } });
        let settings = Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
        let (_exec, ui) = start_grabbing(kicker, base, settings, Pipes::default(), None, grab);
        // Pipelines apart by a write mask alone.
        let recs: Vec<PassRecord> = (0..5).map(|k| record(&Arc::new(RecPipeline { write_masks: vec![(0, k)], ..(*p).clone() }), 64, 48, vec![])).collect();
        let state = |k: usize| ui.state().compiles.iter().find(|(x, _)| x.write_masks == [(0, k as u64)]).map(|x| x.1.clone());
        let mut seq = 0;
        let mut ask = |k: usize| {
            seq += 1;
            ui.after(seq, &recs[k]);
            let until = Instant::now() + Duration::from_secs(60);
            while matches!(state(k), Some(Compile::Asked(_))) { assert!(Instant::now() < until); std::thread::sleep(Duration::from_millis(2)); }
            state(k).unwrap()
        };
        let tries = crate::vendorgrab::MAX_RETRIES;
        for k in 0..3 { assert!(matches!(ask(k), Compile::Later(No(c, _), 1, _) if c == BUSY), "{k}"); }
        assert_eq!(calls.load(SeqCst), 3 * tries);
        // The next has no grab, and that is no round of its own.
        assert!(matches!(ask(3), Compile::Later(No(_, w), 0, _) if w.contains("the last 3 grabs were lost, one more at pass")));
        ui.state().counts.seen += GRAB_AGAIN;
        // One try, lost; the one after it waits again, though its own time has come.
        assert!(matches!(ask(3), Compile::Later(_, 1, _)));
        assert!(matches!(ask(0), Compile::Later(_, 1, _)));
        assert_eq!(calls.load(SeqCst), 3 * tries + 1);
        // Never more than four rounds for one.
        for round in 2..=GRAB_ROUNDS {
            ui.state().counts.seen += GRAB_AGAIN;
            let got = ask(0);
            assert!(if round < GRAB_ROUNDS { matches!(got, Compile::Later(_, r, _) if r == round) } else { matches!(got, Compile::Refused(_)) }, "{round}: {got:?}");
        }
        assert_eq!(calls.load(SeqCst), 3 * tries + GRAB_ROUNDS);
        // One that works, and the rest need not wait for each other any more.
        good.store(true, SeqCst);
        ui.state().counts.seen += GRAB_AGAIN;
        assert!([3, 1, 2, 4].into_iter().all(|k| matches!(ask(k), Compile::Done(_))));
        assert_eq!(calls.load(SeqCst), 3 * tries + GRAB_ROUNDS + 4);
    }

    /// Passes over the limit are refused before they cost a turn, and a run for large passes draws only those once a clear came out equal.
    #[test]
    fn a_run_can_be_for_large_passes() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 9, each: 9, load: false, dump: None, triangles: (100, 200), from: 0, mips: false, turn: None, dry: false, into: 9, half: false }, sampled, to);
        let mut s = ui.state();
        s.compiles.push((Arc::clone(&p), Compile::Done(0)));
        let small = plan(&record(&p, 64, 48, vec![]), sampled).unwrap();
        let of = |n: u32| { let mut x = small.clone(); x.draws[0].instances = n; x };
        assert_eq!(uipass::triangles(&small.draws), 4);
        assert!(!ui.turn(&mut s, 1, &of(200), false) && s.counts.refused.contains_key("ui-limit"));
        assert!(ui.turn(&mut s, 2, &small, false), "the first clear is any");
        (s.turn, s.equal_clears) = (Turn::Idle, [1, 0]);
        assert!(!ui.turn(&mut s, 3, &small, false) && s.counts.enough == 1);
        assert!(ui.turn(&mut s, 4, &of(60), false));
        drop(s);
        // Nor any before as many passes as asked for were seen.
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { from: 50, ..ui.settings.clone() }, sampled, to);
        let mut s = ui.state();
        s.compiles.push((Arc::clone(&p), Compile::Done(0)));
        s.counts.seen = 49;
        assert!(!ui.turn(&mut s, 5, &small, false));
        s.counts.seen = 50;
        assert!(ui.turn(&mut s, 6, &small, false));
    }

    /// A shape gets a turn once it came out equal by copies: first compared from iOS's own memory after Vulkan's pass, and only once that was
    /// equal drawn into iOS's own image, if asked for, in Vulkan's stead where that may be. Its buffers are read in the turn.
    #[cfg(feature = "turn")]
    #[test]
    fn an_equal_shape_gets_a_turn_and_an_equal_turn_the_guests_image() {
        use crate::uishared::tests::{case, kicker};
        use offload::TurnKind::{After, Instead};
        use std::sync::atomic::{AtomicBool, Ordering};
        #[derive(Default)]
        struct Events(AtomicBool, AtomicBool);
        impl offload::TurnEvents for Events {
            fn wait_done(&self, _: Duration) -> Result<bool, String> { self.1.store(true, Ordering::SeqCst); Ok(true) }
            fn leave_out(&self) { assert!(!self.0.load(Ordering::SeqCst)) }
            fn go_on(&self) { self.0.store(true, Ordering::SeqCst) }
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        for (writes, aside, most) in [(false, true, 9), (true, false, 9), (true, true, 9), (true, true, 0)] {
            let (Some(c), Some((_, found))) = (case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            let settings = Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(writes), dry: false, into: most, half: false };
            let (mut exec, ui) = start(k, base().unwrap().1, found, settings);
            let mut seq = 0;
            assert_eq!(ui.turned(9000, &c.rec, aside), None, "no equal picture yet");
            assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
            assert_eq!(ui.state().counts.equal, 1, "{:?}", ui.state().counts);
            assert_eq!(ui.turned(9000, &c.rec, aside), None, "a picture of one colour");
            let shape = plan(&c.rec, sampled).unwrap().shape;
            ui.state().equal(&shape, &[], &[]);
            assert_eq!(ui.turned(9000, &c.rec, aside), None, "an equal sibling, not this pipeline");
            let print = {
                let mut s = ui.state();
                assert!(s.prints.len() == 1 && !s.counts.refused.contains_key("turn-unproved"));
                // Where Vulkan's pass cannot be left out, it did not wait for the proof.
                assert_eq!(s.turns.unproved.get("by copies").copied(), (writes && aside).then_some(1));
                // As an equal picture of more colours would.
                s.equal(&shape, &[0], &[SHOWN]);
                s.prints[0].unwrap()
            };
            let (submitted, enough) = { let s = ui.state(); (s.counts.submitted, s.counts.enough) };
            assert!(!ui.after(9000, &c.rec), "no more copies of it");
            assert_eq!({ let s = ui.state(); (s.counts.submitted, s.counts.enough) }, (submitted, enough + 1));
            let kind = if writes && aside { Instead } else { After };
            let (beside, into, dry) = ("import 40 kick", "import 30 import 40 kick", "import 40 kick import 30 import 40 kick");
            // In Vulkan's stead the first goes dry: into our memory, then into iOS's.
            let jobs = match (writes, aside) {
                (false, _) => vec![beside, beside],
                // Not set aside: no turn into iOS's image at all.
                (true, false) => vec![beside],
                // No more than the most: then they go dry again.
                (true, true) => vec![beside, dry, if most > 0 { into } else { dry }],
            };
            let last = jobs.len() as u32 + 2;
            let mut brought = 0;
            for (n, job) in (2..).zip(jobs.into_iter().chain([""])) {
                if writes && !aside && n > 2 {
                    assert_eq!(ui.turned(9000, &c.rec, aside), None, "proved in place, and Vulkan's picture is there");
                    break;
                }
                let want = if n == 2 { After } else { kind };
                seen.lock().unwrap().order.clear();
                // A minute: on a busy Mac one second was over before the job was laid out. What happens then has tests of its own (`turn`, `uishared`).
                let (turns, events) = (offload::Turns::new(Duration::from_secs(60), true), Arc::new(Events::default()));
                let mut rec = c.rec.clone();
                (rec.after, rec.before) = (None, None);
                rec.textures.values_mut().for_each(|t| t.late = None);
                // As the runtime has them: none before the commit.
                let (e, old) = (events.clone(), rec.buffers[&20].clone());
                rec.buffers.insert(20, RecBuffer::new(old.len, move || { assert!(e.1.load(Ordering::SeqCst), "read before Vulkan came"); old.bytes().filter(|_| n < last) }));
                let id: offload::TurnBufferId = Arc::new(0u8);
                seq += 1;
                let turn = turns.give(seq, &rec, (true, aside), &id, &|| Ok(events.clone() as _), &|n, r, a| ui.turned(n, r, a)).unwrap();
                assert_eq!((turn.kind(), ui.state().vulkan_waits), (want, true));
                turn.cell().encoded();
                rec.turn = Some(turn);
                exec.try_pass(&PassView { record: Some(Arc::new(rec)), seq, width: 100, height: 36, format: 80, bytes_per_pixel: 4 }).unwrap();
                let until = Instant::now() + Duration::from_secs(60);
                while ui.state().turn != Turn::Idle { assert!(Instant::now() < until); std::thread::sleep(Duration::from_millis(5)); }
                assert!(events.0.load(Ordering::SeqCst), "Vulkan goes on");
                // The last cannot be read: no submit, but the shape used one of its `each`.
                let did = seen.lock().unwrap().order.join(" ");
                if uisession::on() {
                    // A slot keeps the source it was brought: once for ours, once for iOS's image. All else is the same.
                    brought += did.matches("import 40").count();
                    assert_eq!(did.replace("import 40 ", ""), job.replace("import 40 ", ""), "submit {n}, {:?}", ui.state().counts);
                    assert!(brought <= 2, "submit {n}: {did}");
                } else {
                    assert_eq!(did, job, "submit {n}, {:?}", ui.state().counts);
                }
                let s = ui.state();
                assert_eq!((s.counts.submitted, s.counts.different, s.over.is_none()), (n.min(last - 1), if writes { 1 } else { n.min(last - 1) - 1 }, true), "{:?}", s.counts);
                assert_eq!(s.shapes.values().sum::<u32>(), n);
                drop(s);
                // A pixel off opens nothing; an equal one its own size alone.
                assert_eq!(ui.state().equal_in_place.len(), (writes && n >= 3) as usize);
                if n == 2 {
                    let mut p = plan(&c.rec, sampled).unwrap();
                    // The picture that was off barred the shape.
                    {
                        let mut s = ui.state();
                        // And its pipeline, in every shape.
                        assert!(s.equal_shapes.is_empty() && s.barred_prints == [print].into());
                        s.equal(&p.shape, &[0], &[SHOWN]);
                        s.barred.clear();
                    }
                    assert_eq!(ui.turned(9000, &c.rec, aside), None, "a barred pipeline is not proved by another equal picture");
                    {
                        let mut s = ui.state();
                        s.barred_prints.clear();
                        s.barred.insert(p.shape.clone());
                    }
                    p.width = 780;
                    ui.state().equal_in_place.insert(in_place(&p, &c.rec, &[print]));
                    assert_eq!(ui.turned(9000, &c.rec, aside), Some(After), "another size");
                    ui.state().turn = Turn::Idle;
                    p.width = 100;
                    let mut s = ui.state();
                    s.equal_in_place = [in_place(&p, &c.rec, &[[0; 32]])].into();
                    s.barred.clear();
                    drop(s);
                    assert_eq!(ui.turned(9000, &c.rec, aside), Some(After), "the same names and size, other programs");
                    let mut s = ui.state();
                    (s.turn, s.vulkan_waits) = (Turn::Idle, false);
                    s.barred.insert(p.shape.clone());
                    s.equal_in_place = [in_place(&p, &c.rec, &[print])].into();
                    drop(s);
                    assert_eq!(ui.turned(9000, &c.rec, aside), Some(After), "barred");
                    let mut s = ui.state();
                    (s.turn, s.barred) = (Turn::Idle, Default::default());
                }
                if !writes {
                    let mut s = ui.state();
                    s.equal(&shape, &[0], &[SHOWN]);
                    (s.barred, s.barred_prints) = Default::default();
                }
            }
        }
    }

    /// A pass whose target is Vulkan's alone, with a landing buffer, as the hook offers it: no turn before copies proved it, then one at a time and not too often. Our job has the buffer as its
    /// target, Vulkan goes on before anything is compared, and its copy after the pass is what ours is compared with. Nobody holds the buffer afterwards. A buffer left as it was proves
    /// nothing; a pixel off ends the landings.
    #[cfg(feature = "landing")]
    #[test]
    fn a_landing_goes_the_whole_way() {
        use crate::uishared::tests::{case, kicker};
        use std::sync::atomic::{AtomicBool, Ordering};
        if !uisession::tests::as_on_the_phone("uilive::tests::a_landing_goes_the_whole_way") { return }
        /// Vulkan draws once it may go on, and its copy is ready then.
        /// `source`: the copy made ahead of the turn, which is ready once it has come, not before. And it comes after the `filled`th fill: else the turn's own thread, which asks all the
        /// time, would have it ready before the landing has looked at anything, and land68's fault would not show.
        struct Events { on: AtomicBool, after: Late, theirs: Vec<u8>, row: usize, source: Late, filled: usize }
        impl offload::TurnEvents for Events {
            fn wait_done(&self, most: Duration) -> Result<bool, String> {
                if FILLED.load(Ordering::SeqCst) <= self.filled { std::thread::sleep(most.min(Duration::from_millis(1))); return Ok(false) }
                self.source.ready();
                Ok(true)
            }
            fn leave_out(&self) { panic!("dry: Vulkan's pass is never left out") }
            fn go_on(&self) {
                self.on.store(true, Ordering::SeqCst);
                let b = Arc::new(self.theirs.clone());
                self.after.recorded(LateBytes::new(b.as_ptr() as usize, b.len(), self.row, b.clone()));
                self.after.ready();
            }
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        const COPY_FD: i32 = 50;
        HALF_ALONE.store(false, Ordering::Relaxed);
        // iOS's 126x126 neither loads nor clears: so in every run, and land3 gave it no landing.
        // The last two take a source iDroid copies ahead in the turn, as 68x72 does: land68 gave them no landing.
        for (format, bpp, w, h, load, own, ahead) in [(BGRA8, 4usize, 100usize, 36usize, CLEAR, false, false), (RGBA16F, 8, 100, 36, CLEAR, false, false), (BGRA8, 4, 126, 126, DONTCARE, false, false),
            (RGBA16F, 8, 98, 98, DONTCARE, false, false), (BGRA8, 4, 126, 126, DONTCARE, true, false), (RGBA16F, 8, 98, 98, CLEAR, true, false), (BGRA8, 4, 68, 72, CLEAR, false, true), (BGRA8, 4, 68, 72, CLEAR, true, true)] {
        let (row, rows) = if own { ((w * bpp).next_multiple_of(128), h) } else { (780 * bpp, 1740) };
        let (Some(mut c), Some((_, mut found))) = (case(w as u32, h as u32, w.next_multiple_of(32) as u32), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        if format == RGBA16F {
            // Its own pipeline, whose programs write the tile's first word, and its own copies.
            let mut p = (*c.rec.pipelines[&9]).clone();
            p.colors[0].1 = format;
            c.rec.pipelines.insert(9, Arc::new(p));
            c.rec.textures.insert(1, texture(format, w as u64, h as u64));
            c.rec.after = Some(late(vec![0x5a; w * h * bpp], w * bpp));
            found.colour0 = Some(0);
        }
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        c.rec.colors[0].load = load;
        // As the phone's Vulkan makes it.
        let size = ((row * rows) as u64).next_multiple_of(0x10000);
        let source = c.rec.textures[&3].shared.unwrap();
        let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (LANDING_FD, size), (COPY_FD, 0x40_0000)], false);
        let settings = Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: true };
        let (mut exec, ui) = start(k, base().unwrap().1, found, settings);
        let mut seq = 0;
        let keep: Arc<dyn std::any::Any + Send + Sync> = Arc::new(0u8);
        let with = |rec: &PassRecord| {
            let mut rec = rec.clone();
            (rec.after, rec.before) = (None, None);
            rec.textures.values_mut().for_each(|t| t.late = None);
            if ahead { rec.textures.get_mut(&3).unwrap().shared = None }
            rec.landing = Some(Arc::new(offload::RecLanding { memory: offload::LateDmaBuf { id: 1, fd: LANDING_FD, offset: 0, size }, bytes_per_row: row as u64, rows: rows as u32, loaded: false, keep: keep.clone() }));
            rec
        };
        assert_eq!(ui.turned(9000, &with(&c.rec), true), None, "no equal picture by copies yet");
        assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
        let shape = plan(&c.rec, sampled).unwrap().shape;
        ui.state().equal(&shape, &[0], &[SHOWN]);
        assert_eq!(ui.turned(9000, &with(&c.rec), false), None, "Vulkan's pass comes first: too late to land");

        // One pixel of another colour, in the second row: it lies a row of the buffer further on, not one of the picture.
        let drawn = |v: u8| { let mut b = vec![crate::iosgpu::UNWRITTEN; w * bpp * h]; b[w * bpp + 2 * bpp + 1] = v; b };
        for (n, ours, theirs, want) in [(1u32, vec![], drawn(9), [0, 1, 0]), (2, vec![(row + 2 * bpp + 1, 9)], drawn(9), [1, 1, 0]), (3, vec![(row + 2 * bpp + 1, 1)], drawn(9), [1, 1, 1])] {
            std::thread::sleep(LANDINGS.1);
            *LANDED.lock().unwrap() = ours;
            seen.lock().unwrap().order.clear();
            let mut rec = with(&c.rec);
            let after = Late::default();
            let copy = Late::default();
            if ahead {
                let t = rec.textures.get_mut(&3).unwrap();
                let row = t.width as usize * crate::uipass::texel_bytes(t.pixel_format as u32).unwrap() as usize;
                let b = Arc::new(vec![7u8; row * t.height as usize]);
                copy.recorded(LateBytes::new(b.as_ptr() as usize, b.len(), row, b.clone()).with_dmabuf(Some(offload::LateDmaBuf { id: 101, fd: COPY_FD, offset: 0x1000 * n as u64, size: 0x40_0000 })));
                t.late = Some(copy.clone());
            }
            let events = Arc::new(Events { on: Default::default(), after: after.clone(), theirs, row: w * bpp, source: copy, filled: FILLED.load(Ordering::SeqCst) });
            let (turns, id) = (offload::Turns::new(Duration::from_secs(60), true), Arc::new(0u8) as offload::TurnBufferId);
            seq += 1;
            let turn = turns.give(seq, &rec, (false, true), &id, &|| Ok(events.clone() as _), &|n, r, a| ui.turned(n, r, a)).expect("a turn");
            assert_eq!(turn.kind(), offload::TurnKind::Instead);
            assert_eq!(ui.turned(9000, &rec, true), None, "the next one so soon");
            turn.cell().encoded();
            (rec.turn, rec.after) = (Some(turn), Some(after));
            exec.try_pass(&PassView { record: Some(Arc::new(rec)), seq, width: w as u32, height: h as u32, format, bytes_per_pixel: bpp as u32 }).unwrap();
            let until = Instant::now() + Duration::from_secs(60);
            // One lock at a time: the message of an assertion reads the state only after the guards of its condition are gone.
            loop {
                let (l, idle, c) = { let s = ui.state(); (format!("{:?}", s.landings), s.turn == Turn::Idle && s.landings.compared >= n, format!("{:?}", s.counts)) };
                if idle && Arc::strong_count(&keep) == 1 { break }
                assert!(Instant::now() < until, "{n}: {l}, {} hold the buffer, {c}", Arc::strong_count(&keep));
                std::thread::sleep(Duration::from_millis(5));
            }
            let did = seen.lock().unwrap().order.join(" ");
            assert!(did.ends_with("kick") && did.matches("kick").count() == 1 && !did.contains("import 30"), "{n}: {did}");
            assert!(events.on.load(Ordering::SeqCst), "{n}: Vulkan goes on");
            let s = ui.state();
            assert_eq!(([s.landings.good, s.landings.nothing, s.landings.different], s.landings.sent, s.over.is_none()), (want, n, true), "{n}");
            assert_eq!(s.barred.contains(&shape), n == 3);
            println!("KIND a landing the whole way, format {format} {w}x{h} load {load}{}, {n}: {did}", match (own, ahead) { (true, true) => ", own rows, a source copied ahead", (true, _) => ", own rows", (_, true) => ", a source copied ahead", _ => "" });
        }
        // Of undefined contents a landing needs an equal copy of just these draws that left no pixel out. The one above did not.
        if load == DONTCARE {
            let idle = |ui: &Ui| { let mut s = ui.state(); (s.turn, s.vulkan_waits, s.landings, s.barred, s.barred_prints) = (Turn::Idle, false, Landings::default(), Default::default(), Default::default()); s.equal(&shape, &[0], &[SHOWN]); };
            let just = outline(&plan(&c.rec, sampled).unwrap());
            assert_eq!(ui.state().whole.get(&just).map(|x| x.0), Some(true));
            for (known, lands, copied) in [(None, false, true), (Some((false, 1)), false, true), (Some((false, WHOLE_TRIES)), false, false), (Some((true, 1)), true, false)] {
                idle(&ui);
                { let mut s = ui.state(); s.whole.clear(); if let Some(k) = known { s.whole.insert(just.clone(), k); } }
                let got = ui.turned(9001, &with(&c.rec), true);
                assert_eq!(got.is_some(), lands, "{known:?}");
                if !lands { assert_eq!(ui.after(9001, &c.rec), copied, "{known:?}: whether it is copied though its shape is proved") }
            }
            idle(&ui);
            let mut other = c.rec.clone();
            let Some(RecCmd::DrawIndexed { count, .. }) = other.cmds.last_mut() else { panic!() };
            *count = 3;
            assert!(plan(&other, sampled).unwrap().shape == shape && ui.turned(9002, &with(&other), true).is_none(), "fewer corners: another pass");
            idle(&ui);
            ui.state().landings.different = 1;
        }
        std::thread::sleep(LANDINGS.1);
        ui.state().barred.clear();
        ui.state().barred_prints.clear();
        ui.state().equal(&shape, &[0], &[SHOWN]);
        assert_eq!(ui.turned(9000, &with(&c.rec), true), None, "none after one that differed");
        }
    }

    /// How often the data of [`level_pass`]'s passes are read before they change.
    #[cfg(feature = "rows")]
    static READS_LEFT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

    /// A recorded pass as a blur's step into level `n` of a texture of `(w, h, levels)`: the first reads a texture of its own, each other one the level before, which its data name as `asked`.
    /// `all`: what every level holds afterwards.
    #[cfg(feature = "rows")]
    fn level_pass(blur: &Arc<RecPipeline>, (w, h, levels): (u64, u64, u32), n: u32, asked: f32, all: Vec<u8>) -> PassRecord {
        let mut r = record(blur, w >> n, h >> n, vec![]);
        let t = r.textures.get_mut(&1).unwrap();
        (*t, t.mipmap_level_count) = (texture(80, w, h), levels as u64);
        t.late = Some(late(all, 4 * w as usize));
        (r.after, r.level) = (t.late.clone(), n);
        let mut outside = texture(80, 16, 16);
        outside.late = Some(late((0..16 * 16 * 4).map(|i| i as u8).collect(), 64));
        r.textures.insert(4, outside);
        let mut data = vec![1u8; 0x3000];
        data[0x800..0x804].copy_from_slice(&asked.to_le_bytes());
        r.buffers.insert(20, RecBuffer::new(0x3000, move || {
            let mut data = data.clone();
            // Where a test says so, iOS writes the last byte behind so many reads.
            if READS_LEFT.fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| n.checked_sub(1)).is_err() { data[0x2fff] ^= 1 }
            Some(data)
        }));
        for c in &mut r.cmds {
            match c {
                RecCmd::FragmentTexture { texture, .. } => *texture = Some(if n > 0 { 1 } else { 4 }),
                RecCmd::FragmentSampler { filters, .. } => *filters = Some([1, 1, 2]),
                RecCmd::Scissor(s) => *s = [0, 0, w >> n, h >> n],
                _ => {}
            }
        }
        r
    }

    /// Both real halves of a row: iDroid's hook over real command buffers on this Mac's GPU, which draws the levels, and our session with its jobs, which goes to a kernel that is fake and a GPU that
    /// draws nothing. Made up is only what the passes draw (iDroid's kit has none, so a recorded pass's draws are put into its records) and what the CPU finds in our buffers.
    #[cfg(feature = "rows")]
    #[test]
    fn both_halves_of_a_row() {
        use crate::uishared::tests::kicker;
        use reims_vgpu_vulkan::rt_platform::rowkit;
        use std::sync::atomic::{AtomicU8, Ordering};
        let vulkan = format!("{}/Android/sdk/emulator/lib64/vulkan", std::env::var("HOME").unwrap_or_default());
        let icd = format!("{vulkan}/MoltenVK_icd.json");
        if !Path::new(&icd).exists() { return println!("SKIP: no MoltenVK") }
        if !uisession::tests::as_on_the_phone_with("uilive::tests::both_halves_of_a_row", &[("SMELT_UI_SLOTS", "6"), ("SMELT_HYBRID", "shadow"), ("VK_DRIVER_FILES", &icd), ("DYLD_LIBRARY_PATH", &vulkan)]) { return }
        let (Some((dir, base)), Some((p, found))) = (base(), fixed_which(true, |p| p.fields.iter().any(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: 1, .. })))) else { return println!("SKIP: no pm4 or grabs") };
        let blur = Arc::new(RecPipeline { fragment: Some(Arc::new(RecFn { name: "variable_blur_downsample_frag_lph".into(), ..Default::default() })), ..(*p).clone() });
        let ([w, h], levels) = (rowkit::SIZE.map(u64::from), rowkit::LEVELS as u32);
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        let (k, seen) = kicker(&dir, &base, &[0, 1, 2, 3, 4, 5, 6, 7].map(|i| (LANDING_FD + i, size)), false);
        seen.lock().unwrap().open = Some(Default::default());
        uichain::ON.set(true);
        let settings = Settings { most: 60, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
        let (mut exec, ui) = start(k, base, found, settings);
        // The first asks for no level of its own; the others for the one before.
        let asked = |n: u32| if n == 0 { 9.0 } else { (n - 1) as f32 };
        let whole = vec![crate::iosgpu::UNWRITTEN; (0..levels).map(|n| ((w >> n) * (h >> n) * 4) as usize).sum()];
        let mut seq = 0;
        for n in 0..levels {
            let r = level_pass(&blur, (w, h, levels), n, asked(n), whole.clone());
            let p = plan(&r, sampled).unwrap();
            if ui.state().proved_by_copies(&p) { continue }
            assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
            ui.state().equal(&p.shape, &[0], &[SHOWN]);
        }
        // The hook's row with the draws of a recorded pass: its pictures, buffers, levels, numbers and what it says of who drew what stay.
        let graft = { let blur = blur.clone(); move |row: &offload::RowRecord| offload::RowRecord { passes: row.passes.iter().enumerate().map(|(k, p)| {
            let mut r = level_pass(&blur, (w, h, levels), k as u32, asked(k as u32), vec![]);
            let target = p.record.colors.iter().find(|c| c.index == 0).expect("colour 0").texture;
            r.textures.insert(1, p.record.textures[&target].clone());
            let reads = p.record.cmds.iter().find_map(|c| if let RecCmd::FragmentTexture { texture, .. } = c { *texture } else { None }).expect("it samples something");
            if reads != target { r.textures.insert(4, p.record.textures[&reads].clone()); }
            (r.after, r.landing, r.level, r.before) = (p.record.after.clone(), p.record.landing.clone(), p.record.level, None);
            assert!(p.drawn.iter().all(|d| d.texture == target), "pass {k}: {:?}", p.drawn);
            offload::RowPass { seq: p.seq, record: Arc::new(r), #[cfg(feature = "pictures")] before: p.before, drawn: p.drawn.iter().map(|d| offload::RowSource { texture: 1, levels: d.levels.clone() }).collect() }
        }).collect() } };
        // `wrong`: the level our GPU draws in another shade than Vulkan's.
        static SHADE: AtomicU8 = AtomicU8::new(0);
        static WRONG: AtomicU8 = AtomicU8::new(9);
        let ask = { let (ui, graft) = (ui.clone(), graft.clone()); move |row: &offload::RowRecord| ui.row_asked(&graft(row)) };
        let give = { let ui = ui.clone(); move |row: offload::RowRecord, turn: Arc<offload::SharedTurn>| {
            // The hook's own thread.
            uichain::ON.set(true);
            for (k, p) in row.passes.iter().enumerate() {
                let fd = p.record.landing.as_ref().expect("a landing for each").memory.fd;
                SHADES.lock().unwrap().insert(fd, SHADE.load(Ordering::SeqCst) + 1 + k as u8 + (WRONG.load(Ordering::SeqCst) == k as u8) as u8);
            }
            // iDroid's own copies of a dry row count as writes, so its real word would be "not final" (SHARED-TARGETS.md, 20).
            #[cfg(feature = "commit")]
            if crate::turn::all_ahead() && std::env::var("SMELT_TEST_WORD").is_err() { crate::turn::commits::told(&[turn.seq()], true) }
            ui.row_given(graft(&row), turn)
        } };
        // iDroid's own word, and not the test's: as it says it with `SMELT_SHARED_OWN_COPIES=1`, and without.
        let (real, own) = (std::env::var("SMELT_TEST_WORD").is_ok_and(|v| v == "idroid"), std::env::var("SMELT_SHARED_OWN_COPIES").is_ok_and(|v| v == "1"));
        #[cfg(feature = "commit")]
        if real { crate::turn::commits::hear() }
        let Some(kit) = rowkit::Kit::new(true, Box::new(exec), Box::new(ask), Arc::new(give), Some(LANDING_FD)) else { return println!("SKIP: no device") };
        let mut rows = vec![(1u32, 0x20u8, 9u8, [0u32, 1, 0], false), (2, 0x40, 9, [0, 2, 0], false), (3, 0x60, 2, [0, 2, 1], false)];
        // The third has a fill of the app's own in its command buffer.
        if real { rows = vec![(1, 0x20, 9, [0, 1, 0], false), (2, 0x40, 9, [0, 2, 0], false), (3, 0x60, 9, [0, 3, 0], true), (4, 0x80, 9, [0, 4, 0], false)] }
        let given = rows.len() as u64;
        for (n, shade, wrong, want, fills) in rows {
            std::thread::sleep(Duration::from_millis(260));
            { let mut l = seen.lock().unwrap(); l.order.clear(); l.behind.clear(); }
            SHADE.store(shade, Ordering::SeqCst);
            WRONG.store(wrong, Ordering::SeqCst);
            // On a busy Mac the hook drops a pass now and then, and gives no row then: the same again.
            let given = || kit.said().get("row: given").copied().unwrap_or(0);
            let (had, tries) = (given(), Instant::now() + Duration::from_secs(60));
            while given() == had {
                assert!(Instant::now() < tries, "{n}: no row: {:?}", kit.said());
                #[cfg(feature = "own_copies")]
                let made = if fills { kit.draw_and_fill(shade) } else { kit.draw(shade) };
                #[cfg(not(feature = "own_copies"))]
                let made = { assert!(!fills); kit.draw(shade) };
                made.finish();
            }
            let until = Instant::now() + Duration::from_secs(60);
            loop {
                let (idle, sum, said) = { let s = ui.state(); (s.turn == Turn::Idle, s.rows.good + s.rows.nothing + s.rows.different, format!("{:?} {:?}", s.rows, s.counts.refused)) };
                if idle && sum == n { break }
                assert!(Instant::now() < until, "{n}: {said}; the hook: {:?}", kit.said());
                std::thread::sleep(Duration::from_millis(5));
            }
            let l = seen.lock().unwrap();
            let did = l.order.join(" ");
            assert!(did.matches("kick").count() == 4 && l.behind == [false, true, true, true], "{n}: {did}; {:?}", l.behind);
            let s = ui.state();
            assert_eq!(([s.rows.good, s.rows.nothing, s.rows.different], s.over.is_none()), (want, true), "{n}: {:?}", s.counts.refused);
            if real {
                // Before the first row nothing was watched, and then rt says of nothing that it was not written.
                assert!(n == 1 || did.contains("kick kick") == (own && !fills), "row {n}: {did}");
                println!("KIND iDroid's own word{}, row {n}{}: {}", if own { ", its own copies left out" } else { "" }, if fills { ", with a fill of the app's" } else { "" }, if did.contains("kick kick") { "laid ahead" } else { "made in the turn" });
            }
            println!("KIND both halves, row {n}: {did}; the hook: {:?}", kit.said());
        }
        assert_eq!(kit.said().get("row: given"), Some(&given), "{:?}", kit.said());
        kit.over();
        uichain::ON.set(false);
    }

    /// Both real halves of a row of any pictures (`SMELT_SHARED_ROWS_TAKE=pictures,loads`): iDroid's hook over real command buffers makes it out of passes into two pictures and two levels of a third, and of some
    /// that load, in rows of their own; our planner, our session with its jobs, a fake kernel. Made up is what `both_halves_of_a_row` says.
    #[cfg(feature = "pictures")]
    #[test]
    fn both_halves_of_a_row_of_any_pictures() {
        use crate::uishared::tests::kicker;
        use reims_vgpu_vulkan::rt_platform::rowkit::{self, Kit, Pass};
        use std::sync::atomic::{AtomicU8, Ordering};
        let vulkan = format!("{}/Android/sdk/emulator/lib64/vulkan", std::env::var("HOME").unwrap_or_default());
        let icd = format!("{vulkan}/MoltenVK_icd.json");
        if !Path::new(&icd).exists() { return println!("SKIP: no MoltenVK") }
        if !uisession::tests::as_on_the_phone_with("uilive::tests::both_halves_of_a_row_of_any_pictures", &[("SMELT_UI_SLOTS", "6"), ("SMELT_HYBRID", "shadow"), ("VK_DRIVER_FILES", &icd), ("DYLD_LIBRARY_PATH", &vulkan)]) { return }
        let (Some((dir, base)), Some((p, mut found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        found.colour0 = Some(0);
        // Every buffer is of the shortest length.
        let (k, seen) = kicker(&dir, &base, &[0, 1, 2, 3, 4, 5, 6, 7].map(|i| (LANDING_FD + i, 0x1_0000)), false);
        seen.lock().unwrap().open = Some(Default::default());
        let settings = Settings { most: 60, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
        let (mut exec, ui) = start_with(k, base, found, settings, Pipes::default(), Some(Reload([((BGRA8, 0), vec![1; 19])].into())));
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &record(&p, 100, 36, vec![crate::iosgpu::UNWRITTEN; 100 * 36 * 4])), Ok(None));
        // The hook's row with the draws of a recorded pass: its pictures, levels, numbers and what it says of who drew what stay.
        let graft = { let p = p.clone(); move |row: &offload::RowRecord| offload::RowRecord { passes: row.passes.iter().map(|x| {
            let target = x.record.colors.iter().find(|c| c.index == 0).expect("colour 0").texture;
            let t = &x.record.textures[&target];
            let mut r = record(&p, (t.width >> x.record.level).max(1), (t.height >> x.record.level).max(1), vec![]);
            r.colors[0].load = x.record.colors.iter().find(|c| c.index == 0).unwrap().load;
            let reads = x.record.cmds.iter().find_map(|c| if let RecCmd::FragmentTexture { texture, .. } = c { *texture } else { None }).expect("it samples something");
            r.textures.insert(1, t.clone());
            r.textures.insert(3, x.record.textures[&reads].clone());
            (r.after, r.landing, r.level, r.before) = (x.record.after.clone(), x.record.landing.clone(), x.record.level, None);
            offload::RowPass { seq: x.seq, record: Arc::new(r), before: x.before, drawn: x.drawn.iter().map(|d| { assert_eq!(d.texture, reads); offload::RowSource { texture: 3, levels: d.levels.clone() } }).collect() }
        }).collect() } };
        for r in [record(&p, 100, 36, vec![]), { let mut r = record(&p, 34, 36, vec![]); let t = r.textures.get_mut(&1).unwrap(); (t.width, t.height, t.mipmap_level_count) = (68, 72, 4); r.level = 1; r }, { let mut r = record(&p, 100, 36, vec![]); r.colors[0].load = LOAD; r }] {
            let q = plan(&r, sampled).unwrap();
            ui.state().equal(&q.shape, &[0], &[SHOWN]);
            ui.state().rows.times.job(&q.shape, 1000);
        }
        ui.state().rows.any = Some(crate::uirow::Takes { loads: true, screen: false, formats: false, levels: false });
        ui.state().rows.most_us = Some(u64::MAX);
        static SHADE: AtomicU8 = AtomicU8::new(0);
        static WRONG: AtomicU8 = AtomicU8::new(9);
        static PLANNED: Mutex<Vec<(usize, crate::uirow::Begin, Vec<usize>)>> = Mutex::new(Vec::new());
        let ask = { let (ui, graft) = (ui.clone(), graft.clone()); move |row: &offload::RowRecord| {
            let row = graft(row);
            let plans: Vec<_> = row.passes.iter().map(|x| plan(&x.record, sampled).unwrap()).collect();
            if let Ok(d) = row::planned(&row, &row::befores(&row), &plans, crate::uirow::Takes::ALL) { *PLANNED.lock().unwrap() = d.steps.iter().map(|s| (s.buffer, s.begin, s.after.clone())).collect() }
            ui.row_asked(&row)
        } };
        let give = { let ui = ui.clone(); move |row: offload::RowRecord, turn: Arc<offload::SharedTurn>| {
            for (k, x) in row.passes.iter().enumerate() {
                let l = x.record.landing.as_ref().expect("a landing for each");
                // Who loads leaves the picture as it is: what a pass before it drew, or what it was before the row.
                let shade = if l.loaded { 5 } else if x.before.is_some() { continue } else { SHADE.load(Ordering::SeqCst) + k as u8 };
                SHADES.lock().unwrap().insert(l.memory.fd, shade + (WRONG.load(Ordering::SeqCst) == k as u8) as u8);
            }
            // iDroid's own copies of a dry row count as writes, so its real word would be "not final" (SHARED-TARGETS.md, 20).
            #[cfg(feature = "commit")]
            if crate::turn::all_ahead() { crate::turn::commits::told(&[turn.seq()], true) }
            ui.row_given(graft(&row), turn)
        } };
        let Some(mut kit) = Kit::with(Some(offload::Takes { pictures: true, loads: true, ..Default::default() }), Box::new(exec), Box::new(ask), Arc::new(give), Some(LANDING_FD)) else { return println!("SKIP: no device") };
        let (a, b) = (kit.add([100, 36], 1, BGRA8), kit.add([64, 48], 1, BGRA8));
        use crate::uirow::Begin::{Ahead, Clear, On};
        let row = |shade: u8| vec![Pass { into: a, level: 0, shade: Some(shade), reads: vec![b] }, Pass { into: 1, level: 0, shade: Some(shade + 1), reads: vec![a] }, Pass { into: 1, level: 1, shade: Some(shade + 2), reads: vec![a] }];
        // The picture the first reads is drawn in a command buffer before.
        kit.commit(&[Pass { into: b, level: 0, shade: Some(5), reads: vec![0] }]).finish();
        // The first picture drawn, read, and drawn on; then the one from the command buffer before, which is copied ahead.
        let loads = |shade: u8| vec![Pass { into: a, level: 0, shade: Some(shade), reads: vec![0] }, Pass { into: 1, level: 0, shade: Some(shade + 1), reads: vec![a] }, Pass { into: a, level: 0, shade: None, reads: vec![0] },
            Pass { into: b, level: 0, shade: None, reads: vec![1] }];
        let plain = vec![(0, Clear, vec![]), (1, Clear, vec![0]), (2, Clear, vec![0])];
        for (n, passes, planned, wrong, want) in [(1u32, row(0x20), plain.clone(), 9u8, [0u32, 1, 0]), (2, row(0x40), plain.clone(), 9, [0, 2, 0]),
            (3, loads(0x50), vec![(0, Clear, vec![]), (1, Clear, vec![0]), (0, On, vec![0, 1]), (2, Ahead, vec![1])], 9, [0, 3, 0]), (4, row(0x60), plain, 1, [0, 3, 1])] {
            let shade = passes[0].shade.unwrap();
            std::thread::sleep(Duration::from_millis(260));
            SHADE.store(shade, Ordering::SeqCst);
            WRONG.store(wrong, Ordering::SeqCst);
            let until = Instant::now() + Duration::from_secs(60);
            // The first of its kind finds no slots: its turn tells how iDroid's buffers lie, it is Vulkan's, and has the slots made. Its like goes.
            let slots = |ui: &Ui| ui.state().turns.unproved.get("slots for its jobs").copied().unwrap_or(0);
            loop {
                { let mut l = seen.lock().unwrap(); l.order.clear(); l.behind.clear(); }
                let was = slots(&ui);
                kit.commit(&passes).finish();
                if slots(&ui) == was { break }
                assert!(Instant::now() < until, "{n}: {:?}", ui.state().counts.refused);
                while ui.state().turn != Turn::Idle { assert!(Instant::now() < until); std::thread::sleep(Duration::from_millis(5)) }
                assert!(seen.lock().unwrap().order.iter().all(|o| o != "kick"), "{n}: slots are made, and nothing is sent");
                std::thread::sleep(Duration::from_millis(30));
            }
            loop {
                let (idle, sum, said) = { let s = ui.state(); (s.turn == Turn::Idle, s.rows.good + s.rows.nothing + s.rows.different, format!("{:?} {:?} {:?}", s.rows, s.counts.refused, s.turns.unproved)) };
                if idle && sum == n { break }
                assert!(Instant::now() < until, "{n}: {said}; the hook: {:?}", kit.said());
                std::thread::sleep(Duration::from_millis(5));
            }
            // Of three pictures both others read the first, and neither waits for the other.
            assert_eq!(*PLANNED.lock().unwrap(), planned, "{n}");
            let l = seen.lock().unwrap();
            let did = l.order.join(" ");
            assert!(did.matches("kick").count() == planned.len() && l.behind == planned.iter().map(|s| !s.2.is_empty()).collect::<Vec<_>>(), "{n}: {did}; {:?}", l.behind);
            let s = ui.state();
            assert_eq!(([s.rows.good, s.rows.nothing, s.rows.different], s.over.is_none()), (want, true), "{n}: {:?}", s.counts.refused);
            println!("KIND both halves of any pictures, row {n}: {did}; the hook: {:?}", kit.said());
        }
        SHADES.lock().unwrap().clear();
        kit.over();
        let _ = rowkit::LEVELS;
    }

    /// `x` as Vulkan clears an RGBA16F pixel to it in every channel: the nearest half.
    #[cfg(feature = "pictures")]
    fn half_pixel(x: f32) -> [u8; 8] {
        let e = x.log2().floor() as i32;
        let h = if x == 0.0 { 0 } else { (((e + 15) as u16) << 10) + ((x / 2f32.powi(e) - 1.0) * 1024.0).round_ties_even() as u16 };
        [h.to_le_bytes(); 4].concat().try_into().unwrap()
    }

    /// Rows of every kind but one with iDroid's real half (`rowkit`): BGRA8 and RGBA16F in one; a pass that may read all levels of a chain of which the row draws two, the others out of iDroid's real copy; and,
    /// by our rules alone, for no shared picture can be made on a Mac, the screen: read where it lies before the row draws it, and out of our buffer after. With `loads_half` also a row that loads two RGBA16F
    /// pictures, one that it drew and one from before it, in buffers with the full target's rows (SHARED-TARGETS.md, 18, "The two halves held against each other").
    #[cfg(all(feature = "pictures", feature = "half"))]
    #[test]
    fn both_halves_of_a_row_of_every_kind() {
        use crate::uirow::Begin::{Ahead, Clear, On};
        use crate::uishared::tests::{kicker, picture};
        use reims_vgpu_vulkan::rt_platform::rowkit::{Kit, Pass};
        use std::sync::atomic::{AtomicU8, Ordering};
        type Planned = Vec<(usize, crate::uirow::Begin, Vec<usize>, usize)>;
        let vulkan = format!("{}/Android/sdk/emulator/lib64/vulkan", std::env::var("HOME").unwrap_or_default());
        let icd = format!("{vulkan}/MoltenVK_icd.json");
        if !Path::new(&icd).exists() { return println!("SKIP: no MoltenVK") }
        if !uisession::tests::as_on_the_phone_with("uilive::tests::both_halves_of_a_row_of_every_kind", &[("SMELT_HYBRID", "shadow"), ("VK_DRIVER_FILES", &icd), ("DYLD_LIBRARY_PATH", &vulkan)]) { return }
        let (Some((dir, base)), Some((p, mut found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        found.colour0 = Some(0);
        const SCREEN_FD: i32 = 95;
        const SCREEN: [u32; 2] = [48, 40];
        let halved = { let mut q = (*p).clone(); q.colors[0].1 = RGBA16F; Arc::new(q) };
        let (k, seen) = kicker(&dir, &base, &[(SCREEN_FD, 0x2000)], false);
        seen.lock().unwrap().open = Some(Default::default());
        HALF_ALONE.store(false, Ordering::Relaxed);
        let settings = Settings { most: 90, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: true };
        let (mut exec, ui) = start_with(k, base, found, settings, Pipes::default(), Some(Reload([((BGRA8, 0), vec![1; 19]), ((RGBA16F, 0), vec![3; 15])].into())));
        // Both pipelines are made, in this order.
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &record(&p, 100, 36, vec![crate::iosgpu::UNWRITTEN; 100 * 36 * 4])), Ok(None));
        let first = { let mut r = record(&halved, 64, 48, vec![]); r.after = Some(late(vec![crate::iosgpu::UNWRITTEN; 64 * 48 * 8], 64 * 8)); r.textures.insert(1, texture(RGBA16F, 64, 48)); r };
        assert_eq!(offer(&mut exec, &mut seq, &first), Ok(None));
        // The hook's row with the draws of a recorded pass: its pictures, levels, numbers, copies and what it says of who drew what stay. The 48x40 picture lies in shared memory, for Smelt's eyes.
        let graft = move |row: &offload::RowRecord| offload::RowRecord { passes: row.passes.iter().map(|x| {
            let c0 = x.record.colors.iter().find(|c| c.index == 0).expect("colour 0");
            let seen = |id: u64| {
                let mut t = x.record.textures[&id].clone();
                if [t.width as u32, t.height as u32] == SCREEN { t.shared = Some(picture(SCREEN_FD as u64, SCREEN_FD, 44, SCREEN[0], SCREEN[1], SCREEN[0], 4)) }
                t
            };
            let t = seen(c0.texture);
            let mut r = record(if t.pixel_format == RGBA16F { &halved } else { &p }, (t.width >> x.record.level).max(1), (t.height >> x.record.level).max(1), vec![]);
            r.colors[0].load = c0.load;
            let reads = x.record.cmds.iter().find_map(|c| if let RecCmd::FragmentTexture { texture, .. } = c { *texture } else { None }).expect("it samples something");
            // Who reads a texture with levels reads between them.
            if x.record.textures[&reads].mipmap_level_count > 1 { r.cmds.iter_mut().for_each(|c| if let RecCmd::FragmentSampler { filters, .. } = c { *filters = Some([1, 1, 2]) }) }
            r.textures.insert(1, t);
            r.textures.insert(3, seen(reads));
            (r.after, r.landing, r.level, r.before) = (x.record.after.clone(), x.record.landing.clone(), x.record.level, None);
            offload::RowPass { seq: x.seq, record: Arc::new(r), before: x.before, drawn: x.drawn.iter().map(|d| { assert_eq!(d.texture, reads); offload::RowSource { texture: 3, levels: d.levels.clone() } }).collect() }
        }).collect() };
        ui.state().rows.any = Some(crate::uirow::Takes { screen: false, ..crate::uirow::Takes::ALL });
        ui.state().rows.most_us = Some(u64::MAX);
        // What each pass of the row clears to; the pass whose picture of ours is another; what was planned; and of the last pass what it was told of the levels it reads, and whether their copy was there.
        static SAID: Mutex<Vec<Option<u8>>> = Mutex::new(Vec::new());
        static WRONG: AtomicU8 = AtomicU8::new(99);
        static YES: AtomicU8 = AtomicU8::new(0);
        static PLANNED: Mutex<Planned> = Mutex::new(Vec::new());
        static LEVELS: Mutex<(Vec<Option<usize>>, bool, bool)> = Mutex::new((Vec::new(), false, false));
        let copy = |r: &offload::RowRecord| r.passes.last().is_some_and(|x| x.record.textures[&3].late.is_some());
        let ask = { let (ui, graft) = (ui.clone(), graft.clone()); move |row: &offload::RowRecord| {
            let row = graft(row);
            let plans: Vec<_> = row.passes.iter().map(|x| plan(&x.record, sampled).unwrap()).collect();
            // As if each had been drawn by copies and was equal.
            for q in &plans { let mut s = ui.state(); s.equal(&q.shape, &[(q.format == RGBA16F) as usize], &[SHOWN]); s.rows.times.job(&q.shape, 1000) }
            if let Ok(d) = row::planned(&row, &row::befores(&row), &plans, crate::uirow::Takes::ALL) { *PLANNED.lock().unwrap() = d.steps.iter().map(|s| (s.buffer, s.begin, s.after.clone(), s.group)).collect() }
            { let mut l = LEVELS.lock().unwrap(); (l.0, l.1) = (row.passes.last().and_then(|x| x.drawn.first()).map(|d| d.levels.clone()).unwrap_or_default(), copy(&row)) }
            let yes = ui.row_asked(&row);
            YES.fetch_add(yes as u8, Ordering::SeqCst);
            yes
        } };
        // How the buffers of the row's passes lie: bytes of a row, rows, and whether they hold something.
        static LIES: Mutex<Vec<(u64, u32, bool)>> = Mutex::new(Vec::new());
        let give = { let (ui, log) = (ui.clone(), seen.clone()); move |row: offload::RowRecord, turn: Arc<offload::SharedTurn>| {
            let row = graft(&row);
            for (k, x) in row.passes.iter().enumerate() {
                let (l, half) = (x.record.landing.as_ref().expect("a landing for each"), x.record.textures[&1].pixel_format == RGBA16F);
                let off = (WRONG.load(Ordering::SeqCst) == k as u8) as u8;
                // Who loads leaves the picture as it is: what a pass before it drew, or what it was before the row.
                let shade = match SAID.lock().unwrap()[k] { Some(s) => s - off, None if l.loaded => 5, None => continue };
                let (mut s, mut h) = (SHADES.lock().unwrap(), HALVES.lock().unwrap());
                (s.remove(&l.memory.fd), h.remove(&l.memory.fd));
                if half { h.insert(l.memory.fd, half_pixel(shade as f32 / 255.0)); } else { s.insert(l.memory.fd, shade); }
            }
            // The fake kernel learns how long iDroid's buffers are.
            for l in row.passes.iter().filter_map(|x| x.record.landing.as_ref()) { log.lock().unwrap().sizes.insert(l.memory.fd, l.memory.size); }
            *LIES.lock().unwrap() = row.passes.iter().map(|x| x.record.landing.as_ref().map_or((0, 0, false), |l| (l.bytes_per_row, l.rows, l.loaded))).collect();
            LEVELS.lock().unwrap().2 = copy(&row);
            // iDroid's own copies of a dry row count as writes, so its real word would be "not final" (SHARED-TARGETS.md, 20).
            #[cfg(feature = "commit")]
            if crate::turn::all_ahead() { crate::turn::commits::told(&[turn.seq()], true) }
            ui.row_given(row, turn)
        } };
        // Its word `screen` would say nothing here: it is of pictures that iDroid itself has in shared memory.
        let takes = offload::Takes { pictures: true, loads: true, formats: true, #[cfg(feature = "loads_half")] loads_half: true, ..Default::default() };
        let Some(mut kit) = Kit::with(Some(takes), Box::new(exec), Box::new(ask), Arc::new(give), Some(LANDING_FD)) else { return println!("SKIP: no device") };
        let (a, h, s, g) = (kit.add([100, 36], 1, BGRA8), kit.add([64, 48], 1, RGBA16F), kit.add(SCREEN, 1, BGRA8), kit.add([40, 20], 1, RGBA16F));
        let pass = |into: usize, level: u8, shade: Option<u8>, reads: usize| Pass { into, level, shade, reads: vec![reads] };
        // In command buffers before: the second RGBA16F picture, the screen, and the chain's last two levels, which Vulkan alone draws.
        kit.commit(&[pass(g, 0, Some(5), 0)]).finish();
        kit.commit(&[pass(s, 0, Some(5), 0)]).finish();
        kit.commit(&[pass(1, 2, Some(0xa2), 0)]).finish();
        kit.commit(&[pass(1, 3, Some(0xa3), 0)]).finish();
        let formats = |shade: u8| vec![pass(a, 0, Some(shade), 0), pass(h, 0, Some(shade + 1), a), pass(a, 0, None, h)];
        let levels = vec![pass(1, 0, Some(0x51), 0), pass(1, 1, Some(0x52), 0), pass(a, 0, Some(0x53), 1)];
        let screen = vec![pass(a, 0, Some(0x61), s), pass(s, 0, None, a), pass(h, 0, Some(0x63), s)];
        let both = vec![(0, Clear, vec![], 0), (1, Clear, vec![0], 0), (0, On, vec![0, 1], 0)];
        let refused = |c: &str| ui.state().counts.refused.get(c).map_or(0, |x| x.0);
        // Without its switch the screen keeps a row from us, by name, and nothing is sent.
        std::thread::sleep(Duration::from_millis(260));
        kit.commit(&screen).finish();
        assert!(refused("row-screen") > 0 && seen.lock().unwrap().order.iter().all(|o| !o.starts_with(&format!("import {LANDING_FD}"))), "{:?}", ui.state().counts.refused);
        ui.state().rows.any = Some(crate::uirow::Takes::ALL);
        let mut rows = vec![(1u32, "both formats", formats(0x40), both.clone(), 99u8, [0u32, 1, 0]),
            (2, "a reader of all levels", levels, vec![(0, Clear, vec![], 0), (1, Clear, vec![], 0), (2, Clear, vec![], 1)], 99, [0, 2, 0]),
            (3, "the screen", screen, vec![(0, Clear, vec![], 0), (1, Ahead, vec![0], 0), (2, Clear, vec![1], 0)], 99, [0, 3, 0]), (4, "both formats, one step off in RGBA16F", formats(0x70), both, 1, [0, 3, 1])];
        if cfg!(feature = "loads_half") {
            let loads = vec![pass(h, 0, Some(0x31), 0), pass(a, 0, Some(0x32), h), pass(h, 0, None, a), pass(g, 0, None, a)];
            let last = rows.pop().unwrap();
            rows.push((4, "loads of RGBA16F", loads, vec![(0, Clear, vec![], 0), (1, Clear, vec![0], 0), (0, On, vec![0, 1], 0), (2, Ahead, vec![1], 0)], 99, [0, 4, 0]));
            rows.push((5, last.1, last.2, last.3, last.4, [0, 4, 1]));
        }
        for (n, what, passes, planned, wrong, want) in rows {
            *SAID.lock().unwrap() = passes.iter().map(|p| p.shade).collect();
            WRONG.store(wrong, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(260));
            let until = Instant::now() + Duration::from_secs(60);
            let slots = || ui.state().turns.unproved.get("slots for its jobs").copied().unwrap_or(0);
            // The first of its kind has its slots made, and its like goes.
            loop {
                { let mut l = seen.lock().unwrap(); (l.order, l.behind, l.imported) = Default::default(); }
                let was = (slots(), YES.load(Ordering::SeqCst));
                kit.commit(&passes).finish();
                // Asked, taken, and not for its slots alone. While any copy is awaited iDroid gives no turn, and asks nobody.
                if slots() == was.0 && YES.load(Ordering::SeqCst) != was.1 { break }
                assert!(Instant::now() < until, "{what}: no turn: {:?}; the hook: {:?}", ui.state().counts.refused, kit.said());
                while ui.state().turn != Turn::Idle { assert!(Instant::now() < until, "{what}"); std::thread::sleep(Duration::from_millis(5)) }
                std::thread::sleep(Duration::from_millis(30));
            }
            loop {
                let (idle, sum, said) = { let s = ui.state(); (s.turn == Turn::Idle, s.rows.good + s.rows.nothing + s.rows.different, format!("{:?} {:?} {:?}", s.rows, s.counts.refused, s.turns.unproved)) };
                if idle && sum == n { break }
                assert!(Instant::now() < until, "{what}: {said}; the hook: {:?}", kit.said());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(*PLANNED.lock().unwrap(), planned, "{what}");
            let (did, behind, imported) = { let l = seen.lock().unwrap(); (l.order.join(" "), l.behind.clone(), l.imported.clone()) };
            assert!(did.matches("kick").count() == planned.len() && behind == planned.iter().map(|s| !s.2.is_empty()).collect::<Vec<_>>(), "{what}: {did}; {behind:?}");
            let (rows, over) = { let s = ui.state(); ([s.rows.good, s.rows.nothing, s.rows.different], s.over.clone()) };
            assert_eq!((rows, over), (want, None), "{what}");
            if what == "loads of RGBA16F" { assert_eq!(*LIES.lock().unwrap(), [(6240, 1740, false), (512, 36, false), (6240, 1740, false), (6240, 1740, true)], "a full buffer for each RGBA16F picture that is loaded") }
            if what == "a reader of all levels" {
                // Who drew which, and that iDroid's copy of the rest is there with the turn and not before.
                assert_eq!(*LEVELS.lock().unwrap(), (vec![Some(0), Some(1), None, None], false, true));
                let placed = crate::uishared::row::tests::PLACED.lock().unwrap().clone();
                for (l, shade) in [0x51, 0x52, 0xa2, 0xa3].into_iter().enumerate() {
                    let rows = uimips::level_rows(&placed, 68, 72, l as u32, 4).unwrap();
                    assert!(!rows.is_empty() && rows.iter().all(|b| *b == shade), "level {l}: {:x?}, not {shade:x}", &rows[..4]);
                }
            }
            let of_the_screen: Vec<_> = imported.iter().filter(|x| x.0 == SCREEN_FD).collect();
            assert!(of_the_screen.len() == (what == "the screen") as usize && of_the_screen.iter().all(|x| x.1 != crate::iosgpu::RELOCATED_TARGET_VA), "{what}: read once where it lies, never a target: {of_the_screen:x?}");
            println!("KIND both halves, {what}: {did}; the hook: {:?}", kit.said());
        }
        (SHADES.lock().unwrap().clear(), HALVES.lock().unwrap().clear());
        kit.over();
    }

    /// Three levels of a texture as one row, as iDroid gives it: not before each pass was proved by copies, not two so close together. One wait for Vulkan, three jobs, Vulkan goes on once, and
    /// every level is compared with its own part of the one copy. Buffers left as they were prove nothing, a pixel off ends the rows. A row that cannot be ours is refused before it has a turn,
    /// and one whose data name another level sends nothing.
    #[cfg(feature = "rows")]
    #[test]
    fn a_row_goes_the_whole_way() {
        if uisession::tests::as_on_the_phone("uilive::tests::a_row_goes_the_whole_way") { a_row(None) }
    }

    /// The same with a level that neither loads nor clears, the first or a later one: refused by name without its switch, and with it until an equal copy of just these draws had every pixel written.
    /// That copy is asked for of the next such pass, three times at most.
    #[cfg(feature = "rows")]
    #[test]
    fn a_row_with_undefined_contents_goes_the_whole_way() {
        if uisession::tests::as_on_the_phone("uilive::tests::a_row_with_undefined_contents_goes_the_whole_way") { [0, 1].into_iter().for_each(|k| a_row(Some(k))) }
    }

    /// `dontcare`: the level of undefined contents.
    #[cfg(feature = "rows")]
    fn a_row(dontcare: Option<u32>) {
        use crate::uishared::tests::kicker;
        use std::sync::atomic::{AtomicU32, Ordering};
        /// Vulkan draws all levels once it may go on, and its one copy is ready then.
        struct Events { on: AtomicU32, after: Late, theirs: Vec<u8>, row: usize }
        impl offload::TurnEvents for Events {
            fn wait_done(&self, _: Duration) -> Result<bool, String> { Ok(true) }
            fn leave_out(&self) { panic!("dry: Vulkan's passes are never left out") }
            fn go_on(&self) {
                self.on.fetch_add(1, Ordering::SeqCst);
                let b = Arc::new(self.theirs.clone());
                self.after.recorded(LateBytes::new(b.as_ptr() as usize, b.len(), self.row, b.clone()));
                self.after.ready();
            }
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        let (Some((dir, base)), Some((p, found))) = (base(), fixed_which(true, |p| p.fields.iter().any(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: 1, .. })))) else { return println!("SKIP: no pm4 or grabs") };
        let (w, h, levels) = (40u64, 120u64, 3u32);
        let blur = Arc::new(RecPipeline { fragment: Some(Arc::new(RecFn { name: "variable_blur_downsample_frag_lph".into(), ..Default::default() })), ..(*p).clone() });
        let pass = |n: u32, asked: f32, all: Vec<u8>| { let mut r = level_pass(&blur, (w, h, levels), n, asked, all); if dontcare == Some(n) { r.colors[0].load = DONTCARE } r };
        // All levels, untouched by "the GPU" but for one pixel in the second row of each.
        let theirs = |v: u8| -> Vec<u8> { (0..levels).flat_map(|n| { let (w, h) = ((w >> n) as usize, (h >> n) as usize); let mut b = vec![crate::iosgpu::UNWRITTEN; w * h * 4]; b[4 * w + 9] = v; b }).collect() };
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        let (k, seen) = kicker(&dir, &base, &[0, 1, 2].map(|i| (LANDING_FD + i, size)), false);
        // The jobs of a row wait for each other's fences, so the fake kernel has to know them.
        seen.lock().unwrap().open = Some(Default::default());
        uichain::ON.set(true);
        let settings = Settings { most: 30, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
        let (mut exec, ui) = start(k, base, found, settings);
        let (mut seq, keep) = (0, Arc::new(0u8) as Arc<dyn std::any::Any + Send + Sync>);
        let row = |at: u64, asked: [f32; 3], after: &Late, levels: [Vec<Option<usize>>; 3]| offload::RowRecord { passes: levels.into_iter().enumerate().map(|(i, levels)| {
            let mut r = pass(i as u32, asked[i], vec![]);
            r.textures.get_mut(&1).unwrap().late = None;
            (r.after, r.before) = (Some(after.clone()), None);
            r.landing = Some(Arc::new(offload::RecLanding { memory: offload::LateDmaBuf { id: 1 + i as u64, fd: LANDING_FD + i as i32, offset: 0, size }, bytes_per_row: 780 * 4, rows: 1740, loaded: false, keep: keep.clone() }));
            offload::RowPass { seq: at + i as u64, record: Arc::new(r), #[cfg(feature = "pictures")] before: None, drawn: if i > 0 { vec![offload::RowSource { texture: 1, levels }] } else { vec![] } }
        }).collect() };
        let before = || [vec![], vec![Some(0), None, None], vec![Some(0), Some(1), None]];
        let right = [9.0, 0.0, 1.0];
        assert!(!ui.row_asked(&row(9000, right, &Late::default(), before())), "no equal pictures by copies yet");
        let whole = vec![crate::iosgpu::UNWRITTEN; theirs(0).len()];
        for n in 0..levels {
            let r = pass(n, right[n as usize], whole.clone());
            let p = plan(&r, sampled).unwrap();
            // The levels but the first have one shape: proved once, no more copies are asked for.
            if ui.state().proved_by_copies(&p) { continue }
            assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
            ui.state().equal(&p.shape, &[0], &[SHOWN]);
        }
        let refused = |c: &str| ui.state().counts.refused.get(c).map_or(0, |x| x.0);
        if dontcare.is_some() {
            let was = refused("row-undefined");
            assert!(!ui.row_asked(&row(9000, right, &Late::default(), before())) && refused("row-undefined") == was + 1 && ui.state().rows.look.is_none(), "off by default: {:?}", ui.state().counts.refused);
            ui.state().rows.dontcare = true;
        }
        let was = refused("row-undefined");
        // By name, and nothing is given to us.
        assert!(!ui.row_asked(&row(9000, right, &Late::default(), [vec![], vec![None; 3], vec![Some(0), Some(1), None]])) && refused("row-level") == 1);
        assert!(!ui.row_asked(&{ let mut r = row(9000, right, &Late::default(), before()); r.passes[1].drawn.clear(); r }) && refused("row-level") == 2);
        assert!(!ui.row_asked(&{ let mut r = row(9000, right, &Late::default(), before()); Arc::make_mut(&mut r.passes[0].record).colors[0].load = 1; r }) && refused("row-load") == 1, "{:?}", ui.state().counts.refused);
        if let Some(k) = dontcare {
            let this = pass(k, right[k as usize], whole.clone());
            let just = outline(&plan(&this, sampled).unwrap());
            assert_eq!(ui.state().whole.get(&just), Some(&(true, 1)), "the copy above wrote every pixel");
            // No copy yet, or one that left pixels out: the next such pass is copied although its shape is proved, no other one, and then none any more.
            let idle = |s: &mut State| (s.turn, s.vulkan_waits) = (Turn::Idle, false);
            let other = pass(2, right[2], whole.clone());
            for known in [None, Some((false, 1)), Some((false, WHOLE_TRIES - 1))] {
                { let mut s = ui.state(); s.whole.remove(&just); if let Some(x) = known { s.whole.insert(just.clone(), x); } }
                assert!(!ui.row_asked(&row(9000, right, &Late::default(), before())) && ui.state().turn == Turn::Idle, "{known:?}");
                assert!(!ui.after(9101, &other) && ui.state().rows.look.is_some(), "{known:?}: another pass is copied");
                assert!(ui.after(9102, &this) && ui.state().rows.look.is_none(), "{known:?}: it is not copied");
                idle(&mut ui.state());
                assert!(!ui.after(9103, &this), "{known:?}: copied again, and nobody asked");
            }
            assert_eq!(refused("row-undefined"), was);
            ui.state().whole.insert(just.clone(), (false, WHOLE_TRIES));
            assert!(!ui.row_asked(&row(9000, right, &Late::default(), before())) && refused("row-undefined") == was + 1 && ui.state().rows.look.is_none() && !ui.after(9104, &this), "no more copies");
            // Of other draws than those that were seen.
            ui.state().whole.insert(just.clone(), (true, 1));
            let mut r = row(9000, right, &Late::default(), before());
            let Some(RecCmd::DrawIndexed { count, .. }) = Arc::make_mut(&mut r.passes[k as usize].record).cmds.last_mut() else { panic!() };
            *count = 3;
            assert!(!ui.row_asked(&r) && ui.state().turn == Turn::Idle, "fewer corners: another pass");
            ui.state().rows.look = None;
        }
        assert!(!ui.row_asked(&{ let mut r = row(9000, right, &Late::default(), before()); let one = offload::RowPass { seq: 9, record: r.passes[2].record.clone(), #[cfg(feature = "pictures")] before: None, drawn: r.passes[2].drawn.clone() }; r.passes.push(one); r }) && refused("row-slots") == 1);
        assert_eq!(ui.state().turn, Turn::Idle);

        // What "the GPU" changed in each buffer; what the data say of the levels; good, nothing, different; jobs sent.
        let pixel = 780 * 4 + 9;
        let mut runs = vec![(1u32, vec![], right, [0, 1, 0], 3), (2, vec![(pixel, 9)], right, [1, 1, 0], 3), (3, vec![(pixel, 9)], [9.0, 0.0, 0.0], [1, 1, 0], 2), (4, vec![(pixel, 1)], right, [1, 1, 1], 3)];
        // Between the asking and the drawing a copy of these draws shows a pixel left out: nothing is sent.
        if dontcare.is_some() { runs.insert(3, (5, vec![(pixel, 9)], right, [1, 1, 0], 0)) }
        // Laid ahead: iOS writes a buffer between the word at the commit and the row's going. Nothing is sent, and the next row is made in its turn.
        if crate::turn::all_ahead() {
            let last = runs.pop().unwrap();
            runs.extend([(6, vec![(pixel, 9)], right, [1, 1, 0], 0), (7, vec![(pixel, 9)], right, [2, 1, 0], 3), (last.0, last.1, last.2, [2, 1, 1], last.4)]);
        }
        for (n, ours, asked, want, kicks) in runs {
            // Laid ahead, what is wrong with a later pass is known before the first is sent.
            let kicks = if crate::turn::all_ahead() && n == 3 { 0 } else { kicks };
            std::thread::sleep(Duration::from_millis(260));
            *LANDED.lock().unwrap() = ours;
            seen.lock().unwrap().order.clear();
            let after = Late::default();
            let events = Arc::new(Events { on: Default::default(), after: after.clone(), theirs: theirs(if n == 1 { crate::iosgpu::UNWRITTEN } else { 9 }), row: 4 * w as usize });
            seq += 3;
            let r = row(seq - 2, asked, &after, before());
            // As many as went already, and no more.
            { let mut s = ui.state(); s.rows.runs = Some(s.rows.sent); }
            assert!(!ui.row_asked(&r) && ui.state().turn == Turn::Idle, "{n}: over what a run may have");
            { let mut s = ui.state(); s.rows.runs = Some(s.rows.sent + 1); }
            assert!(ui.row_asked(&r), "{n}: {:?}", ui.state().counts.refused);
            assert!(!ui.row_asked(&r), "{n}: the next one so soon");
            // iDroid's thread for us comes to the row's passes after the row was asked for: none of them is taken for the row, the last neither.
            for p in &r.passes {
                exec.try_pass(&PassView { record: Some(p.record.clone()), seq: p.seq, width: 40, height: 120, format: BGRA8, bytes_per_pixel: 4 }).unwrap();
                assert!(matches!(ui.state().turn, Turn::Row(n, _) if n == seq));
            }
            let (turns, id) = (offload::Turns::new(Duration::from_secs(60), true), Arc::new(0u8) as offload::TurnBufferId);
            let turn = turns.give(seq, &r.passes[2].record, (false, true), &id, &|| Ok(events.clone() as _), &|_, _, _| Some(offload::TurnKind::Instead)).expect("a turn");
            turn.cell().encoded();
            let just = dontcare.map(|k| outline(&plan(&r.passes[k as usize].record, sampled).unwrap()));
            if n == 5 { ui.state().whole.insert(just.clone().unwrap(), (false, 2)); }
            #[cfg(feature = "commit")]
            if crate::turn::all_ahead() { crate::turn::commits::told(&[seq], true) }
            // Two of the three passes are read at the commit; the first has a copied source, and is made in the turn.
            READS_LEFT.store(if n == 6 { 2 } else { u32::MAX }, Ordering::SeqCst);
            ui.row_given(r, turn);
            let until = Instant::now() + Duration::from_secs(60);
            while ui.state().turn != Turn::Idle || Arc::strong_count(&keep) > 1 {
                assert!(Instant::now() < until, "{n}: {:?}, {} hold a buffer", ui.state().rows, Arc::strong_count(&keep));
                std::thread::sleep(Duration::from_millis(5));
            }
            let did = seen.lock().unwrap().order.join(" ");
            assert!(did.matches("kick").count() == kicks && events.on.load(Ordering::SeqCst) == 1, "{n}: {did}");
            let s = ui.state();
            assert_eq!(([s.rows.good, s.rows.nothing, s.rows.different], s.over.is_none()), (want, true), "{n}: {:?}", s.counts.refused);
            drop(s);
            if n == 5 {
                assert_eq!(refused("row-undefined"), was + 2);
                ui.state().whole.insert(just.unwrap(), (true, 3));
            }
            READS_LEFT.store(u32::MAX, Ordering::SeqCst);
            if n == 6 { assert_eq!(refused(crate::uishared::row::BYTES_CHANGED), 1) }
            if n == 7 { assert!(!did.contains("kick kick"), "no row is laid ahead any more: {did}") }
            println!("KIND a row the whole way{}, {n}: {did}", dontcare.map_or(String::new(), |k| format!(", level {k} of undefined contents")));
        }
        assert_eq!(refused("ui-chain-level"), 1, "the third row's data named level 0 for the pass into level 2");
        std::thread::sleep(Duration::from_millis(260));
        assert!(!ui.row_asked(&row(9000, right, &Late::default(), before())), "none after one that differed");
        uichain::ON.set(false);
    }

    /// A row of any pictures: one drawn, one that reads it, the first drawn on, and one that was there before the row and reads the second. Four passes, three buffers, one turn. Without the switch, or without
    /// its loads, it is refused by name; with them not before each pass was proved by copies. Each picture is compared once, behind its last pass, with Vulkan's. A picture with two buffers sends nothing, one
    /// that nobody drew ends the rows; and where no fence comes Vulkan goes on at iDroid's limit, and nothing of ours follows.
    #[cfg(feature = "rows")]
    #[test]
    fn a_row_of_any_pictures_goes_the_whole_way() {
        use crate::uirow::Takes;
        use crate::uishared::tests::kicker;
        use std::sync::atomic::{AtomicU32, Ordering};
        if !uisession::tests::as_on_the_phone_with("uilive::tests::a_row_of_any_pictures_goes_the_whole_way", &[("SMELT_UI_SLOTS", "3")]) { return }
        /// Vulkan draws the whole row once it may go on, and its copies are ready then: rows without gaps.
        struct Events { on: AtomicU32, after: Vec<(Late, Vec<u8>, usize)> }
        impl offload::TurnEvents for Events {
            fn wait_done(&self, _: Duration) -> Result<bool, String> { Ok(true) }
            fn leave_out(&self) { panic!("dry: Vulkan's passes are never left out") }
            fn go_on(&self) {
                self.on.fetch_add(1, Ordering::SeqCst);
                for (late, theirs, row) in &self.after {
                    let b = Arc::new(theirs.clone());
                    late.recorded(LateBytes::new(b.as_ptr() as usize, b.len(), *row, b.clone()));
                    late.ready();
                }
            }
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        let Some((p, mut found)) = fixed() else { return println!("SKIP: no grabs") };
        found.colour0 = Some(0);
        // The pictures: A, B, and S, the one that was there before.
        const SIZES: [(u64, u64); 3] = [(100, 36), (50, 18), (48, 40)];
        const SCREEN_FD: i32 = 95;
        // B in RGBA16F, whose pipeline is another one.
        let halved = { let mut q = (*p).clone(); q.colors[0].1 = RGBA16F; Arc::new(q) };
        // S lies in shared memory, as the screen does; it lands like the others, and that memory is nobody's to touch.
        // The last pass may read two levels of one texture, A and B: it begins a group of its own.
        for (hangs, both, screen, levels) in [(false, false, false, false), (true, false, false, false), (false, true, false, false), (false, true, true, false), (true, false, true, false), (false, false, true, true), (true, false, false, true)] {
        let format = |of: usize| if both && of == 1 { RGBA16F } else { BGRA8 };
        let bpp = |of: usize| bytes_of(format(of)) as u64;
        let takes = Takes { loads: true, screen, formats: both, levels };
        let size = |of: usize| (780 * bpp(of) * 1740).next_multiple_of(0x10000);
        // Of which picture, whether it loads, and whose it reads: else what `record` has, a texture from outside.
        let pass = |of: usize, load: bool, reads: Option<usize>| {
            let ((w, h), n) = (SIZES[of], (SIZES[of].0 * SIZES[of].1 * bpp(of)) as usize);
            let mut r = record(if format(of) == RGBA16F { &halved } else { &p }, w, h, vec![]);
            r.after = Some(late(vec![crate::iosgpu::UNWRITTEN; n], (w * bpp(of)) as usize));
            r.textures.insert(1, texture(format(of), w, h));
            if screen && of == 2 { r.textures.get_mut(&1).unwrap().shared = Some(crate::uishared::tests::picture(SCREEN_FD as u64, SCREEN_FD, 44, w as u32, h as u32, w as u32, 4)) }
            if load { (r.colors[0].load, r.before) = (LOAD, r.after.clone()) }
            if let Some(from) = reads { r.textures.insert(3, texture(format(from), SIZES[from].0, SIZES[from].1)); }
            r
        };
        let four = || {
            let mut four = [pass(0, false, None), pass(1, false, Some(0)), pass(0, true, None), pass(2, true, Some(if levels { 0 } else { 1 }))];
            if levels {
                let t = four[3].textures.get_mut(&3).unwrap();
                t.mipmap_level_count = 2;
                // Its sampler reads between levels; and the copy of the texture that a pass drawn by itself would have.
                t.late = Some(late(vec![7; (100 * 36 + 50 * 18) * 4], 400));
                four[3].cmds.iter_mut().for_each(|c| if let RecCmd::FragmentSampler { filters, .. } = c { *filters = Some([1, 1, 2]) });
            }
            four
        };
        const BEFORES: [Option<usize>; 4] = [None, None, Some(0), None];
        const OF: [usize; 4] = [0, 1, 0, 2];
        let row = |at: u64, afters: &[Late], keep: &Arc<dyn std::any::Any + Send + Sync>, twice: bool| offload::RowRecord { passes: four().into_iter().enumerate().map(|(k, mut r)| {
            let of = OF[k];
            (r.after, r.before) = (afters.get(of).cloned(), None);
            r.textures.get_mut(&1).unwrap().late = None;
            let drawn = match k { 1 => vec![offload::RowSource { texture: 3, levels: vec![Some(0)] }], 3 => vec![offload::RowSource { texture: 3, levels: if levels { vec![Some(2), None] } else { vec![Some(1)] } }], _ => vec![] };
            if !drawn.is_empty() { r.textures.get_mut(&3).unwrap().late = None }
            // A row with its pictures' copies (`afters`) is one that has its turn, and there iDroid's copy of the texture whose second level the row did not draw is too.
            if levels && k == 3 && !afters.is_empty() { r.textures.get_mut(&3).unwrap().late = Some(late(vec![7; (100 * 36 + 50 * 18) * 4], 400)) }
            let fd = LANDING_FD + if twice && k == 2 { 3 } else { of as i32 };
            r.landing = Some(Arc::new(offload::RecLanding { memory: offload::LateDmaBuf { id: fd as u64, fd, offset: 0, size: size(of) }, bytes_per_row: 780 * bpp(of), rows: 1740, loaded: of == 2, keep: keep.clone() }));
            offload::RowPass { seq: at + k as u64, record: Arc::new(r), drawn, #[cfg(feature = "pictures")] before: BEFORES[k] }
        }).collect() };
        // Untouched by "the GPU" but for a pixel or two of each: the same places of every buffer, as its own rows have them.
        let changes = vec![(780 * 4 + 9, 9u8), (780 * 8 + 9, 9)];
        let theirs = |of: usize| {
            let mut b = vec![crate::iosgpu::UNWRITTEN; (780 * bpp(of) * 40) as usize + 6240];
            changes.iter().for_each(|&(at, v)| b[at] = v);
            b.chunks((780 * bpp(of)) as usize).take(SIZES[of].1 as usize).flat_map(|r| &r[..(SIZES[of].0 * bpp(of)) as usize]).copied().chain(std::iter::repeat(crate::iosgpu::UNWRITTEN)).take((SIZES[of].0 * SIZES[of].1 * bpp(of)) as usize).collect::<Vec<u8>>()
        };
        {
            let Some((dir, base)) = base() else { return println!("SKIP: no pm4") };
            let (k, seen) = kicker(&dir, &base, &[0, 1, 2, 0].iter().enumerate().map(|(i, &of)| (LANDING_FD + i as i32, size(of))).chain([(SCREEN_FD, 0x1_0000)]).collect::<Vec<_>>(), hangs);
            seen.lock().unwrap().open = Some(Default::default());
            HALF_ALONE.store(false, std::sync::atomic::Ordering::Relaxed);
            let gpu = Arc::clone(&k.exec);
            let settings = Settings { most: 60, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: both };
            let (mut exec, ui) = start_with(k, base, found.clone(), settings, Pipes::default(), Some(Reload([((BGRA8, 0), vec![1; 19])].into())));
            let (mut seq, keep) = (0, Arc::new(0u8) as Arc<dyn std::any::Any + Send + Sync>);
            let refused = |c: &str| ui.state().counts.refused.get(c).map_or(0, |x| x.0);
            let ask = |ui: &Ui| ui.row_asked_as(&row(9000, &[], &keep, false), &BEFORES);
            if hangs {
                // Its pipeline is made, and no job goes: that would be the end already.
                while !exec.0.after(9000, &four()[0]) { std::thread::sleep(Duration::from_millis(5)) }
                let mut s = ui.state();
                (s.turn, s.vulkan_waits) = (Turn::Idle, false);
            } else {
                assert_eq!(offer(&mut exec, &mut seq, &four()[0]), Ok(None));
                if both { assert_eq!(offer(&mut exec, &mut seq, &four()[1]), Ok(None)) }
                // Its job has left a time.
                let shape = plan(&four()[0], sampled).unwrap().shape;
                assert_eq!(ui.state().rows.times.shapes[&shape].len(), 1);
            }
            ui.state().rows.times = Default::default();
            let prove = |r: &PassRecord| { let p = plan(r, sampled).unwrap(); let i = (p.format == RGBA16F) as usize; ui.state().equal(&p.shape, &[i], &[SHOWN]) };
            prove(&four()[0]);
            // The rows of one texture's levels, which are all there is without the switch, share the three slots with everything else.
            assert!(!ask(&ui) && refused("row-slots") == 1, "off by default: {:?}", ui.state().counts.refused);
            // No number, no row.
            ui.state().rows.any = Some(takes);
            assert!(!ask(&ui) && refused("row-long") == 1, "{:?}", ui.state().counts.refused);
            ui.state().rows.most_us = Some(3999);
            for (off, name) in [(Takes { loads: false, ..takes }, "row-load"), (Takes { formats: false, ..takes }, "row-format"), (Takes { screen: false, ..takes }, "row-screen"), (Takes { levels: false, ..takes }, "row-levels")] {
                if off == takes { continue }
                ui.state().rows.any = Some(off);
                let was = refused(name);
                assert!(!ask(&ui) && refused(name) == was + 1, "{name}: {:?}", ui.state().counts.refused);
            }
            ui.state().rows.any = Some(takes);
            for r in four() {
                let p = plan(&r, sampled).unwrap();
                if ui.state().proved_by_copies(&p) { continue }
                assert!(!ask(&ui) && ui.state().turn == Turn::Idle, "{} is not proved", p.shape);
                prove(&r);
            }
            // Proved, but nobody knows how long they take; then a microsecond too long; then the user's number changed for it.
            assert!(!ask(&ui) && refused("row-long") == 1 && ui.state().turns.unproved.contains_key("a time of its shape"));
            for r in four() { let p = plan(&r, sampled).unwrap(); let mut s = ui.state(); s.rows.times.shapes.remove(&p.shape); [400, 1000, 700].into_iter().for_each(|us| s.rows.times.job(&p.shape, us)) }
            assert!(!ask(&ui) && refused("row-long") == 2 && ui.state().turn == Turn::Idle, "{:?}", ui.state().counts.refused);
            ui.state().rows.most_us = Some(u64::MAX);
            let mut other = row(9000, &[], &keep, false);
            other.passes.truncate(1);
            assert!(!ui.row_asked_as(&other, &BEFORES[..1]) && refused("row-short") == 1 && ui.state().turn == Turn::Idle);
            drop(other);
            // A pass over the limit of triangles is known before Vulkan waits.
            let mut other = row(9000, &[], &keep, false);
            for (all, no) in [(1000u64, 0), (1001, 1)] {
                // All in the first draw, but one triangle for each other.
                let cmds = &mut Arc::make_mut(&mut other.passes[3].record).cmds;
                let mut left = cmds.iter().filter(|c| matches!(c, RecCmd::DrawIndexed { .. } | RecCmd::Draw { .. })).count() as u64;
                let first = all - (left - 1);
                let of = left;
                cmds.iter_mut().for_each(|c| if let RecCmd::DrawIndexed { count, .. } | RecCmd::Draw { count, .. } = c { *count = 3 * if left == of { first } else { 1 }; left -= 1 });
                assert_eq!(uipass::triangles(&plan(&other.passes[3].record, sampled).unwrap().draws), all);
                let yes = ui.row_asked_as(&other, &BEFORES);
                assert_eq!((yes, refused("row-limit")), (no == 0, no), "{:?}", ui.state().counts.refused);
                { let mut s = ui.state(); (s.turn, s.vulkan_waits, s.rows.last) = (Turn::Idle, false, None) }
            }
            drop(other);

            // Four passes, and three slots for all: theirs are made before, one at a time, while memory allows it, and nothing is sent. The row's turn tells how its buffers lie, and Vulkan goes on
            // at once; it is not asked to wait while slots are made, for no turn is given then.
            let (sent, mut left) = (seen.lock().unwrap().order.len(), Vec::new());
            let made = |mbs: Vec<u64>| {
                let n = AtomicU32::new(0);
                *FREE_MB.lock().unwrap() = Some(Box::new(move || mbs[(n.fetch_add(1, Ordering::SeqCst) as usize).min(mbs.len() - 1)]));
                std::thread::sleep(Duration::from_millis(260));
                let was = gpu.ui_room_changed();
                let r = row(9000, &[], &keep, false);
                assert!(ui.row_asked_as(&r, &BEFORES), "{:?}", ui.state().counts.refused);
                assert!(!ask(&ui), "one row at a time");
                let events = Arc::new(Events { on: Default::default(), after: vec![] });
                let (turns, id) = (offload::Turns::new(Duration::from_secs(60), true), Arc::new(0u8) as offload::TurnBufferId);
                let turn = turns.give(9003, &r.passes[3].record, (false, true), &id, &|| Ok(events.clone() as _), &|_, _, _| Some(offload::TurnKind::Instead)).expect("a turn");
                turn.cell().encoded();
                ui.row_given_as(r, &BEFORES, turn);
                let until = Instant::now() + Duration::from_secs(60);
                // iDroid says it to Vulkan from a thread of its own.
                while events.on.load(Ordering::SeqCst) == 0 { assert!(Instant::now() < until, "Vulkan goes on"); std::thread::sleep(Duration::from_millis(1)) }
                while ui.state().turn != Turn::Idle { assert!(!ui.state().vulkan_waits && Instant::now() < until); std::thread::sleep(Duration::from_millis(2)) }
                gpu.ui_room_changed() - was
            };
            left.push((made(vec![1199]), refused("row-memory"), refused("row-room")));
            left.push((made(vec![1200, 700, 700, 699]), refused("row-memory"), refused("row-room")));
            left.push((made(vec![1200]), refused("row-memory"), refused("row-room")));
            // The two that the second time made are used by the third.
            assert_eq!(left, [(0, 1, 0), (2, 1, 1), (2, 1, 1)]);
            assert!(seen.lock().unwrap().order.len() == sent && !ui.state().turns.waits.contains_key("row"), "nothing is sent");
            // Now its making is known, and counts: a microsecond less than all of it, and the row is too long.
            let all = { let s = ui.state(); 4000 + s.rows.room.as_ref().unwrap().making };
            for (most, no) in [(all - 1, true), (all, false)] {
                std::thread::sleep(Duration::from_millis(260));
                let was = refused("row-long");
                ui.state().rows.most_us = Some(most);
                let yes = ask(&ui);
                assert_eq!((!yes, refused("row-long") - was), (no, no as u64), "{:?}", ui.state().counts.refused);
                { let mut s = ui.state(); (s.turn, s.vulkan_waits, s.rows.most_us) = (Turn::Idle, false, Some(u64::MAX)) }
            }
            let mut slots = gpu.ui_room_changed();

            let mut runs = vec![("good", [1, 0, 0], 4), ("a picture that is as it was", [1, 1, 0], 4), ("two buffers for one picture", [1, 1, 0], 0), ("a slot is gone since", [1, 1, 0], 0), ("a picture nobody drew", [1, 1, 1], 4)];
            // Between two groups the CPU sees that a level is as we filled it: the last pass is not sent, and nothing is compared.
            if levels { *runs.last_mut().unwrap() = ("a picture nobody drew", [1, 1, 0], 3) }
            if hangs { runs = vec![("no fence", [0, 0, 0], 1)] }
            for (what, want, kicks) in runs {
                std::thread::sleep(Duration::from_millis(260));
                *LANDED.lock().unwrap() = if what == "a picture nobody drew" { vec![] } else { changes.clone() };
                *BEFORE.lock().unwrap() = [(LANDING_FD + 2, if what == "a picture that is as it was" { None } else { Some(3) })].into();
                seen.lock().unwrap().order.clear();
                let afters: Vec<Late> = SIZES.iter().map(|_| Late::default()).collect();
                let events = Arc::new(Events { on: Default::default(), after: afters.iter().enumerate().map(|(of, l)| (l.clone(), theirs(of), (bpp(of) * SIZES[of].0) as usize)).collect() });
                seq += 4;
                let r = row(seq - 3, &afters, &keep, what == "two buffers for one picture");
                assert!(ui.row_asked_as(&r, &BEFORES), "{what}: {:?}", ui.state().counts.refused);
                assert_eq!(gpu.ui_room_changed(), slots, "{what}: every row before found its slots");
                if what == "a slot is gone since" { assert_eq!(gpu.ui_give_back_room().unwrap(), 4); gpu.ui_room_for(4) }
                let limit = Duration::from_millis(if hangs { 400 } else { 60_000 });
                let (turns, id) = (offload::Turns::new(limit, true), Arc::new(0u8) as offload::TurnBufferId);
                let turn = turns.give(seq, &r.passes[3].record, (false, true), &id, &|| Ok(events.clone() as _), &|_, _, _| Some(offload::TurnKind::Instead)).expect("a turn");
                turn.cell().encoded();
                #[cfg(feature = "commit")]
                if crate::turn::all_ahead() { crate::turn::commits::told(&[seq], true) }
                ui.row_given_as(r, &BEFORES, turn);
                let until = Instant::now() + Duration::from_secs(60);
                while ui.state().turn != Turn::Idle && ui.state().over.is_none() || events.on.load(Ordering::SeqCst) == 0 {
                    assert!(Instant::now() < until, "{what}: {:?}", ui.state().rows);
                    std::thread::sleep(Duration::from_millis(5));
                }
                let did = seen.lock().unwrap().order.join(" ");
                let n = did.matches("kick").count();
                assert!(!did.contains(&format!("import {SCREEN_FD}")), "{what}: {did}");
                assert!((if hangs { n >= kicks } else { n == kicks }) && events.on.load(Ordering::SeqCst) == 1, "{what}: {did}, Vulkan went on {} times", events.on.load(Ordering::SeqCst));
                let (rows, over, bad) = { let s = ui.state(); ([s.rows.good, s.rows.nothing, s.rows.different], s.over.clone(), s.counts.refused.clone()) };
                assert_eq!((rows, over.is_some()), (want, hangs), "{what}: {over:?} {bad:?}");
                if what == "two buffers for one picture" { assert_eq!(refused("row-landing"), 1) }
                // None is made while Vulkan waits: the row is Vulkan's.
                if what == "a slot is gone since" {
                    assert_eq!((gpu.ui_room_changed(), refused("row-room"), refused("shared-job")), (slots + 4, 2, 0), "{bad:?}");
                    // They are made again: asked before the first and before each, said in the log, and then memory is short: all four go back. And again.
                    assert_eq!((made(vec![1200, 700, 700, 700, 700, 700, 699]), gpu.ui_give_back_room().unwrap()), (8, 0));
                    assert_eq!(made(vec![1200]), 4);
                    slots = gpu.ui_room_changed();
                }
                // What was drawn is held by nobody any more, but for what a job without an end may still write.
                if hangs { assert!(Arc::strong_count(&keep) > 1) } else { while Arc::strong_count(&keep) > 1 { assert!(Instant::now() < until, "{what}: held"); std::thread::sleep(Duration::from_millis(5)) } }
                if !hangs && n == 4 { let s = ui.state(); assert!(s.rows.times.went.len() == 1 && !s.rows.times.beyond.is_empty(), "how long it held Vulkan counts for the next") }
                println!("KIND a row of any pictures{}, {what}: {did}", match (both, screen) { _ if levels => ", its last a reader of levels", (true, true) => " in both formats, the screen with them", (true, false) => " in both formats", (false, true) => ", the screen with them", _ => "" });
            }
            std::thread::sleep(Duration::from_millis(260));
            if levels && !hangs { assert_eq!(refused("row-dropped"), 1) } else { assert!(!ask(&ui), "no row any more") }
            *FREE_MB.lock().unwrap() = None;
            BEFORE.lock().unwrap().clear();
        }
        }
    }

    /// The rows above once more, each laid before Vulkan comes as far as it can be (`SMELT_UI_ROW_AHEAD=1`): the same pictures, refusals and
    /// ends, and jobs go one right behind the other, with nothing mapped between them.
    ///
    /// **That the bytes are final the test says itself.** With iDroid's real word nothing is laid ahead in a dry row: its own copies for the comparison are in the row's command buffer and count as writes
    /// (SHARED-TARGETS.md, 20).
    #[cfg(all(feature = "rows", feature = "commit"))]
    #[test]
    fn rows_laid_ahead_go_the_whole_way_where_the_test_says_final() {
        for (name, there) in [("both_halves_of_a_row", true), ("a_row_goes_the_whole_way", true), ("a_row_of_any_pictures_goes_the_whole_way", true), ("both_halves_of_a_row_of_any_pictures", cfg!(feature = "pictures")),
            ("both_halves_of_a_row_of_every_kind", cfg!(all(feature = "pictures", feature = "half")))] {
            if !there { continue }
            let name = format!("uilive::tests::{name}");
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", &name, "--nocapture"]).envs([("SMELT_UI_ROW_AHEAD", "1"), ("SMELT_TEST_ALL_AHEAD", "1")]).output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && said.contains("1 passed"), "{name}: {said}\n{}", String::from_utf8_lossy(&out.stderr).lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
            said.lines().filter(|l| l.starts_with("SKIP")).for_each(|l| println!("{l}"));
            let rows: Vec<_> = said.lines().filter(|l| l.starts_with("KIND")).collect();
            rows.iter().for_each(|l| println!("AHEAD, FINAL SAID BY THE TEST: {l}"));
            assert!(rows.is_empty() || rows.iter().any(|l| l.contains("kick kick")), "{name}: nothing was laid ahead");
        }
    }

    /// iDroid's real word at the commit, and nobody else's: a dry row is laid ahead only where iDroid leaves its own copies out (`SMELT_SHARED_OWN_COPIES=1`), and not if the app itself writes a buffer in the same
    /// command buffer.
    #[cfg(feature = "own_copies")]
    #[test]
    fn a_dry_row_is_laid_ahead_on_idroid_s_own_word() {
        for own in ["1", "0"] {
            let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "uilive::tests::both_halves_of_a_row", "--nocapture"])
                .envs([("SMELT_UI_ROW_AHEAD", "1"), ("SMELT_TEST_ALL_AHEAD", "1"), ("SMELT_TEST_WORD", "idroid"), ("SMELT_SHARED_OWN_COPIES", own)]).output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            said.lines().filter(|l| l.starts_with("KIND iDroid") || l.starts_with("SKIP")).for_each(|l| println!("{l}"));
            assert!(out.status.success() && said.contains("1 passed"), "{own}: {said}\n{}", String::from_utf8_lossy(&out.stderr).lines().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"));
        }
    }

    /// How many rows a run may have is said by a switch, within a bound that no switch moves.
    #[cfg(feature = "rows")]
    #[test]
    fn a_run_has_as_many_rows_as_it_is_told_and_never_more_than_120() {
        assert_eq!([None, Some("80"), Some(" 120 "), Some("121"), Some("100000"), Some("0"), Some(""), Some("-1"), Some("many")].map(row::runs), [40, 80, 120, 120, 120, 0, 40, 40, 40]);
    }

    /// Each pass of a kind of row has the bytes that it was made of ahead held against those there when the row goes, twenty times and no more. A pass that Vulkan was too quick for in the first rows has all of its
    /// twenty still to come; another kind has its own.
    #[cfg(feature = "rows")]
    #[test]
    fn twenty_rows_of_a_kind_have_their_bytes_proved() {
        let kind = |n: u32| vec![("a".to_string(), vec![0], (n, 36), 80u64, false); 2];
        let mut rows = row::Rows::default();
        // The second pass is made ahead from the 16th row on.
        for n in 0..40 {
            let proves = rows.proves(&kind(1));
            assert_eq!(proves, [n < 20, n < 35], "{n}");
            let same: Vec<usize> = (0..2).filter(|&k| proves[k] && (k == 0 || n >= 15)).collect();
            rows.was_proved(&kind(1), &same);
        }
        assert_eq!(rows.proves(&kind(2)), [true, true]);
    }

    /// By what a row is measured before it goes: the making of its jobs, of each shape the slowest of its last eight, one after the other, and on top the most that one of the last four rows took beyond that. Once
    /// a row of its kind went, by the longest of the last four of those alone, up or down.
    #[cfg(feature = "rows")]
    #[test]
    fn a_row_s_forecast_is_a_sum_at_first_and_then_its_own_kind_s() {
        let mut t = row::Times::default();
        let jobs = |v: &[&str]| -> Vec<row::Wanted> { v.iter().map(|s| (s.to_string(), vec![0], (8, 8), 80, false)).collect() };
        let of = |t: &row::Times, v: &[&str], making: u64| t.forecast(&jobs(v), Some(making)).map(|f| f.0);
        assert_eq!(of(&t, &["a"], 7), Err(0));
        [900, 100, 200].into_iter().for_each(|us| t.job("a", us));
        t.job("b", 50);
        assert_eq!((of(&t, &["a", "b", "a"], 7), of(&t, &["a", "c"], 7), t.forecast(&jobs(&["a"]), None).unwrap().0), (Ok(1857), Err(1), 900));
        // What was long ago does not count for ever.
        (0..8).for_each(|_| t.job("a", 300));
        assert_eq!(of(&t, &["a", "b"], 100), Ok(450));
        // It took 1000 more: that counts for all others, and for its own kind what it took.
        t.held(&jobs(&["a", "b"]), Some(100), 1450);
        assert_eq!((of(&t, &["b"], 0), of(&t, &["a", "b"], 5000)), (Ok(1050), Ok(1450)));
        // Its kind gets faster, and the forecast with it once the slow one is out of the last four.
        for (us, want) in [(200, 1450), (210, 1450), (190, 1450), (180, 210)] { t.held(&jobs(&["a", "b"]), Some(100), us); assert_eq!(of(&t, &["a", "b"], 100), Ok(want), "{us}") }
        assert_eq!(of(&t, &["b"], 0), Ok(50), "none of the last four took more than its sum");
    }

    /// A copy that had to make its slot closed another for it and wrote all of its memory: neither counts for a row, which finds its slots with its programs in them.
    #[cfg(feature = "rows")]
    #[test]
    fn a_copy_that_made_its_slot_counts_without_it() {
        use uisession::lap;
        for new in [false, true] {
            uisession::begin();
            let of = |name: &'static str, ms: u64| { std::thread::sleep(Duration::from_millis(ms)); lap(name) };
            of("build", 30);
            of("slot", 60);
            if new { of("new-slot", 5) }
            of("write", 60);
            of("gpu", 4);
            let us = row::took();
            assert!(if new { (4000..60_000).contains(&us) } else { (124_000..250_000).contains(&us) }, "{new}: {us}");
        }
    }

    /// With a vertex program of ours in the pass, a turn draws beside Vulkan's picture only: also where the shape is proved, in place and dry, and the turn comes in Vulkan's stead. iOS's image
    /// is never mapped. And what such a pass shows proves nothing.
    #[cfg(feature = "turn")]
    #[test]
    fn a_turn_with_our_vertex_program_keeps_off_the_guests_image() {
        use crate::uishared::tests::{case, kicker};
        use offload::TurnKind::{After, Instead};
        struct Events;
        impl offload::TurnEvents for Events {
            fn wait_done(&self, _: Duration) -> Result<bool, String> { Ok(true) }
            fn leave_out(&self) { panic!("Vulkan's pass was left out") }
            fn go_on(&self) {}
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        assert_eq!([(false, None, false), (false, Some(3), false), (true, None, false), (false, Some(0), false), (false, None, true), (false, Some(3), true)].map(|(b, c, v)| proves(b, c, v)), [true, true, false, false, false, false]);
        for dry in [false, true] {
            let (Some(mut c), Some((_, found))) = (case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
            let Some(vert) = crate::uivert::tests::vert("5") else { return println!("SKIP: no library folder") };
            let p = Arc::new(crate::uivert::tests::live(&c.rec.pipelines[&9]));
            c.rec.pipelines.insert(9, p);
            let (k, seen) = kicker(&c.dir, &c.base, &c.sizes(), false);
            let settings = Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry, into: 9, half: false };
            let (mut exec, ui) = start_with(k, base().unwrap().1, found, settings, Pipes { vert: Some(vert), ..Pipes::default() }, None);
            let mut seq = 0;
            assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
            assert_eq!(ui.state().ours, Some([0].into()), "the pipeline has our vertex program");
            let plan = plan(&c.rec, sampled).unwrap();
            for proved in [false, true] {
                let mut s = ui.state();
                s.equal(&plan.shape, &[0], &[SHOWN]);
                (s.barred, s.barred_prints) = Default::default();
                // As if it had been proved, in place and dry.
                let key = in_place(&plan, &c.rec, &s.prints_of(&plan).unwrap());
                if proved { (s.equal_in_place, s.equal_dry) = ([key.clone()].into(), [key].into()) }
                drop(s);
                seen.lock().unwrap().order.clear();
                let turns = offload::Turns::new(Duration::from_secs(60), true);
                let mut rec = c.rec.clone();
                (rec.after, rec.before) = (None, None);
                rec.textures.values_mut().for_each(|t| t.late = None);
                let id: offload::TurnBufferId = Arc::new(0u8);
                seq += 1;
                let turn = turns.give(seq, &rec, (true, true), &id, &|| Ok(Arc::new(Events) as _), &|n, r, a| ui.turned(n, r, a)).unwrap();
                assert_eq!(turn.kind(), if proved { Instead } else { After });
                turn.cell().encoded();
                rec.turn = Some(turn);
                exec.try_pass(&PassView { record: Some(Arc::new(rec)), seq, width: 100, height: 36, format: 80, bytes_per_pixel: 4 }).unwrap();
                let until = Instant::now() + Duration::from_secs(60);
                while ui.state().turn != Turn::Idle { assert!(Instant::now() < until); std::thread::sleep(Duration::from_millis(5)); }
                let did = seen.lock().unwrap().order.join(" ");
                assert!(!did.contains("import 30"), "dry {dry}, proved {proved}: {did}");
                assert_eq!(did.contains("kick"), !proved, "beside Vulkan's picture alone: {did}");
                assert!(ui.state().over.is_none() && proved != ui.state().equal_in_place.is_empty());
            }
        }
    }

    /// A pass that states a size smaller than its target neither clears nor draws the rest. One that loads is a pass of the whole target whose draws are cut to the
    /// part; one that clears is a pass as large as the part. By copies only, and only with the switch; of a level, or larger than its target, never.
    #[cfg(feature = "turn")]
    #[test]
    fn a_pass_into_a_part_of_its_target_is_cut_to_it() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let mut rec = record(&p, 100, 36, vec![0x5a; 100 * 36 * 4]);
        // Its two draws reach 24 wide and 16 high; one more lies wholly outside, one reaches beyond the part on both sides.
        for scissor in [[20, 0, 16, 16], [0, 11, 100, 25], [8, 4, 50, 50]] {
            let draw = rec.cmds.last().unwrap().clone();
            rec.cmds.extend([RecCmd::Scissor(scissor), draw]);
        }
        let whole = plan(&rec, sampled).unwrap();
        assert!(whole.part.is_none() && whole.draws.len() == 5);
        rec.part = Some((12, 10));
        let of = |r: &PassRecord| plan(r, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1));
        let rects = |p: &Plan| p.draws.iter().map(|d| (d.scissor.x, d.scissor.y, d.scissor.w, d.scissor.h)).collect::<Vec<_>>();
        let cut = [(0, 0, 12, 10), (8, 0, 4, 10), (8, 4, 4, 6)];
        for (load, size) in [(LOAD, (100, 36)), (CLEAR, (12, 10)), (0, (12, 10))] {
            rec.colors[0].load = load;
            let q = of(&rec);
            assert_eq!(((q.width, q.height), q.part, rects(&q)), (size, Some((12, 10)), cut.to_vec()), "load action {load}");
            // Where a draw lies does not move: only what it may reach.
            assert!(q.draws.iter().all(|d| d.viewport == (100, 36)) && q.shape.ends_with(" part"), "{}", q.shape);
            assert_eq!(without_parts(&q, false).map_err(|n| n.0), Err("ui-part".into()));
            assert!(without_parts(&q, true).is_ok() && without_parts(&whole, false).is_ok());
            for (what, copies) in [(crate::turn::Use::Compare, true), (crate::turn::Use::Over, true), (crate::turn::Use::Instead, false)] {
                assert_eq!(crate::turn::wanted(&rec, &q, what, copies).map_err(|n| n.0), Err("turn-part".into()));
            }
        }
        // Without a scissor a draw reaches as far as the part.
        rec.colors[0].load = LOAD;
        let mut bare = rec.clone();
        bare.cmds.retain(|c| !matches!(c, RecCmd::Scissor(_)));
        assert_eq!(rects(&of(&bare)), [(0, 0, 12, 10); 5]);
        let class = |change: &dyn Fn(&mut PassRecord)| { let mut r = rec.clone(); change(&mut r); plan(&r, sampled).map_err(|n| n.0).err().unwrap_or_default() };
        assert_eq!(class(&|r| r.part = Some((101, 10))), "ui-part");
        assert_eq!(class(&|r| r.part = Some((12, 0))), "ui-part");
        assert_eq!(class(&|r| { r.level = 1; r.colors[0].load = CLEAR; r.textures.get_mut(&1).unwrap().mipmap_level_count = 2 }), if cfg!(feature = "levels") { "ui-part" } else { "" });
        #[cfg(feature = "depth")]
        assert_eq!(class(&|r| r.depth = Some(offload::RecDepth { texture: 2, level: 0, slice: 0, load: CLEAR, store: 0, clear: 0 })), "ui-part");
        // With `SMELT_UI_HALF=also` the run is for all; else for what it names.
        assert_eq!([(false, false, false, false), (false, false, false, true), (false, true, false, true), (true, false, true, false), (false, true, true, false)].map(|(l, h, m, a)| beside_the_run(l, h, m, a)),
            [false, true, false, false, true]);
    }

    /// Both kinds through the worker, on a GPU that draws nothing: of a part that loads the whole target is compared, the rest too; of one that clears the part alone.
    #[cfg(feature = "turn")]
    #[test]
    fn a_part_that_loads_is_compared_whole_and_one_that_clears_in_its_part() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        PART_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        let p = Arc::new(RecPipeline { colors: vec![(0, 80), (1, 115), (2, 55)], ..(*p).clone() });
        let (w, h) = (64u64, 48u64);
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let settings = Settings { most: 9, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false };
        let (mut exec, ui) = start_with(kicker, base, found, settings, Pipes::default(), Some(Reload(BTreeMap::from([((80, 2), vec![2; 18])]))));
        ui.state().equal_clears = [1, 0];
        let pass = |load: u64, after: Vec<u8>, before: Option<&[u8]>| {
            let mut r = record(&p, w, h, after);
            r.textures.insert(4, texture(55, w, h));
            r.colors = [(0, 1, load, 1), (1, 2, 0, 0), (2, 4, 0, 0)].map(|(index, texture, load, store)| RecAttachment { index, texture, load, store, clear: [0; 4] }).to_vec();
            r.before = before.map(|b| late(b.to_vec(), 4 * w as usize));
            r.part = Some((20, 10));
            r
        };
        let mut seq = 0;
        let counts = |ui: &Ui| { let s = ui.state(); (s.counts.submitted, s.counts.equal, s.counts.different, s.over.clone()) };
        let earlier: Vec<u8> = (0..4 * w * h).map(|i| (i % 251) as u8).collect();
        assert_eq!(offer(&mut exec, &mut seq, &pass(LOAD, earlier.clone(), Some(&earlier))), Ok(None));
        assert_eq!(counts(&ui), (1, 1, 0, None));
        // The last pixel, far outside the part.
        let mut other = earlier.clone();
        *other.last_mut().unwrap() ^= 1;
        assert_eq!(offer(&mut exec, &mut seq, &pass(LOAD, other, Some(&earlier))), Ok(None));
        assert_eq!(counts(&ui), (2, 1, 1, None));
        // The fill in the part, anything else around it.
        let at = |x: u64, y: u64| ((y * w + x) * 4) as usize;
        let mut after = earlier.clone();
        for y in 0..10 { after[at(0, y)..at(20, y)].fill(crate::iosgpu::UNWRITTEN) }
        assert_eq!(offer(&mut exec, &mut seq, &pass(CLEAR, after.clone(), None)), Ok(None));
        assert_eq!(counts(&ui), (3, 2, 1, None));
        after[at(19, 9)] ^= 1;
        assert_eq!(offer(&mut exec, &mut seq, &pass(CLEAR, after, None)), Ok(None));
        assert_eq!(counts(&ui), (4, 2, 2, None));
    }

    /// A proof is of the pass's very pipelines: a sibling of the same names has none by it, nor a pass of which one pipeline alone was equal, nor one that is
    /// placed anew or was never whole. Dropped pipelines take every proof with them; what came out different stays barred.
    #[cfg(feature = "turn")]
    #[test]
    fn a_proof_is_of_the_very_pipelines() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let rec = record(&p, 100, 36, vec![0x5a; 100 * 36 * 4]);
        let one = plan(&rec, sampled).unwrap();
        // The same functions by name, with another constant.
        let mut q = (*p).clone();
        q.vertex = Arc::new(RecFn { constants: vec![(9, 1, vec![1])], ..(*p.vertex).clone() });
        let q = Arc::new(q);
        let sibling = Plan { pipelines: vec![q.clone()], ..one.clone() };
        let both = Plan { pipelines: vec![p.clone(), q.clone(), p.clone()], ..one.clone() };
        assert_eq!(one.shape, sibling.shape);
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 9, each: 99, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: false, into: 9, half: false }, sampled, to);
        let mut s = ui.state();
        let (a, b) = ([1; 32], [2; 32]);
        s.compiles = vec![(p.clone(), Compile::Done(0)), (q.clone(), Compile::Done(1))];
        s.prints = vec![Some(a), Some(b)];
        s.equal(&one.shape, &[0], &[SHOWN]);
        assert_eq!([&one, &sibling, &both].map(|p| s.proved_by_copies(p)), [true, false, false]);
        // Different in another shape: whatever comes out equal after that, the pipeline is proved no more.
        s.bar("some other shape", &[0]);
        s.equal(&one.shape, &[0], &[SHOWN]);
        assert!(!s.proved_by_copies(&one) && s.barred(&one) && s.barred(&both) && !s.barred(&sibling));
        // It gets no more than a few submits then.
        s.shapes.insert(one.shape.clone(), BARRED_EACH);
        assert!(!ui.turn(&mut s, 1, &one, true));
        assert_eq!((s.counts.enough, s.turn == Turn::Idle), (1, true));
        assert!(ui.turn(&mut s, 1, &sibling, true));
        s.turn = Turn::Idle;
        s.barred_prints.clear();
        assert!(s.proved_by_copies(&one) && !s.barred(&one));
        assert_eq!(s.prints_of(&both), Some(vec![a, b]), "each once");
        let keys = [&one, &sibling, &both].map(|p| in_place(p, &rec, &s.prints_of(p).unwrap()));
        assert!(keys[0] != keys[1] && keys[0] != keys[2] && keys[1] != keys[2]);
        assert_ne!(in_place(&one, &rec, &[a]), in_place(&one, &rec, &[b]), "the same pipeline, placed otherwise");
        // A block that is not where it was placed, and one that is being made.
        s.prints[0] = None;
        assert!(!s.proved_by_copies(&one) && s.prints_of(&one).is_none());
        (s.prints[0], s.compiles[0].1) = (Some(a), Compile::Asked(0));
        assert!(!s.proved_by_copies(&one));
        s.compiles[0].1 = Compile::Done(0);
        assert!(s.proved_by_copies(&one));
        (s.equal_in_place, s.equal_dry) = ([keys[0].clone()].into(), [keys[0].clone()].into());
        s.bar("another clear", &[1]);
        s.shapes.insert(one.shape.clone(), 9);
        s.forget();
        assert!(s.shapes.is_empty() && s.barred_prints == [b].into());
        assert!(!s.proved_by_copies(&one) && s.equal_in_place.is_empty() && s.equal_dry.is_empty());
        assert_eq!((s.barred.len(), s.turns.forgotten), (2, 1));
    }

    /// A shape that had its submits is still drawn for a pipeline no equal picture has shown, a few times, by copies alone; not for one that is barred, rests, was
    /// refused, or is the vendor's where the run is for ours. With turns and without.
    #[test]
    fn a_full_shape_is_drawn_for_a_pipeline_not_shown_yet() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let one = plan(&record(&p, 100, 36, vec![0x5a; 100 * 36 * 4]), sampled).unwrap();
        let other = |n: u8| { let mut q = (*p).clone(); q.vertex = Arc::new(RecFn { constants: vec![(9, 1, vec![n])], ..(*p.vertex).clone() }); Arc::new(q) };
        let (q, r) = (other(1), other(2));
        let [sibling, third] = [&q, &r].map(|q| Plan { pipelines: vec![q.clone()], ..one.clone() });
        for turns in [None, Some(true)] {
            let (to, from) = std::sync::mpsc::channel();
            let ui = Ui::new(Settings { most: 99, each: 1, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: turns, dry: false, into: 9, half: false }, sampled, to);
            let mut s = ui.state();
            s.compiles = vec![(p.clone(), Compile::Done(0)), (q.clone(), Compile::Done(1))];
            s.prints = vec![Some([1; 32]), Some([2; 32])];
            let asks = |s: &mut State, p: &Plan| { let yes = ui.turn(s, 1, p, true); s.turn = Turn::Idle; yes };
            assert!(asks(&mut s, &one));
            assert_eq!(s.submitted(&one.shape, &[0], 1), (1, false));
            s.equal(&one.shape, &[0], &[(true, true)]);
            assert!(!asks(&mut s, &one) && s.counts.enough == 1, "it was shown");
            // One that others kept from being drawn; what one run is for; barred; resting.
            assert!(asks(&mut s, &sibling));
            s.ours = Some([0].into());
            assert!(!asks(&mut s, &sibling), "the vendor's");
            s.ours = Some([1].into());
            assert!(asks(&mut s, &sibling));
            s.ours = None;
            s.barred_prints = [[2; 32]].into();
            assert!(!asks(&mut s, &sibling), "barred");
            s.barred_prints.clear();
            s.nothing_new(&[1]);
            assert!(!asks(&mut s, &sibling), "it rests");
            s.vain.clear();
            // A pass asked for that is never submitted uses up nothing; a submit does.
            for n in 0..UNPROVED_EXTRA {
                assert!(asks(&mut s, &sibling) && asks(&mut s, &sibling));
                assert_eq!(s.submitted(&one.shape, &[1], 1), (2 + n, true));
            }
            assert!(!asks(&mut s, &sibling), "no more than {UNPROVED_EXTRA}");
            // One not made yet is asked for once, and leads to no submit; one that cannot be made is not.
            let waiting = s.counts.waiting;
            assert!(!asks(&mut s, &third) && !asks(&mut s, &third));
            assert_eq!((s.counts.waiting, from.try_iter().filter(|m| matches!(m, Message::Compile(_))).count()), (waiting + 2, 1));
            let enough = s.counts.enough;
            s.compiles[2].1 = Compile::Refused(No("ui-compile".into(), "no".into()));
            assert!(!asks(&mut s, &third) && s.counts.enough == enough + 1 && s.counts.refused.is_empty());
            // An equal picture ends it before that; pipelines placed anew begin again.
            s.extra.clear();
            assert!(asks(&mut s, &sibling));
            s.equal(&one.shape, &[1], &[(true, false)]);
            assert!(!asks(&mut s, &sibling), "it was shown");
            s.extra.insert([2; 32], UNPROVED_EXTRA);
            s.forget();
            assert!(s.extra.is_empty() && s.shapes.is_empty());
        }
    }

    /// A pipeline is proved by a picture only if a pixel changed where its draws reach, and by a pixel of its own only where no other's do. Pictures that prove
    /// nothing new are not asked for without end.
    #[cfg(feature = "turn")]
    #[test]
    fn a_pipeline_that_shows_nothing_is_not_proved() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let mut one = plan(&record(&p, 100, 36, vec![]), sampled).unwrap();
        let q = Arc::new(RecPipeline { write_masks: vec![(0, 7)], ..(*p).clone() });
        one.pipelines = vec![p.clone(), q.clone()];
        let first = one.draws[0].clone();
        let draw = |pipe: usize, x: u32, y: u32, w: u32, h: u32| { let mut d = first.clone(); (d.pipe, d.scissor) = (pipe, Rect { x, y, w, h }); d };
        // The first everywhere, the second (its scissor past the edge) in the last ten columns of rows 30 to 35.
        one.draws = vec![draw(0, 0, 0, 100, 36), draw(1, 90, 30, 50, 6)];
        let pixels = |of: Vec<(usize, usize)>| move |i: usize| of.contains(&(i % 100, i / 100));
        assert_eq!(shown(&one, &pixels(vec![])), [(false, false); 2]);
        assert_eq!(shown(&one, &pixels(vec![(89, 30), (90, 29)])), [(true, true), (false, false)]);
        assert_eq!(shown(&one, &pixels(vec![(99, 35)])), [(true, false), (true, false)]);
        assert_eq!(shown(&one, &pixels(vec![(0, 0), (90, 30)])), [(true, true), (true, false)]);
        // Two draws of one pipeline over each other are one pipeline's; a draw of nothing reaches nothing.
        one.draws = vec![draw(0, 0, 0, 100, 36), draw(0, 0, 0, 50, 36), draw(1, 0, 0, 100, 36)];
        one.draws[2].instances = 0;
        assert_eq!(shown(&one, &pixels(vec![(3, 3)])), [(true, true), (false, false)]);

        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 99, each: 99, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: false, into: 9, half: false }, sampled, to);
        let mut s = ui.state();
        s.compiles = vec![(p, Compile::Done(0)), (q, Compile::Done(1))];
        s.prints = vec![Some([1; 32]), Some([2; 32])];
        s.equal(&one.shape, &[0, 1], &[(true, true), (false, false)]);
        assert!(!s.proved_by_copies(&one) && !s.rests(&one), "it proved the first");
        for rest in [8, 16, 32, 64, 128, 256, 512, 512, 512] {
            s.equal(&one.shape, &[0, 1], &[(true, true), (false, false)]);
            assert!(!s.proved_by_copies(&one));
            s.counts.seen += rest - 1;
            assert!(s.rests(&one), "{rest}");
            s.counts.seen += 1;
            assert!(!s.rests(&one), "never for good");
        }
        s.nothing_new(&[0, 1]);
        assert!(s.rests(&one));
        assert_eq!(s.proofs(), "pipelines proved by copies 1, 1 of them by a pixel no other's draws reach; barred 0");
        s.equal(&one.shape, &[0, 1], &[(true, false), (true, false)]);
        assert!(s.proved_by_copies(&one) && !s.rests(&one));
        assert_eq!(s.proofs(), "pipelines proved by copies 2, 1 of them by a pixel no other's draws reach; barred 0");
    }

    /// The pipelines that make room are placed anew when they come back, maybe at the same address with the same words: only a new equal picture proves them.
    #[cfg(feature = "turn")]
    #[test]
    fn what_made_room_has_to_be_equal_again() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let settings = Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: false, into: 9, half: false };
        let (mut w, ui, _from) = worker(kicker, base, settings, Pipes::default(), None, Box::new(move |_| Ok(found.clone())));
        let one = plan(&record(&p, 100, 36, vec![]), sampled).unwrap();
        // As the worker's loop does.
        let compile = |w: &mut Worker| {
            let i = w.compile(&p).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1));
            ui.state().compiles.push((p.clone(), Compile::Done(i)));
            i
        };
        assert_eq!(compile(&mut w), 0);
        assert_eq!(w.pipes.print(&w.made[0]), ui.state().prints[0]);
        assert!(ui.state().prints[0].is_some() && !ui.state().proved_by_copies(&one));
        {
            // A program that is not as it was placed is noticed the first time, and later as soon as any program was placed: placing is what once damaged one (step3h).
            let print = ui.state().prints[0].unwrap();
            let spoil = |w: &mut Worker| w.pipes.programs.blocks[0].1[0] ^= 1;
            spoil(&mut w);
            assert!(!w.still_placed(0, print) && !w.still_placed(0, print), "a no is not kept");
            spoil(&mut w);
            assert!(w.still_placed(0, print) && w.still_placed(0, print));
            let place = |w: &mut Worker| { let like = w.made[0].compiled.places[0]; w.pipes.programs.place(like, vec![1, 2, 3, 4]).unwrap() };
            let stamp = w.pipes.programs.stamp;
            place(&mut w);
            assert!(w.pipes.programs.stamp != stamp && w.still_placed(0, print));
            spoil(&mut w);
            place(&mut w);
            assert!(!w.still_placed(0, print), "noticed with the next program that is placed");
            spoil(&mut w);
            assert!(w.still_placed(0, print));
        }
        ui.state().equal(&one.shape, &[0], &[SHOWN]);
        ui.state().equal_in_place.insert("x".into());
        assert!(ui.state().proved_by_copies(&one));
        w.make_room();
        {
            let mut s = ui.state();
            assert!(s.prints == [None] && s.compiles.is_empty() && s.equal_prints.is_empty() && s.equal_in_place.is_empty() && s.turns.forgotten == 1);
            // A picture that is compared only now says nothing of what comes next.
            s.equal(&one.shape, &[0], &[SHOWN]);
            assert!(s.equal_prints.is_empty());
        }
        assert_eq!(compile(&mut w), 1);
        assert!(ui.state().prints[1].is_some() && !ui.state().proved_by_copies(&one));
        ui.state().equal(&one.shape, &[1], &[SHOWN]);
        assert!(ui.state().proved_by_copies(&one));
    }

    /// A turn to compare a pass that loads needs a copy of what it loads, made as it begins: the first such pass asks for it, so that the next of
    /// its size gets the turn; and only while the shape has submits left.
    #[cfg(feature = "turn")]
    #[test]
    fn a_turn_for_a_pass_that_loads_asks_for_what_it_loads() {
        use crate::uishared::tests::{case, kicker};
        let (Some(mut c), Some((_, found))) = (case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (k, _) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let settings = Settings { most: 9, each: 2, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(false), dry: false, into: 9, half: false };
        let (mut exec, ui) = start(k, base().unwrap().1, found, settings);
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
        c.load();
        let shape = plan(&c.rec, sampled).unwrap().shape;
        ui.state().equal(&shape, &[0], &[SHOWN]);
        ui.state().equal_clears[0] = 1;
        c.rec.before = None;
        assert!(!ui.before(100, 36, 80));
        assert_eq!(ui.turned(9000, &c.rec, false), None);
        assert!(!ui.after(9000, &c.rec), "no copies after it: it is a turn's");
        assert!(ui.before(100, 36, 80) && !ui.before(780, 1740, 80));
        assert!(!ui.state().counts.refused.contains_key("turn-load"));
        c.rec.before = c.rec.after.clone();
        assert_eq!(ui.turned(9001, &c.rec, false), Some(offload::TurnKind::After));
        assert!(!ui.before(100, 36, 80), "asked for once a turn");
        let mut s = ui.state();
        s.turn = Turn::Idle;
        s.shapes.insert(shape, 2);
        drop(s);
        c.rec.before = None;
        assert_eq!(ui.turned(9002, &c.rec, false), None);
        assert!(!ui.before(100, 36, 80), "nothing is left to compare");
    }

    /// Passes of different sizes that load, in turn in every frame, as iOS's screens have them: each asks for a copy of what it loads, and none takes another's place. In
    /// step3i two did, and of 13,000 passes that waited not one was drawn. By copies, and once their shape is proved, in turns.
    #[cfg(feature = "turn")]
    #[test]
    fn passes_that_load_do_not_starve_each_other() {
        use crate::uishared::tests::case;
        let mut passes = Vec::new();
        for (w, h, row) in [(100, 36, 128), (300, 300, 320), (780, 1740, 800)] {
            let Some(mut c) = case(w, h, row) else { return println!("SKIP: no pm4 or grabs") };
            c.load();
            passes.push(c.rec);
        }
        for proved in [false, true] {
            let (to, _from) = std::sync::mpsc::channel();
            let ui = Ui::new(Settings { most: 99, each: 99, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false }, sampled, to);
            {
                let mut s = ui.state();
                s.compiles = vec![(passes[0].pipelines[&9].clone(), Compile::Done(0))];
                s.prints = vec![Some([1; 32])];
                s.equal_clears[0] = 1;
                if proved {
                    s.equal_shapes.insert(plan(&passes[0], sampled).unwrap().shape);
                    s.equal_prints.insert([1; 32]);
                }
            }
            let (mut seq, mut drawn) = (0, [0; 3]);
            for _ in 0..8 {
                for (k, r) in passes.iter_mut().enumerate() {
                    seq += 1;
                    // As the runtime does it: asked as the pass begins, and at its end.
                    let (w, h) = (r.textures[&1].width, r.textures[&1].height);
                    r.before = if ui.before(w, h, 80) { r.after.clone() } else { None };
                    if ui.turned(seq, r, false).is_some() || ui.after(seq, r) {
                        drawn[k] += 1;
                        // Its work is done by the time the next one comes.
                        ui.state().turn = Turn::Idle;
                    }
                }
            }
            assert!(drawn.iter().all(|&n| n >= 2), "proved {proved}: {drawn:?}, {:?}", ui.state().counts);
        }
    }

    /// A pass that had its turn and never came to our thread (step4e: the executor's queue was full) takes nobody else's: what a pass loads is copied for the next one, which is drawn.
    #[cfg(feature = "turn")]
    #[test]
    fn a_turn_nobody_took_is_given_back() {
        use crate::uishared::tests::case;
        let Some(mut c) = case(100, 36, 128) else { return println!("SKIP: no pm4 or grabs") };
        c.load();
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 99, each: 99, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false }, sampled, to);
        {
            let mut s = ui.state();
            s.compiles = vec![(c.rec.pipelines[&9].clone(), Compile::Done(0))];
            s.prints = vec![Some([1; 32])];
            s.equal_clears[0] = 1;
        }
        let after = c.rec.after.clone();
        let mut pass = |seq: u64| { c.rec.before = if ui.before(100, 36, 80) { after.clone() } else { None }; ui.turned(seq, &c.rec, false).is_some() || ui.after(seq, &c.rec) };
        assert!(!pass(1) && pass(2), "the first asks, the second is copied");
        // Its record is lost on the way. While it may still come, nothing else goes.
        assert!(!pass(3) && !pass(4));
        ui.state().turn = Turn::Given(2, Instant::now().checked_sub(Duration::from_secs(3)).unwrap());
        assert!((5..=8).any(&mut pass), "{:?}", ui.state().turn);
    }

    /// However a turn ends, before our thread took it or after, our state is free again, and Vulkan goes on. Through the real thread, with iDroid's own turns.
    #[cfg(feature = "turn")]
    #[test]
    fn every_end_of_a_turn_gives_it_back() {
        use crate::uishared::tests::{case, kicker};
        use std::sync::atomic::{AtomicBool, Ordering};
        /// How long Vulkan takes to come: at once, never, or not at all, for the device is gone.
        struct Events(Result<bool, String>, AtomicBool);
        impl offload::TurnEvents for Events {
            fn wait_done(&self, most: Duration) -> Result<bool, String> {
                if self.0 == Ok(false) { std::thread::sleep(most.min(Duration::from_millis(20))) }
                self.0.clone()
            }
            fn leave_out(&self) {}
            fn go_on(&self) { self.1.store(true, Ordering::SeqCst) }
            fn as_any(&self) -> &dyn std::any::Any { self }
        }
        let (Some(c), Some((_, found))) = (case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (k, _) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let settings = Settings { most: 99, each: 99, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
        let (mut exec, ui) = start(k, base().unwrap().1, found, settings);
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
        let shape = plan(&c.rec, sampled).unwrap().shape;
        let old = || Instant::now().checked_sub(GIVEN_FOR + Duration::from_millis(10)).unwrap();
        let idle = |what: &str| {
            let until = Instant::now() + Duration::from_secs(30);
            while ui.state().turn != Turn::Idle { assert!(Instant::now() < until, "{what}: {:?}", ui.state().turn); std::thread::sleep(Duration::from_millis(2)); }
            assert!(!ui.state().vulkan_waits && ui.state().over.is_none(), "{what}: {:?}", ui.state().over);
        };
        for (round, what) in ["comes", "never comes", "fails", "its buffer ends", "refused by the hook", "never handed over", "comes too late", "taken twice"].into_iter().cycle().take(16).enumerate() {
            {
                let mut s = ui.state();
                (s.barred, s.barred_prints) = Default::default();
                s.equal(&shape, &[0], &[SHOWN]);
            }
            seq += 1;
            let events = Arc::new(Events(match what { "never comes" => Ok(false), "fails" => Err("gone".into()), _ => Ok(true) }, AtomicBool::new(false)));
            let turns = offload::Turns::new(Duration::from_millis(if what == "never comes" { 300 } else { 60_000 }), true);
            let mut rec = c.rec.clone();
            (rec.after, rec.before) = (None, None);
            rec.textures.values_mut().for_each(|t| t.late = None);
            let id: offload::TurnBufferId = Arc::new(0u8);
            let turn = turns.give(seq, &rec, (true, true), &id, &|| Ok(events.clone() as _), &|n, r, a| ui.turned(n, r, a)).unwrap_or_else(|| panic!("round {round}, {what}: no turn, {:?}", ui.state().turn));
            assert!(matches!(ui.state().turn, Turn::Given(n, _) if n == seq));
            let view = |rec: PassRecord| PassView { record: Some(Arc::new(rec)), seq, width: 100, height: 36, format: 80, bytes_per_pixel: 4 };
            let back = ui.state().taken_back;
            match what {
                // iDroid asked, and then had none to give: it comes back with the same pass.
                "refused by the hook" => { drop(turn); ui.after(seq, &c.rec); }
                "never handed over" | "comes too late" => {
                    turn.cell().encoded();
                    ui.state().turn = Turn::Given(seq, old());
                    assert!(ui.state().turn == Turn::Idle && ui.state().taken_back == back + 1, "{what}");
                    if what == "comes too late" {
                        rec.turn = Some(turn);
                        exec.try_pass(&view(rec)).unwrap();
                        assert!(ui.state().turn == Turn::Idle);
                    } else { drop(turn) }
                }
                _ => {
                    turn.cell().encoded();
                    if what == "its buffer ends" { turn.cell().fail("its command buffer ended") }
                    rec.turn = Some(turn);
                    let view = view(rec);
                    exec.try_pass(&view).unwrap();
                    if what == "taken twice" { exec.try_pass(&view).unwrap(); }
                }
            }
            idle(what);
            if what != "refused by the hook" {
                let until = Instant::now() + Duration::from_secs(30);
                while !events.1.load(Ordering::SeqCst) { assert!(Instant::now() < until, "{what}: Vulkan still waits"); std::thread::sleep(Duration::from_millis(2)); }
            }
        }
    }

    /// Passes that end, are handed over, lost, finished and come too late in any order: a turn is never out for longer than its time, and every pass is drawn again and again.
    #[cfg(feature = "turn")]
    #[test]
    fn no_order_of_events_keeps_a_turn() {
        use crate::uishared::tests::case;
        let mut passes = Vec::new();
        for (w, h, row, load) in [(100, 36, 128, true), (300, 300, 320, true), (100, 36, 128, false)] {
            let Some(mut c) = case(w, h, row) else { return println!("SKIP: no pm4 or grabs") };
            if load { c.load() }
            passes.push(c.rec);
        }
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut any = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        for run in 0..20 {
            let (to, from) = std::sync::mpsc::channel();
            let ui = Arc::new(Ui::new(Settings { most: 9999, each: 9999, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false }, sampled, to));
            let mut exec = UiExec(ui.clone());
            {
                let mut s = ui.state();
                s.compiles = vec![(passes[0].pipelines[&9].clone(), Compile::Done(0))];
                s.prints = vec![Some([1; 32])];
                s.equal_clears[0] = 1;
            }
            // What was given and is still on its way, and whether our thread has one.
            let (mut out, mut working, mut drawn): (Vec<(u64, usize)>, bool, [u32; 3]) = (vec![], false, [0; 3]);
            for step in 0..600u64 {
                match any(8) {
                    0..4 => {
                        let k = any(3) as usize;
                        let r = &mut passes[k];
                        let (w, h) = (r.textures[&1].width, r.textures[&1].height);
                        r.before = if r.colors[0].load == LOAD && ui.before(w, h, 80) { r.after.clone() } else { None };
                        if ui.after(step, r) {
                            assert!(!working, "run {run}, step {step}: two at once");
                            out.push((step, k));
                        }
                    }
                    // Handed over: maybe one that was taken back meanwhile.
                    4 | 5 if !out.is_empty() => {
                        let (seq, k) = out.remove(any(out.len() as u64) as usize);
                        let mine = matches!(ui.state().turn, Turn::Given(n, _) if n == seq);
                        exec.try_pass(&PassView { record: Some(Arc::new(passes[k].clone())), seq, width: 100, height: 36, format: 80, bytes_per_pixel: 4 }).unwrap();
                        if mine {
                            assert!(ui.state().turn == Turn::Taken && matches!(from.recv_timeout(Duration::from_secs(30)), Ok(Message::Pass(_))));
                            (working, drawn[k]) = (true, drawn[k] + 1);
                        }
                    }
                    // Our thread is done with it, as `Worker::run`.
                    6 if working => { ui.state().turn = Turn::Idle; working = false; }
                    // Time goes by; or a pass is lost.
                    7 => {
                        let mut s = ui.state();
                        if let Turn::Given(n, at) = s.turn { s.turn = Turn::Given(n, at.checked_sub(GIVEN_FOR * 2).unwrap()) }
                        drop(s);
                        assert!(!matches!(ui.state().turn, Turn::Given(..)), "run {run}, step {step}");
                        if any(2) == 0 { out.clear() }
                    }
                    _ => {}
                }
            }
            assert!(drawn.iter().all(|&n| n >= 3), "run {run}: {drawn:?}, {:?}", ui.state().counts);
        }
    }

    /// Pictures of one colour prove nothing (step3i's first screen), so the pass is drawn again until one says something: soon at first, then more rarely, and never not at all.
    /// Through the thread, as they come.
    #[cfg(feature = "turn")]
    #[test]
    fn a_picture_that_says_nothing_is_asked_for_again() {
        use crate::uishared::tests::{case, kicker};
        let (Some(c), Some((_, found))) = (case(100, 36, 128), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (k, _) = kicker(&c.dir, &c.base, &c.sizes(), false);
        let settings = Settings { most: 9, each: 9, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: Some(true), dry: true, into: 0, half: false };
        let (mut exec, ui) = start(k, base().unwrap().1, found, settings);
        let (mut seq, mut at) = (0, Vec::new());
        for n in 1..=4 {
            assert_eq!(offer(&mut exec, &mut seq, &c.rec), Ok(None));
            let s = ui.state();
            assert_eq!((s.counts.equal, s.equal_shapes.len(), s.equal_prints.len()), (n, 0, 0), "one colour");
            at.push(s.counts.seen);
        }
        assert_eq!(at.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), [8, 16, 32], "passes from one to the next");
    }

    /// A run in which passes wait and none is drawn says so after 2,000, and again after as many; a submit begins the count anew. Nothing is asked for of a pass into a deeper
    /// level, of which the runtime copies nothing.
    #[test]
    fn a_standstill_has_a_name() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let (to, _from) = std::sync::mpsc::channel();
        let ui = Ui::new(Settings { most: 99, each: 99, load: true, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 0, half: false }, sampled, to);
        let load = Plan { load: true, ..plan(&record(&p, 100, 36, vec![]), sampled).unwrap() };
        let mut s = ui.state();
        (s.compiles, s.equal_clears[0]) = (vec![(p.clone(), Compile::Done(0))], 1);
        assert!(!ui.turn(&mut s, 1, &Plan { level: 1, ..load.clone() }, false) && s.before.is_empty() && s.counts.waiting == 1);
        let mut pass = |s: &mut State| { s.counts.seen += 1; assert!(!ui.turn(s, 1, &load, false)); s.stands() };
        for round in 1..=2 {
            assert!((1..STANDS).all(|_| pass(&mut s).is_none()));
            let l = pass(&mut s).unwrap();
            assert!(l.starts_with(&format!("STANDSTILL: no submit for {} passes, {} of them waited; copies asked for 1, 100x36 format 80 for ", round * STANDS, round * STANDS + 1)), "{l}");
        }
        s.counts.submitted += 1;
        assert!((0..STANDS).all(|_| pass(&mut s).is_none()));
        assert!(pass(&mut s).unwrap().starts_with("STANDSTILL: no submit for 2000 passes, 2000 of them waited"));
        // Nobody waits: nothing stands still.
        s.counts.submitted += 1;
        assert!((0..3 * STANDS).all(|_| { s.counts.seen += 1; s.stands().is_none() }));
    }

    /// A device that fails ends it: no second submit, and the hook hears of it.
    #[test]
    fn a_fault_after_the_submit_is_the_last() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (mut kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        kicker.exec = Arc::new(crate::pvrexec::PvrExecutor::new(Box::new(|| Err("gone".into())), dir, Default::default(), region()));
        let (mut exec, ui) = start(kicker, base, found, Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false });
        let mut seq = 0;
        let r = record(&p, 64, 48, vec![0x5a; 64 * 48 * 4]);
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        {
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.fault), (1, true));
        }
        assert!(!ui.after(500, &r));
        let v = PassView { record: Some(Arc::new(r)), seq: 501, width: 64, height: 48, format: 80, bytes_per_pixel: 4 };
        assert!(exec.try_pass(&v).unwrap_err().contains("gone"));
    }

    /// `r`'s texture 3 as a BGRA8 one of 64x48 with 4 levels, its copy of all of them or of the first alone, under a sampler that reads levels.
    fn with_levels(r: &mut PassRecord, all: bool) -> Vec<u8> {
        let n = uimips::rows_bytes(64, 48, if all { 4 } else { 1 }, 4) as u32;
        let rows: Vec<u8> = (0..n / 4).flat_map(|i| (i * 0x0001_0203 + 0x55).to_le_bytes()).collect();
        let t = r.textures.get_mut(&3).unwrap();
        (*t, t.mipmap_level_count) = (texture(80, 64, 48), 4);
        t.late = Some(late(rows.clone(), 256));
        for c in &mut r.cmds {
            if let RecCmd::FragmentSampler { filters, .. } = c { *filters = Some([1, 1, 2]) }
        }
        rows
    }

    /// A texture with levels goes into the job in the vendor's layout, its entry beside it, and the job passes the check. A copy of level 0 alone is no
    /// picture of it: that pass is refused before a submit, and none like it is asked for again.
    #[test]
    fn a_pass_that_reads_levels() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let dump = std::env::temp_dir().join(format!("smelt-ui-levels-{}", std::process::id()));
        let (mut exec, ui) = start(kicker, base, found, Settings { most: 9, each: 9, load: false, dump: Some(dump.clone()), triangles: (0, 1000), from: 0, mips: true, turn: None, dry: false, into: 9, half: false });
        let mut r = record(&p, 64, 48, vec![0x5a; 64 * 48 * 4]);
        let rows = with_levels(&mut r, true);
        let q = plan(&r, sampled).unwrap();
        assert_eq!((q.levels.clone(), q.shape.ends_with(" levels")), (vec![4], true));
        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        {
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.equal), (1, 1), "{:?}", s.counts);
        }
        // The dumped job: one entry of ours, and at its address the placed texels.
        let s = Snapshot::load_tri(&dump.join("first")).unwrap();
        let rd = |a: u64, n: usize| s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec()).unwrap();
        let e = rd(0xf0_4001_0040, 8);
        let va = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
        assert_eq!(e, uimips::entry(80, va, 64, 48, "rgba", 4, 0, 4).unwrap());
        let want: Vec<u32> = uimips::place(&rows, 64, 48, 4, 4).unwrap().as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
        assert_eq!(rd(va, want.len()), want);
        std::fs::remove_dir_all(&dump).unwrap();

        // Once a clear came out equal, a run for levels takes no other pass.
        ui.state().equal_clears = [1, 0];
        let plain = plan(&record(&p, 64, 48, vec![]), sampled).unwrap();
        assert!(!ui.turn(&mut ui.state(), 900, &plain, false));
        assert_eq!(ui.state().counts.enough, 1);

        let mut r = record(&p, 64, 48, vec![0x5a; 64 * 48 * 4]);
        with_levels(&mut r, false);
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        assert!(!ui.after(901, &r));
        let s = ui.state();
        assert_eq!((s.counts.submitted, s.one_level, s.counts.refused["ui-mipmaps"].clone()), (1, true, (2, ONE_LEVEL.to_string())));
    }

    /// iOS's blur: level 2 of a chain drawn from the level before, the target's own texture. Compared is that level of the copy; the job is one of the level's size.
    #[cfg(feature = "levels")]
    #[test]
    fn a_pass_that_draws_a_level() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed()) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let (mut exec, ui) = start(kicker, base, found, Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false });
        // 256x192 with 4 levels, drawn at level 2: 64x48. Everything but that level is another colour.
        let mut r = record(&p, 64, 48, vec![]);
        let copy = |drawn: u8| late((0..4).flat_map(|l| vec![if l == 2 { drawn } else { 0x11 }; (256 >> l) * (192 >> l) * 4]).collect(), 1024);
        let t = r.textures.get_mut(&1).unwrap();
        (*t, t.mipmap_level_count) = (texture(80, 256, 192), 4);
        t.late = Some(copy(0x5a));
        (r.after, r.level) = (t.late.clone(), 2);
        for c in &mut r.cmds {
            match c {
                RecCmd::FragmentTexture { texture, .. } => *texture = Some(1),
                RecCmd::FragmentSampler { filters, .. } => *filters = Some([1, 1, 2]),
                _ => {}
            }
        }
        let q = plan(&r, sampled).unwrap();
        assert_eq!((q.width, q.height, q.level, q.levels.clone(), q.shape.ends_with(" levels into a level")), (64, 48, 2, vec![4], true));
        let class = |change: &dyn Fn(&mut PassRecord)| { let mut r = r.clone(); change(&mut r); plan(&r, sampled).map_err(|n| n.0).err().unwrap_or_default() };
        assert_eq!(class(&|r| r.level = 4), "ui-target-level");
        assert_eq!(class(&|r| r.colors[0].load = 1), "ui-target-level");
        assert_eq!(class(&|r| r.colors[1].texture = 1), "ui-attachments");
        // Level 0 drawn from the later ones is as good; under a sampler of level 0 it reads itself.
        let whole = |r: &mut PassRecord, mip: u64| {
            r.level = 0;
            r.cmds.iter_mut().for_each(|c| if let RecCmd::FragmentSampler { filters, .. } = c { *filters = Some([1, 1, mip]) });
        };
        assert_eq!((class(&|r| whole(r, 2)), class(&|r| whole(r, 0))), (String::new(), "ui-texture".into()));

        let mut seq = 0;
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        r.after = Some(copy(0x5b));
        assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
        {
            let s = ui.state();
            assert_eq!((s.counts.submitted, s.counts.equal, s.counts.different, s.counts.worst), (2, 1, 1, (64 * 48, 1)), "{:?}", s.counts);
        }
        // The smallest iOS draws (recorded: 4x15, 16x5): a corner of the same target, so only the viewport and scissor are small.
        for (w, h, levels, level) in [(256u64, 80u64, 5u64, 4u32), (39, 120, 4, 3)] {
            let (lw, lh) = (w >> level, h >> level);
            let mut r = r.clone();
            let rows: Vec<u8> = (0..levels as u32).flat_map(|l| vec![if l == level { 0x5a } else { 0x11 }; ((w >> l) * (h >> l) * 4) as usize]).collect();
            let t = r.textures.get_mut(&1).unwrap();
            (*t, t.mipmap_level_count) = (texture(80, w, h), levels);
            t.late = Some(late(rows, 4 * w as usize));
            (r.after, r.level) = (t.late.clone(), level);
            r.textures.insert(2, texture(115, lw, lh));
            for c in &mut r.cmds {
                match c {
                    RecCmd::Viewport(v) => *v = [0.0, 0.0, lw as f64, lh as f64, 0.0, 1.0].map(f64::to_bits),
                    RecCmd::Scissor(s) => *s = [0, 0, lw, lh],
                    _ => {}
                }
            }
            let equal = ui.state().counts.equal;
            assert_eq!(offer(&mut exec, &mut seq, &r), Ok(None));
            assert_eq!(ui.state().counts.equal, equal + 1, "{lw}x{lh}: {:?}", ui.state().counts.refused);
        }
    }

    /// With `SMELT_UI_CHAIN` the level before is a plain picture: the job is, word for word and byte for byte, that of a pass that samples a texture with one level and these texels. A
    /// function nobody read, a level that is not the one before, and a turn are refused by name; without the switch nothing changes.
    #[cfg(feature = "levels")]
    #[test]
    fn a_pass_reads_the_level_before_alone() {
        let (Some((dir, base)), Some((p, found))) = (base(), fixed_which(true, |p| p.fields.iter().any(|f| f.stage == Stage::Fragment && matches!(f.kind, Kind::Buffer { slot: 1, .. })))) else { return println!("SKIP: no pm4 or grabs") };
        let (kicker, kicks) = crate::hybrid::tests::kicker_into(&dir, region());
        let (mut exec, ui) = start(kicker, base, found, Settings { most: 9, each: 9, load: false, dump: None, triangles: (0, 1000), from: 0, mips: false, turn: None, dry: false, into: 9, half: false });
        const NAME: &str = "variable_blur_downsample_frag_lph";
        let named = |n: &str| Arc::new(RecPipeline { fragment: Some(Arc::new(RecFn { name: n.into(), ..Default::default() })), ..(*p).clone() });
        // 39x120 with 4 levels; drawn at level `n`. Every texel of the level before is another.
        let (w, h, levels) = (39u64, 120u64, 4u32);
        let texel = |l: u32, i: u64| if l == 0 { [0x11; 4] } else { ((l as u64) << 24 | i * 7).to_le_bytes()[..4].try_into().unwrap() };
        let rows = |n: u32| -> Vec<u8> { (0..levels).flat_map(|l| (0..(w >> l) * (h >> l)).flat_map(move |i| if l == n { [0x5a; 4] } else { texel(l, i) })).collect() };
        let pass = |n: u32, asked: f32, name: &str, own: bool| {
            let mut r = record(&named(name), w >> n, h >> n, vec![]);
            let t = r.textures.get_mut(&1).unwrap();
            (*t, t.mipmap_level_count) = (texture(80, w, h), levels as u64);
            t.late = Some(late(rows(n), 4 * w as usize));
            (r.after, r.level) = (t.late.clone(), n);
            // The same level as a texture of its own.
            let (lw, lh) = (w >> (n - 1), h >> (n - 1));
            let mut alone = texture(80, lw, lh);
            alone.late = Some(late((0..lw * lh).flat_map(|i| texel(n - 1, i)).collect(), 4 * lw as usize));
            r.textures.insert(4, alone);
            let mut data = vec![1u8; 0x3000];
            data[0x800..0x804].copy_from_slice(&asked.to_le_bytes());
            r.buffers.insert(20, RecBuffer::new(0x3000, move || Some(data.clone())));
            for c in &mut r.cmds {
                match c {
                    RecCmd::FragmentTexture { texture, .. } => *texture = Some(if own { 1 } else { 4 }),
                    RecCmd::FragmentSampler { filters, .. } => *filters = Some([1, 1, 2]),
                    RecCmd::Scissor(s) => *s = [0, 0, w >> n, h >> n],
                    _ => {}
                }
            }
            r
        };
        let class = |r: &PassRecord, chain: bool| plan_with(r, sampled, chain).map(|p| p.one).map_err(|n| n.0);
        assert_eq!(class(&pass(2, 1.0, NAME, true), true), Ok(Some(uichain::One { texture: 0, level: 1 })));
        assert_eq!(class(&pass(2, 1.0, NAME, false), true), Ok(None));
        assert_eq!(class(&pass(2, 1.0, "variable_blur_frag_lph", true), true), Err("ui-chain-function:variable_blur_frag_lph".into()));
        let q = plan_with(&pass(2, 1.0, NAME, true), sampled, false).unwrap();
        assert_eq!((q.one, q.levels), (None, vec![4]), "without the switch the whole chain, as before");
        let q = plan_with(&pass(2, 1.0, NAME, true), sampled, true).unwrap();
        assert!(q.shape.contains(" one level") && q.levels == [1]);
        assert_eq!(crate::uishared::pictures(&pass(2, 1.0, NAME, true), &q).map(|_| ()).unwrap_err().0, "ui-chain-turn");

        uichain::ON.set(true);
        let mut seq = 0;
        for n in [1, 2, 3] {
            for own in [true, false] { assert_eq!(offer(&mut exec, &mut seq, &pass(n, (n - 1) as f32, NAME, own)), Ok(None)) }
            {
                let s = ui.state();
                assert_eq!((s.counts.equal, s.counts.submitted), (2 * n, 2 * n), "{:?}", s.counts.refused);
            }
            let k = kicks.lock().unwrap();
            let [a, b] = k.last_chunk().unwrap();
            assert!(a.1 == b.1 && a.2 == b.2, "level {n}: commands");
            assert!(a.0.keys().eq(b.0.keys()), "level {n}: places");
            for (va, m) in &a.0 { if let Some(i) = m.iter().zip(&b.0[va]).position(|(x, y)| x != y) { panic!("level {n}: {:#x} differs", va + i as u64) } }
        }
        // The data says another level: no job.
        assert_eq!(offer(&mut exec, &mut seq, &pass(2, 0.0, NAME, true)), Ok(None));
        let s = ui.state();
        assert!(s.counts.submitted == 6 && s.counts.refused.contains_key("ui-chain-level"), "{:?}", s.counts.refused);
        uichain::ON.set(false);
    }

    /// A copy that is neither level 0 nor all levels is a copy's fault, not the hook's age.
    #[test]
    fn a_copy_of_levels_is_whole() {
        let until = Instant::now();
        let of = |n: usize, row: usize| wait_levels(&late(vec![7; n], row), (64, 48, 4, 4), until);
        assert_eq!(of(0x3000 + 0xc00 + 0x300 + 0xc0, 256).unwrap().len(), 0x3fc0);
        assert_eq!(of(0x3000, 256).unwrap_err(), ONE_LEVEL);
        assert!(of(0x3f00, 256).is_err_and(|e| e != ONE_LEVEL) && of(0x3fc0, 512).is_err_and(|e| e != ONE_LEVEL));
    }

    /// Each thing a pass must not have, under its own name.
    #[test]
    fn what_is_not_ours_is_refused_by_name() {
        let Some((p, _)) = fixed() else { return println!("SKIP: no grabs") };
        let good = record(&p, 64, 48, vec![]);
        let q = plan(&good, sampled).unwrap();
        assert_eq!((q.draws.len(), q.textures.len(), q.samplers.len() <= 1, q.buffers.len()), (2, 1, true, 2), "{q:?}");
        assert_eq!(q.draws[1].scissor, Rect { x: 8, y: 0, w: 16, h: 16 });
        // Instances are drawn as many as asked for, and none is no draw.
        let of_instances = |instances| {
            let mut r = good.clone();
            r.cmds.push(RecCmd::DrawInstanced { primitive: 3, start: 0, count: 3, instances });
            plan(&r, sampled).unwrap().draws.iter().map(|d| d.instances).collect::<Vec<_>>()
        };
        assert_eq!((of_instances(5), of_instances(0)), (vec![1, 1, 5], vec![1, 1]));
        let class = |change: &dyn Fn(&mut PassRecord)| {
            let mut r = good.clone();
            change(&mut r);
            plan(&r, sampled).map_err(|n| n.0).err().unwrap_or_default()
        };
        let of = |f: &dyn Fn(&mut RecPipeline)| { let mut x = (*p).clone(); f(&mut x); Arc::new(x) };
        let thin = || of(&|p| p.vertex = self::thin());
        // RGBA8 is the display's: alone, neither loaded nor cleared.
        let rgba8 = |r: &mut PassRecord, alone: bool, load: u64| {
            r.textures.get_mut(&1).unwrap().pixel_format = 70;
            r.colors[0].load = load;
            if alone { r.colors.truncate(1) }
            r.pipelines.insert(9, of(&|p| p.colors = if alone { vec![(0, 70)] } else { vec![(0, 70), (1, 115)] }));
        };
        assert_eq!([(true, 0), (true, 2), (true, 1), (false, 0)].map(|(alone, load)| class(&|r| rgba8(r, alone, load))),
            ["", "ui-target-format:70", "ui-target-format:70", "ui-target-format:70"]);
        let table: Vec<(&str, String)> = vec![
            ("ui-target-format:554", class(&|r| r.textures.get_mut(&1).unwrap().pixel_format = 554)),
            ("ui-attachments", class(&|r| r.textures.get_mut(&1).unwrap().pixel_format = 115)), // the pipelines are for BGRA8
            ("ui-attachments", class(&|r| r.textures.get_mut(&2).unwrap().pixel_format = 105)),
            ("ui-attachments", class(&|r| r.colors.truncate(1))),
            ("ui-size", class(&|r| r.textures.get_mut(&1).unwrap().width = 833)),
            ("ui-store", class(&|r| r.colors[0].store = 0)),
            ("ui-store", class(&|r| r.colors[1].store = 1)),
            ("ui-load", class(&|r| r.colors[1].load = 1)),
            ("", class(&|r| r.colors[0].clear[3] = 1f64.to_bits())),
            ("ui-clear-colour", class(&|r| r.colors[0].clear[3] = 0.1f64.to_bits())),
            ("ui-clear-colour", class(&|r| (r.colors[1].load, r.colors[1].clear[3]) = (2, 1f64.to_bits()))),
            // With `planes` such a texture is taken, but not with levels.
            (if cfg!(feature = "planes") { "" } else { "ui-texture-format:542" }, class(&|r| r.textures.get_mut(&3).unwrap().pixel_format = 542)),
            (if cfg!(feature = "planes") { "ui-planes" } else { "ui-texture-format:542" }, class(&|r| { let t = r.textures.get_mut(&3).unwrap(); (t.pixel_format, t.mipmap_level_count) = (542, 2) })),
            ("", class(&|r| { with_levels(r, true); })),
            ("ui-mipmaps", class(&|r| { with_levels(r, true); r.textures.get_mut(&3).unwrap().pixel_format = 70 })),
            (if cfg!(feature = "astc") { "" } else { "ui-texture-format:204" }, class(&|r| r.textures.get_mut(&3).unwrap().pixel_format = 204)),
            (if cfg!(feature = "astc") { "ui-mipmaps" } else { "ui-texture-format:204" }, class(&|r| { with_levels(r, true); r.textures.get_mut(&3).unwrap().pixel_format = 204 })),
            ("ui-mipmaps", class(&|r| { with_levels(r, true); r.textures.get_mut(&3).unwrap().height = 961 })),
            ("ui-mipmaps", class(&|r| { with_levels(r, true); r.textures.get_mut(&3).unwrap().mipmap_level_count = 7 })),
            ("", class(&|r| r.textures.get_mut(&3).unwrap().mipmap_level_count = 5)), // level 0 alone is read
            ("ui-texture", class(&|r| r.cmds.iter_mut().for_each(|c| if let RecCmd::FragmentTexture { texture, .. } = c { *texture = Some(1) }))),
            ("ui-texture-type", class(&|r| r.textures.get_mut(&3).unwrap().texture_type = 3)),
            ("ui-command:setBlendColor", class(&|r| r.cmds.insert(2, RecCmd::Other("setBlendColor")))),
            ("ui-pipeline", class(&|r| r.cmds.insert(2, RecCmd::Pipeline(None)))),
            ("ui-cull", class(&|r| r.cmds.insert(2, RecCmd::CullMode(2)))),
            ("ui-viewport", class(&|r| r.cmds.insert(3, RecCmd::Viewport([1.0, 0.0, 64.0, 48.0, 0.0, 1.0].map(f64::to_bits))))),
            ("ui-points", class(&|r| r.cmds.push(RecCmd::Draw { primitive: 0, start: 0, count: 3 }))),
            ("", class(&|r| { r.pipelines.insert(9, thin()); r.cmds.push(RecCmd::Draw { primitive: 0, start: 0, count: 1 }) })),
            ("", class(&|r| { r.pipelines.insert(9, thin()); r.cmds.push(RecCmd::Draw { primitive: 1, start: 0, count: 3 }) })),
            ("ui-index", class(&|r| { r.pipelines.insert(9, thin()); r.cmds.push(RecCmd::DrawIndexed { primitive: 0, count: 2, index_type: 0, buffer: 21, offset: 0 }) })),
            ("ui-index", class(&|r| { r.pipelines.insert(9, thin()); r.cmds.push(RecCmd::DrawIndexed { primitive: 1, count: 2, index_type: 1, buffer: 21, offset: 0 }) })),
            ("ui-primitive:2", class(&|r| r.cmds.push(RecCmd::Draw { primitive: 2, start: 0, count: 3 }))),
            ("ui-lines", class(&|r| r.cmds.push(RecCmd::Draw { primitive: 1, start: 0, count: 3 }))),
            ("ui-buffer", class(&|r| r.cmds.push(RecCmd::DrawIndexed { primitive: 3, count: 3, index_type: 0, buffer: 77, offset: 0 }))),
            // A clear alone is planned with nothing bound; nothing at all is not.
            ("", class(&|r| (r.colors[0].load, _) = (CLEAR, r.cmds.truncate(3)))),
            ("ui-nothing", class(&|r| (r.colors[0].load, _) = (LOAD, r.cmds.truncate(3)))),
            ("ui-nothing", class(&|r| (r.colors[0].load, _) = (0, r.cmds.truncate(3)))),
            ("ui-size", class(&|r| { r.buffers.insert(20, RecBuffer::new(uipass::DATA_MOST, || None)); })),
            ("ui-depth", class(&|r| { r.pipelines.insert(9, of(&|p| p.depth_pixel_format = 252)); })),
            ("ui-vertex-step", class(&|r| { r.pipelines.insert(9, of(&|p| p.steps[0].1 = 2)); })),
            ("ui-push", class(&|r| { r.pipelines.insert(9, of(&|p| p.push = None)); })),
            ("ui-push", class(&|r| { r.pipelines.insert(9, of(&|p| p.push.as_mut().unwrap().blocks[1] = Some((64, 0)))); })),
        ];
        for (want, got) in &table { assert_eq!(want, got) }
    }
}
