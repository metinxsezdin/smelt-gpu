//! Our compiler's fragment program in place of the vendor's, in iOS's own UI passes (`SMELT_UI_OWN=1`; shadow mode only, because `uilive`
//! is). The vendor's vertex program, its varyings and every other word of the pass stay, so the picture against Vulkan's judges our program.
//!
//! - `SMELT_UI_OWN=1`: on. Anything else: this file does nothing.
//! - `SMELT_UI_AIR=dir`: iOS's metallibs, each a file named by the SHA-256 of its bytes (64 hex digits). They are iOS's: on the phone and in
//!   `$PVRSP`, never in git. A library that is not there, or whose bytes are not its name's, is a refusal by name.
//!
//! **What is taken (step 1).** A pipeline whose program from our compiler, moved to the tile word its pass keeps colour 0 in, is the vendor's
//! own word for word, with the same temporaries, iterators and entry sizes, and which takes no data (no DMA, no per-draw program). So the rule
//! "tile word 2 is bit 18" is not relied on: the vendor's compile of that very pipeline says it. learn7 is to show the rule for the other
//! write words; until then a program that differs is refused. Every refusal leaves the vendor's program in place, and a line in the log.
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
use smelt_cmd::draws::Rect;
use smelt_cmd::multi::{self, Topology};
use smelt_shaderc::isel::{Blend, ColourState};
use smelt_shaderc::{lower, passes, varying};

use crate::manydraws::Programs;
use crate::pushbind::Stage;
use crate::uipass::{Pipe, Pipes, Ui};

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
const TILE: u32 = 3 << 18;

/// What colour 0 holds before a pass whose first draw must cover all of it (BGRA8, no colour of iOS's boot).
pub const MARK: u32 = 0xff35_c2e7;

/// The libraries, and what came of each pipeline's function.
pub struct Own {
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
    /// Where the vendor's four are: nothing of the pipeline may name them.
    pub vendors: [u64; 4],
    /// The colour is written over what was there: no blending, all channels.
    pub opaque: bool,
    /// The vertex shader's position: Metal buffer index, byte offset, stride (four floats), where the pipeline says so.
    position: Option<(u32, u64, u64)>,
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
            say!("on: libraries from {}", o.dir.display());
            Some(o)
        }
        Err(e) => {
            say!("off: {e}");
            None
        }
    }
}

fn read(own: Option<&str>, air: Option<&str>) -> Result<Option<Own>, String> {
    match (own, air) {
        (None | Some("" | "0"), _) => Ok(None),
        (Some("1"), Some(d)) if !d.is_empty() => Ok(Some(Own { dir: d.into(), libraries: BTreeMap::new() })),
        (Some("1"), _) => Err("SMELT_UI_AIR is not set".into()),
        (Some(x), _) => Err(format!("SMELT_UI_OWN={x} is not known (1: programs that equal the vendor's)")),
    }
}

impl Own {
    fn library(&mut self, h: &[u8; 32]) -> Result<Arc<Vec<u8>>, String> {
        let dir = &self.dir;
        self.libraries.entry(*h).or_insert_with(|| {
            let name = hex(h);
            let b = std::fs::read(dir.join(&name)).map_err(|e| format!("own-library: {name}: {e}"))?;
            let is = crate::cmd::library_hash(&b);
            if is != *h { return Err(format!("own-library: {name}: the file's bytes are {}'s", hex(&is))) }
            Ok(Arc::new(b))
        }).clone()
    }

    /// The per-pixel program of `p`'s fragment function for `p`'s own colour state.
    fn compile(&mut self, p: &RecPipeline) -> Result<varying::PixelProgram, String> {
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
        // A fault of the compiler must not end the thread that owns the GPU's work.
        std::panic::catch_unwind(|| {
            let e = lower::specialize_with(&b, &f.name, &f.constants)?;
            varying::select_pixel_for(&passes::optimise(&lower::lower(&e)?)?, &ColourState { format, blend, write_mask })
        }).map_err(|_| "own-compile: the compiler failed".to_string())?.map_err(|e| {
            // Without the piece of iOS's shader some refusals quote.
            format!("own-compile: {}", e.to_string().split('`').next().unwrap_or_default().trim_end_matches([':', ' ']))
        })
    }
}

