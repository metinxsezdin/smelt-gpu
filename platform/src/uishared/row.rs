//! A row of passes in one turn (SHARED-TARGETS.md, 14 and 18): Vulkan waits once, our jobs follow each other on the GPU, and Vulkan goes on.
//!
//! Dry: each picture of the row ([`uirow`]) is drawn into a landing buffer of its own, by all passes that draw it, one after the other; a pass that reads one reads the buffer where Vulkan would have read its
//! picture. Nothing of iOS's is written, and the turn always ends "untouched", so Vulkan draws every pass. All or nothing: a pass that is refused, fails or is late ends the row, and none of its pictures is used.

use super::*;
use crate::uirow::{Begin, Read, Row};

/// One pass of a row.
pub struct Pass<'a> {
    pub rec: &'a Arc<PassRecord>,
    pub plan: &'a Plan,
    /// Of a pass that neither loads nor clears: an equal copy of just these draws had every pixel written. Then nobody can see what lay under them, and it is drawn as one that clears to zero.
    pub covered: bool,
}

/// Where a picture of the row lands ([`crate::uirow::Buffer`]), the number of that memory (`LateDmaBuf::id`), and the buffer's word that nobody draws or reads there. `at.loaded`: it holds what the picture was
/// before the row, once Vulkan waits.
pub struct Place {
    pub at: Buffer,
    pub id: u64,
    pub landing: Landing,
}

/// A picture of the row as its buffer holds it behind the last pass that draws it.
#[derive(Debug, PartialEq)]
pub struct Drawn {
    pub ours: Vec<u8>,
    /// Of one that was there before the row: whether any of the words that were looked at ([`grid`]) is another now.
    pub changed: Option<bool>,
}

/// What [`land`] left.
#[derive(Debug, PartialEq)]
pub enum Landed {
    /// No picture of the row is of use, and what was sent is over.
    NotDrawn(No),
    /// Each picture, by [`Row::buffers`]. Nobody compared them yet.
    Drawn(Vec<Drawn>),
    /// Submitted, and no end of it: nothing more is submitted in this process.
    Over(String),
}

enum Stop {
    Refused(No),
    Fault(String),
}

impl From<No> for Stop {
    fn from(n: No) -> Stop { Stop::Refused(n) }
}

fn step(e: crate::pvrexec::ExecError) -> Stop {
    // What the session refuses by a name of its own keeps it: `row-room` is not to stand in the log as any job's trouble.
    if let crate::pvrexec::ExecError::Region(why) = &e && why.starts_with("refused: ") { return Stop::Refused(crate::uilive::no_of(why)) }
    if e.unsent() { Stop::Refused(No("shared-job".into(), format!("{e:?}"))) } else { Stop::Fault(format!("{e:?}")) }
}

/// What can be said before Vulkan waits.
fn wanted(row: &Row, passes: &[Pass], places: &[Place]) -> Result<(), No> {
    if (row.steps.len(), row.buffers.len()) != (passes.len(), places.len()) { return no("row-order", format!("{} passes and {} buffers for a row of {} and {}", passes.len(), places.len(), row.steps.len(), row.buffers.len())) }
    for (k, (p, s)) in passes.iter().zip(&row.steps).enumerate() {
        if p.plan.undefined && !p.covered { return no("row-undefined", format!("pass {k} neither loads nor clears colour 0, and no equal copy shows every pixel written")) }
        if let Some((w, h)) = p.plan.part { return no("turn-part", format!("pass {k} renders {w}x{h} of its target")) }
        if row.buffers.get(s.buffer).is_none_or(|b| b.format != p.plan.format) { return no("row-format", format!("pass {k} draws into another format than its buffer has")) }
        if s.group < k.checked_sub(1).map_or(0, |j| row.steps[j].group) { return no("row-order", format!("pass {k} is of a group that is over")) }
        for (&i, r) in &s.reads {
            let Read::Levels(all) = r else { continue };
            // What the CPU places must be done by then, and the CPU waits between groups alone.
            if all.iter().flatten().any(|&b| row.buffers.get(b).and_then(|b| b.passes.iter().rfind(|j| **j < k)).is_none_or(|&j| row.steps[j].group >= s.group)) { return no("row-levels", format!("pass {k} reads levels that its own group draws")) }
            levels_there(p.rec, p.plan, k, i, all)?;
        }
        if p.plan.load != (s.begin != Begin::Clear) { return no("row-load", format!("pass {k}: its plan and the row's do not say the same of what it loads")) }
        // A load of RGBA16F was captured in rows as long as the width alone (SHARED-TARGETS.md, 17).
        let at = &places[s.buffer].at;
        if p.plan.load && p.plan.format == uipass::RGBA16F && at.bytes_per_row != 8 * uipass::TARGET.0 as u64 { return no("landing-row-load", format!("pass {k} loads RGBA16F in rows of {} bytes", at.bytes_per_row)) }
    }
    match row.buffers.iter().zip(places).position(|(b, p)| b.ahead != p.at.loaded) {
        Some(b) if places[b].at.loaded => no("landing-load", format!("buffer {b} holds something, and the first pass that draws it clears")),
        Some(b) => no("landing-load", format!("a pass loads what buffer {b} does not hold")),
        None => Ok(()),
    }
}

/// Whether of texture `i`, of which the row drew the levels `drawn` names, the others come with a copy. To be asked once the row has its turn: for a row that is only asked for iDroid has recorded none.
fn levels_there(rec: &PassRecord, plan: &Plan, k: usize, i: usize, drawn: &[Option<usize>]) -> Result<(), No> {
    let late = plan.textures.get(i).and_then(|t| rec.textures.get(&t.0)).is_some_and(|t| t.late.is_some());
    match drawn.iter().position(Option::is_none) {
        Some(n) if !late => no("row-levels", format!("pass {k} may read level {n} of texture {i}, which the row did not draw, and no copy of it comes")),
        _ => Ok(()),
    }
}

/// `SMELT_UI_ROW_LEVELS=1` (off by default): place complete BGRA8 mipmap chains on the GPU via [`crate::uilevels`]
/// instead of reading and placing them on the CPU (`levelpic` PASSED byte-for-byte, 162 us for two chains at 396 MHz).
pub fn gpu_levels_on() -> bool {
    std::env::var("SMELT_UI_ROW_LEVELS").is_ok_and(|v| v == "1")
}

/// Plans a GPU level-placement pass ([`crate::uilevels`]) for one `Read::Levels` texture of a row.
/// Refuses partial chains (`levels-source`: undrawn levels stay on the CPU), RGBA16F (`levels-format`), and wrong
/// carrier/sampler inputs (`levels-pipe`, `levels-sampler`).
pub fn gpu_level_plan(t: &RecTexture, drawn: &[Option<usize>], pipe: &crate::uipass::Pipe, sampler: crate::uipass::Sampler) -> Result<(crate::uilevels::Order, Ui), No> {
    if drawn.iter().any(Option::is_none) {
        return no("levels-source", format!("texture {}x{} has undrawn level(s); CPU placement required", t.width, t.height));
    }
    let order = crate::uilevels::Order::of(t.pixel_format, t.width as u32, t.height as u32, drawn.len() as u32).map_err(|e| crate::uilive::no_of(&e))?;
    let levels = crate::uilevels::textures(t.width as u32, t.height as u32, drawn.len() as u32);
    let ui = crate::uilevels::ui(&order, pipe, sampler, levels).map_err(|e| crate::uilive::no_of(&e))?;
    Ok((order, ui))
}

/// Prepares the [`crate::uilevels`] GPU placement job targeting `target_va` in the texture unit's order, reading each
/// drawn level directly from its row buffer (`places[b]`, `COPIES | id`).
#[allow(clippy::too_many_arguments)]
pub fn gpu_level_job(m: &Maker, row: &Row, places: &[Place], rec: &Arc<PassRecord>, t: &RecTexture, drawn: &[Option<usize>], pipe: &crate::uipass::Pipe, sampler: crate::uipass::Sampler, target_va: u64, anew: bool) -> Result<(crate::uilevels::Order, Prepared), No> {
    let (order, ui) = gpu_level_plan(t, drawn, pipe, sampler)?;
    let mut textures = BTreeMap::new();
    for (l, b) in drawn.iter().enumerate() {
        let b = b.expect("checked complete by gpu_level_plan");
        let (from, place) = (&row.buffers[b], &places[b]);
        let bpp = uipass::texel_bytes(from.format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", from.format)))? as u64;
        textures.insert(l, Picture { id: COPIES | place.id, fd: place.at.fd, size: place.at.size, row: (place.at.bytes_per_row / bpp) as u32, width: from.size.0, height: from.size.1, format: from.format, offset: 0 });
    }
    let kicker = m.kicker.beside(order.target(target_va));
    let ml = Maker { kicker: &kicker, base: m.base, pipes: m.pipes, reload: m.reload, rings: false };
    let pics = Pictures { target: no("shared-none", "it places levels"), textures, placed: BTreeMap::new(), rings: BTreeMap::new() };
    Ok((order, super::prepare_as(&ml, &ui, &pics, rec, anew)?))
}

/// The levels of a texture as [`crate::uimips::place`] takes them: those the row drew out of their buffers, which are done, the others out of the copy the turn brought. The CPU copies them while Vulkan waits.
fn levels_of(row: &Row, places: &[Place], cpu: &dyn Cpu, k: usize, t: &RecTexture, drawn: &[Option<usize>]) -> Result<Vec<u8>, No> {
    use crate::uimips::{extent, rows_bytes};
    let (w, h, n) = (t.width as u32, t.height as u32, drawn.len() as u32);
    let bpp = uipass::texel_bytes(t.pixel_format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", t.pixel_format)))?;
    let mut out = match (&t.late, drawn.iter().any(Option::is_none)) {
        (Some(l), true) => crate::uilive::wait_levels(l, (w, h, n, bpp), std::time::Instant::now()).map_err(|e| No("ui-copy".into(), format!("the levels of pass {k}: {e}")))?,
        _ => vec![0; rows_bytes(w, h, n, bpp) as usize],
    };
    for (l, b) in drawn.iter().enumerate().filter_map(|(l, b)| Some((l as u32, (*b)?))) {
        let (at, all) = (&places[b].at, cpu.look(places[b].at.fd, places[b].at.size).ok_or_else(|| No("landing-look".into(), "the CPU cannot read a buffer".into()))?);
        let rows = at.rows(&all, (extent(w, l) * bpp) as usize, extent(h, l));
        // A job that was dropped has its fence all the same. Here it is seen, if its buffer was ours to fill.
        if !row.buffers[b].ahead && rows.iter().all(|x| *x == crate::iosgpu::UNWRITTEN) { return no("row-dropped", format!("level {l} for pass {k} is as we filled it: its job drew nothing")) }
        let from = rows_bytes(w, h, l, bpp) as usize;
        out[from..from + rows.len()].copy_from_slice(&rows);
    }
    #[cfg(test)]
    { *tests::PLACED.lock().unwrap() = out.clone(); }
    Ok(out)
}

/// Puts `bytes` of the levels into `ui` where the pass may read several that the row drew.
fn with_levels(rec: &PassRecord, plan: &Plan, s: &crate::uirow::Step, ui: &mut Ui, bytes: &mut dyn FnMut(&RecTexture, &[Option<usize>]) -> Result<Vec<u8>, No>) -> Result<(), No> {
    for (&i, r) in &s.reads {
        let Read::Levels(all) = r else { continue };
        let (Some(t), Some(x)) = (plan.textures.get(i).and_then(|t| rec.textures.get(&t.0)), ui.textures.get_mut(i)) else { return no("ui-texture", "no such texture") };
        (x.format, x.width, x.height, x.levels, x.bytes) = (t.pixel_format as u32, t.width as u32, t.height as u32, all.len() as u32, Arc::new(bytes(t, all)?));
    }
    Ok(())
}

/// Where a picture that was there before the row is looked at, before and behind it: at most some 66 by 66 words. All of it would be read while Vulkan waits, and 5.4 MB take 6.6 ms (land5).
pub(crate) fn grid(at: &Buffer, (w, h): (u32, u32), bpp: u64) -> Vec<u64> {
    let axis = |n: u32| (0..n as u64).step_by((n as usize / 32).max(1)).chain([n as u64 - 1]).collect::<std::collections::BTreeSet<_>>();
    axis(h).into_iter().flat_map(|y| axis(w).into_iter().map(move |x| (x, y))).map(|(x, y)| y * at.bytes_per_row + x * bpp).collect()
}

/// The numbers of memories that stand for copies nobody made yet.
const STAND_IN: u64 = 1 << 60;
/// Those of the places for levels that the CPU puts together between two groups, by pass and texture: what lies there is written anew before each job goes ([`crate::uisession::Session::rewrite`]).
const LEVELS: u64 = 1 << 59;

/// How the levels that a pass reads together come to its job.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Levels {
    /// In the job itself, which can only be made once they are there.
    Inside,
    /// In memory of their own beside it, written once the job is laid ([`write_levels`]). So with `SMELT_UI_ROW_AHEAD`.
    Beside,
}

/// Bytes of a texture's levels as they are placed ([`crate::uimips::place`]).
fn placed_bytes(t: &RecTexture, levels: usize) -> Result<usize, No> {
    let bpp = uipass::texel_bytes(t.pixel_format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", t.pixel_format)))?;
    crate::uimips::offsets(t.width as u32, t.height as u32, levels as u32, bpp).last().map(|n| *n as usize).ok_or_else(|| No("ui-mipmaps".into(), "no levels".into()))
}

thread_local! {
    static GPU_LEVELS_PIPE: std::cell::RefCell<Option<crate::uipass::Pipe>> = const { std::cell::RefCell::new(None) };
    static GPU_LEVELS_SAMPLER: std::cell::RefCell<Option<crate::uipass::Sampler>> = const { std::cell::RefCell::new(None) };
}

/// Installs the [`crate::uilevels`] carrier pipeline for this thread's row runs (`SMELT_UI_ROW_LEVELS=1`).
pub fn note_gpu_levels_pipe(pipe: crate::uipass::Pipe) {
    GPU_LEVELS_PIPE.with(|c| *c.borrow_mut() = Some(pipe));
}

/// Installs the nearest sampler for [`crate::uilevels`] on this thread's row runs (`SMELT_UI_ROW_LEVELS=1`).
pub fn note_gpu_levels_sampler(sampler: crate::uipass::Sampler) {
    GPU_LEVELS_SAMPLER.with(|c| *c.borrow_mut() = Some(sampler));
}

/// Installs the [`crate::uilevels`] carrier pipeline and nearest sampler for this thread's row runs (`SMELT_UI_ROW_LEVELS=1`).
pub fn set_gpu_levels_carrier(pipe: crate::uipass::Pipe, sampler: crate::uipass::Sampler) {
    note_gpu_levels_pipe(pipe);
    note_gpu_levels_sampler(sampler);
}

/// Runs [`gpu_level_job`] on the GPU for one `Read::Levels` texture, returning the placed chain bytes.
/// Returns `Ok(None)` when `SMELT_UI_ROW_LEVELS` is off, no carrier is installed, or the chain is refused (CPU fallback).
#[allow(clippy::too_many_arguments)]
fn place_levels_gpu(exec: &crate::pvrexec::PvrExecutor, m: &Maker, row: &Row, places: &[Place], p: &Pass, x: &RecTexture, all: &[Option<usize>], sent: &[u64]) -> Result<Option<Vec<u8>>, Stop> {
    if !gpu_levels_on() { return Ok(None) }
    let Some(pipe) = GPU_LEVELS_PIPE.with(|c| c.borrow().clone()) else { return Ok(None) };
    let Some(sampler) = GPU_LEVELS_SAMPLER.with(|c| *c.borrow()) else { return Ok(None) };
    let Ok((order, lv_job)) = gpu_level_job(m, row, places, p.rec, x, all, &pipe, sampler, m.kicker.desc.layout.image, false) else { return Ok(None) };
    let after: Vec<u64> = all.iter().filter_map(|&b| b)
        .filter_map(|b| row.buffers[b].passes.last().copied())
        .filter_map(|j| sent.get(j).copied())
        .collect();
    let beside = crate::uisession::Beside { ta: &lv_job.ta, textures: &lv_job.textures, texels: &lv_job.texels, ..Default::default() };
    let lv_t = exec.ui_lay(&crate::uisession::Job {
        desc: &lv_job.desc, snap: &lv_job.snap, fill: None, before: None, after: &after,
        anew: false, changes: crate::uipool::changes(&lv_job.snap), source: None, onto: None,
        unordered: false, beside,
    }).map_err(step)?;
    crate::uisession::done(lv_job.snap);
    let r = (|| -> Result<Vec<u8>, Stop> {
        exec.ui_kick(lv_t, None).map_err(step)?;
        exec.ui_wait(lv_t).map_err(|e| Stop::Fault(format!("{e:?}")))?;
        exec.ui_picture(lv_t, order.bytes as usize).map_err(step)
    })();
    exec.ui_release(lv_t);
    Ok(Some(r?))
}

/// Puts the levels that pass `k` reads together, and writes them where its job `t`, which is laid, finds them.
/// When `SMELT_UI_ROW_LEVELS=1` and a carrier is set, complete BGRA8 chains are placed on the GPU via [`place_levels_gpu`];
/// refusals fall back transparently to CPU [`levels_of`] + [`crate::uimips::place`].
#[allow(clippy::too_many_arguments)]
fn write_levels(exec: &crate::pvrexec::PvrExecutor, m: &Maker, row: &Row, places: &[Place], cpu: &dyn Cpu, p: &Pass, k: usize, t: u64, at: &[(usize, u64)], sent: &[u64]) -> Result<(), Stop> {
    for (&i, r) in &row.steps[k].reads {
        let Read::Levels(all) = r else { continue };
        let (Some(x), Some(&(_, va))) = (p.plan.textures.get(i).and_then(|t| p.rec.textures.get(&t.0)), at.iter().find(|a| a.0 == i)) else { return Err(No("row-levels".into(), format!("texture {i} of pass {k} has no place")).into()) };
        let bytes = match place_levels_gpu(exec, m, row, places, p, x, all, sent)? {
            Some(b) => {
                lap("levels-gpu");
                b
            }
            None => {
                let rows = levels_of(row, places, cpu, k, x, all)?;
                lap("levels-read");
                let bpp = uipass::texel_bytes(x.pixel_format as u32).unwrap_or(4);
                let b = crate::uimips::place(&rows, x.width as u32, x.height as u32, all.len() as u32, bpp).map_err(|e| crate::uilive::no_of(&e))?;
                lap("levels-placed");
                b
            }
        };
        exec.ui_rewrite(t, va, &bytes).map_err(step)?;
        lap("levels-written");
    }
    Ok(())
}

/// Pass `k`'s job, into its buffer and out of the others of the row. `at`: where a buffer lies, and its number. `blank`: to be laid out and not sent: past the kept jobs, and where a copy is not there yet something
/// stands for its memory.
fn job<'p>(m: &Maker, row: &Row, p: &Pass, k: usize, at: &dyn Fn(usize) -> (&'p Buffer, u64), mut ui: Ui, how: Levels, blank: bool) -> Result<Prepared, No> {
    let s = &row.steps[k];
    let place = at(s.buffer).0;
    let format = uipass::target_format(p.plan.format).ok_or_else(|| No(format!("ui-target-format:{}", p.plan.format), "no such target".into()))?;
    let full = (format != m.kicker.desc.target.format).then(|| m.kicker.on(uipass::TARGET, format));
    let full = full.as_ref().unwrap_or(m.kicker);
    let kicker = full.beside(place.target(&full.desc, (p.plan.width, p.plan.height))?);
    let m = &Maker { kicker: &kicker, base: m.base, pipes: m.pipes, reload: m.reload, rings: false };
    let drawn: BTreeMap<usize, usize> = s.reads.iter().filter_map(|(&i, r)| if let Read::Picture(b) = r { Some((i, *b)) } else { None }).collect();
    let levels: Vec<usize> = s.reads.iter().filter_map(|(&i, r)| matches!(r, Read::Levels(_)).then_some(i)).collect();
    // Its levels are in `ui` ([`with_levels`]), and iOS's own are older.
    let mut pics = pictures_but(p.rec, p.plan, &drawn.iter().map(|(&i, &b)| (i, b)).chain(levels.iter().map(|&i| (i, 0))).collect())?;
    // As a landing by itself (`uishared::land`): what the draws cover to the last pixel, over a clear to zero.
    if p.plan.undefined { (ui.undefined, ui.clear) = (false, [0; 2]) }
    if ui.load != p.plan.load { return no("row-load", format!("pass {k} is described as another than it was planned")) }
    if ui.pipes.iter().any(|p| p.vert.is_some()) { return no("shared-vert", "a vertex program of ours draws beside Vulkan's picture only") }
    for (&i, &b) in &drawn {
        let (from, (there, id), t) = (&row.buffers[b], at(b), ui.textures.get_mut(i).ok_or_else(|| No("ui-texture".into(), "no such texture".into()))?);
        let bpp = uipass::texel_bytes(from.format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", from.format)))? as u64;
        // One picture in rows, whichever level of iOS's it stands for: asked for a further level, the GPU gives the only one there is (lodpic2 [phone]).
        (t.format, t.width, t.height, t.levels, t.bytes) = (from.format as u32, from.size.0, from.size.1, 1, Arc::default());
        pics.textures.insert(i, Picture { id: COPIES | id, fd: there.fd, size: there.size, row: (there.bytes_per_row / bpp) as u32, width: t.width, height: t.height, format: from.format, offset: 0 });
    }
    if how == Levels::Beside {
        for (&i, r) in &s.reads {
            let Read::Levels(all) = r else { continue };
            let (Some(t), Some(x)) = (p.plan.textures.get(i).and_then(|t| p.rec.textures.get(&t.0)), ui.textures.get_mut(i)) else { return no("ui-texture", "no such texture") };
            (x.format, x.width, x.height, x.levels, x.bytes) = (t.pixel_format as u32, t.width as u32, t.height as u32, all.len() as u32, Arc::default());
            pics.placed.insert(i, (LEVELS | (k as u64) << 16 | i as u64, Arc::new(vec![0; placed_bytes(t, all.len())?])));
        }
    }
    if blank {
        for (i, t) in ui.textures.iter().enumerate().filter(|(_, t)| t.levels <= 1 && t.bytes.is_empty()) {
            let bpp = uipass::texel_bytes(t.format).ok_or_else(|| No("ui-texture-format".into(), format!("{}", t.format)))? as u64;
            pics.textures.entry(i).or_insert(Picture { id: STAND_IN | (k as u64) << 16 | i as u64, fd: -1, size: (t.width as u64 * bpp * t.height as u64).next_multiple_of(0x1_0000), row: t.width, width: t.width, height: t.height, format: t.format as u64, offset: 0 });
        }
    }
    if let Some(i) = (0..p.plan.textures.len()).find(|i| !pics.textures.contains_key(i) && !levels.contains(i) && p.rec.textures[&p.plan.textures[*i].0].late.is_none()) {
        return no("shared-copy", format!("texture {i} of pass {k} is not in shared memory"));
    }
    let job = super::prepare_as(m, &ui, &Pictures { target: no("shared-none", "it lands"), ..pics }, p.rec, blank)?;
    if job.desc.layout.image_size != place.size {
        return no("landing-length", format!("job {k} was laid for a target of {:#x} bytes, the buffer has {:#x}", job.desc.layout.image_size, place.size));
    }
    Ok(job)
}

/// What a job wants of its slot, and nothing of iDroid's.
pub struct Wants {
    pub desc: smelt_cmd::desc::Desc,
    pub snap: smelt_cmd::snap::Snapshot,
    /// Where its pictures and texels will lie: address and bytes.
    pub clear: Vec<(u64, u64)>,
}

/// The row's jobs as [`land`] will make them, of which nothing is sent: for their slots ([`crate::uisession::Session::make_room`]). `places`: each buffer and its number.
pub fn wants(m: &Maker, row: &Row, passes: &[Pass], places: &[(Buffer, u64)], how: Levels, make: &mut dyn FnMut(usize) -> Result<Ui, No>) -> Result<Vec<Wants>, No> {
    passes.iter().enumerate().map(|(k, p)| {
        let mut ui = make(k)?;
        if how == Levels::Inside { with_levels(p.rec, p.plan, &row.steps[k], &mut ui, &mut |t, all| {
            let bpp = uipass::texel_bytes(t.pixel_format as u32).ok_or_else(|| No("ui-texture-format".into(), format!("{}", t.pixel_format)))?;
            Ok(vec![0; crate::uimips::rows_bytes(t.width as u32, t.height as u32, all.len() as u32, bpp) as usize])
        })? }
        let job = job(m, row, p, k, &|b| (&places[b].0, places[b].1), ui, how, true)?;
        let clear = job.textures.iter().map(|t| (t.0, t.1.len() as u64)).chain(job.texels.iter().map(|t| (t.va, (t.bytes.len() as u64).next_multiple_of(0x1000)))).collect();
        Ok(Wants { desc: job.desc, snap: job.snap, clear })
    }).collect()
}

/// What of a row may be made and laid before Vulkan has come (`SMELT_UI_ROW_AHEAD`, `turn::land_row`).
pub struct Ahead<'a> {
    /// Whether pass `k`'s buffers may be read as soon as its command buffer was committed ([`crate::turn::apart`]).
    pub may: &'a dyn Fn(usize) -> bool,
    /// For each pass the number of the slot its like was tried with ([`crate::uisession::Session::make_room`]). Empty: not known.
    pub slots: &'a [u32],
    /// Whether the bytes of pass `k`, if it is made ahead, are proved ([`BYTES_CHANGED`]).
    pub proves: &'a dyn Fn(usize) -> bool,
    /// Reads such a pass's buffers again.
    pub now: &'a dyn Fn(usize) -> Result<Vec<Arc<Vec<u8>>>, No>,
    /// The passes of which the bytes were the same.
    pub same: std::cell::RefCell<Vec<usize>>,
}