/// `w` with its one write to tile word 0 moved to `to`.
fn at_tile_word(mut w: Vec<u32>, to: u32) -> Result<Vec<u32>, String> {
    let n = w.len();
    if n < 3 || w[n - 1] != END || w[n - 2] & 0xf != 0xa || w[n - 2] & TILE != 0 {
        return Err("own-tile: the program does not end with one write to tile word 0".into());
    }
    match to {
        0 => {}
        2 => w[n - 2] |= 1 << 18,
        t => return Err(format!("own-tile: colour 0 at tile word {t}")),
    }
    Ok(w)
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
    let name = p.fragment.as_ref().map_or("-", |f| f.name.as_str());
    // The vendor's side first: only a program without data reaches our compiler here, so none of iOS's large ones.
    match dataless(&pipes.programs, made).and_then(|()| own.compile(p)).and_then(|o| put(&mut pipes.programs, made, p, &o)) {
        Ok(o) => {
            say!("{name}: OUR program, {} words at {:#x}, entry {:#x}, tile word {:?}{}", o.program.1.len(), o.program.0, (o.entry.0 - IND) / 16, tile_word(&o.program.1),
                if o.opaque { "" } else { ", blended" });
            made.own = Some(Arc::new(o));
        }
        Err(e) => say!("{name}: the vendor's program stays: {e}"),
    }
    pipes.own = Some(own);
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

fn put(programs: &mut Programs, made: &mut Pipe, p: &RecPipeline, o: &varying::PixelProgram) -> Result<Placed, String> {
    dataless(programs, made)?;
    let pl = &mut made.compiled.pipeline;
    // The vendor's, from where it was placed.
    let gone = |what: &str| format!("own-vendor: its {what} is not placed");
    let at = IND + 16 * (pl.state.ed & 0xfff) as u64;
    let e: [u32; 4] = block(programs, at).and_then(|w| w.get(..4)).ok_or_else(|| gone("entry"))?.try_into().unwrap();
    let start = PDS + (((e[0] & !(1 << 31)) as u64) << 4);
    let s: [u32; 2] = block(programs, start).and_then(|w| w.get(..2)).ok_or_else(|| gone("start"))?.try_into().unwrap();
    let (usc, iter) = (USC + ((s[0] as u64) << 2), PDS + e[3] as u64);
    let theirs = block(programs, usc).ok_or_else(|| gone("program"))?;
    if !o.block.is_empty() || o.uniform.is_some() {
        return Err("own-data: our program is given data: not built yet".into());
    }
    let c0 = made.colour0.ok_or("own-tile: the compile does not show where colour 0 lies")?;
    let program = at_tile_word(o.words.clone(), c0)?;
    if program != theirs {
        let n = if program.len() == theirs.len() { format!(", {} words of them others", program.iter().zip(theirs).filter(|(a, b)| a != b).count()) } else { String::new() };
        return Err(format!("own-differs: our program has {} words, the vendor's {}{n}: learn7 first", program.len(), theirs.len()));
    }
    let mut iterators = varying::douti_block(&o.state.issues).map_err(|e| format!("own-iterators: {e}"))?;
    if e[3] == 0 || block(programs, iter).and_then(|w| w.get(..iterators.len())) != Some(&iterators[..]) {
        return Err("own-iterators: the vertex program's varyings lie elsewhere".into());
    }
    // Bit 8 is right here: no sample with a bias (the note at `indirect_entry`).
    let sizes = varying::indirect_entry(0, None, 0, None, &o.state.issues)[2];
    if [s[1], e[2]] != [o.doutu_hi, sizes] {
        return Err(format!("own-sizes: temporaries {} and entry word {sizes:08x}, the vendor's {} and {:08x}", o.doutu_hi, s[1], e[2]));
    }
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
        let st: Vec<u32> = [((u - USC) >> 2) as u32, o.doutu_hi].into_iter().chain(START).collect();
        let d = programs.place(start, st.clone())?;
        let en = vec![((d - PDS) >> 4) as u32, 0, sizes, (i - PDS) as u32];
        Ok(Placed { entry: (programs.place_entry(en.clone().try_into().unwrap())?, en), start: (d, st), iterators: (i, iterators.clone()), program: (u, program.clone()),
            vendors: [at, start, iter, usc], opaque: p.blends.iter().all(|b| b.0 != 0), position })
    };
    let r = all().inspect_err(|_| *programs = saved)?;
    pl.state.ed = pl.state.ed & !0xfff | ((r.entry.0 - IND) / 16) as u32;
    Ok(r)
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
        if !p.frag_dma.is_empty() || p.frag_usc.is_some() { return no("the vendor's data or per-draw program is still there") }
        let words = |(a, w): &(u64, Vec<u32>)| rd(*a, w.len()).filter(|x| x == w);
        let Some(e) = words(&o.entry) else { return no("its entry is not as placed") };
        let at = [entry, PDS + ((e[0] as u64) << 4), PDS + e[3] as u64];
        if e[0] >> 31 != 0 || e[1] != 0 || at[1] != o.start.0 || at[2] != o.iterators.0 { return no("its entry names another block") }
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
        if [at[0], at[1], at[2], usc].iter().any(|a| o.vendors.contains(a)) { return no("a part of the vendor's is still named") }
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

/// The log's line for a submit: how much of the picture was ours to draw.
pub fn report(pipes: &Pipes, n: u32, ui: &Ui, laid: bool, ours: &[u8]) {
    if pipes.own.is_none() { return }
    let left = ours.as_chunks::<4>().0.iter().filter(|p| u32::from_le_bytes(**p) == MARK).count();
    say!("submit {n}: {} of {} draws with OUR program; {}", draws(ui), ui.draws.len(),
        if laid { format!("colour 0 was filled with the mark and not the earlier picture ({left} pixels of it left as they were)") } else { "no mark".into() });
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

    /// The bytes and the push blocks of ui5's boot logo pass (its fourth dump, `pass.txt`): pipeline 0 moves the colour, 1 blends a texture over it,
    /// 2 reads the result in place.
    fn pushes() -> [Push; 3] {
        let f = |stage, offset, kind| Field { stage, offset, kind };
        let v = |slot, offset| f(Stage::Vertex, offset, Kind::Buffer { slot, mask: 15 });
        let push = |len, ranges, fields| Push { len, ranges, fields, blocks: [None, None], bindings: vec![Binding { binding: 0, slot: 1, stride: Some(48) }] };
        [
            push(8, [Some((0, 8)), None], vec![v(2, 0)]),
            push(100, [Some((0, 44)), Some((44, 100))], vec![v(2, 0), v(3, 8), f(Stage::Fragment, 48, Kind::Buffer { slot: 2, mask: 3 }), f(Stage::Fragment, 56, Kind::Texture { slot: 3 }),
                f(Stage::Fragment, 64, Kind::Sampler { slot: 0 })]),
            push(96, [Some((0, 44)), Some((44, 96))], vec![v(2, 0), v(3, 8), f(Stage::Fragment, 44, Kind::FetchedColor { color: 0 }), f(Stage::Fragment, 48, Kind::Buffer { slot: 1, mask: 1 }),
                f(Stage::Fragment, 56, Kind::Texture { slot: 3 }), f(Stage::Fragment, 64, Kind::ConstexprSampler)]),
        ]
    }

    /// The pipelines of a `pass.txt`, as far as this module reads them.
    fn pipelines(text: &str) -> Vec<RecPipeline> {
        let between = |s: &str, a: &str, b: &str| -> String { let s = &s[s.find(a).unwrap() + a.len()..]; s[..s.find(b).unwrap()].to_string() };
        let numbers = |s: &str| -> Vec<u64> { s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap()).collect() };
        let text = &text[text.find("pipelines ").unwrap()..text.find("\ntextures ").unwrap()];
        text.split("RecPipeline { ").skip(1).map(|p| {
            let f = &p[p.find("fragment: ").unwrap()..p.find("colors: ").unwrap()];
            let hash: Vec<u8> = numbers(&between(f, "library_hash: Some([", "])")).iter().map(|&x| x as u8).collect();
            let constants = between(f, "constants: [", "] })").split("), (").filter(|c| !c.is_empty()).map(|c| { let n = numbers(c); (n[0] as u32, n[1] as u32, n[2..].iter().map(|&x| x as u8).collect()) }).collect();
            let pairs = |s: &str| numbers(s).chunks(2).map(|x| (x[0], x[1])).collect::<Vec<_>>();
            let blends = numbers(&between(p, "blends: [", "], vertex_layout"));
            RecPipeline { fragment: Some(Arc::new(RecFn { library_hash: hash.try_into().ok(), name: between(f, "name: \"", "\""), constants })), colors: pairs(&between(p, "colors: [", "], blends")),
                blends: blends.chunks(8).map(|b| (b[0], b[1..].try_into().unwrap())).collect(), write_masks: pairs(&between(p, "write_masks: [", "], steps")),
                vertex_layout: Some((vec![(1, 48)], vec![(0, 31, 0, 1)])), ..Default::default() }
        }).collect()
    }

    struct Pass { base: crate::iosgpu::IosBase, dir: PathBuf, s: Snapshot, recs: Vec<RecPipeline> }

    fn recorded() -> Option<Pass> {
        let (dir, base) = base()?;
        let d = PathBuf::from(std::env::var("PVRSP").ok()?).join("hybrid/shadow1/out/ui5/smelt-ui/equal-3");
        Some(Pass { base, dir, s: Snapshot::load_tri(&d).ok()?, recs: pipelines(&std::fs::read_to_string(d.join("pass.txt")).ok()?) })
    }

    fn library() -> Option<Own> {
        let d = std::env::var("PVRSP").ok()? + "/hybrid/own/air";
        std::path::Path::new(&d).is_dir().then(|| read(Some("1"), Some(&d)).unwrap().unwrap())
    }

    /// The pass again from the recorded one, with our program where it fits (`own`) or as it was.
    fn again(p: &Pass, own: Option<Own>) -> (Pipes, Ui) {
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        assert_eq!(r.pipes.len(), 3);
        let mut pipes = Pipes::default();
        pipes.own = own;
        // The moved colour last, so that its extra blocks move none of the others'.
        let kept: Vec<Kept> = [1, 2, 0].into_iter().map(|i| {
            let block = r.draws.iter().find(|d| d.pipe == i).unwrap().push.clone().unwrap();
            let mut f = vcown::find_programs(&as_compile(&p.s, &r.pipes[i], &block)).unwrap();
            f.colour0 = Some(2);
            // Our job maps only the arrays' pages it needs: the rest is zero here.
            f.samplers = vcown::SAMPLER_ARRAYS.map(|va| Buf { va, flags: 0, words: (0..0x4000).step_by(0x400).flat_map(|i| rd(&p.s, va + 4 * i, 0x400).unwrap_or(vec![0; 0x400])).collect() }).to_vec();
            let mut pipe = pipes.add(&f, pushes()[i].clone()).unwrap();
            let vendors = Kept { pipe: pipe.clone(), usc: usc(&|a, k| rd(&p.s, a, k), &r.pipes[i]).unwrap() };
            replace(&mut pipes, &mut pipe, &p.recs[i]);
            // `translate` knows a pipeline by the vendor's programs; ours goes in after it.
            Kept { pipe, ..vendors }
        }).collect();
        let swapped: Vec<_> = kept.iter().map(|k| Kept { pipe: { let mut q = k.pipe.clone(); q.own = None; q }, usc: k.usc.clone() }).collect();
        let (mut ui, taken) = translate(&Recording { s: &p.s, index: Default::default() }, &r, &swapped).unwrap();
        assert_eq!(taken, [0, 1, 2]);
        for (q, i) in ui.pipes.iter_mut().zip([2, 0, 1]) { *q = kept[i].pipe.clone() }
        ui.load = true;
        (pipes, ui)
    }

    /// The moved colour's pipeline with its push block, a scratch compile of it, and the libraries: what `uilive`'s test drives the live path with.
    pub(crate) fn moved() -> Option<(RecPipeline, Push, vcown::VendorFound, Own)> {
        let (p, own) = (recorded()?, library()?);
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let mut f = vcown::find_programs(&as_compile(&p.s, &r.pipes[0], &r.draws[0].push.clone().unwrap())).unwrap();
        f.colour0 = Some(2);
        Some((p.recs[0].clone(), pushes()[0].clone(), f, own))
    }

    /// The first program of ours in one of iOS's passes, offline: ui5's boot logo pass, built once with the vendor's three programs and once with
    /// ours in place of the first. The two jobs differ in our four blocks and in the entry the first draw's state names, nothing else; the
    /// blocks hold the vendor's words but for the addresses in them. And each changed word of ours is refused.
    #[test]
    fn the_moved_colour_is_ours_and_nothing_else_changes() {
        let (Some(p), Some(own)) = (recorded(), library()) else { return println!("SKIP: no ui5 dump or no library folder") };
        let (kicker, _) = crate::hybrid::tests::kicker_into(&p.dir, region());
        let reload = Reload(BTreeMap::from([(2, vec![2; 18])]));
        let job = |pipes: &Pipes, ui: &Ui| {
            let job = build(&p.base, pipes, ui, Some(&reload)).unwrap();
            let (desc, s) = kicker.finish(&job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
            (job, desc, s)
        };
        let (vp, vu) = again(&p, None);
        let (_, _, theirs) = job(&vp, &vu);
        let (op, ou) = again(&p, Some(own));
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
        assert!(read(Some("1"), None).is_err_and(|e| e.contains("SMELT_UI_AIR")) && read(Some("2"), Some("x")).is_err_and(|e| e.contains("not known")));
        let w = |x: u32| vec![1, x, END];
        assert_eq!(at_tile_word(w(0x8012_686a), 2).unwrap()[1], 0x8016_686a);
        assert_eq!(at_tile_word(w(0x8012_686a), 0).unwrap()[1], 0x8012_686a);
        assert!(at_tile_word(w(0x8012_686a), 3).is_err() && at_tile_word(w(0x8016_686a), 2).is_err() && at_tile_word(vec![1, 2, 3], 2).is_err());
        let (Some(p), Some(mut own)) = (recorded(), library()) else { return println!("SKIP: no ui5 dump or no library folder") };
        let r = multi::read(&|a, n| rd(&p.s, a, n), STREAM).unwrap().pass;
        let block = |i: usize| r.draws.iter().find(|d| d.pipe == i).unwrap().push.clone().unwrap();
        let with = |own: &mut Own, i: usize, c0: Option<u32>, rec: &RecPipeline| -> String {
            let mut f = vcown::find_programs(&as_compile(&p.s, &r.pipes[i], &block(i))).unwrap();
            f.colour0 = c0;
            let mut pipes = Pipes::default();
            let mut made = pipes.add(&f, pushes()[i].clone()).unwrap();
            let (was, blocks) = (made.compiled.clone(), pipes.programs.blocks.clone());
            let e = own.compile(rec).and_then(|o| put(&mut pipes.programs, &mut made, rec, &o)).unwrap_err();
            assert!(made.compiled == was && pipes.programs.blocks == blocks);
            println!("OWN refused: {e}");
            e
        };
        let mut change = |i: usize, c0: Option<u32>, f: &dyn Fn(&mut RecPipeline)| { let mut q = p.recs[i].clone(); f(&mut q); with(&mut own, i, c0, &q) };
        assert!(change(1, Some(2), &|_| {}).starts_with("own-data"), "a texture");
        assert!(change(0, Some(0), &|_| {}).starts_with("own-differs"), "another tile word than the vendor's");
        assert!(change(0, Some(3), &|_| {}).starts_with("own-tile"));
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
}