/// What a row is refused by, before its first job goes, if the buffers of a pass that was made ahead hold other bytes by then: the word that they are final was wrong. No row is laid ahead after that
/// (`turn::land_row`).
pub const BYTES_CHANGED: &str = "row-ahead-bytes-changed";

/// Whether the bytes that pass `k` was made of are those its buffers hold now.
fn same_bytes(k: usize, read: &[Arc<Vec<u8>>], now: &[Arc<Vec<u8>>]) -> Result<(), No> {
    if read.len() != now.len() { return no(BYTES_CHANGED, format!("pass {k} was made of {} buffers and has {} now", read.len(), now.len())) }
    for (i, (a, b)) in read.iter().zip(now).enumerate().filter(|(_, (a, b))| a != b) {
        let n = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        let at = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        return no(BYTES_CHANGED, format!("buffer {i} of pass {k}, {} bytes, now {}: {n} are others than at the commit, from byte {at:#x} on", a.len(), b.len()));
    }
    Ok(())
}

/// The numbers of a row's jobs, from the first on, and how many. What was laid of them and did not go is let go with this, whatever ended the row: else no later job of the session would go.
struct Numbers<'a>(&'a crate::pvrexec::PvrExecutor, u64, usize);
impl Drop for Numbers<'_> {
    fn drop(&mut self) { self.0.ui_clear(self.1, self.2); }
}

/// Whether everything that the words of a pass depend on is there before Vulkan comes: each texture lies in shared memory, or in a buffer of the row, or is a copy
/// of one level that comes with the turn, and iDroid says already where it will lie (feature `place`, while [`super::ToCome`] lives); without that word such a pass is made in the turn. Levels that the CPU has to place between two groups are written beside the job then ([`Levels::Beside`]).
fn known(p: &Pass, s: &crate::uirow::Step) -> bool {
    p.plan.textures.iter().enumerate().all(|(i, t)| match s.reads.get(&i) {
        Some(_) => true,
        None => p.rec.textures.get(&t.0).is_some_and(|x| matches!(Picture::of(x), Ok(Some(_))) || Picture::of_copy(x, p.plan.levels[i]).is_some()),
    })
}

/// The copies that pass `k` was made for before they ran.
#[cfg(feature = "place")]
type Promised = Vec<(usize, reims_vgpu_vulkan::offload::Late, reims_vgpu_vulkan::offload::LatePlace)>;
#[cfg(feature = "place")]
fn promised(p: &Pass, s: &crate::uirow::Step, k: usize) -> Promised {
    let from = p.plan.textures.iter().enumerate().filter(|(i, _)| !s.reads.contains_key(i)).filter_map(|(_, t)| p.rec.textures.get(&t.0)).filter(|t| t.shared.is_none());
    from.filter_map(|t| t.late.as_ref().and_then(|l| Some((k, l.clone(), l.place().ok()?)))).collect()
}

/// Whether they are there, once Vulkan came, and where they were said to be.
#[cfg(feature = "place")]
fn kept_their_word(all: &Promised) -> Result<(), No> {
    for (k, late, place) in all {
        let b = late.wait(Duration::ZERO).map_err(|e| No("ui-copy".into(), format!("a source of pass {k}: {e}")))?;
        if !b.is_at(place) { return no("row-copy-elsewhere", format!("a source of pass {k} does not lie where its job was made for")) }
    }
    Ok(())
}

/// Lays job `k` and says its number. The numbers of those before it are `of(j)`; `number` is its own, where it has one.
#[allow(clippy::too_many_arguments)]
fn lay(exec: &crate::pvrexec::PvrExecutor, row: &Row, place: &Place, k: usize, job: &Prepared, of: &dyn Fn(usize) -> u64, number: Option<u64>, slot: Option<u32>) -> Result<u64, Stop> {
    let s = &row.steps[k];
    // The buffer's first job, or one that goes on in what the last left there: that is named in every case, and one of a group before is done.
    let last = row.buffers[s.buffer].passes.iter().rfind(|j| **j < k).copied();
    let after: Vec<u64> = s.after.iter().copied().chain(last.filter(|j| !s.after.contains(j))).map(of).collect();
    let on = last.map(|j| place.landing.on(of(j)));
    let beside = crate::uisession::Beside { ta: &job.ta, textures: &job.textures, texels: &job.texels, landing: Some(on.as_ref().unwrap_or(&place.landing)), number, slot, ..Default::default() };
    exec.ui_lay(&crate::uisession::Job { desc: &job.desc, snap: &job.snap, fill: None, before: None, after: &after, anew: false, changes: crate::uipool::changes(&job.snap), source: None, onto: None,
        unordered: false, beside }).map_err(step)
}

/// `SMELT_SHARED_ROWS=instead` and `SMELT_LANDING=instead`: Smelt's rendered row replaces Vulkan's passes and lands directly into their targets.
pub fn rows_instead() -> bool {
    #[cfg(test)]
    if let Some(on) = tests::INSTEAD.get() { return on }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("SMELT_SHARED_ROWS").is_ok_and(|v| v.trim() == "instead")
            && std::env::var("SMELT_LANDING").is_ok_and(|v| v.trim() == "instead")
    })
}

/// What a row in Vulkan's stead is left to Vulkan by after all: a buffer of it is as it was before our jobs. A job that the GPU dropped has a fence that comes as if all were well (all3, submit 147), and
/// nobody holds such a row against Vulkan's: without this look iOS's picture would be the filling. One that loads and truly changes nothing is Vulkan's too, which costs its drawing and is never wrong.
/// Of a picture that several passes draw, one dropped among them is not seen here.
pub const NOTHING_DRAWN: &str = "row-nothing-drawn";

/// Whether our jobs changed every picture of the row, wherever [`grid`] looks. `before`: what those held that were there before it.
fn all_drawn(row: &Row, places: &[Place], before: &BTreeMap<usize, (Vec<[u8; 4]>, Vec<u64>)>, cpu: &dyn Cpu) -> Result<(), No> {
    for (b, (of, p)) in row.buffers.iter().zip(places).enumerate() {
        let bpp = uipass::texel_bytes(of.format as u32).map(u64::from).ok_or_else(|| No(format!("ui-target-format:{}", of.format), "no such target".into()))?;
        let new;
        let at = match before.get(&b) { Some((_, at)) => at, None => { new = grid(&p.at, of.size, bpp); &new } };
        let now = cpu.words(p.at.fd, p.at.size, at).ok_or_else(|| No("landing-look".into(), "the CPU cannot read a buffer".into()))?;
        let as_it_was = match before.get(&b) { Some((was, _)) => now == *was, None => now.iter().all(|w| *w == [crate::iosgpu::UNWRITTEN; 4]) };
        if as_it_was { return no(NOTHING_DRAWN, format!("picture {b} of {}, {}x{}: DROPPED, or nothing drawn", row.buffers.len(), of.size.0, of.size.1)) }
    }
    Ok(())
}

/// Draws the row while Vulkan waits. `make(k)` describes pass `k`; it is asked when the pictures are ours, in order, and what it says of a texture the row drew does not count. `submit(k, ..)`
/// right before job `k` goes. `m`'s kicker is of the full target; a pass into another format than it has gets one of its own.
///
/// With `ahead` the passes that are [`known`] are made and laid as soon as the command buffer was committed and its buffers' bytes are final, until Vulkan comes; each is sent in its place in the row, after the
/// turn was asked for, as ever. A job is the same, word for word, whenever it is made.
#[allow(clippy::too_many_arguments)]
pub fn land(m: &Maker, row: &Row, passes: &[Pass], places: &[Place], make: &mut dyn FnMut(usize) -> Result<Ui, No>, how: Levels, ahead: Option<&Ahead>, turn: &dyn Turn, cpu: &dyn Cpu, submit: &mut dyn FnMut(usize) -> Result<(), No>) -> Landed {
    let mut held = Held(turn, TurnEnd::Untouched);
    let exec = Arc::clone(&m.kicker.exec);
    let bytes = |f: u64| uipass::texel_bytes(f as u32).map(u64::from).ok_or_else(|| No(format!("ui-target-format:{f}"), "no such target".into()));
    let (mut sent, mut waited, mut before) = (Vec::new(), None, BTreeMap::new());
    let at = |b: usize| (&places[b].at, places[b].id);
    // The numbers of the row's jobs, where some are laid before those they come after; and which those are.
    let (mut first, mut laid) = (None, vec![false; passes.len()]);
    // Where the levels a job reads lie beside it: texture and address.
    let mut beside = vec![Vec::new(); passes.len()];
    // What was read ahead, by pass, where it is to be proved.
    let mut read: Vec<(usize, Vec<Arc<Vec<u8>>>)> = Vec::new();
    // While these live no other copy of iDroid's goes where a job was made to read one.
    #[cfg(feature = "place")]
    let mut copies = Promised::new();
    let theirs = |job: &Prepared, k: usize| -> Vec<(usize, u64)> { job.texels.iter().filter(|x| x.id >> 16 == (LEVELS >> 16 | k as u64)).map(|x| ((x.id & 0xffff) as usize, x.va)).collect() };
    let room = || match exec.ui_others_at_once() { n if n < passes.len() => Err(No("row-slots".into(), format!("{} passes, and {n} jobs at once", passes.len()))), _ => Ok(()) };
    // Those that no kept job served though they are on (`SMELT_UI_KEEP`): what a kept job costs beyond a patch comes when nobody waits.
    let (mut again, quick) = (Vec::new(), crate::uikeep::quick());
    let made = (|| -> Result<(), Stop> {
        wanted(row, passes, places)?;
        // Before Vulkan waits: the buffers are nobody else's. What one is to hold ahead comes with the turn.
        if !places.iter().filter(|p| !p.at.loaded).all(|p| cpu.fill(p.at.fd, p.at.size, crate::iosgpu::UNWRITTEN)) { return Err(No("landing-look".into(), "the CPU cannot write a buffer".into()).into()) }
        // A job that is laid and then not sent is let go by its number.
        if ahead.is_some() || how == Levels::Beside {
            first = Some(Numbers(&exec, exec.ui_numbers(passes.len()).map_err(step)?, passes.len()));
            room()?;
        }
        if let (Some(a), Some(from)) = (ahead, first.as_ref().map(|f| f.1)) {
            #[cfg(feature = "place")]
            let _come = super::ToCome::on();
            let inside = |k: usize| how == Levels::Inside && row.steps[k].reads.values().any(|r| matches!(r, Read::Levels(_)));
            let which: Vec<usize> = (0..passes.len()).filter(|&k| known(&passes[k], &row.steps[k]) && !inside(k) && (a.may)(k)).collect();
            let word = if which.is_empty() { None } else { turn.committed(TURN_WAIT) };
            lap("committed");
            // Why not, if not, by name.
            match word { Some(true) => {} _ => crate::uisession::say(if which.is_empty() { "row-ahead-none" } else if word.is_none() { "row-ahead-no-word" } else { "row-ahead-not-final" }, 1) }
            if word == Some(true) {
                for k in which {
                    // From then on the first job that can go goes first.
                    if turn.came() { break }
                    // What it says before the job is made is what it is held to.
                    #[cfg(feature = "place")]
                    copies.extend(promised(&passes[k], &row.steps[k], k));
                    let ui = make(k)?;
                    if (a.proves)(k) { read.push((k, ui.buffers.clone())) }
                    let job = job(m, row, &passes[k], k, &at, ui, how, false)?;
                    if !crate::uikeep::served() { again.push(k) }
                    beside[k] = theirs(&job, k);
                    let r = lay(&exec, row, &places[row.steps[k].buffer], k, &job, &|j| from + j as u64, Some(from + k as u64), a.slots.get(k).copied());
                    #[cfg(test)]
                    tests::saw(k, &job);
                    crate::uisession::done(job.snap);
                    r?;
                    laid[k] = true;
                    lap("laid");
                }
                crate::uisession::say("row-laid-ahead", laid.iter().filter(|l| **l).count() as u64);
            }
        }
        turn.wait(TURN_WAIT).map_err(|e| No("shared-fence".into(), e))?;
        // Nothing goes that was made for a copy which is not there.
        #[cfg(feature = "place")]
        kept_their_word(&copies)?;
        if let Some(a) = ahead.filter(|_| !read.is_empty()) {
            // For the test alone, and Vulkan waits: a step of its own, which is no part of what the row holds (`turn::steps`).
            lap("begins");
            let r: Result<(), No> = read.drain(..).try_for_each(|(k, was)| { same_bytes(k, &was, &(a.now)(k)?)?; a.same.borrow_mut().push(k); Ok(()) });
            lap(crate::turn::BYTES_PROVED);
            r?;
        }
        for (b, (of, p)) in row.buffers.iter().zip(places).enumerate().filter(|x| x.1.1.at.loaded) {
            let at = grid(&p.at, of.size, bytes(of.format)?);
            before.insert(b, (cpu.words(p.at.fd, p.at.size, &at).ok_or_else(|| No("landing-look".into(), "the CPU cannot read a buffer".into()))?, at));
        }
        for (k, (p, s)) in passes.iter().zip(&row.steps).enumerate() {
            let place = &places[s.buffer];
            if k > 0 && s.group > row.steps[k - 1].group {
                // The CPU reads what the group before drew. That takes its time, and the turn may be gone by then.
                if let Some(&t) = sent.last() { exec.ui_wait(t).map_err(|e| Stop::Fault(format!("{e:?}")))?; }
                turn.wait(Duration::ZERO).map_err(|e| No("shared-fence".into(), format!("between two groups: {e}")))?;
                lap("group");
            }
            // The jobs wait for each other on the GPU. All other jobs of this session go on as its settings say.
            let gpu = |waited: &mut Option<bool>| { let was = exec.ui_fences(true); waited.get_or_insert(was); };
            let t = match first.as_ref().map(|f| f.1) {
                Some(from) if laid[k] => {
                    write_levels(&exec, m, row, places, cpu, p, k, from + k as u64, &beside[k], &sent)?;
                    gpu(&mut waited);
                    submit(k)?;
                    from + k as u64
                }
                _ => {
                    let mut ui = make(k)?;
                    if how == Levels::Inside { with_levels(p.rec, p.plan, s, &mut ui, &mut |t, all| levels_of(row, places, cpu, k, t, all))? }
                    let job = job(m, row, p, k, &at, ui, how, false)?;
                    if !crate::uikeep::served() { again.push(k) }
                    gpu(&mut waited);
                    room()?;
                    // With levels to be written it is laid first, and asked for once they are there.
                    if how == Levels::Inside { submit(k)? }
                    let t = lay(&exec, row, place, k, &job, &|j| sent[j], first.as_ref().map(|f| f.1 + k as u64), ahead.and_then(|a| a.slots.get(k).copied()))?;
                    #[cfg(test)]
                    tests::saw(k, &job);
                    if how == Levels::Beside {
                        write_levels(&exec, m, row, places, cpu, p, k, t, &theirs(&job, k), &sent)?;
                        submit(k)?;
                    }
                    crate::uisession::done(job.snap);
                    t
                }
            };
            exec.ui_kick(t, Some(&|| turn.wait(Duration::ZERO))).map_err(step)?;
            sent.push(t);
            lap("kicked");
        }
        Ok(())
    })();
    // What went is waited for, whatever became of the rest: it reads what Vulkan gets back.
    let over = match (&made, sent.last()) { (Err(Stop::Fault(_)), _) | (_, None) => Ok(()), (_, Some(&t)) => exec.ui_wait(t).map(drop).map_err(|e| Stop::Fault(format!("{e:?}"))) };
    lap("job");
    let end = over.and(made);
    let instead = rows_instead();
    let end = if instead && end.is_ok() { all_drawn(row, places, &before, cpu).map_err(Stop::from) } else { end };
    if matches!(end, Err(Stop::Fault(_))) {
        held.1 = TurnEnd::Broken;
        exec.poison_keep();
        passes.iter().for_each(|p| std::mem::forget(Arc::clone(p.rec)));
    } else if end.is_ok() && instead {
        held.1 = TurnEnd::Drawn;
    }
    drop(held);
    lap("ends");
    crate::uisession::mark_end();
    drop(quick);
    // What was laid and did not go: nobody waits for that any more.
    drop(first);
    match end {
        Err(Stop::Fault(why)) => return Landed::Over(why),
        end => {
            sent.iter().for_each(|&t| exec.ui_release(t));
            if let Some(was) = waited { exec.ui_fences(was); }
            exec.ui_look_due();
            if let Err(Stop::Refused(why)) = end { return Landed::NotDrawn(why) }
        }
    }
    if instead {
        return Landed::Drawn(vec![]);
    }
    let ours: Option<Vec<_>> = row.buffers.iter().zip(places).enumerate().map(|(b, (of, p))| {
        let all = cpu.look(p.at.fd, p.at.size)?;
        let changed = before.get(&b).map(|(was, at)| at.iter().zip(was).any(|(&at, was)| all.get(at as usize..at as usize + 4) != Some(&was[..])));
        Some(Drawn { ours: p.at.rows(&all, bytes(of.format).ok()? as usize * of.size.0 as usize, of.size.1), changed })
    }).collect();
    lap("look");
    if crate::uikeep::on() {
        // Nothing of this is sent, and a pass that is refused now is made anew next time as well.
        let inside = |k: usize| how == Levels::Inside && row.steps[k].reads.values().any(|r| matches!(r, Read::Levels(_)));
        again.retain(|&k| !inside(k));
        crate::uisession::say("row-not-kept", again.len() as u64);
        crate::turn::as_one("kept-for-later", || for k in again {
            if let Ok(j) = make(k).and_then(|ui| job(m, row, &passes[k], k, &at, ui, how, false)) { crate::uisession::done(j.snap) }
        });
    }
    ours.map_or_else(|| Landed::Over("the CPU cannot read a landing buffer".into()), Landed::Drawn)
}

#[cfg(test)]
pub(crate) mod tests {
    /// The levels the CPU put together last, for a test that is alone in its process.
    pub(crate) static PLACED: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

    // Whether this thread's rows are drawn in Vulkan's stead ([`rows_instead`]). None: as the switches say.
    thread_local!(pub(super) static INSTEAD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) });
    // What this thread's rows laid, by pass.
    thread_local!(static SAW: std::cell::RefCell<BTreeMap<usize, Words>> = const { std::cell::RefCell::new(BTreeMap::new()) });
    // How many of them a kept job served.
    thread_local!(static SERVES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    pub(super) fn saw(k: usize, p: &Prepared) { SERVES.set(SERVES.get() + crate::uikeep::served() as u32); SAW.with_borrow_mut(|s| s.insert(k, (p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone()))); }

    use super::super::tests::{Case, Fake, Hands, Seen, case, kicker};
    use super::*;
    use crate::uirow::{self, Asked, Takes};
    use crate::uisession::LandingBuffer;

    /// Memory of iOS's: the target of every pass here lies in it, as the screen does.
    const TARGET_FD: i32 = 30;
    const FDS: [i32; 4] = [70, 71, 72, 73];
    const FULL: (u64, u64) = (780 * 4, (780 * 4 * 1740u64).next_multiple_of(0x10000));

    /// A pass, whose picture it goes on in, and whose it reads.
    #[derive(Clone)]
    struct Say { rec: Arc<PassRecord>, plan: Plan, ui: Ui, before: Option<usize>, reads: Option<usize>, all: Vec<Option<usize>>, covered: bool }

    impl Say {
        /// Metal's `load`.
        fn of(c: &mut Case, load: u64) -> Say {
            c.rec.colors[0].load = load;
            let (rec, plan, ui) = c.made();
            Say { rec, plan, ui, before: None, reads: None, all: vec![], covered: false }
        }
        /// The same into RGBA16F.
        fn half(c: &mut Case, load: u64) -> Say {
            let was = c.rec.clone();
            c.rec.textures.get_mut(&1).unwrap().pixel_format = uipass::RGBA16F;
            c.rec.pipelines.values_mut().for_each(|p| Arc::make_mut(p).colors[0].1 = uipass::RGBA16F);
            let mut s = Say::of(c, load);
            s.ui.format = uipass::RGBA16F;
            c.rec = was;
            s
        }
        /// It samples the 100x36 picture that pass `j` leaves, where it sampled something from outside: iOS's texture is in nobody's shared memory, and no copy of it comes.
        fn reads(self, j: usize) -> Say { self.reads_as(j, BGRA8) }
        fn reads_as(mut self, j: usize, format: u64) -> Say {
            let t = Arc::make_mut(&mut self.rec).textures.get_mut(&3).unwrap();
            (t.shared, t.late, t.pixel_format, t.width, t.height) = (None, None, format, 100, 36);
            self.reads = Some(j);
            self
        }
        /// It may read all levels of a 100x36 texture, and `drawn` says who drew which; `late`: what iDroid's copy of it holds, the levels one behind the other.
        fn levels(mut self, drawn: &[Option<usize>], late: Option<Vec<u8>>) -> Say {
            let i = self.at();
            self = self.reads(0);
            let t = Arc::make_mut(&mut self.rec).textures.get_mut(&3).unwrap();
            t.mipmap_level_count = drawn.len() as u64;
            t.late = late.map(|b| {
                let (l, b) = (reims_vgpu_vulkan::offload::Late::default(), Arc::new(b));
                l.recorded(reims_vgpu_vulkan::offload::LateBytes::new(b.as_ptr() as usize, b.len(), 400, b.clone()));
                l.ready();
                l
            });
            self.plan.levels[i] = drawn.len() as u32;
            (self.reads, self.all) = (None, drawn.to_vec());
            self
        }
        fn on(self, j: usize) -> Say { Say { before: Some(j), ..self } }
        fn at(&self) -> usize { self.plan.textures.iter().position(|t| t.0 == 3).unwrap() }
    }

    fn planned(says: &[Say]) -> Result<Row, No> {
        uirow::row(&says.iter().map(|s| Asked { rec: &s.rec, plan: &s.plan, shared: false, before: s.before, drawn: s.reads.map(|j| (s.at(), vec![Some(j)])).into_iter().chain((!s.all.is_empty()).then(|| (s.at(), s.all.clone()))).collect(), covered: true }).collect::<Vec<_>>(),
            Takes { screen: false, formats: true, levels: true, loads: true })
    }

    /// The CPU, that may touch the landing buffers and nothing else.
    struct Ours(Hands);
    impl Cpu for Ours {
        fn look(&self, fd: i32, n: u64) -> Option<Vec<u8>> { assert!(FDS.contains(&fd)); self.0.look(fd, n) }
        fn mark(&self, fd: i32, _: u64, _: &[u64]) -> bool { panic!("marks in {fd}") }
        fn fill(&self, fd: i32, n: u64, b: u8) -> bool { assert!(FDS.contains(&fd)); self.0.fill(fd, n, b) }
        fn words(&self, fd: i32, n: u64, at: &[u64]) -> Option<Vec<[u8; 4]>> { assert!(FDS.contains(&fd) && at.iter().all(|a| a + 4 <= n)); self.0.words(fd, n, at) }
    }

    /// How a row goes: rows of the full target's or of the pass's own, what the CPU finds at each look, the job that is not to go, and whether any fence comes. `ahead`: made before Vulkan comes, but for pass `not`,
    /// whose buffers may not be read then.
    #[derive(Clone)]
    struct How { shape: (u64, u64), looks: Vec<u8>, stops: usize, hangs: bool, ahead: bool, not: usize, levels: Levels, proves: Option<usize> }
    const WELL: How = How { shape: FULL, looks: Vec::new(), stops: 9, hangs: false, ahead: false, not: 9, levels: Levels::Inside, proves: None };

    type Words = (Vec<smelt_cmd::snap::Buf>, std::collections::HashMap<&'static str, Vec<u32>>, Vec<u32>);
    #[derive(Debug)]
    struct Got { end: Landed, order: String, behind: Vec<bool>, merged: u32, imported: Vec<(i32, u64, u64)>, ends: Vec<TurnEnd>, free: usize, jobs: Vec<Words> }

    fn fake(seen: &Seen) -> Fake { Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() } }

    fn go_in(c: &Case, says: &[Say], row: &Row, how: How, turn: &dyn Fn(Seen) -> Box<dyn Turn>) -> Got {
        let source = c.rec.textures[&3].shared.unwrap();
        // iOS's own target is there to be mapped, if anybody asked for it.
        let full = how.shape.0 == FULL.0;
        // Bytes of a row and in all: those of RGBA16F are twice as many in full rows, and in rows of the pass's own by its width.
        let shape = |format: u64| match (full, format) { (_, BGRA8) => how.shape, (true, _) => (780 * 8, (780 * 8 * 1740u64).next_multiple_of(0x10000)), _ => ((100u64 * 8).next_multiple_of(128), 0x10000) };
        let sizes: Vec<_> = [(source.fd, source.size), (TARGET_FD, 0x40_0000)].into_iter().chain(FDS.iter().enumerate().map(|(i, f)| (*f, row.buffers.get(i).map_or(how.shape.1, |b| shape(b.format).1)))).collect();
        let (k, seen) = kicker(&c.dir, &c.base, &sizes, how.hangs);
        seen.lock().unwrap().open = Some(Default::default());
        let mut buffers: Vec<_> = FDS.iter().map(|&f| LandingBuffer::made(f, Arc::new(()))).collect();
        let places: Vec<_> = row.buffers.iter().zip(&mut buffers).zip(FDS).map(|((b, l), fd)| Place {
            at: Buffer { fd, offset: 0, size: shape(b.format).1, bytes_per_row: shape(b.format).0, rows: if full { 1740 } else { b.size.1 }, loaded: b.ahead }, id: 200 + fd as u64, landing: l.next().unwrap() }).collect();
        let passes: Vec<_> = says.iter().map(|s| Pass { rec: &s.rec, plan: &s.plan, covered: s.covered }).collect();
        let mut went = Vec::new();
        SAW.take();
        // The bytes as they are when the row goes: one of the pass that `how` names is another.
        let now = |k: usize| {
            let mut b = says[k].ui.buffers.clone();
            if how.proves == Some(k) { let last = Arc::make_mut(b.last_mut().unwrap()); *last.last_mut().unwrap() ^= 1 }
            Ok(b)
        };
        let end = {
            let turn = turn(seen.clone());
            land(&c.maker(&k), row, &passes, &places, &mut |k| Ok(says[k].ui.clone()), how.levels, how.ahead.then_some(&Ahead { may: &|k| k != how.not, slots: &[], proves: &|_| how.proves.is_some(), now: &now, same: Default::default() }), &*turn, &Ours(Hands { seen: Some(seen.clone()), looks: how.looks.into(), ..Hands::default() }), &mut |k| {
                assert!(crate::uikeep::is_quick(), "Vulkan waits");
                if k == how.stops { return no("told", "to stop") }
                went.push(k);
                Ok(())
            })
        };
        let saw = SAW.take();
        let jobs = went.iter().filter_map(|k| saw.get(k).cloned()).collect();
        drop(places);
        let free = buffers.iter_mut().filter_map(|b| b.next()).count();
        let mut log = seen.lock().unwrap();
        let order = std::mem::take(&mut log.order);
        let ends = order.iter().filter_map(|o| match o.as_str() { "done Untouched" => Some(TurnEnd::Untouched), "done Broken" => Some(TurnEnd::Broken), "done Drawn" => Some(TurnEnd::Drawn), _ => None }).collect();
        Got { end, order: order.join(" "), behind: log.behind.clone(), merged: log.merged, imported: log.imported.clone(), ends, free, jobs }
    }

    fn go(c: &Case, says: &[Say], how: How) -> Got { go_in(c, says, &planned(says).unwrap_or_else(|n| panic!("{}: {}", n.0, n.1)), how, &|seen| Box::new(fake(&seen))) }

    fn picture(b: u8, changed: Option<bool>) -> Drawn { Drawn { ours: vec![b; 100 * 4 * 36], changed } }
    fn told(end: &Landed) -> String { if let Landed::Drawn(d) = end { format!("{:?}", d.iter().map(|d| (d.ours.len(), d.ours[0], d.changed)).collect::<Vec<_>>()) } else { format!("{end:?}") } }

    /// Three passes, each reading the picture of the one before: Vulkan is waited for once, every job goes without waiting for the one before on the CPU, and the kernel is told whom it comes
    /// after; Vulkan goes on once, untouched, behind the last, and only then the pictures are read. One that is refused, or a job that never ends, ends the row.
    #[test]
    fn a_row_is_one_turn_and_the_gpu_keeps_its_order() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_is_one_turn_and_the_gpu_keeps_its_order") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let one = Say::of(&mut c, 2);
        let source = one.rec.textures[&3].shared.unwrap();
        let chain = |n: usize| (0..n).map(|k| if k == 0 { one.clone() } else { one.clone().reads(k - 1) }).collect::<Vec<_>>();
        let looks = How { looks: vec![1, 2, 3], ..WELL };
        let g = go(&c, &chain(3), looks.clone());
        assert!(g.end == Landed::Drawn((1..4).map(|b| picture(b, None)).collect()), "{}", told(&g.end));
        assert_eq!(g.order, format!("fill fill fill wait import {} import 70 wait kick import 70 import 71 wait kick import 71 import 72 wait kick done Untouched look look look", source.fd));
        assert_eq!((g.behind, g.ends, g.free), (vec![false, true, true], vec![TurnEnd::Untouched], 4), "the first waits for nobody, each other one for the one before");
        // Each buffer is the target of one job and the texture of the next, whole, at two addresses.
        for fd in [70, 71] {
            let v: Vec<_> = g.imported.iter().filter(|x| x.0 == fd).collect();
            assert!(v.len() == 2 && v[0].1 == RELOCATED_TARGET_VA && v[1].1 != v[0].1 && v.iter().all(|x| x.2 == FULL.1), "{v:x?}");
        }
        println!("KIND a row of three: {}", g.order);
        // By name, before Vulkan is asked.
        let class = |spoil: &dyn Fn(&mut Vec<Say>)| {
            let row = planned(&chain(3)).unwrap();
            let mut says = chain(3);
            spoil(&mut says);
            let g = go_in(&c, &says, &row, looks.clone(), &|seen| Box::new(fake(&seen)));
            assert!(!g.order.contains("wait") && g.ends == [TurnEnd::Untouched], "{}", g.order);
            match g.end { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") }
        };
        assert_eq!(class(&|s| s[1].plan.load = true), "row-load");
        assert_eq!(class(&|s| s[1].plan.undefined = true), "row-undefined");
        assert_eq!(class(&|s| s[1].plan.format = uipass::RGBA16F), "row-format");
        assert_eq!(class(&|s| s[1].plan.part = Some((8, 8))), "turn-part");
        assert_eq!(class(&|s| { s.pop(); }), "row-order");
        assert_eq!(planned(&[one.clone(), one.clone().reads(1)]).unwrap_err().0, "row-order");
        // More passes than jobs at once: said before any job goes.
        let g = go(&c, &chain(4), looks);
        assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == "row-slots") && !g.order.contains("kick"), "{:?} {}", g.end, g.order);
    }

    /// The screen loaded, a pass that reads it, the screen loaded on. One buffer for the screen, which holds before the first job what the screen held: the third job goes on in it, behind the first, which drew
    /// there, and the second, which reads it. Its job is, word for word, the first one's, and that is the one of a landing by itself. In full rows and in rows of the pass's own.
    #[test]
    fn a_pass_that_loads_goes_on_in_the_picture_s_buffer() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_pass_that_loads_goes_on_in_the_picture_s_buffer") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        for shape in [FULL, (512, 0x10000)] {
            let says = [loads.clone(), clears.clone().reads(0), loads.clone().on(0)];
            let g = go(&c, &says, How { shape, looks: vec![7, 1, 2], ..WELL });
            // Two pictures of three passes, the first with what was there before the row.
            assert!(g.end == Landed::Drawn(vec![picture(1, Some(true)), picture(2, None)]), "{}", told(&g.end));
            let source = says[0].rec.textures[&3].shared.unwrap().fd;
            // What the buffer is to hold ahead comes with the turn: it is not filled, and looked at only then.
            assert_eq!(g.order, format!("fill wait words import {source} import 70 wait kick import 70 import 71 wait kick import {source} import 70 wait kick done Untouched look look"));
            assert_eq!((g.behind, g.merged, g.ends, g.free), (vec![false, true, true], 1, vec![TurnEnd::Untouched], 4), "the third waits for both");
            assert!(g.jobs[0] == g.jobs[2] && g.jobs[0] != g.jobs[1], "going on is another job than beginning");
            println!("KIND a row that loads, rows of {}: {}", shape.0, g.order);
            // The landing of the same pass by itself.
            let (k, seen) = kicker(&c.dir, &c.base, &[(source, says[0].rec.textures[&3].shared.unwrap().size), (70, shape.1)], false);
            let (mut buffer, mut job) = (LandingBuffer::made(70, Arc::new(())), None);
            let at = Buffer { fd: 70, offset: 0, size: shape.1, bytes_per_row: shape.0, rows: if shape == FULL { 1740 } else { 36 }, loaded: true };
            let landing = buffer.next().unwrap();
            let end = super::super::land(&c.maker(&k), &loads.rec, &loads.plan, &mut || Ok(loads.ui.clone()), &at, &landing, &fake(&seen), &Hands::default(), &mut |p| { job = Some((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
            assert!(matches!(end, super::super::Landed::Drawn { .. }) && job.as_ref() == Some(&g.jobs[0]), "not the job of a landing by itself: {}", matches!(end, super::super::Landed::Drawn { .. }));
            // Nothing changed wherever it was looked at.
            let g = go(&c, &says, How { shape, looks: vec![1, 1, 2], ..WELL });
            assert!(g.end == Landed::Drawn(vec![picture(1, Some(false)), picture(2, None)]), "{}", told(&g.end));
        }
        // The first clears: then the buffer is ours from the beginning, and the pass that loads finds what our own job left.
        let says = [clears.clone(), clears.clone().reads(0), loads.clone().on(0)];
        let g = go(&c, &says, How { looks: vec![1, 2], ..WELL });
        assert!(g.end == Landed::Drawn(vec![picture(1, None), picture(2, None)]) && g.order.starts_with("fill fill wait import"), "{} {}", told(&g.end), g.order);
        // The buffer does not hold what the row says of it.
        let mut row = planned(&[loads.clone(), clears.clone().reads(0)]).unwrap();
        row.buffers[0].ahead = false;
        let with = |row: &Row, says: &[Say], shape| match go_in(&c, says, row, How { shape, ..WELL }, &|seen| Box::new(fake(&seen))) { Got { end: Landed::NotDrawn(n), order, .. } if !order.contains("wait") => n.0, g => format!("{} {}", told(&g.end), g.order) };
        assert_eq!(with(&row, &[clears.clone(), clears.clone().reads(0)], FULL), "row-load");
        // RGBA16F was captured loading in rows as long as its width alone.
        let mut half = [loads.clone(), clears.clone()];
        half.iter_mut().for_each(|s| { s.plan.format = uipass::RGBA16F; Arc::make_mut(&mut s.rec).textures.get_mut(&1).unwrap().pixel_format = uipass::RGBA16F });
        let row = planned(&half).unwrap();
        assert_eq!(with(&row, &half, (896, 0x10000)), "landing-row-load");
    }

    /// BGRA8, RGBA16F that reads it, and the first drawn on, which reads the RGBA16F: each pass has a target of its own format, and its job is, word for word, the one of a landing by itself. In full rows and
    /// in rows of the pass's own. The step is off without its word.
    #[test]
    fn a_row_holds_both_formats() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_holds_both_formats") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads, half) = (Say::of(&mut c, 2), Say::of(&mut c, 1), Say::half(&mut c, 2));
        assert_eq!((half.plan.format, clears.plan.format), (uipass::RGBA16F, BGRA8));
        let says = [clears.clone(), half.clone().reads(0), loads.on(0).reads_as(1, uipass::RGBA16F)];
        let off = uirow::row(&says.iter().map(|s| Asked { rec: &s.rec, plan: &s.plan, shared: false, before: s.before, drawn: s.reads.map(|j| (s.at(), vec![Some(j)])).into_iter().collect(), covered: true }).collect::<Vec<_>>(),
            Takes { formats: false, ..Takes::ALL });
        assert_eq!(off.unwrap_err().0, "row-format");
        for shape in [FULL, (512, 0x10000)] {
            let g = go(&c, &says, How { shape, looks: vec![1, 2], ..WELL });
            assert!(g.end == Landed::Drawn(vec![picture(1, None), Drawn { ours: vec![2; 100 * 8 * 36], changed: None }]), "{}", told(&g.end));
            let source = clears.rec.textures[&3].shared.unwrap();
            assert_eq!(g.order, format!("fill fill wait import {} import 70 wait kick import 70 import 71 wait kick import 71 import 70 wait kick done Untouched look look", source.fd));
            assert_eq!((g.behind, g.ends, g.free), (vec![false, true, true], vec![TurnEnd::Untouched], 4));
            // The memory of both is mapped whole, each by its own length.
            let long = if shape == FULL { 0xa6_0000 } else { 0x1_0000 };
            assert!(g.imported.iter().filter(|x| x.0 == 71).all(|x| x.2 == long) && g.imported.iter().filter(|x| x.0 == 70).all(|x| x.2 == shape.1), "{:x?}", g.imported);
            println!("KIND a row of both formats, rows of {}: {}", shape.0, g.order);
            // The same RGBA16F pass behind another of its format, and first of a row: the format of the row's first pass is nothing to it.
            let first = [half.clone(), clears.clone()];
            let h = go(&c, &first, How { shape, looks: vec![2, 1], ..WELL });
            let (k, seen) = kicker(&c.dir, &c.base, &[(source.fd, source.size), (70, long)], false);
            let k = k.on(uipass::TARGET, uipass::target_format(uipass::RGBA16F).unwrap());
            let (mut buffer, mut job) = (LandingBuffer::made(70, Arc::new(())), None);
            let at = Buffer { fd: 70, offset: 0, size: long, bytes_per_row: if shape == FULL { 6240 } else { 896 }, rows: if shape == FULL { 1740 } else { 36 }, loaded: false };
            let landing = buffer.next().unwrap();
            let end = super::super::land(&c.maker(&k), &half.rec, &half.plan, &mut || Ok(half.ui.clone()), &at, &landing, &fake(&seen), &Hands::default(), &mut |p| { job = Some((p.snap.bufs.clone(), p.snap.parts.clone(), p.ta.clone())); Ok(()) });
            assert!(matches!(end, super::super::Landed::Drawn { .. }) && job.as_ref() == Some(&h.jobs[0]), "not the job of a landing by itself");
            let b = go(&c, &[clears.clone(), clears.clone()], How { shape, looks: vec![1, 2], ..WELL });
            assert!(h.jobs[1] == b.jobs[1] && g.jobs[0] == b.jobs[0], "a pass into BGRA8 is another beside RGBA16F");
        }
    }

    /// Two levels drawn by the row and a pass that may read both: a group ends before it, the CPU puts the levels together out of the two buffers, and the job holds them as the vendor would have placed them. A
    /// level the row did not draw comes out of iDroid's copy. A pass that goes on in a picture of the group before finds what was left there.
    #[test]
    fn a_reader_of_levels_begins_a_group() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_reader_of_levels_begins_a_group") { return }
        let (Some(mut c), Some(mut d)) = (case(100, 36, 128), case(50, 18, 128)) else { return };
        let (top, small, loads) = (Say::of(&mut c, 2), Say::of(&mut d, 2), Say::of(&mut c, 1));
        let all = |a: u8, b: u8| [vec![a; 400 * 36], vec![b; 200 * 18]].concat();
        // The levels lie in the job, placed.
        let holds = |job: &Words, levels: &[u8]| {
            let want = crate::uimips::place(levels, 100, 36, 2, 4).unwrap();
            let want: Vec<u32> = want.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
            job.0.iter().any(|b| b.words.windows(want.len()).step_by(0x400).any(|w| w == want))
        };
        let source = top.rec.textures[&3].shared.unwrap().fd;
        let says = [top.clone(), small.clone().reads(0), top.clone().levels(&[Some(0), Some(1)], None)];
        let row = planned(&says).unwrap();
        assert_eq!(row.steps.iter().map(|s| (s.group, s.after.clone())).collect::<Vec<_>>(), [(0, vec![]), (0, vec![0]), (1, vec![])]);
        let g = go(&c, &says, How { looks: vec![0x11, 0x22, 1, 2, 3], ..WELL });
        assert!(matches!(&g.end, Landed::Drawn(d) if d.iter().map(|d| d.ours[0]).eq([1, 2, 3])), "{}", told(&g.end));
        assert_eq!(g.order, format!("fill fill fill wait import {source} import 70 wait kick import 70 import 71 wait kick wait look look import 72 wait kick done Untouched look look look"));
        assert_eq!((g.behind, g.free), (vec![false, true, false], 4), "the CPU waited, so the GPU does not");
        assert!(holds(&g.jobs[2], &all(0x11, 0x22)) && !holds(&g.jobs[2], &all(0x22, 0x11)));
        println!("KIND a row of two groups: {}", g.order);

        // The second level is iOS's, and comes with the copy.
        let says = [top.clone(), top.clone().levels(&[Some(0), None], Some(all(0x66, 0x77)))];
        let g = go(&c, &says, How { looks: vec![0x11, 1, 2], ..WELL });
        assert!(matches!(g.end, Landed::Drawn(_)) && holds(&g.jobs[1], &all(0x11, 0x77)), "{} {}", told(&g.end), g.order);
        assert_eq!(g.order.matches("look").count(), 3);

        // It goes on in the first picture, a group later.
        let says = [top.clone(), top.clone(), loads.clone().on(0).levels(&[Some(1), None], Some(all(0x66, 0x77)))];
        let g = go(&c, &says, How { looks: vec![0x11, 1, 2], ..WELL });
        assert!(matches!(g.end, Landed::Drawn(_)) && holds(&g.jobs[2], &all(0x11, 0x77)), "{} {}", told(&g.end), g.order);
        assert_eq!(g.imported.iter().filter(|x| x.0 == 70 && x.1 == RELOCATED_TARGET_VA).count(), 2);

        // By name, before Vulkan is asked.
        let class = |says: &[Say], row: &Row| { let g = go_in(&c, says, row, WELL, &|seen| Box::new(fake(&seen))); assert!(!g.order.contains("wait"), "{}", g.order); match g.end { Landed::NotDrawn(n) => n.0, e => format!("{e:?}") } };
        let says = [top.clone(), top.clone().levels(&[Some(0), None], None)];
        assert_eq!(class(&says, &planned(&says).unwrap()), "row-levels");
        let says = [top.clone(), small.clone().reads(0), top.clone().levels(&[Some(0), Some(1)], None)];
        let mut same = planned(&says).unwrap();
        same.steps[2].group = 0;
        assert_eq!(class(&says, &same), "row-levels");
        let mut back = planned(&says).unwrap();
        back.steps[0].group = 2;
        assert_eq!(class(&says, &back), "row-order");
    }

    /// The failure cases between two groups. No job of the second goes, the word is "untouched", and no picture is looked at for the compare.
    #[test]
    fn whatever_fails_between_two_groups_leaves_the_row_to_vulkan() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::whatever_fails_between_two_groups_leaves_the_row_to_vulkan") { return }
        let (Some(mut c), Some(mut d)) = (case(100, 36, 128), case(50, 18, 128)) else { return };
        let (top, small) = (Say::of(&mut c, 2), Say::of(&mut d, 2));
        let says = [top.clone(), small.reads(0), top.levels(&[Some(0), Some(1)], None)];
        let row = planned(&says).unwrap();
        let well = || How { looks: vec![0x11, 0x22, 1], ..WELL };
        type Turns<'a> = &'a dyn Fn(Seen) -> Box<dyn Turn>;
        let usual: Turns = &|seen| Box::new(fake(&seen));
        let leaves: Turns = &|seen| Box::new(Leaves(fake(&seen), 4.into()));
        let later: Turns = &|seen| Box::new(Leaves(fake(&seen), 5.into()));
        let f = crate::iosgpu::UNWRITTEN;
        for (what, how, turn, class, looks) in [("the turn is lost between two groups", well(), leaves, "shared-fence", 0), ("the turn is lost while the levels are placed", well(), later, "shared-job", 2),
            ("the second group's job is refused", How { stops: 2, ..well() }, usual, "told", 2), ("a level's job was dropped", How { looks: vec![0x11, f, 1], ..well() }, usual, "row-dropped", 2), ("no fence", How { hangs: true, ..well() }, usual, "over", 0)] {
            let g = go_in(&c, &says, &row, how, turn);
            let got = match &g.end { Landed::NotDrawn(n) => n.0.as_str(), Landed::Over(_) => "over", Landed::Drawn(_) => "drawn" };
            assert_eq!(got, class, "{what}: {:?} {}", g.end, g.order);
            assert_eq!((g.order.matches("kick").count(), g.order.matches("look").count()), (2, looks), "{what}: {}", g.order);
            assert_eq!(g.ends, [if class == "over" { TurnEnd::Broken } else { TurnEnd::Untouched }], "{what}");
            assert_eq!(g.free == 4, class != "over", "{what}: {} free", g.free);
            println!("KIND a row of two groups, {what}: {}", g.order);
        }
    }

    /// An RGBA16F picture drawn on within a row, and one that was there before it: taken where the buffer has the full target's rows, which is how such a load was captured, and refused by name in rows of the
    /// pass's own. So a row whose BGRA8 pictures have rows of their own may hold it, if iDroid makes this one buffer a full one.
    #[test]
    fn a_row_goes_on_in_rgba16f_in_full_rows() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_goes_on_in_rgba16f_in_full_rows") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, half, on) = (Say::of(&mut c, 2), Say::half(&mut c, 2), Say::half(&mut c, 1));
        for (what, says, looks, want) in [("drawn on", vec![half.clone(), clears.clone().reads_as(0, uipass::RGBA16F), on.clone().on(0)], vec![1, 2], vec![(100 * 8 * 36, None), (100 * 4 * 36, None)]),
            ("there before", vec![on.clone(), clears.clone().reads_as(0, uipass::RGBA16F)], vec![7, 1, 2], vec![(100 * 8 * 36, Some(true)), (100 * 4 * 36, None)])] {
            let g = go(&c, &says, How { looks, ..WELL });
            assert!(matches!(&g.end, Landed::Drawn(d) if d.iter().map(|d| (d.ours.len(), d.changed)).collect::<Vec<_>>() == want), "{what}: {} {}", told(&g.end), g.order);
            // Its own length, and going on is another job than beginning.
            assert!(g.imported.iter().filter(|x| x.0 == 70).all(|x| x.2 == 0xa6_0000) && (says.len() < 3 || g.jobs[2] != g.jobs[0]), "{what}: {:x?}", g.imported);
            println!("KIND a row with RGBA16F {what}: {}", g.order);
            let g = go(&c, &says, How { shape: (512, 0x10000), ..WELL });
            assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == "landing-row-load") && !g.order.contains("wait"), "{what}: {:?}", g.end);
        }
    }

    /// Tells of the commit as `word` says, and Vulkan comes at the look numbered `at`.
    struct Told(Fake, Option<bool>, std::cell::Cell<u32>);
    impl Turn for Told {
        fn vulkan_drew(&self) -> bool { false }
        fn wait(&self, most: Duration) -> Result<(), String> { self.0.wait(most) }
        fn came(&self) -> bool { self.2.set(self.2.get().saturating_sub(1)); self.2.get() == 0 }
        fn committed(&self, _: Duration) -> Option<bool> { self.0.seen.lock().unwrap().order.push("committed".into()); self.1 }
        fn done(&self, end: TurnEnd) { self.0.done(end) }
    }

    /// Made ahead, a row is the same jobs, word for word, each behind the same ones, in the same order: only before Vulkan comes. A pass of which something is known in the turn alone is made there, in its place,
    /// though those behind it are laid by then. Vulkan comes meanwhile: the rest is made in the turn. Without the word that the bytes are final everything is as without.
    #[test]
    fn a_row_is_laid_before_vulkan_comes() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_is_laid_before_vulkan_comes") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        let source = clears.rec.textures[&3].shared.unwrap().fd;
        let says = [clears.clone(), clears.clone().reads(0), loads.clone().on(0)];
        let row = planned(&says).unwrap();
        let how = |ahead, not| How { looks: vec![1, 2], ahead, not, ..WELL };
        let plain = go(&c, &says, how(false, 9));
        let with = |says: &[Say], row: &Row, h: How, word, at: u32| go_in(&c, says, row, h, &|seen| Box::new(Told(fake(&seen), word, at.into())));
        let same = |g: &Got, what: &str| {
            assert!(g.end == plain.end && g.jobs == plain.jobs && g.jobs.len() == 3, "{what}: {} {}", told(&g.end), g.order);
            assert_eq!((&g.behind, g.merged, &g.ends, g.free), (&plain.behind, plain.merged, &plain.ends, 4), "{what}");
        };
        let g = with(&says, &row, how(true, 9), Some(true), 99);
        same(&g, "all ahead");
        assert_eq!(g.order, format!("fill fill committed import {source} import 70 import 70 import 71 import {source} import 70 wait wait kick wait kick wait kick done Untouched look look"));
        println!("KIND a row laid ahead: {}", g.order);
        // The first pass, or the one in the middle, is made in the turn.
        for (not, order) in [(0, format!("import 70 import 71 import {source} import 70 wait import {source} import 70 wait kick wait kick wait kick")), (1, format!("import {source} import 70 import {source} import 70 wait wait kick import 70 import 71 wait kick wait kick"))] {
            let g = with(&says, &row, how(true, not), Some(true), 99);
            same(&g, "all but one");
            assert_eq!(g.order, format!("fill fill committed {order} done Untouched look look"));
        }
        // Vulkan is there after the first job.
        let g = with(&says, &row, how(true, 9), Some(true), 2);
        same(&g, "Vulkan comes");
        assert_eq!(g.order, format!("fill fill committed import {source} import 70 wait wait kick import 70 import 71 wait kick import {source} import 70 wait kick done Untouched look look"));
        for word in [Some(false), None] {
            let g = with(&says, &row, how(true, 9), word, 99);
            same(&g, "no word");
            assert_eq!(g.order.replace("committed ", ""), plain.order);
        }
        // Levels that the CPU places are known between the groups alone; what comes after their reader is laid before, and goes behind it.
        let says = [clears.clone(), clears.clone().levels(&[Some(0), None], Some(vec![0x22; 400 * 36 + 200 * 18])), clears.clone().reads(1)];
        let row = planned(&says).unwrap_or_else(|n| panic!("{}: {}", n.0, n.1));
        assert_eq!(row.steps.iter().map(|s| s.group).collect::<Vec<_>>(), [0, 1, 1]);
        let how = |ahead| How { looks: vec![0x11, 1, 2, 3], ahead, levels: Levels::Beside, ..WELL };
        let (a, b) = (with(&says, &row, how(false), None, 99), with(&says, &row, how(true), Some(true), 99));
        assert!(a.end == b.end && a.jobs == b.jobs && a.behind == b.behind && b.jobs.len() == 3, "{} {}", told(&b.end), b.order);
        assert_eq!(b.order, format!("fill fill fill committed import {source} import 70 import 71 import 71 import 72 wait wait kick wait look wait kick wait kick done Untouched look look look"));
        assert!(!a.order.contains("kick wait kick") && b.order.contains("look wait kick"), "{}", a.order);
        // What the CPU wrote, whether the job was laid ahead or in its turn: the levels as they are placed, once, and where the job's own entry says that its texture lies.
        let placed = crate::uimips::place(&[vec![0x11; 400 * 36], vec![0x22; 200 * 18]].concat(), 100, 36, 2, 4).unwrap();
        for ahead in [true, false] {
            crate::uisession::REWRITTEN.take();
            let g = with(&says, &row, how(ahead), Some(true), 99);
            let wrote = crate::uisession::REWRITTEN.take();
            assert!(wrote.len() == 1 && wrote[0].1 == placed, "{ahead}: {} writes", wrote.len());
            let of = &says[1].ui.textures[says[1].at()];
            let texture = uipass::Texture { format: BGRA8 as u32, width: 100, height: 36, levels: 2, bytes: Arc::default(), ..of.clone() };
            let entry = uipass::image(&texture, wrote[0].0, Some(&uipass::Span { va: wrote[0].0, size: (placed.len() as u64).next_multiple_of(0x1000), row: 0, placed: true })).unwrap();
            assert!(g.jobs[1].0.iter().any(|b| b.words.windows(8).any(|w| w == entry)), "{ahead}: the job's texture is not at {:#x}", wrote[0].0);
        }
        // In the job itself, as without the switch, they can only be known then; and the picture is the same.
        let inside = with(&says, &row, How { levels: Levels::Inside, ..how(true) }, Some(true), 99);
        assert!(inside.end == a.end && inside.behind == a.behind && inside.jobs[1] != b.jobs[1] && inside.jobs[2] == b.jobs[2], "{} {}", told(&inside.end), inside.order);
        assert_eq!(inside.order, format!("fill fill fill committed import {source} import 70 import 71 import 72 wait wait kick wait look import 71 wait kick wait kick done Untouched look look look"));
        // The job whose levels turn out dropped, or that may not go, is let go though it is laid.
        for (looks, stops, class) in [(vec![crate::iosgpu::UNWRITTEN], 9, "row-dropped"), (vec![0x11], 1, "told")] {
            for ahead in [true, false] {
                let g = with(&says, &row, How { looks: looks.clone(), stops, ..how(ahead) }, Some(true), 99);
                assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == class) && g.free == 4 && g.order.matches("kick").count() == 1, "{class}, {ahead}: {} {}", told(&g.end), g.order);
            }
        }
        println!("KIND a row with levels laid ahead: {}", b.order);
    }

    /// With kept jobs on, row after row: every job is, word for word, the one made anew. While Vulkan waits, or may come, none is kept and none is proved; that is done behind the row, by the pass made once more. So a
    /// kept job serves once its shape was seen, kept, and proved 20 times.
    #[test]
    fn a_row_is_made_of_kept_jobs_and_nobody_waits_for_their_proofs() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_is_made_of_kept_jobs_and_nobody_waits_for_their_proofs") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        let says = [clears.clone(), clears.clone().reads(0), loads.clone().on(0)];
        let row = planned(&says).unwrap();
        let how = |ahead| How { looks: vec![1, 2], ahead, ..WELL };
        let plain = go(&c, &says, how(false));
        crate::uikeep::ON.set(true);
        let mut served = Vec::new();
        for n in 1..=40 {
            SERVES.take();
            let g = go_in(&c, &says, &row, how(n % 2 == 0), &|seen| Box::new(Told(fake(&seen), Some(true), 99.into())));
            assert!(g.end == plain.end && g.jobs == plain.jobs && g.jobs.len() == 3 && g.behind == plain.behind, "row {n}: {} {}", told(&g.end), g.order);
            served.push(SERVES.take());
        }
        crate::uikeep::ON.set(false);
        assert!(!crate::uikeep::is_quick());
        // By the rule: a pass whose next patch needs a proof is made anew, and once more behind the row, where its shape is seen, then kept, then proved. The first two passes are of one shape.
        let proof = |n: u64| n <= 20 || n.is_power_of_two();
        let (mut shapes, mut want) = ([(0u8, 0u64); 2], Vec::new());
        for _ in 1..=40 {
            let mut later = Vec::new();
            for of in [0, 0, 1] { let s = &mut shapes[of]; if s.0 == 2 && !proof(s.1 + 1) { s.1 += 1 } else { later.push(of) } }
            want.push(3 - later.len() as u32);
            for of in later { let s = &mut shapes[of]; if s.0 < 2 { s.0 += 1 } else { s.1 += 1 } }
        }
        assert_eq!(served, want);
        println!("KIND a row of kept jobs: of 40 rows of three passes so many were served: {served:?}");
    }

    /// Whatever ends a row that was laid ahead, nothing of it stays behind: no job goes later, and iDroid's buffers are free.
    #[test]
    fn what_was_laid_and_did_not_go_is_let_go() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::what_was_laid_and_did_not_go_is_let_go") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let one = Say::of(&mut c, 2);
        let says = [one.clone(), one.clone().reads(0), one.clone().reads(1)];
        let row = planned(&says).unwrap();
        type Turns<'a> = &'a dyn Fn(Seen) -> Box<dyn Turn>;
        let usual: Turns = &|seen| Box::new(Told(fake(&seen), Some(true), 99.into()));
        let never: Turns = &|seen| Box::new(Told(Fake { gives: Err("it never came".into()), ..fake(&seen) }, Some(true), 99.into()));
        // The bytes proved, and the same: the row goes. One byte of the last pass is another: nothing goes.
        let g = go_in(&c, &says, &row, How { ahead: true, looks: vec![1, 2, 3], proves: Some(9), ..WELL }, usual);
        assert!(matches!(g.end, Landed::Drawn(_)) && g.jobs.len() == 3, "{}", told(&g.end));
        for k in 0..3 {
            let g = go_in(&c, &says, &row, How { ahead: true, proves: Some(k), ..WELL }, usual);
            assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == BYTES_CHANGED && n.1.contains(&format!("of pass {k}, "))), "{}", told(&g.end));
            assert_eq!((g.order.matches("kick").count(), g.ends, g.free), (0, vec![TurnEnd::Untouched], 4), "{}", g.order);
            // A pass that is made in the turn reads what is there then.
            let g = go_in(&c, &says, &row, How { ahead: true, proves: Some(k), not: k, looks: vec![1, 2, 3], ..WELL }, usual);
            assert!(matches!(g.end, Landed::Drawn(_)), "{}", told(&g.end));
        }
        for (what, stops, turn, class, kicks) in [("Vulkan never comes", 9, never, "shared-fence", 0), ("the first is not to go", 0, usual, "told", 0), ("a later one", 1, usual, "told", 1)] {
            let g = go_in(&c, &says, &row, How { ahead: true, stops, ..WELL }, turn);
            assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == class), "{what}: {}", told(&g.end));
            assert_eq!((g.order.matches("kick").count(), g.ends, g.free), (kicks, vec![TurnEnd::Untouched], 4), "{what}: {}", g.order);
        }
    }

    /// Leaves after so many asks: Vulkan has its pictures back.
    struct Leaves(Fake, std::cell::Cell<u32>);
    impl Turn for Leaves {
        fn vulkan_drew(&self) -> bool { false }
        fn wait(&self, most: Duration) -> Result<(), String> {
            let _ = self.0.wait(most);
            self.1.set(self.1.get().saturating_sub(1));
            if self.1.get() == 0 { Err("the turn is over".into()) } else { Ok(()) }
        }
        fn done(&self, end: TurnEnd) { self.0.done(end) }
    }

    /// SHARED-TARGETS.md, 18, "If our half fails in the middle": whatever fails, and whenever, the turn ends once and never as drawn, behind the last of our jobs that went; the CPU touches our buffers alone, and
    /// iOS's memory, though every pass's target lies in it, is mapped for no job. So the row is Vulkan's as it was. After a job without an end nothing goes any more, and its buffers are given to nobody.
    #[test]
    fn whatever_fails_in_a_row_leaves_it_to_vulkan() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::whatever_fails_in_a_row_leaves_it_to_vulkan") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        assert_eq!(clears.rec.textures[&1].shared.unwrap().fd, TARGET_FD);
        let half = Say::half(&mut c, 2);
        // Of one format, and of both.
        for says in [[loads.clone(), clears.reads(0), loads.clone().on(0)], [loads.clone(), half.reads(0), loads.on(0).reads_as(1, uipass::RGBA16F)]] {
        let both = says[1].plan.format != BGRA8;
        let row = planned(&says).unwrap();
        let well = || How { looks: vec![7, 1, 2], ..WELL };
        type Turns<'a> = &'a dyn Fn(Seen) -> Box<dyn Turn>;
        let usual: Turns = &|seen| Box::new(fake(&seen));
        let leaves: Turns = &|seen| Box::new(Leaves(fake(&seen), 3.into()));
        let never: Turns = &|seen| Box::new(Fake { gives: Err("nobody came".into()), ..fake(&seen) });
        for (what, how, turn, class, kicks) in [("Vulkan never comes", well(), never, "shared-fence", 0), ("refused before the first kick", How { stops: 0, ..well() }, usual, "told", 0), ("a later job is refused", How { stops: 2, ..well() }, usual, "told", 2),
            ("the turn is no longer ours", well(), leaves, "shared-job", 1), ("no fence", How { hangs: true, ..well() }, usual, "over", 1)] {
            let g = go_in(&c, &says, &row, how, turn);
            let got = match &g.end { Landed::NotDrawn(n) => n.0.as_str(), Landed::Over(_) => "over", Landed::Drawn(_) => "drawn" };
            assert_eq!(got, class, "{what}: {:?}", g.end);
            let n = g.order.matches("kick").count();
            assert!(if class == "over" { n >= kicks } else { n == kicks }, "{what}: {}", g.order);
            assert_eq!(g.ends, [if class == "over" { TurnEnd::Broken } else { TurnEnd::Untouched }], "{what}");
            assert!(g.order.rfind("kick").is_none_or(|k| k < g.order.find("done").unwrap()), "{what}: {}", g.order);
            assert!(!g.imported.iter().any(|x| x.0 == TARGET_FD) && !g.order.contains("look"), "{what}: iOS's own picture, or one of a row that is not whole: {}", g.order);
            assert_eq!(g.free == 4, class != "over", "{what}: {} free", g.free);
            println!("KIND a row{}, {what}: {}", if both { " of both formats" } else { "" }, g.order);
        }
        }
    }

    /// In Vulkan's stead a row is drawn only if every picture of it was changed by our jobs; a job that the GPU dropped, whose fence came all the same, leaves the whole row to Vulkan. The look comes before the
    /// turn ends, for after it nobody can take the picture back.
    #[test]
    fn a_dropped_job_never_stands_in_vulkan_s_stead() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_dropped_job_never_stands_in_vulkan_s_stead") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, loads) = (Say::of(&mut c, 2), Say::of(&mut c, 1));
        let filling = crate::iosgpu::UNWRITTEN;
        INSTEAD.set(Some(true));
        // Two pictures: the first is there before the row, the second is not. The CPU sees: the first before, the first behind, the second behind.
        for (what, looks, drawn) in [("both drawn", vec![7, 1, 2], true), ("the first as it was", vec![7, 7, 2], false), ("the second still the filling", vec![7, 1, filling], false)] {
            let g = go(&c, &[loads.clone(), clears.clone().reads(0)], How { looks, ..WELL });
            assert_eq!(g.ends, [if drawn { TurnEnd::Drawn } else { TurnEnd::Untouched }], "{what}: {}", g.order);
            match &g.end { Landed::Drawn(d) => assert!(drawn && d.is_empty(), "{what}"), Landed::NotDrawn(n) => assert!(!drawn && n.0 == NOTHING_DRAWN, "{what}: {n:?}"), e => panic!("{what}: {e:?}") }
            assert!(g.order.rfind("words") > g.order.rfind("kick") && g.order.rfind("words") < g.order.find("done"), "{what}: {}", g.order);
            assert_eq!(g.free, 4, "{what}: {} free", g.free);
        }
        // Beside Vulkan it never says so, whatever was drawn.
        INSTEAD.set(Some(false));
        let g = go(&c, &[loads, clears.reads(0)], How { looks: vec![7, 1, 2], ..WELL });
        INSTEAD.set(None);
        assert_eq!(g.ends, [TurnEnd::Untouched]);
    }

    /// A pass that neither loads nor clears goes in a row where its draws were seen to cover every pixel, at any place of it, and every job is word for word that of a row whose pass clears to zero.
    /// Where they were not, the row is refused by name before Vulkan is asked.
    #[test]
    fn a_row_draws_undefined_contents_as_a_clear() {
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_draws_undefined_contents_as_a_clear") { return }
        let Some(mut c) = case(100, 36, 128) else { return };
        let (clears, undefined) = (Say::of(&mut c, 2), Say::of(&mut c, 0));
        assert_eq!((undefined.plan.undefined, undefined.plan.load, undefined.plan.clear), (true, false, [0; 2]));
        let row = |this: &Say, at: usize| (0..3).map(|k| { let s = if k == at { this.clone() } else { clears.clone() }; if k > 0 { s.reads(k - 1) } else { s } }).collect::<Vec<_>>();
        let how = || How { looks: vec![1, 2, 3], ..WELL };
        for at in 0..3 {
            let want = go(&c, &row(&clears, at), how());
            assert!(matches!(want.end, Landed::Drawn(_)) && want.jobs.len() == 3, "{}", want.order);
            let g = go(&c, &row(&Say { covered: true, ..undefined.clone() }, at), how());
            assert!(matches!(g.end, Landed::Drawn(_)), "{at}: {:?}", g.end);
            assert!(g.jobs == want.jobs, "{at}: not the jobs of a row that clears");
            println!("KIND a row whose pass {at} has undefined contents: the jobs of a clear; {}", g.order);
            let g = go(&c, &row(&undefined, at), how());
            assert!(matches!(&g.end, Landed::NotDrawn(n) if n.0 == "row-undefined") && g.jobs.is_empty() && !g.order.contains("wait") && !g.order.contains("kick"), "{at}: {:?} {}", g.end, g.order);
        }
    }

    /// What the first pass reads from outside is copied in the row's own turn: until Vulkan came the copy is recorded and no more, so where it lies may be asked only then. The job maps the copy's
    /// memory and its texels go through nobody's hands; one that never came ends the row before any job.
    #[cfg(feature = "turn")]
    #[test]
    fn a_row_takes_a_source_that_is_copied_in_its_turn() {
        use reims_vgpu_vulkan::offload::{Late, LateBytes};
        if !crate::uisession::tests::as_on_the_phone("uishared::row::tests::a_row_takes_a_source_that_is_copied_in_its_turn") { return }
        /// The copy is there once Vulkan came, not before; or it failed by then.
        struct Comes<'a>(&'a Fake, Late, bool);
        impl Turn for Comes<'_> {
            fn vulkan_drew(&self) -> bool { false }
            fn wait(&self, most: Duration) -> Result<(), String> {
                if !self.0.seen.lock().unwrap().order.contains(&"wait".to_string()) { if self.2 { self.1.ready() } else { self.1.fail("the copy is lost") } }
                self.0.wait(most)
            }
            fn committed(&self, _: Duration) -> Option<bool> { Some(true) }
            fn done(&self, end: TurnEnd) { self.0.done(end) }
        }
        let Some(mut c) = case(100, 36, 128) else { return };
        c.rec.textures.get_mut(&1).unwrap().shared = None;
        let (_, plan, ui) = c.made();
        const COPY_FD: i32 = 60;
        let size = (780 * 4 * 1740u64).next_multiple_of(0x10000);
        // The same made ahead, for the place that iDroid says; `moved`: the copy lies elsewhere in the end, which iDroid does not do.
        let mut jobs = Vec::new();
        for (comes, ahead, moved) in [(true, false, false), (false, false, false), (true, true, false), (false, true, false), (true, true, true)] {
            if moved && cfg!(not(feature = "place")) { continue }
            let bytes = Arc::new(vec![7u8; 40 * 20 * 8]);
            let late = Late::default();
            // In the second page of its memory.
            late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), 40 * 8, bytes.clone()).with_dmabuf(Some(LateDmaBuf { id: 9, fd: COPY_FD, offset: 0x1000, size: 0x4000 })));
            let mut rec = c.rec.clone();
            let t = rec.textures.get_mut(&3).unwrap();
            (t.shared, t.late) = (None, Some(late.clone()));
            let rec = Arc::new(rec);
            let (k, seen) = kicker(&c.dir, &c.base, &[(COPY_FD, 0x4000), (70, size)], false);
            let mut buffer = LandingBuffer::made(70, Arc::new(()));
            let landing = buffer.next().unwrap();
            let place = Place { at: Buffer { fd: 70, offset: 0, size, bytes_per_row: 780 * 4, rows: 1740, loaded: false }, id: 200, landing };
            let row = Row { buffers: vec![uirow::Buffer { size: (100, 36), format: BGRA8, ahead: false, passes: vec![0] }], steps: vec![uirow::Step { buffer: 0, begin: Begin::Clear, reads: BTreeMap::new(), after: vec![], group: 0 }] };
            let turn = Fake { drew: false, gives: Ok(()), seen: seen.clone(), ends: Default::default() };
            let mut make = |_: usize| {
                let ui = Ui { textures: crate::turn::textures_but(&rec, &plan, &BTreeMap::new())?, ..ui.clone() };
                if moved { late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), 40 * 8, bytes.clone()).with_dmabuf(Some(LateDmaBuf { id: 9, fd: COPY_FD, offset: 0x2000, size: 0x4000 }))) }
                Ok(ui)
            };
            SAW.take();
            let ahead = ahead.then(|| Ahead { may: &|_| true, slots: &[], proves: &|_| false, now: &|_| unreachable!(), same: Default::default() });
            let early = ahead.is_some() && cfg!(feature = "place");
            let end = land(&c.maker(&k), &row, &[Pass { rec: &rec, plan: &plan, covered: false }], &[place], &mut make, Levels::Inside, ahead.as_ref(), &Comes(&turn, late.clone(), comes), &Hands { seen: Some(seen.clone()), looks: vec![1].into(), ..Hands::default() }, &mut |_| Ok(()));
            let order = seen.lock().unwrap().order.join(" ");
            println!("KIND a row's copied source, comes {comes}{}: {order}", if early { ", made for its place" } else { "" });
            if moved {
                assert!(matches!(&end, Landed::NotDrawn(n) if n.0 == "row-copy-elsewhere") && !order.contains("kick"), "{end:?}: {order}");
            } else if comes {
                jobs.push(SAW.take());
                assert!(matches!(end, Landed::Drawn(_)), "{end:?}");
                assert_eq!(order, if early { format!("fill import {COPY_FD} import 70 wait wait kick done Untouched look") } else { format!("fill wait import {COPY_FD} import 70 wait kick done Untouched look") });
            } else {
                assert!(matches!(&end, Landed::NotDrawn(n) if n.0 == "ui-copy") && !order.contains("kick"), "{end:?}: {order}");
            }
        }
        assert!(jobs.len() == 2 && jobs[0] == jobs[1] && jobs[0].len() == 1, "another job, made for the place");
    }

    #[test]
    fn gpu_levels_plan_and_refusals() {
        assert!(!gpu_levels_on());
        let tex = |format: u64, w: u64, h: u64, levels: u64| {
            let mut t = crate::uilive::tests::texture(format, w, h);
            t.mipmap_level_count = levels;
            t
        };
        let Some(pass) = crate::uiown::tests::dumped("step3/smelt-ui/into-2") else { return };
        let Some(pvrsp) = std::env::var_os("PVRSP") else { return };
        let (_, from) = crate::uiown::tests::again(&pass, None, &(0..pass.recs.len()).collect::<Vec<_>>());
        let sampler = *from.samplers.iter().find(|s| s.word == 0).expect("a nearest sampler");
        let kept = crate::uicache::kept_compiles(&std::path::PathBuf::from(pvrsp).join("uicache3"));
        let (push, f) = kept.iter().find_map(|(key, f)| {
            let (r, p) = crate::uiown::tests::pipelines(&format!("pipelines {key}\ntextures ")).pop()?;
            crate::uiown::side(&r).starts_with(crate::uilevels::CARRIER).then_some((p, f))
        }).expect("carrier not in cache");
        let mut pipes = crate::uipass::Pipes::default();
        let pipe = pipes.add(f, push).unwrap();
        // Partial chain is refused for CPU fallback.
        let r = gpu_level_plan(&tex(BGRA8, 104, 32, 3), &[Some(0), None, Some(2)], &pipe, sampler);
        assert!(matches!(r, Err(ref n) if n.0 == "levels-source"), "{r:?}");
        // RGBA16F is refused (`levels-format`).
        let r = gpu_level_plan(&tex(uipass::RGBA16F, 104, 32, 3), &[Some(0), Some(1), Some(2)], &pipe, sampler);
        assert!(matches!(r, Err(ref n) if n.0 == "levels-format"), "{r:?}");
        // Wrong sampler is refused (`levels-sampler`).
        let bad_sampler = crate::uipass::Sampler { word: 1, ..sampler };
        let r = gpu_level_plan(&tex(BGRA8, 104, 32, 3), &[Some(0), Some(1), Some(2)], &pipe, bad_sampler);
        assert!(matches!(r, Err(ref n) if n.0 == "levels-sampler"), "{r:?}");
        // Complete BGRA8 chain succeeds with proper carrier pipe.
        let (order, ui) = gpu_level_plan(&tex(BGRA8, 104, 32, 3), &[Some(0), Some(1), Some(2)], &pipe, sampler).unwrap();
        assert_eq!(ui.draws.len(), 3);
        assert_eq!(order.size, (128, 64));
    }
}
