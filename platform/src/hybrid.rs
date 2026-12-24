//! Smelt as iDroid's offload executor (feature `hybrid`; INTEGRATION-NOTES.md §4, METAL-DESIGN.md
//! §4 option 1): reims-vgpu-vulkan's `offload` hook offers each render pass the Vulkan platform
//! commits; [`SmeltOffload`] answers it. The hook is off unless gpu-host starts with
//! `SMELT_HYBRID=shadow|replace`.
//!
//! [`SmeltOffload::ios`] is the path of an offered pass: bridge -> `CommandList` -> `pvrexec::plan_ios`
//! -> `pvrexec::ios_buildable` -> programs from the vendor compiler ([`VendorCompiler`]) -> smelt-cmd
//! `passes::ios_pass` -> the GPU ([`IosGpu`], e.g. [`PvrExecutor`]) under `sync::Sync`. Any refusal on the
//! way declines (not ours, Vulkan draws it); a fault or a hang is an `Err`, which turns the hook off for
//! the session (a hang first runs the executor's poison-and-keep cleanup through `Sync`'s `on_hang`).
//!
//! **The pass's commands**: reims' render encoder records the offered pass up to `endEncoding`
//! (`PassView::record`); [`record_bridge`] makes it the `CommandList` (crate::bridge). [`install`] runs
//! the iOS path with the vendor compiler still refusing (extraction not measured) and no GPU side, so
//! every pass is declined; [`Refusals`] counts why (log summary every `SMELT_HYBRID_SUMMARY_S`
//! seconds, 30 by default; a dump on demand: with `SMELT_HYBRID_DUMP=<path>`, creating `<path>` makes
//! the next pass write the table to `<path>.out` and remove `<path>`; also logged when the hook faults).

use reims_vgpu_vulkan::core::platform::ObjId;
use reims_vgpu_vulkan::offload::{self, OffloadExecutor, PassView, Pixels};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smelt_cmd::passes::{self, IosBlock, IosDraw, IosInputs, IosPlaces};

use crate::cmd::{Cmd, CommandList};
use crate::iosgpu::Ready;
use crate::objects::{Bytes, FnRef};
use crate::pvrexec::{self, ExecError, IosDrawPlan, IosJob, IosTable, PvrExecutor};
use crate::sync::{GpuFence, Limits, ResourceId, Sync};
use crate::guestmem::{GuestMem, Wrapper};
use crate::present_route::{Display, Drawable, PresentRoute, Route};
use crate::target_owner::{LearnedOwner, PassInfo, Route as OwnerRoute};

/// What runs a pass's commands: `Ok(None)` declines.
pub type Runner = Box<dyn FnMut(&CommandList) -> Result<Option<Pixels>, String> + Send>;
/// A pass's commands as Smelt's `CommandList`, or why there are none (a class of [`Refusals`]).
pub type Bridge = Box<dyn FnMut(&PassView) -> Result<CommandList, crate::bridge::Refusal> + Send>;

/// The bridge from the encoder's record (crate::bridge), after the cheap checks of the iOS layout
/// (c0 BGRA8 or RGBA8, alone or with the 3-target layout, as `plan_ios` takes since 738d03e; it gives the finer reasons), so no buffer is read for a pass the
/// plan refuses anyway.
pub fn record_bridge() -> Bridge {
    use crate::bridge::Refusal;
    let mut early = Precheck::default();
    // SMELT_ONLY_PRESENT=1: every other pass is declined unread, so the display's own pass keeps the executor's time.
    let only_present = std::env::var("SMELT_ONLY_PRESENT").ok().as_deref() == Some("1");
    Box::new(move |pass: &PassView| {
        let no = |class: &str, detail: String| Refusal { class: class.into(), detail };
        let rec = pass.record.as_ref().ok_or_else(|| no("bridge-no-record", "offered without a record".into()))?;
        if !matches!(pass.format, 70 | 80 | 81) {
            return Err(no("shape-c0-format", format!("c0 format {}", pass.format)));
        }
        if !matches!(rec.colors.len(), 1..=3) {
            return Err(no("shape-attachments", format!("{} colour attachments", rec.colors.len())));
        }
        if only_present && !rec.pipelines.values().any(|p| p.vertex.name == crate::guest_tex::PRESENT_VERTEX) {
            return Err(no("not-present", "SMELT_ONLY_PRESENT".into()));
        }
        // Nothing to prepare for: do not hold the commit up with the frame's copy.
        if crate::screen::wanted() && !crate::screen::active() {
            return Err(no("screen-off", "off or the time is over".into()));
        }
        early.check(rec)?;
        crate::bridge::command_list(rec)
    })
}

/// The plan's refusals that the record alone decides, before any buffer is read or translated (shadow2: the
/// translate of a pass whose pipeline the plan refuses cost ~10 ms a pass). Same classes as `plan_ios` /
/// `ios_buildable`, plus "samples" (MSAA). A pipeline's own verdict (fragment, c0 blend, vertex layout) is
/// cached by its id, so a refused pipeline is declined in microseconds the next time.
#[derive(Default)]
pub struct Precheck {
    pipes: std::collections::HashMap<u64, (Arc<reims_vgpu_vulkan::offload::RecPipeline>, Option<String>)>,
}

impl Precheck {
    /// The class and detail of the first refusal the record decides, or `Ok` (the full path decides).
    pub fn check(&mut self, rec: &reims_vgpu_vulkan::offload::PassRecord) -> Result<(), crate::bridge::Refusal> {
        use reims_vgpu_vulkan::offload::RecCmd;
        let no = |class: String, detail: String| crate::bridge::Refusal { class, detail };
        // MSAA: a multisampled colour target or pipeline (no MSAA resolve in the iOS pass yet).
        if let Some(t) = rec.colors.iter().filter_map(|c| rec.textures.get(&c.texture)).find(|t| t.sample_count > 1) {
            return Err(no("samples".into(), format!("colour target of {} samples (MSAA not supported)", t.sample_count)));
        }
        if let Some(p) = rec.pipelines.values().find(|p| p.raster_sample_count > 1) {
            return Err(no("samples".into(), format!("pipeline of {} raster samples (MSAA not supported)", p.raster_sample_count)));
        }
        let Some(c0) = rec.colors.iter().find(|c| c.index == 0) else { return Ok(()) };
        // c0 Load (capst c_ld_*, capmix2 h_ld3_*) or Clear, stored. DontCare stored: c0 alone only (capdc1 d_dc_*).
        if c0.load == 0 && (rec.colors.len() > 1 || c0.store != 1) {
            return Err(no("LoadAction".into(), format!("c0 load 0 (DontCare: captured alone and stored only) store {}, {} colour attachments",
                c0.store, rec.colors.len())));
        }
        if !matches!(c0.load, 0..=2) || c0.store != 1 {
            return Err(no("LoadAction".into(), format!("c0 load {} store {}", c0.load, c0.store)));
        }
        // c0 BGRA8_sRGB (81): alone, clear, stored, single sample (capfmt81); MSAA + resolve refused above.
        let f0 = rec.textures.get(&c0.texture).map_or(0, |t| t.pixel_format);
        if f0 == 81 && (rec.colors.len() > 1 || c0.load != 2) {
            return Err(no("shape-c0-format".into(), format!("c0 format 81 (BGRA8_sRGB) load {} with {} colour attachments (measured: alone, clear; capfmt81)",
                c0.load, rec.colors.len())));
        }
        let (w, h) = rec.textures.get(&c0.texture).map_or((0, 0), |t| (t.width, t.height));
        let full = [0.0, 0.0, w as f64, h as f64, 0.0, 1.0];
        let (mut pipe, mut viewport, mut scissor) = (None, None, None);
        for (i, c) in rec.cmds.iter().filter(|c| !matches!(c, RecCmd::Other(_))).enumerate() {
            match c {
                RecCmd::Pipeline(p) => pipe = *p,
                RecCmd::Viewport(v) => viewport = Some(v.map(f64::from_bits)),
                RecCmd::Scissor(r) => scissor = Some(*r),
                RecCmd::Draw { .. } | RecCmd::DrawIndexed { .. } | RecCmd::DrawInstanced { .. } | RecCmd::DrawIndexedInstanced { .. } => {
                    let Some(p) = pipe.and_then(|id| rec.pipelines.get(&id).map(|p| (id, p))) else { continue };
                    let names = format!("{}+{}", p.1.vertex.name, p.1.fragment.as_ref().map_or("-", |f| f.name.as_str()));
                    let shader = |why: String| no(format!("Shader {names}"), format!("command {i}: {why}"));
                    if let Some(why) = self.pipeline(p.0, p.1) {
                        return Err(shader(why));
                    }
                    let v = viewport.unwrap_or(full);
                    if v != full {
                        return Err(shader(format!("viewport {v:?} (not the whole {w}x{h} target)")));
                    }
                    let r = scissor.unwrap_or([0, 0, w, h]);
                    if r[2] == 0 || r[3] == 0 || r[0] + r[2] > w || r[1] + r[3] > h {
                        return Err(shader(format!("scissor {r:?} outside the {w}x{h} target")));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// A pipeline's own refusal (cached by id while the same descriptor is recorded under it).
    fn pipeline(&mut self, id: u64, p: &Arc<reims_vgpu_vulkan::offload::RecPipeline>) -> Option<String> {
        if let Some((q, v)) = self.pipes.get(&id)
            && (Arc::ptr_eq(q, p) || **q == **p)
        {
            return v.clone();
        }
        let names = format!("{} + {}", p.vertex.name, p.fragment.as_ref().map_or("(none)", |f| f.name.as_str()));
        let blend = p.blends.iter().find(|b| b.0 == 0).map(|b| b.1);
        let v = if p.fragment.is_none() {
            Some(format!("pipeline {names}: no fragment function (not in the iOS table)"))
        } else if blend.is_some() && blend != Some(pvrexec::PREMUL_OVER) {
            Some(format!("pipeline {names}: c0 blend {blend:?} is neither off nor premultiplied over"))
        } else if !p.vertex_layout.as_ref().is_none_or(|l| (l.0.len() == 1 && l.0[0].1 > 0) || (l.0.is_empty() && l.1.is_empty())) {
            // None / empty = attribute-less vertex pulling (primitive_image; vcown::find accepts capimg1, 2026-12-18).
            Some(format!("pipeline {names}: not one vertex buffer layout nor attribute-less ({:?})", p.vertex_layout.as_ref().map(|l| &l.0)))
        } else {
            None
        };
        self.pipes.insert(id, (Arc::clone(p), v.clone()));
        v
    }
}

/// Per refusal class: passes, their draws, and the first detail seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub passes: u64,
    pub draws: u64,
    pub example: String,
}

/// The refusal counter of a shadow run: what to measure next.
pub struct Refusals {
    pub table: BTreeMap<String, Tally>,
    /// Passes that reached the executor, and the highest pass number seen: the hook's passes it never
    /// saw (skipped while it was busy, or never ended) are `max_seq - seen`.
    pub seen: u64,
    pub max_seq: u64,
    /// Time in the bridge and in the run (plan, compile, GPU side) on the executor's thread.
    pub bridge_ns: u64,
    pub run_ns: u64,
    /// The class of the last pass counted (its first refusal, or "accepted"): the chain line's verdict.
    pub verdict: String,
    every: Duration,
    last: Instant,
    dump: Option<PathBuf>,
}

impl Refusals {
    /// From `SMELT_HYBRID_SUMMARY_S` and `SMELT_HYBRID_DUMP` (module doc).
    pub fn from_env() -> Refusals {
        let s = std::env::var("SMELT_HYBRID_SUMMARY_S").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
        // A relative path is the process's working directory's: logged absolute, as the collector must read it there.
        let dump = std::env::var_os("SMELT_HYBRID_DUMP").map(PathBuf::from).map(|p| std::env::current_dir().map_or(p.clone(), |d| d.join(&p)));
        if let Some(p) = &dump {
            eprintln!("smelt-hybrid: refusal dump trigger {} (table at {}.out)", p.display(), p.display());
        }
        Refusals::new(Duration::from_secs(s), dump)
    }

    pub fn new(every: Duration, dump: Option<PathBuf>) -> Refusals {
        Refusals { table: BTreeMap::new(), seen: 0, max_seq: 0, bridge_ns: 0, run_ns: 0, verdict: String::new(), every, last: Instant::now(), dump }
    }

    /// Counts one pass of `draws` draws under `class` ("accepted" for a pass that ran).
    pub fn count(&mut self, class: &str, draws: u64, detail: &str) {
        self.verdict = class.to_owned();
        let t = self.table.entry(class.to_owned()).or_default();
        t.passes += 1;
        t.draws += draws;
        if t.example.is_empty() {
            t.example = short(detail);
            // The cause of each class once (shadow2: the summary named "Shader ..." 310 times with no cause).
            if class != "accepted" {
                eprintln!("smelt-hybrid: refusal {class}: {}", t.example);
            }
        }
        let summary = self.last.elapsed() >= self.every;
        if summary {
            self.last = Instant::now();
            // stderr, as the load line (count2: log lines missed gpu-host.log); every SMELT_HYBRID_SUMMARY_S.
            eprintln!("smelt-hybrid: refusals: {}", self.summary());
        }
        // The table is also written at every summary (shadow2: refusals.tsv came back empty), and on demand.
        if let Some(p) = &self.dump
            && (summary || p.exists())
        {
            let mut out = p.clone().into_os_string();
            out.push(".out");
            let _ = std::fs::write(&out, self.render());
            let _ = std::fs::remove_file(p);
        }
    }

    /// A pass the executor was handed (pass number `seq`).
    pub fn saw(&mut self, seq: u64) {
        self.seen += 1;
        self.max_seq = self.max_seq.max(seq);
    }

    /// One line: unseen passes, then class passes/draws, most passes first.
    pub fn summary(&self) -> String {
        let mut v: Vec<_> = self.table.iter().collect();
        v.sort_by(|a, b| b.1.passes.cmp(&a.1.passes).then(a.0.cmp(b.0)));
        let per = |ns: u64| if self.seen == 0 { 0 } else { ns / self.seen / 1000 };
        let head = format!("unseen {}, bridge {} us/pass, run {} us/pass", self.max_seq.saturating_sub(self.seen), per(self.bridge_ns), per(self.run_ns));
        std::iter::once(head).chain(v.iter().map(|(k, t)| format!("{k} {}/{}", t.passes, t.draws))).collect::<Vec<_>>().join(", ")
    }

    /// The table: one class a line (passes, draws, first detail), after the unseen passes.
    pub fn render(&self) -> String {
        let head = format!("unseen\t{}\t-\t{} seen, highest pass {}\n", self.max_seq.saturating_sub(self.seen), self.seen, self.max_seq);
        head + &self.table.iter().map(|(k, t)| format!("{k}\t{}\t{}\t{}\n", t.passes, t.draws, t.example)).collect::<String>()
    }
}

/// The class of a refusal text: its prefix up to the first ':' (each step prefixes a fixed name).
fn class_of(why: &str) -> &str {
    why.split(':').next().unwrap_or(why).trim()
}

/// Smelt's executor of the offload hook.
pub struct SmeltOffload {
    /// The pass's commands.
    pub bridge: Bridge,
    /// Their run.
    pub run: Runner,
    /// Why passes were declined.
    pub refusals: Arc<Mutex<Refusals>>,
    /// Direct present (replace mode only; `None` = today's behaviour).
    pub routing: Option<Routing>,
    /// Replace mode's target owner (shared with the runner; `owner: None` in shadow = today's behaviour).
    pub gate: Arc<Mutex<Gate>>,
    /// The time cap on our work per frame window: past it, passes are declined unseen by the bridge.
    pub budget: Budget,
}

/// Our time per window (a 60 Hz frame, 16.7 ms): at most `cap_ns` of bridge + run in a window; passes past it
/// are declined as "budget" without being bridged or planned (shadow1: 12 ms a pass held present up to 4.3 s).
pub struct Budget {
    window: Instant,
    spent_ns: u64,
    pub cap_ns: u64,
}

impl Budget {
    const WINDOW: Duration = Duration::from_micros(16_667);

    /// `SMELT_HYBRID_BUDGET_US` (default 2000 us a frame; 0 = no cap).
    pub fn from_env() -> Budget {
        let us: u64 = std::env::var("SMELT_HYBRID_BUDGET_US").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(2000);
        Budget::new(us * 1000)
    }

    pub fn new(cap_ns: u64) -> Budget {
        Budget { window: Instant::now(), spent_ns: 0, cap_ns }
    }

    /// Whether this window's cap is used up (a new window starts after 16.7 ms).
    pub fn over(&mut self) -> bool {
        if self.window.elapsed() >= Budget::WINDOW {
            self.window = Instant::now();
            self.spent_ns = 0;
        }
        self.cap_ns != 0 && self.spent_ns >= self.cap_ns
    }

    pub fn spend(&mut self, ns: u64) {
        self.spent_ns = self.spent_ns.saturating_add(ns);
    }
}

/// The runner's view of the target owner: the owner (replace only) and the pass being run's info.
#[derive(Default)]
pub struct Gate {
    pub owner: Option<LearnedOwner>,
    info: Option<PassInfo>,
}

static OWNER_GATE: std::sync::OnceLock<Arc<Mutex<Gate>>> = std::sync::OnceLock::new();

// ---------------------------------------------------------------- present routing (present_route.rs)

/// A fence of our executor's pass, for [`PresentRoute`].
pub type RouteFence = Box<dyn GpuFence + Send>;
impl GpuFence for RouteFence {
    fn wait(&self, timeout: Duration) -> crate::sync::FenceWait {
        (**self).wait(timeout)
    }
}
/// For a pass we drew: the drawable it wrote and the fence of its completion (`None`: not a drawable).
pub type DrawnTarget = Box<dyn FnMut(&PassView) -> Option<(Drawable, RouteFence)> + Send>;

/// The wiring of [`PresentRoute`] into the hook: inert unless the hook's mode is `Replace`, so shadow mode
/// never calls `target` and never presents directly.
pub struct Routing {
    enabled: bool,
    pub route: Arc<Mutex<PresentRoute<RouteFence>>>,
    target: DrawnTarget,
}

impl Routing {
    pub fn new(mode: offload::Mode, target: DrawnTarget) -> Routing {
        let enabled = mode == offload::Mode::Replace;
        Routing { enabled, route: Arc::new(Mutex::new(PresentRoute::new(enabled))), target }
    }

    /// The pass's surface: its colour attachment 0's texture.
    fn surface(pass: &PassView) -> Option<u64> {
        pass.record.as_deref()?.colors.iter().find(|c| c.index == 0).map(|c| c.texture)
    }

    fn after(&mut self, pass: &PassView, ran: &Result<Option<Pixels>, String>) {
        if !self.enabled {
            return;
        }
        let Some(surface) = Self::surface(pass) else { return };
        let mut route = self.route.lock().unwrap_or_else(|p| p.into_inner());
        match ran {
            Ok(Some(_)) => match (self.target)(pass) {
                Some((d, fence)) => route.drew(surface, d, fence),
                None => route.vulkan_drew(surface),
            },
            _ => route.vulkan_drew(surface), // declined or faulted: the vendor/Vulkan path draws it
        }
    }
}

/// The present hook: shows `surface` directly when our pass drew it, else runs `vulkan` (today's present).
///
/// # Safety
/// As [`PresentRoute::present`].
pub unsafe fn present<W: Wrapper, D: Display>(route: &Mutex<PresentRoute<RouteFence>>, surface: u64, mem: &mut GuestMem<W>, disp: &mut D, vulkan: impl FnOnce()) -> Route {
    // SAFETY: the caller's contract.
    let r = unsafe { route.lock().unwrap_or_else(|p| p.into_inner()).present(surface, mem, disp) };
    if r == Route::Direct {
        return r;
    }
    vulkan();
    r
}

/// Where a drawn surface lives as a guest [`Drawable`] (its `idroid-surfaces` range), given its
/// texture id and record; `None` = not proven yet. Never guessed: the default locates nothing.
pub type Locator = Box<dyn Fn(u64, &reims_vgpu_vulkan::offload::RecTexture) -> Option<Drawable> + Send>;

/// A pass's fence once its runner returned pixels: the run is synchronous (`Ios::run` waits its kick's
/// smelt-kmd fence through `Sync::finish` before reading the target back), so it has signalled.
pub struct Finished;
impl GpuFence for Finished {
    fn wait(&self, _: Duration) -> crate::sync::FenceWait {
        crate::sync::FenceWait::Signalled
    }
}

/// The real `target`: colour attachment 0 of a pass we drew, when it is RGBA8 (70/71; BGRA and every other
/// format refused: `Display` takes linear RGBA8 only) and `locate` proves where its image lives.
pub fn drawn_target(locate: Locator) -> DrawnTarget {
    Box::new(move |pass: &PassView| {
        let rec = pass.record.as_deref()?;
        let tex = rec.colors.iter().find(|c| c.index == 0)?.texture;
        let t = rec.textures.get(&tex)?;
        if !matches!(t.pixel_format, 70 | 71) || u64::from(pass.width) != t.width || u64::from(pass.height) != t.height {
            return None;
        }
        let d = locate(tex, t)?;
        Some((d, Box::new(Finished) as RouteFence))
    })
}

/// Direct present is on: `SMELT_HYBRID=replace` and the kill switch `SMELT_HYBRID_DIRECT` is not `0`.
pub fn direct_on(mode: offload::Mode, kill: Option<&str>) -> bool {
    mode == offload::Mode::Replace && kill.map(str::trim) != Some("0")
}

/// What the present hook does for a surface (guest memory and display bound inside).
pub type Presenter = Box<dyn FnMut(u64) -> Route + Send>;
static PRESENTER: std::sync::OnceLock<Mutex<Presenter>> = std::sync::OnceLock::new();

/// The present hook's decision: true only for [`Route::Direct`]; a panic, a poisoned lock or any
/// refusal is false, and reims-vgpu's own Vulkan present runs unchanged.
pub fn decide(p: &Mutex<Presenter>, surface: u64) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut f = p.lock().ok()?;
        Some(f(surface) == Route::Direct)
    }))
    .ok()
    .flatten()
    .unwrap_or(false)
}

fn present_hook(surface: u64) -> bool {
    if crate::screen::wanted() {
        crate::screen::presented(surface);
        return false;
    }
    if let Some(g) = OWNER_GATE.get()
        && let Ok(mut g) = g.lock()
        && let Some(o) = g.owner.as_mut()
    {
        o.present(); // end of frame, whatever the route
    }
    PRESENTER.get().is_some_and(|p| decide(p, surface))
}

/// The presenter of the phone today: no guest memory or display of a drawable is bound in the process
/// yet (INTEGRATION-NOTES 2026-12-18), so every present is Vulkan's and the route's state is dropped.
fn unbound_presenter(route: Arc<Mutex<PresentRoute<RouteFence>>>) -> Presenter {
    Box::new(move |surface| {
        route.lock().unwrap_or_else(|p| p.into_inner()).vulkan_drew(surface);
        Route::Vulkan("no guest memory/display bound".into())
    })
}

/// A presenter over guest memory and a display: [`present`] with nothing of its own on fallback
/// (reims-vgpu's Vulkan present follows every non-Direct answer).
pub fn bound_presenter<W: Wrapper + Send + 'static, D: Display + Send + 'static>(route: Arc<Mutex<PresentRoute<RouteFence>>>, mut mem: GuestMem<W>, mut disp: D) -> Presenter
where
    GuestMem<W>: Send,
{
    Box::new(move |surface| {
        // SAFETY: `mem`'s memfd mapping lives as long as the presenter (owned here).
        unsafe { present(&route, surface, &mut mem, &mut disp, || {}) }
    })
}

impl SmeltOffload {
    /// The iOS render-server path (module doc). `limits`: the hang limits of `Sync`.
    pub fn ios(bridge: Bridge, table: IosTable, compiler: Box<dyn VendorCompiler>, gpu: Box<dyn IosGpu>, limits: Limits) -> SmeltOffload {
        let refusals = Arc::new(Mutex::new(Refusals::from_env()));
        let counted = Arc::clone(&refusals);
        let gate = Arc::new(Mutex::new(Gate::default()));
        let gated = Arc::clone(&gate);
        let mut ios = Ios { table, compiler, gpu, limits, refused: Vec::new(), kept: None };
        let run: Runner = Box::new(move |list| {
            let draws = list.cmds.iter().filter(|c| matches!(c, crate::cmd::Cmd::Draw { .. } | crate::cmd::Cmd::DrawIndexed { .. })).count() as u64;
            let mut r = counted.lock().unwrap_or_else(|p| p.into_inner());
            let planned = ios.plan(list);
            // Replace mode: the owner routes the pass on its pre-submit verdict (shadow: no owner, as before).
            let routed = {
                let mut g = gated.lock().unwrap_or_else(|p| p.into_inner());
                let info = g.info.take();
                match (g.owner.as_mut(), info) {
                    (Some(o), Some(mut i)) => {
                        i.accepted = planned.is_ok();
                        Some((o.route(&i), i))
                    }
                    _ => None,
                }
            };
            if let Some((route, _)) = &routed
                && *route != OwnerRoute::Smelt
            {
                // Vendor, or VendorAfterFlush: our submits are synchronous (`Ios::submit` waits its fence),
                // so the chain's Smelt work has already finished; nothing to flush.
                match planned {
                    Ok(_) => r.count("owner-vendor", draws, "chain not all-accepted for N frames"),
                    Err(Step::Refuse(why)) => r.count(class_of(&why), draws, &why),
                    Err(Step::Fault(e)) => {
                        r.count("fault", draws, &e);
                        return Err(e);
                    }
                }
                return Ok(None);
            }
            let ran = planned.and_then(|p| ios.submit(p));
            if let (Some((_, info)), Err(Step::Refuse(_))) = (&routed, &ran) {
                // A late refusal after Route::Smelt: the owner moves the chain to the vendor (declined).
                let mut g = gated.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(o) = g.owner.as_mut() {
                    let _ = o.route(&PassInfo { accepted: false, ..info.clone() });
                }
            }
            match ran {
                Ok(px) => {
                    r.count("accepted", draws, "");
                    Ok(Some(px))
                }
                Err(Step::Refuse(why)) => {
                    r.count(class_of(&why), draws, &why);
                    Ok(None)
                }
                Err(Step::Fault(e)) => {
                    r.count("fault", draws, &e);
                    eprintln!("smelt-hybrid: refusals at the fault:\n{}", r.render());
                    Err(e)
                }
            }
        });
        SmeltOffload { bridge, run, refusals, routing: None, gate, budget: Budget::from_env() }
    }

    /// One that declines every pass.
    pub fn declining() -> SmeltOffload {
        SmeltOffload {
            bridge: Box::new(|_| Err(crate::bridge::Refusal { class: "declining".into(), detail: String::new() })),
            run: Box::new(|_| Ok(None)),
            refusals: Arc::new(Mutex::new(Refusals::new(Duration::from_secs(30), None))),
            routing: None,
            gate: Arc::new(Mutex::new(Gate::default())),
            budget: Budget::new(0),
        }
    }
}

/// The executor's stage for the watchdog (shadow6: the hook went silent mid-pass with no line saying where).
pub mod watch {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
    use std::time::Instant;

    pub const STAGES: [&str; 5] = ["idle", "pass", "bridge", "run", "vendor-compile"];
    static STAGE: AtomicUsize = AtomicUsize::new(0);
    static SINCE_NS: AtomicU64 = AtomicU64::new(0);
    static OFF_SAID: AtomicBool = AtomicBool::new(false);

    fn now_ns() -> u64 {
        static E: OnceLock<Instant> = OnceLock::new();
        u64::try_from(E.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    /// The executor is now in `STAGES[k]`.
    pub fn set(k: usize) {
        SINCE_NS.store(now_ns(), Relaxed);
        STAGE.store(k, Relaxed);
    }

    /// The stalled line, where the executor has been in one stage other than idle for `stall_s` seconds or more.
    pub fn stalled(stall_s: u64) -> Option<String> {
        let k = STAGE.load(Relaxed);
        let s = now_ns().saturating_sub(SINCE_NS.load(Relaxed)) / 1_000_000_000;
        (k != 0 && s >= stall_s).then(|| format!("smelt-hybrid: hook stalled {s} s in {}", STAGES[k]))
    }

    /// One line the first time the hook is seen off for the session (its own warning goes to the log level only).
    pub fn off_once(on: bool) -> Option<&'static str> {
        (!on && !OFF_SAID.swap(true, Relaxed)).then_some("smelt-hybrid: hook off for the session (an answer past SMELT_HYBRID_TIMEOUT_MS, or the executor failed); no more passes")
    }
}

/// Every `every`: the stalled line, the hook-off line, and the refusal summary where the executor has not printed
/// one for two periods (never blocks on the executor: `try_lock`).
fn watchdog(refusals: Arc<Mutex<Refusals>>, every: Duration) {
    let _ = std::thread::Builder::new().name("smelt-watch".into()).spawn(move || loop {
        std::thread::sleep(every);
        if let Some(l) = watch::stalled(5) {
            eprintln!("{l}");
        }
        if let Some(l) = watch::off_once(offload::active().is_some()) {
            eprintln!("{l}");
        }
        if let Ok(mut r) = refusals.try_lock()
            && r.last.elapsed() >= every * 2
        {
            r.last = Instant::now();
            eprintln!("smelt-hybrid: refusals (watchdog): {}", r.summary());
        }
    });
}

impl OffloadExecutor for SmeltOffload {
    fn try_pass(&mut self, pass: &PassView) -> Result<Option<Pixels>, String> {
        crate::cpu::place_this_thread("the executor");
        watch::set(1);
        self.refusals.lock().unwrap_or_else(|p| p.into_inner()).verdict.clear();
        crate::screen::begin(pass.seq);
        let r = self.try_pass_counted(pass);
        crate::screen::end(|| format!("refused: {}", self.refusals.lock().unwrap_or_else(|p| p.into_inner()).verdict));
        watch::set(0);
        if let Some(rec) = pass.record.as_deref() {
            let last = self.refusals.lock().unwrap_or_else(|p| p.into_inner()).verdict.clone();
            let verdict = match (&r, last.as_str()) {
                (Err(_), _) => Some("fault"),
                (_, "accepted") => None,
                (_, "") => Some("uncounted"),
                (_, c) => Some(c),
            };
            crate::chain_log::pass(rec, verdict);
        }
        r
    }
}

impl SmeltOffload {
    fn try_pass_counted(&mut self, pass: &PassView) -> Result<Option<Pixels>, String> {
        self.refusals.lock().unwrap_or_else(|p| p.into_inner()).saw(pass.seq);
        if let Some(rec) = pass.record.as_deref() {
            crate::surface_log::pass(rec);
            crate::shared_log::pass(rec);
        }
        let owned = {
            let mut g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
            g.info = None;
            g.owner.is_some()
        };
        if owned && let Some(rec) = pass.record.as_deref() {
            self.gate.lock().unwrap_or_else(|p| p.into_inner()).info = Some(PassInfo::from_record(rec, false));
        }
        let t = Instant::now();
        let ns = |t: Instant| u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let bridged = if self.budget.over() {
            Err(crate::bridge::Refusal { class: "budget".into(), detail: format!("over {} us of our work in this frame", self.budget.cap_ns / 1000) })
        } else {
            watch::set(2);
            let b = (self.bridge)(pass);
            let spent = ns(t);
            self.budget.spend(spent);
            self.refusals.lock().unwrap_or_else(|p| p.into_inner()).bridge_ns += spent;
            b
        };
        match bridged {
            Ok(list) => {
                let t = Instant::now();
                watch::set(3);
                let ran = (self.run)(&list);
                let spent = ns(t);
                self.budget.spend(spent);
                self.refusals.lock().unwrap_or_else(|p| p.into_inner()).run_ns += spent;
                if let Some(r) = self.routing.as_mut() {
                    r.after(pass, &ran);
                }
                ran
            }
            Err(r) => {
                let draws = pass.record.as_deref().map_or(0, crate::bridge::draws);
                self.refusals.lock().unwrap_or_else(|p| p.into_inner()).count(&r.class, draws, &r.detail);
                if let Some(rec) = pass.record.as_deref() {
                    let mut g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
                    g.info = None;
                    if let Some(o) = g.owner.as_mut() {
                        // Vendor or VendorAfterFlush; our submits are synchronous, so no flush is pending.
                        let _ = o.route(&PassInfo::from_record(rec, false));
                    }
                }
                if let Some(r) = self.routing.as_mut() {
                    r.after(pass, &Ok(None));
                }
                Ok(None)
            }
        }
    }
}

// ---------------------------------------------------------------- the iOS path (steps a, b, d)

/// Why a step stops: `Refuse` = not ours (Vulkan draws the pass), `Fault` = off for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Refuse(String),
    Fault(String),
}

/// A plan refusal under its class: `ExecError::name()`, and for a shader the pipeline's functions
/// (bounded by the guest's pipelines; ranks which block the most passes). The cause comes right after
/// the class, short ([`CAUSE_MAX`] characters): the error's own text, not its Debug dump.
fn refuse(e: ExecError) -> Step {
    let cause = match &e {
        ExecError::Shader { why, .. } => why.clone(),
        ExecError::PassLimit(s) | ExecError::Target(s) | ExecError::MissingData(s) | ExecError::Geometry(s) | ExecError::Region(s) => s.clone(),
        _ => format!("{e:?}"),
    };
    let class = match &e {
        ExecError::Shader { vertex, fragment, .. } => format!("Shader {}+{}", vertex.function, fragment.as_ref().map_or("-", |f| f.function.as_str())),
        _ => e.name().to_owned(),
    };
    Step::Refuse(format!("{class}: {}", short(&cause)))
}

/// The longest refusal cause kept (characters).
pub const CAUSE_MAX: usize = 160;

fn short(s: &str) -> String {
    if s.chars().count() <= CAUSE_MAX { s.to_owned() } else { s.chars().take(CAUSE_MAX - 3).collect::<String>() + "..." }
}

/// The key of a vendor compile. A narrow adapter: platform/src/progcache.rs's key replaces it once that lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgKey {
    pub vertex: FnRef,
    pub fragment: FnRef,
    /// (colour index, MTLPixelFormat) of the pass the pipeline draws into.
    pub colors: Vec<(u64, u64)>,
    /// The attachments that blend, with their write masks: the vendor compiles both into the program. iOS makes pipelines that
    /// differ in nothing else (20 of the 421 sets of functions, constants and formats in our recording). A mask without
    /// blending is not here: the hook does not record it.
    pub blends: Vec<(u64, crate::objects::Blend)>,
    /// The vertex descriptor, which the vertex fetch is compiled for; empty for none.
    pub layout: crate::objects::VertexLayout,
}

impl ProgKey {
    /// Whether a pipeline of these colours, blends and vertex descriptor is compiled as this key's (its functions aside).
    pub fn same_state(&self, colors: &[(u64, u64)], blends: &[(u64, crate::objects::Blend)], layout: Option<(&[(u64, u64)], &[(u64, u64, u64, u64)])>) -> bool {
        self.colors == colors && self.blends == blends && (&self.layout.layouts[..], &self.layout.attributes[..]) == layout.unwrap_or_default()
    }
}

/// A vendor-compiled program as our pass consumes it: its words and the GPU address they are placed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub va: u64,
    pub words: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorPrograms {
    pub vertex: Program,
    pub fragment: Program,
    /// The vendor job's draw found in its GPU memory (`vcown::find`): placed whole by the GPU side
    /// (`vcown::place`), its programs at their own VAs. None: `vertex`/`fragment` are written as they are.
    pub placed: Option<Arc<crate::vcown::VendorFound>>,
    /// The job's own data (vertex/index buffers, textures) is the vendor job's: true only when the caller states
    /// that the pass is the very draw the vendor job captured (vcown v2: vcomp m2v_fixed's own buffers).
    pub data_is_the_jobs: bool,
}

/// Step (a): the Vulkan side (hybrid) compiles the pipeline's metal2vulkan SPIR-V through the vendor Vulkan
/// driver (as pvr/captrim2v.c does; vcomp PASS 2026-12-18) and hands back the compiled program words.
/// `Err(Step::Refuse)` when it cannot (the pass stays on Vulkan).
pub trait VendorCompiler: Send {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step>;
}

/// Today's Vulkan side: it can compile, and finding the compiled programs in a vendor job's GPU memory is
/// `vcown::find` (vcown v2 PASS 2026-12-18 03:08). Reading that memory from inside gpu-host after the vendor
/// pipeline's job ran is not built (needs a phone run), so every pass is still refused here.
pub struct VulkanCompiler;

impl VendorCompiler for VulkanCompiler {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step> {
        Err(Step::Refuse(format!("{} + {}: reading the vendor job's GPU memory from gpu-host is not built", key.vertex.function, key.fragment.function)))
    }
}

/// The vendor side from a dump of the vendor job's GPU memory (vadump format, e.g. vcomp `m2v_fixed.va.ta3d`):
/// `vcown::find` on it, for the one key the dump is the compile of; any other key is refused.
pub struct DumpCompiler {
    pub key: ProgKey,
    pub found: Arc<crate::vcown::VendorFound>,
    pub data_is_the_jobs: bool,
}

impl DumpCompiler {
    pub fn load(dump: &std::path::Path, key: ProgKey, data_is_the_jobs: bool) -> Result<DumpCompiler, String> {
        let v = smelt_cmd::snap::Snapshot::load_va(dump)?;
        Ok(DumpCompiler { key, found: Arc::new(crate::vcown::find(&v)?), data_is_the_jobs })
    }
}

impl VendorCompiler for DumpCompiler {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step> {
        if *key != self.key {
            return Err(Step::Refuse(format!("{} + {}: not the pipeline the vendor dump compiled", key.vertex.function, key.fragment.function)));
        }
        let f = &self.found;
        Ok(VendorPrograms {
            vertex: Program { va: f.vertex.0, words: f.vertex.1.clone() },
            fragment: Program { va: f.fragment.0, words: f.fragment.1.clone() },
            placed: Some(Arc::clone(f)),
            data_is_the_jobs: self.data_is_the_jobs,
        })
    }
}

/// A kicked job: its fence, the instant before the kick call and the one after it returned.
pub struct Kicked {
    pub fence: Box<dyn GpuFence>,
    pub kick_start: Instant,
    pub kicked: Instant,
}

/// Where a job is laid out (allocator choices) and the words ios_pass takes as input.
pub struct IosLayout {
    pub places: IosPlaces,
    pub inputs: IosInputs,
    /// Per draw: its draw-state ISPA word (va, value without blend).
    pub ispa: Vec<(u64, u32)>,
    /// The target is linear.
    pub linear: bool,
    /// Optional c0 reload info (reload USC program + target image state) for LoadOp::Load passes.
    pub load: Option<passes::IosLoad>,
}

/// The GPU side of the iOS path.
pub trait IosGpu: Send {
    /// The job's layout with its draws' programs (a placed vendor draw moves the ISPA slot and pass places),
    /// or a refusal.
    fn layout(&mut self, job: &IosJob, progs: &[VendorPrograms]) -> Result<IosLayout, Step>;
    /// Writes the blocks and the job's own data, kicks it.
    fn kick(&mut self, job: &IosJob, blocks: &[IosBlock]) -> Result<Kicked, Step>;
    /// c0 after the fence.
    fn pixels(&mut self, job: &IosJob) -> Result<Pixels, Step>;
    /// The hang cleanup (poison the device, free nothing, keep mappings).
    fn poison_keep(&self);
    /// Screen mode with `ready` and `again` below.
    fn keeps(&self) -> bool {
        false
    }
    /// Screen mode: the job the last `kick` queued, where the next frame can be made from it.
    fn ready(&mut self) -> Option<Ready> {
        None
    }
    /// Queues `ready` again with `draw`'s texture. The answer is `kick`'s: a refusal, so the hook leaves Vulkan's picture alone.
    fn again(&mut self, _ready: &Ready, _draw: IosDrawPlan) -> Step {
        Step::Refuse("no job kept".into())
    }
}

/// [`PvrExecutor`] as the GPU side. Its own runs are rawtri-input jobs; assembling `IosBlock`s into a job
/// (snapshot) of its own is not built, so it refuses at `layout` (no GPU touched).
impl IosGpu for PvrExecutor {
    fn layout(&mut self, _job: &IosJob, _: &[VendorPrograms]) -> Result<IosLayout, Step> {
        if self.hung() {
            return Err(Step::Fault("executor hung earlier".into()));
        }
        Err(Step::Refuse("PvrExecutor: the iOS job layout (places, ISPA words, snapshot) is not built".into()))
    }
    fn kick(&mut self, _: &IosJob, _: &[IosBlock]) -> Result<Kicked, Step> {
        Err(Step::Refuse("PvrExecutor: iOS kick not built".into()))
    }
    fn pixels(&mut self, _: &IosJob) -> Result<Pixels, Step> {
        Err(Step::Fault("PvrExecutor: no iOS job ran".into()))
    }
    fn poison_keep(&self) {
        PvrExecutor::poison_keep(self);
    }
}

struct Ios {
    table: IosTable,
    compiler: Box<dyn VendorCompiler>,
    gpu: Box<dyn IosGpu>,
    limits: Limits,
    /// Pipelines whose vendor compile was refused for good, with the refusal: a pass
    /// drawing with one is refused before translate (which copies every bound buffer) and the compile.
    refused: Vec<(ProgKey, String)>,
    /// Screen mode: the display pass's last job that went the full way.
    kept: Option<Kept>,
}

/// Everything the display pass's job takes from the pass, but for its texture's place and bytes: two passes with equal keys
/// give the same job, word for word. The ids and offsets of its objects are left out (they change from frame to frame) and what
/// they name is here instead. What the job does not read is not here: fragment buffers' bytes, vertex buffers above 1,
/// vertices no index names.
#[derive(Clone, Debug, PartialEq)]
struct PresentKey {
    /// The pass's commands in order, without ids and buffer offsets.
    cmds: Vec<Cmd>,
    prog: ProgKey,
    /// The pipeline's colour formats and blends.
    colors: Vec<(u64, u64)>,
    blends: Vec<(u64, crate::objects::Blend)>,
    /// Pixel format, width and height of the target and of the sampled texture.
    target: (u64, u64, u64),
    texture: (u64, u64, u64),
    /// The indices as drawn, and the vertices they name: position (16 bytes) and texture coordinate (8) of each.
    indices: Vec<u32>,
    vertices: Vec<u8>,
}

/// More indices than any display pass has; `guest_tex::bind_present_vertices` refuses above 128.
const KEY_INDICES: u64 = 128;

impl PresentKey {
    /// The key of `list` and its sampled texture, where it is the display's own pass: one draw of
    /// [`crate::guest_tex::PRESENT_VERTEX`] with one texture into one target. None: any other pass, or one the plan may refuse.
    fn of(list: &CommandList) -> Option<(PresentKey, ObjId)> {
        const NONE: ObjId = ObjId(0);
        let desc = |id: &ObjId| list.refs.textures.get(id).map(|t| { let d = t.0.d.lock().desc; (d.pixel_format, d.width, d.height) });
        let buffer = |id: &ObjId| list.refs.buffers.contains_key(id).then_some(NONE);
        // `n` bytes at `at` of a buffer.
        let bytes = |id: &ObjId, at: u64, n: u64| -> Option<Vec<u8>> {
            let b = list.refs.buffers.get(id)?.0.d.lock();
            let Bytes::Own(b) = &b.bytes else { return None };
            Some(b.get(usize::try_from(at).ok()?..usize::try_from(at.checked_add(n)?).ok()?)?.to_vec())
        };
        let mut cmds = Vec::with_capacity(list.cmds.len());
        let (mut target, mut pipe, mut texture) = (None, None, None);
        let mut slots: [Option<(ObjId, u64)>; 2] = [None; 2];
        let mut drawn = None;
        for c in &list.cmds {
            cmds.push(match c {
                Cmd::BeginRender { color0: Some(t), load, store, clear } if target.is_none() => {
                    target = Some(desc(t)?);
                    Cmd::BeginRender { color0: None, load: *load, store: *store, clear: *clear }
                }
                Cmd::SetRenderPipeline(id) => {
                    pipe = Some(*id);
                    Cmd::SetRenderPipeline(NONE)
                }
                Cmd::SetVertexBuffer { buffer: b, offset, index } => {
                    if let Some(s) = slots.get_mut(*index as usize) {
                        *s = Some((*b, *offset));
                    }
                    Cmd::SetVertexBuffer { buffer: buffer(b)?, offset: 0, index: *index }
                }
                Cmd::SetFragmentBuffer { buffer: b, index, .. } => Cmd::SetFragmentBuffer { buffer: buffer(b)?, offset: 0, index: *index },
                Cmd::SetFragmentTexture { texture: Some(t), index: 0 } => {
                    texture = Some((*t, desc(t)?));
                    Cmd::SetFragmentTexture { texture: Some(NONE), index: 0 }
                }
                Cmd::Draw { start, count, .. } | Cmd::DrawIndexed { offset: start, count, .. } if drawn.is_none() && (1..=KEY_INDICES).contains(count) => {
                    let (indices, cmd) = match c {
                        Cmd::DrawIndexed { primitive, index_type, buffer: b, .. } => {
                            let w = if *index_type == 0 { 2 } else { 4 };
                            let v = bytes(b, *start, w * count)?.chunks_exact(w as usize)
                                .map(|c| c.iter().rev().fold(0, |x, &b| x << 8 | u32::from(b))).collect();
                            (v, Cmd::DrawIndexed { primitive: *primitive, count: *count, index_type: *index_type, buffer: NONE, offset: 0 })
                        }
                        _ => ((*start..start.checked_add(*count)?).map(|i| u32::try_from(i).ok()).collect::<Option<Vec<_>>>()?, c.clone()),
                    };
                    let (&[Some(pos), Some(tex)], Some(id)) = (&slots, pipe) else { return None };
                    let mut vertices = Vec::with_capacity(24 * indices.len());
                    for &i in &indices {
                        for ((b, at), n) in [(pos, 16), (tex, 8)] {
                            vertices.extend(bytes(&b, at.checked_add(n * u64::from(i))?, n)?);
                        }
                    }
                    drawn = Some((indices, vertices, id, texture?));
                    cmd
                }
                Cmd::SetFragmentSampler { .. } | Cmd::SetViewport(_) | Cmd::SetScissor(_) | Cmd::SetCullMode(_) | Cmd::SetFrontFacing(_)
                    | Cmd::EndEncoding => c.clone(),
                _ => return None,
            });
        }
        let (target, (indices, vertices, id, (tex_id, texture))) = (target?, drawn?);
        let p = list.refs.render_pipelines.get(&id)?.0.d.lock();
        // A vertex descriptor would add what the plan checks against the buffers' lengths; this shader has none.
        if p.vertex.function != crate::guest_tex::PRESENT_VERTEX || p.layout.as_ref().is_some_and(|l| !l.layouts.is_empty() || !l.attributes.is_empty()) {
            return None;
        }
        // `Ios::plan` compiles for the pass's formats, not the pipeline's.
        let prog = ProgKey { vertex: p.vertex.clone(), fragment: p.fragment.clone()?, colors: vec![(0, target.0)], blends: p.blends.clone(), layout: Default::default() };
        Some((PresentKey { cmds, prog, colors: p.colors.clone(), blends: p.blends.clone(), target, texture, indices, vertices }, tex_id))
    }
}

/// A job that went the full way, for the frames that differ from it only in their texture.
struct Kept {
    key: PresentKey,
    found: Arc<crate::vcown::VendorFound>,
    ready: Ready,
    /// Its draw without the texture's and vertices' bytes.
    draw: IosDrawPlan,
}

/// The one resource a lone pass writes (c0); the hook offers committed passes in order, so it has no
/// Vulkan dependency of its own to wait for here.
const C0: ResourceId = ResourceId(0);

/// A pass planned, placed and laid out, not yet submitted (the pre-submit verdict of [`Ios::plan`]).
enum Planned {
    /// `key`: of a display pass, to keep the job under.
    Full { job: IosJob, blocks: Vec<IosBlock>, key: Option<(PresentKey, Arc<crate::vcown::VendorFound>)> },
    /// The job kept in [`Ios::kept`], with this frame's texture in `draw`.
    Again { draw: IosDrawPlan },
}

/// `draw` without what belongs to its one frame. Every field is named, so that a new one is looked at here: a frame's own memory
/// kept for the next would show an old picture.
fn without_frame(draw: IosDrawPlan) -> IosDrawPlan {
    let IosDrawPlan { vertex, fragment, blend, blends, primitive, index, vertices, layout, vertex_buffers, fragment_buffers, fragment_textures,
        fragment_tex0_bytes: _, vertex_data: _, fragment_samplers, viewport, scissor, vertex_program, fragment_program } = draw;
    IosDrawPlan { vertex, fragment, blend, blends, primitive, index, vertices, layout, vertex_buffers, fragment_buffers, fragment_textures,
        fragment_tex0_bytes: None, vertex_data: Vec::new(), fragment_samplers, viewport, scissor, vertex_program, fragment_program }
}

/// `draw` with the bytes of `texture` taken out of `list` (`plan_ios` copies them), as `guest_tex::bind_draw_textures` wants them.
fn with_texture(mut draw: IosDrawPlan, list: &CommandList, texture: ObjId) -> IosDrawPlan {
    draw.fragment_tex0_bytes = list.refs.textures.get(&texture)
        .map(|t| pvrexec::Tex0 { bytes: std::mem::take(&mut t.0.d.lock().bytes).into_vec(), late: t.1.clone() })
        .filter(|t| !t.bytes.is_empty() || t.late.is_some());
    draw
}

impl Ios {
    /// plan_ios + vendor programs (find) + layout (place) + the pass blocks; nothing is kicked.
    fn plan(&mut self, list: &CommandList) -> Result<Planned, Step> {
        // Cheap first: the draw limit before translate (which copies each bound buffer per draw).
        let draws = list.cmds.iter().filter(|c| matches!(c, crate::cmd::Cmd::Draw { .. } | crate::cmd::Cmd::DrawIndexed { .. })).count();
        if draws > pvrexec::MAX_IOS_DRAWS_PER_PASS {
            return Err(refuse(ExecError::PassLimit(format!("{draws} draws in one pass (at most {})", pvrexec::MAX_IOS_DRAWS_PER_PASS))));
        }
        // Cheap too: a pipeline whose vendor compile was refused for good refuses the pass before translate.
        for c in &list.cmds {
            let crate::cmd::Cmd::SetRenderPipeline(id) = c else { continue };
            let Some(pl) = list.refs.render_pipelines.get(id) else { continue };
            let pd = pl.0.d.lock();
            let Some(f) = pd.fragment.as_ref() else { continue };
            let layout = pd.layout.as_ref().map(|l| (&l.layouts[..], &l.attributes[..]));
            if let Some((_, why)) = self.refused.iter().find(|(k, _)| k.vertex == pd.vertex && k.fragment == *f && k.same_state(&pd.colors, &pd.blends, layout)) {
                return Err(Step::Refuse(why.clone()));
            }
        }
        // The display's own pass is the same job every frame but for its texture.
        let present = if self.gpu.keeps() { PresentKey::of(list) } else { None };
        if let (Some((key, texture)), Some(k)) = (&present, &self.kept)
            && *key == k.key
            && matches!(self.compiler.programs(&key.prog), Ok(VendorPrograms { placed: Some(f), .. }) if Arc::ptr_eq(&f, &k.found))
        {
            return Ok(Planned::Again { draw: with_texture(k.draw.clone(), list, *texture) });
        }
        let job = pvrexec::plan_ios(list, &self.table).map_err(refuse)?;
        pvrexec::ios_buildable(&job).map_err(refuse)?;
        // ios_pass takes the BGRA8 clear word; its byte order against `clear_abgr` is not pinned, so only the
        // order-free all-zero clear goes on.
        let clear = match job.clear_abgr {
            _ if job.target.load != 2 => 0,
            Some(0) => 0,
            c => return Err(Step::Refuse(format!("clear-word: c0 clear word {c:?}, only 0 (transparent black) until the BGRA8 word order is pinned"))),
        };
        let mut colors = vec![(0, job.target.format)];
        colors.extend(job.more.iter().map(|a| (a.index, a.format)));
        let mut progs = Vec::new();
        for d in &job.draws {
            let key = ProgKey { vertex: d.vertex.clone(), fragment: d.fragment.clone(), colors: colors.clone(), blends: d.blends.clone(), layout: d.layout.clone() };
            watch::set(4);
            let got = self.compiler.programs(&key);
            watch::set(3);
            match got {
                Ok(p) => progs.push(p),
                Err(e) => {
                    let e = tag("vendor-compile", e);
                    // Kept unless it may go otherwise next time (vendorgrab::RETRY).
                    if let Step::Refuse(why) = &e
                        && !why.contains(crate::vendorgrab::RETRY)
                        && !self.refused.iter().any(|(k, _)| *k == key)
                    {
                        self.refused.push((key, why.clone()));
                    }
                    return Err(e);
                }
            }
        }
        let lay = self.gpu.layout(&job, &progs).map_err(|e| match e { Step::Refuse(w) if w.starts_with("shadow-planned") => Step::Refuse(w), e => tag("layout", e) })?;
        if lay.ispa.len() != job.draws.len() {
            return Err(Step::Fault(format!("layout: {} ISPA words for {} draws", lay.ispa.len(), job.draws.len())));
        }
        let draws: Vec<IosDraw> = lay.ispa.iter().zip(&progs).zip(&job.draws).map(|((&(ispa_va, ispa), p), d)| IosDraw {
            ispa_va,
            ispa,
            blend: d.blend, // plan_ios: premultiplied over or off
            // a placed vendor draw is written by the GPU side whole
            programs: if p.placed.is_some() { vec![] } else { vec![(p.vertex.va, p.vertex.words.clone()), (p.fragment.va, p.fragment.words.clone())] },
        }).collect();
        let (w, h) = (job.target.width as u32, job.target.height as u32);
        let load_op = |l: u64| match l {
            0 => Ok(passes::LoadOp::DontCare),
            1 => Ok(passes::LoadOp::Load),
            2 => Ok(passes::LoadOp::Clear),
            _ => Err(Step::Refuse(format!("ios_pass: unsupported loadAction {l}"))),
        };
        let c0_load = load_op(job.target.load)?;
        if c0_load == passes::LoadOp::Load && lay.load.is_none() {
            return Err(Step::Refuse("ios_pass: c0 load needs IosLoad (reload program, target state) from the layout; not wired".into()));
        }
        let blocks = if c0_load == passes::LoadOp::Clear && job.more.is_empty() && job.target.format != pvrexec::BGRA8_SRGB {
            passes::ios_pass(w, h, lay.linear, None, clear, &draws, &lay.places, &lay.inputs)
        } else {
            let att_fmt = |f: u64| match f {
                70 | 80 => Ok(passes::AttFormat::Bgra8),
                pvrexec::BGRA8_SRGB => Ok(passes::AttFormat::Bgra8Srgb),
                115 => Ok(passes::AttFormat::Rgba16f),
                55 => Ok(passes::AttFormat::R32f),
                _ => Err(Step::Refuse(format!("ios_pass: unsupported attachment format {f}"))),
            };
            let mut atts = Vec::with_capacity(1 + job.more.len());
            let c0_clear = if job.target.format == pvrexec::BGRA8_SRGB {
                passes::srgb_clear_words([0.0; 4]).map_err(|e| Step::Refuse(format!("ios_pass: {e}")))?
            } else {
                [clear, 0]
            };
            atts.push(passes::Attachment {
                format: att_fmt(job.target.format)?,
                load: c0_load,
                store: job.target.store != 0,
                memoryless: false,
                clear: c0_clear,
            });
            for m in &job.more {
                atts.push(passes::Attachment {
                    format: att_fmt(m.format)?,
                    load: load_op(m.load)?,
                    store: m.store != 0,
                    memoryless: m.store == 0,
                    clear: [0; 2],
                });
            }
            let ios_load = if c0_load == passes::LoadOp::Load { lay.load.as_ref() } else { None };
            passes::ios_pass_atts(w, h, lay.linear, None, &atts, &draws, &lay.places, &lay.inputs, ios_load)
        }.map_err(|e| Step::Refuse(format!("ios_pass: {e}")))?;
        let key = present.map(|p| p.0).zip(match &progs[..] { [p] => p.placed.clone(), _ => None });
        Ok(Planned::Full { job, blocks, key })
    }

    /// Kicks a planned pass and waits for it (synchronous: nothing of ours is outstanding after it returns).
    fn submit(&mut self, p: Planned) -> Result<Pixels, Step> {
        let gpu = &mut self.gpu;
        let (mut job, blocks, key) = match p {
            Planned::Full { job, blocks, key } => (job, blocks, key),
            Planned::Again { draw } => {
                let Some(k) = &self.kept else { return Err(Step::Refuse("kick: no job kept".into())) };
                return Err(tag("kick", gpu.again(&k.ready, draw)));
            }
        };
        let hung = std::cell::Cell::new(false);
        let k = {
            let mut sync = Sync::new(self.limits, Box::new(|_, _| false), Box::new(|| hung.set(true)));
            sync.before(&[], &[C0]).map_err(|e| Step::Fault(format!("sync: {e:?}")))?;
            let k = gpu.kick(&job, &blocks);
            if let (Some((key, found)), Some(ready)) = (key, gpu.ready())
                && let Some(d) = job.draws.pop()
            {
                self.kept = Some(Kept { key, found, ready, draw: without_frame(d) });
            }
            let k = k.map_err(|e| tag("kick", e))?;
            let j = sync.submitted(k.fence, k.kick_start, k.kicked, &[], &[C0]);
            sync.finish(j)
        };
        if hung.get() {
            gpu.poison_keep();
        }
        k.map_err(|e| Step::Fault(format!("sync: {e:?}")))?;
        gpu.pixels(&job).map_err(|e| tag("pixels", e))
    }
}

/// A step's refusal under the class `step` (the counter's key); a fault as it is.
fn tag(step: &str, e: Step) -> Step {
    match e {
        Step::Refuse(why) => Step::Refuse(format!("{step}: {why}")),
        f => f,
    }
}

/// The GPU side [`install`] has until one is wired for the process: refuses at `layout`.
struct NoGpuSide;

impl IosGpu for NoGpuSide {
    fn layout(&mut self, _: &IosJob, _: &[VendorPrograms]) -> Result<IosLayout, Step> {
        // Shadow: plan_ios + the vendor grab (find) passed; place/kick need our own GPU submit (user's yes each time).
        Err(Step::Refuse("shadow-planned: plan + find OK; no GPU side (place/kick are own submits)".into()))
    }
    fn kick(&mut self, _: &IosJob, _: &[IosBlock]) -> Result<Kicked, Step> {
        Err(Step::Refuse("no GPU side installed".into()))
    }
    fn pixels(&mut self, _: &IosJob) -> Result<Pixels, Step> {
        Err(Step::Fault("no GPU side: no job ran".into()))
    }
    fn poison_keep(&self) {}
}

/// Installs Smelt as the process's offload executor (off unless `SMELT_HYBRID` says on): the record
/// bridge and the iOS path, with an open iOS table (`SMELT_HYBRID_TABLE=closed`: empty, every shader refused
/// before the vendor compiler, as before shadow1), the vendor grab compiler and no GPU side, so it declines
/// every pass and counts why ([`Refusals`]).
pub fn install() {
    let table = if std::env::var("SMELT_HYBRID_TABLE").ok().as_deref() == Some("closed") { IosTable::default() } else { IosTable::open() };
    let mode = offload::Mode::parse(std::env::var("SMELT_HYBRID").ok().as_deref());
    #[cfg(feature = "turn")]
    if crate::turn::probe_wanted(mode) {
        return crate::turn::install_probe();
    }
    #[cfg(feature = "ui")]
    if crate::uilive::wanted(mode) {
        return crate::uilive::install();
    }
    let kick_on = mode != offload::Mode::Off && std::env::var("SMELT_HYBRID_KICK").ok().as_deref() == Some("1");
    let gpu: Box<dyn IosGpu> = match std::env::var("SMELT_HYBRID_BASE").ok().filter(|s| !s.is_empty()) {
        Some(dir) => match crate::iosgpu::IosBase::load_pm4(std::path::Path::new(&dir)) {
            Ok(mut base) => {
                if kick_on {
                    let (kw, kh) = std::env::var("SMELT_HYBRID_KICK_SIZE").ok()
                        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
                        .unwrap_or((780, 1740));
                    base.size = (kw, kh);
                    match crate::iosgpu::ReplayKicker::for_pm4(std::path::Path::new(&dir), &base) {
                        Ok(rk) => {
                            if mode == offload::Mode::Replace && crate::screen::wanted() {
                                match crate::iosgpu::ReplayKicker::for_pm4(std::path::Path::new(&dir), &base) {
                                    Ok(k) => {
                                        crate::screen::install(k, crate::iosgpu::kick_for());
                                        offload::set_present_route(present_hook);
                                        offload::set_self_drawn(crate::screen::draws_alone);
                                        offload::set_late_textures(crate::screen::expect, crate::screen::dropped);
                                    }
                                    Err(e) => eprintln!("smelt-hybrid: screen: no kicker ({e})"),
                                }
                            }
                            let mut exec = crate::iosgpu::IosExec::new(base, if mode == offload::Mode::Replace {
                                crate::iosgpu::OneShotKicker::for_a_while(rk, crate::iosgpu::kick_for())
                            } else {
                                crate::iosgpu::OneShotKicker::new(rk)
                            });
                            exec.allow_vendor_data = true;
                            Box::new(exec)
                        }
                        Err(e) => {
                            eprintln!("smelt-hybrid: SMELT_HYBRID_KICK=1 init failed ({e}); falling back to NoKick");
                            base.allow_any_size = true;
                            Box::new(crate::iosgpu::IosExec::new(base, crate::iosgpu::NoKick))
                        }
                    }
                } else {
                    base.allow_any_size = true;
                    Box::new(crate::iosgpu::IosExec::new(base, crate::iosgpu::NoKick))
                }
            }
            Err(e) => {
                eprintln!("smelt-hybrid: SMELT_HYBRID_BASE={dir} failed ({e}); using NoGpuSide");
                Box::new(NoGpuSide)
            }
        },
        None => Box::new(NoGpuSide),
    };
    let mut exec = SmeltOffload::ios(record_bridge(), table, Box::new(crate::vendorgrab::GrabCompiler::new(crate::vendorgrab::phone_draw())), gpu, Limits::default());
    if mode != offload::Mode::Off {
        offload::set_present_seen(crate::chain_log::present);
    }
    // Replace: the target owner (N from SMELT_HYBRID_OWNER_N, default 3) and the present hook for its frame end.
    // Not with SMELT_ONLY_PRESENT: the display's pass samples a frame Vulkan drew and wrote back before it, and Vulkan draws
    // the pass too, so the chain rule has nothing to guard and would keep the pass Vulkan's for good.
    if mode == offload::Mode::Replace && std::env::var("SMELT_ONLY_PRESENT").ok().as_deref() != Some("1") {
        let n = std::env::var("SMELT_HYBRID_OWNER_N").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(3);
        exec.gate.lock().unwrap_or_else(|p| p.into_inner()).owner = Some(LearnedOwner::new(n));
        let _ = OWNER_GATE.set(Arc::clone(&exec.gate));
        offload::set_present_route(present_hook);
    }
    // Routing only for replace with the kill switch off: shadow keeps `routing: None` (today's bytes).
    if direct_on(mode, std::env::var("SMELT_HYBRID_DIRECT").ok().as_deref()) {
        let routing = Routing::new(mode, drawn_target(Box::new(|_, _| None)));
        let _ = PRESENTER.set(Mutex::new(unbound_presenter(Arc::clone(&routing.route))));
        offload::set_present_route(present_hook);
        exec.routing = Some(routing);
    }
    if mode != offload::Mode::Off {
        let every = exec.refusals.lock().unwrap_or_else(|p| p.into_inner()).every;
        watchdog(Arc::clone(&exec.refusals), every.max(Duration::from_secs(1)));
    }
    offload::install(Box::new(exec));
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use reims_vgpu_vulkan::offload::{Mode, Offload, Outcome, VulkanTarget};

    use super::*;

    struct Vk;
    impl VulkanTarget for Vk {
        fn read(&mut self, row: usize) -> Option<Vec<u8>> {
            Some(vec![0; row])
        }
        fn write(&mut self, _: &Pixels) {}
    }

    fn list() -> CommandList {
        CommandList { command_buffer: Default::default(), cmds: Vec::new(), refs: Default::default() }
    }

    fn hook(mode: Mode, exec: SmeltOffload) -> Option<Arc<Offload>> {
        Offload::new(mode, Box::new(exec), Duration::from_millis(300))
    }

    #[test]
    fn budget_declines_past_its_cap_and_refusals_are_short() {
        let mut b = Budget::new(1000);
        assert!(!b.over());
        b.spend(1000);
        assert!(b.over());
        assert!(!Budget::new(0).over());
        let Step::Refuse(r) = refuse(ExecError::PassLimit("x".repeat(500))) else { panic!() };
        assert!(r.starts_with("PassLimit: xxx") && r.chars().count() <= CAUSE_MAX + 11, "{r}");
    }

    #[test]
    fn off_never_calls_the_bridge() {
        let calls = Arc::new(Mutex::new(0));
        let c = Arc::clone(&calls);
        let mut exec = SmeltOffload::declining();
        exec.bridge = Box::new(move |_| { *c.lock().unwrap() += 1; Err(crate::bridge::Refusal { class: "x".into(), detail: String::new() }) });
        assert!(hook(Mode::Off, exec).is_none());
        assert_eq!(*calls.lock().unwrap(), 0);
    }

    fn ios(bridge: Bridge) -> SmeltOffload {
        SmeltOffload::ios(bridge, IosTable::default(), Box::new(VulkanCompiler), Box::new(NoGpu), Limits::default())
    }

    struct NoGpu;
    impl IosGpu for NoGpu {
        fn layout(&mut self, _: &IosJob, _: &[VendorPrograms]) -> Result<IosLayout, Step> { Err(Step::Fault("unreachable".into())) }
        fn kick(&mut self, _: &IosJob, _: &[IosBlock]) -> Result<Kicked, Step> { Err(Step::Fault("unreachable".into())) }
        fn pixels(&mut self, _: &IosJob) -> Result<Pixels, Step> { Err(Step::Fault("unreachable".into())) }
        fn poison_keep(&self) {}
    }

    #[test]
    fn shadow_calls_the_bridge_and_a_plan_refusal_declines() {
        let calls = Arc::new(Mutex::new(0));
        let c = Arc::clone(&calls);
        let exec = ios(Box::new(move |_| { *c.lock().unwrap() += 1; Ok(list()) }));
        let refusals = Arc::clone(&exec.refusals);
        let h = hook(Mode::Shadow, exec).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(h.is_on());
        let r = refusals.lock().unwrap();
        assert_eq!(r.table.keys().collect::<Vec<_>>(), ["NotOneRenderPass"], "{}", r.render());
    }

    #[test]
    fn a_runner_fault_turns_it_off() {
        let mut exec = SmeltOffload::declining();
        exec.bridge = Box::new(|_| Ok(list()));
        exec.run = Box::new(|_| Err("hang".into()));
        let h = hook(Mode::Shadow, exec).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Disabled);
        assert!(h.offer(1, 1, 80, 4).is_none());
    }

    #[test]
    fn the_vulkan_compiler_refuses_until_extraction_is_measured() {
        let f = FnRef { library_hash: [0; 32], function: "v".into(), constants: Vec::new() };
        let k = ProgKey { vertex: f.clone(), fragment: f, colors: vec![(0, 80)], blends: vec![], layout: Default::default() };
        assert!(matches!(VulkanCompiler.programs(&k), Err(Step::Refuse(_))));
    }

    #[test]
    fn the_default_declines() {
        let h = hook(Mode::Shadow, SmeltOffload::declining()).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
    }

    #[test]
    fn the_record_bridge_counts_a_pass_without_a_record() {
        let exec = SmeltOffload::ios(record_bridge(), IosTable::default(), Box::new(VulkanCompiler), Box::new(NoGpu), Limits::default());
        let refusals = Arc::clone(&exec.refusals);
        let h = hook(Mode::Shadow, exec).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
        assert_eq!(refusals.lock().unwrap().table["bridge-no-record"].passes, 1);
    }

    #[test]
    fn refusals_count_by_class_and_dump_on_demand() {
        let dir = std::env::temp_dir().join(format!("smelt-refusals-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let trigger = dir.join("dump");
        let mut r = Refusals::new(Duration::from_secs(3600), Some(trigger.clone()));
        r.count("Shader", 12, "draw 0: a");
        r.count("Shader", 4, "draw 3: b");
        r.count("LoadAction", 16, "c0 load");
        assert_eq!(r.table["Shader"], Tally { passes: 2, draws: 16, example: "draw 0: a".into() });
        assert_eq!(r.summary(), "unseen 0, bridge 0 us/pass, run 0 us/pass, Shader 2/16, LoadAction 1/16");
        assert!(!dir.join("dump.out").exists());
        std::fs::write(&trigger, b"").unwrap();
        r.count("LoadAction", 2, "");
        let out = std::fs::read_to_string(dir.join("dump.out")).unwrap();
        assert!(out.contains("LoadAction\t2\t18\tc0 load") && !trigger.exists(), "{out}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_watchdog_names_a_stalled_stage() {
        super::watch::set(4);
        assert_eq!(super::watch::stalled(0).as_deref(), Some("smelt-hybrid: hook stalled 0 s in vendor-compile"));
        assert_eq!(super::watch::stalled(3600), None);
        super::watch::set(0);
        assert_eq!(super::watch::stalled(0), None, "idle is never stalled");
        assert!(super::watch::off_once(false).is_some() && super::watch::off_once(false).is_none());
    }

    #[test]
    fn the_perf_window_reports_rates_and_zeroes() {
        use reims_vgpu_vulkan::offload::perf;
        use std::sync::atomic::Ordering::Relaxed;
        perf::COMMITS.store(20, Relaxed);
        perf::COMMIT_NS.store(2_000_000, Relaxed);
        perf::COPY_BYTES.store(4_000_000, Relaxed);
        let line = perf::window(2_000_000_000);
        assert!(line.contains("commits 10.0/s cpu 100.0 us avg; copy-in 2.00 MB/s"), "{line}");
        assert_eq!(perf::COMMITS.load(Relaxed), 0);
    }

    #[test]
    fn a_step_refusal_is_classed_by_its_step() {
        assert_eq!(class_of("vendor-compile: v + f: not measured"), "vendor-compile");
        assert_eq!(tag("layout", Step::Refuse("x: y".into())), Step::Refuse("layout: x: y".into()));
    }

    /// The reims side of gap (a): the record reaches the executor at `endEncoding` only; a pass
    /// never ended is skipped, and the counter sees it as unseen.
    #[test]
    fn a_recorded_pass_reaches_the_executor_at_its_end() {
        use reims_vgpu_vulkan::offload::{RecAttachment, RecCmd};
        let got: Arc<Mutex<Vec<(u64, Option<usize>)>>> = Arc::default();
        let g = Arc::clone(&got);
        let mut exec = SmeltOffload::declining();
        exec.bridge = Box::new(move |p| {
            g.lock().unwrap().push((p.seq, p.record.as_ref().map(|r| r.cmds.len())));
            Err(crate::bridge::Refusal { class: "x".into(), detail: String::new() })
        });
        let refusals = Arc::clone(&exec.refusals);
        let h = hook(Mode::Shadow, exec).unwrap();
        let (never, _rec1) = h.offer_recorded(1, 1, 80, 4).unwrap();
        let (t, rec) = h.offer_recorded(1, 1, 80, 4).unwrap();
        rec.note(|r| {
            r.colors.push(RecAttachment { index: 0, texture: 1, load: 2, store: 1, clear: [0; 4] });
            r.cmds.push(RecCmd::Scissor([0, 0, 1, 1]));
        });
        assert!(got.lock().unwrap().is_empty(), "nothing before endEncoding");
        rec.end();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
        assert_eq!(h.finish(never, &mut Vk), Outcome::Skipped);
        assert_eq!(*got.lock().unwrap(), [(2, Some(1))]);
        let s = refusals.lock().unwrap().summary();
        assert!(s.starts_with("unseen 1, bridge ") && s.ends_with(", x 1/0"), "{s}");
    }

    /// A 2D render target (`RecTexture` has a private reader field, so no struct literal here).
    fn rec_texture(format: u64, width: u64, height: u64, samples: u64) -> reims_vgpu_vulkan::offload::RecTexture {
        let mut t = reims_vgpu_vulkan::offload::RecTexture::default();
        (t.texture_type, t.pixel_format, t.width, t.height) = (2, format, width, height);
        (t.depth, t.mipmap_level_count, t.sample_count, t.array_length, t.usage) = (1, 1, samples, 1, 4);
        t
    }

    /// A pass the shadow runs saw: c0 BGRA8, 23 indexed draws of one pipeline over a 4 MB vertex buffer.
    fn heavy(blend: [u64; 7], samples: u64) -> reims_vgpu_vulkan::offload::PassRecord {
        use reims_vgpu_vulkan::offload::{PassRecord, RecAttachment, RecBuffer, RecCmd, RecFn, RecPipeline};
        let mut rec = PassRecord::default();
        rec.colors.push(RecAttachment { index: 0, texture: 1, load: 2, store: 1, clear: [0; 4] });
        let tex = rec_texture(80, 1080, 2400, samples);
        rec.textures.insert(1, tex);
        let f = |n: &str| Arc::new(RecFn { library_hash: Some([7; 32]), name: n.into(), constants: vec![] });
        rec.pipelines.insert(9, Arc::new(RecPipeline {
            vertex: f("v"), fragment: Some(f("f")), colors: vec![(0, 80)], blends: vec![(0, blend)],
            vertex_layout: Some((vec![(0, 16)], vec![(0, 30, 0, 0)])), raster_sample_count: 1, depth_pixel_format: 0, stencil_pixel_format: 0,
            write_masks: vec![], steps: vec![], push: None, #[cfg(feature = "planes")] planes: vec![],
        }));
        let vb = vec![0u8; 4 << 20];
        rec.buffers.insert(5, RecBuffer::new(vb.len() as u64, move || Some(vb.clone())));
        let ib: Vec<u8> = (0..30u16).flat_map(|i| (i % 3).to_le_bytes()).collect();
        rec.buffers.insert(6, RecBuffer::new(ib.len() as u64, move || Some(ib.clone())));
        rec.cmds.push(RecCmd::Pipeline(Some(9)));
        for _ in 0..23 {
            rec.cmds.push(RecCmd::VertexBuffer { buffer: 5, offset: 0, index: 0 });
            rec.cmds.push(RecCmd::DrawIndexed { primitive: 3, count: 30, index_type: 0, buffer: 6, offset: 0 });
        }
        rec
    }

    #[test]
    fn a_refused_pipeline_is_declined_before_any_buffer_is_read() {
        let off = [1, 1, 0, 1, 1, 0, 15];
        let rec = heavy(off, 1);
        // The old path: bridge reads every buffer, plan_ios translates and refuses the blend.
        let t = Instant::now();
        let list = crate::bridge::command_list(&rec).unwrap();
        let e = pvrexec::plan_ios(&list, &IosTable::open()).unwrap_err();
        let old = t.elapsed();
        assert!(matches!(e, ExecError::Shader { .. }), "{e:?}");
        let mut pre = Precheck::default();
        let r = pre.check(&rec).unwrap_err();
        assert_eq!(r.class, "Shader v+f");
        assert!(r.detail.contains("neither off nor premultiplied over"), "{}", r.detail);
        let t = Instant::now();
        for _ in 0..1000 {
            assert!(pre.check(&rec).is_err());
        }
        let new = t.elapsed() / 1000;
        eprintln!("bench: declined pass old {old:?}, precheck (cached) {new:?}");
        assert!(new < Duration::from_micros(200), "{new:?}");
        // Premultiplied over goes on to the full path; MSAA is its own class.
        assert!(pre.check(&heavy([1, 5, 0, 1, 5, 0, 15], 1)).is_ok());
        assert_eq!(Precheck::default().check(&heavy([1, 5, 0, 1, 5, 0, 15], 4)).unwrap_err().class, "samples");
    }

    #[test]
    fn the_fence_pair_is_skipped_and_other_commands_refused_by_selector() {
        use reims_vgpu_vulkan::offload::{PassRecord, RecAttachment, RecCmd};
        let mut rec = PassRecord::default();
        rec.colors.push(RecAttachment { index: 0, texture: 1, load: 2, store: 1, clear: [0; 4] });
        rec.cmds.push(RecCmd::Other("waitForFence:beforeStages:"));
        rec.cmds.push(RecCmd::Other("updateFence:afterStages:"));
        assert_eq!(crate::bridge::command_list(&rec).unwrap().cmds.len(), 2);
        rec.cmds.push(RecCmd::Other("setDepthBias:slopeScale:clamp:"));
        assert_eq!(crate::bridge::command_list(&rec).unwrap_err().class, "bridge-command:setDepthBias:slopeScale:clamp:");
    }

    #[test]
    fn direct_only_for_replace_without_the_kill_switch() {
        assert!(direct_on(Mode::Replace, None));
        assert!(direct_on(Mode::Replace, Some("1")));
        assert!(!direct_on(Mode::Replace, Some("0")));
        assert!(!direct_on(Mode::Replace, Some(" 0 ")));
        assert!(!direct_on(Mode::Shadow, None));
        assert!(!direct_on(Mode::Off, None));
    }

    #[test]
    fn the_hook_is_false_on_anything_but_direct() {
        let p = |r: Route| Mutex::new(Box::new(move |_| r.clone()) as Presenter);
        assert!(decide(&p(Route::Direct), 1));
        assert!(!decide(&p(Route::Vulkan("x".into())), 1));
        let panics = Mutex::new(Box::new(|_| -> Route { panic!("boom") }) as Presenter);
        assert!(!decide(&panics, 1));
        assert!(!decide(&panics, 1)); // poisoned lock: still false, no panic
        let r = Arc::new(Mutex::new(PresentRoute::<RouteFence>::new(true)));
        r.lock().unwrap().drew(5, Drawable { id: 7, offset: 0, w: 1, h: 1, pitch: 4 }, Box::new(Finished));
        assert!(!decide(&Mutex::new(unbound_presenter(Arc::clone(&r))), 5));
        assert_eq!(r.lock().unwrap().direct, 0);
    }

    #[test]
    fn drawn_target_refuses_unproven_and_non_rgba8() {
        use reims_vgpu_vulkan::offload::{RecAttachment, RecTexture};
        const D: Drawable = Drawable { id: 7, offset: 0x1000, w: 64, h: 32, pitch: 256 };
        let pass = |fmt: u64| {
            let mut rec = reims_vgpu_vulkan::offload::PassRecord::default();
            rec.colors.push(RecAttachment { index: 0, texture: 5, load: 2, store: 1, clear: [0; 4] });
            rec.textures.insert(5, rec_texture(fmt, 64, 32, 1));
            PassView { record: Some(Arc::new(rec)), seq: 1, width: 64, height: 32, format: fmt, bytes_per_pixel: 4 }
        };
        assert!(drawn_target(Box::new(|_, _| None))(&pass(70)).is_none());
        let mut t = drawn_target(Box::new(|id, _| (id == 5).then_some(D)));
        assert!(t(&pass(80)).is_none());
        let (d, f) = t(&pass(70)).unwrap();
        assert_eq!(d, D);
        assert_eq!(f.wait(Duration::ZERO), crate::sync::FenceWait::Signalled);
    }

    #[test]
    fn shadow_mode_never_presents_directly_and_replace_does() {
        use crate::present_route::{Display, Drawable, Route};
        use reims_vgpu_vulkan::offload::RecAttachment;
        struct W;
        impl crate::guestmem::Wrapper for W {
            type Handle = ();
            unsafe fn wrap(&mut self, _: u64, _: u64, _: u64) -> Result<(), String> { Ok(()) }
        }
        struct Ready;
        impl GpuFence for Ready {
            fn wait(&self, _: Duration) -> crate::sync::FenceWait { crate::sync::FenceWait::Signalled }
        }
        #[derive(Default)]
        struct Disp(u32);
        impl Display for Disp {
            fn show(&mut self, _: u64, _: u64, _: u32, _: u32, _: u64) -> Result<(), String> { self.0 += 1; Ok(()) }
        }
        const D: Drawable = Drawable { id: 7, offset: 0x1000, w: 64, h: 32, pitch: 256 };
        for mode in [Mode::Shadow, Mode::Replace] {
            let asked = Arc::new(Mutex::new(0u32));
            let a = Arc::clone(&asked);
            let mut exec = SmeltOffload::declining();
            exec.bridge = Box::new(|_| Ok(list()));
            exec.run = Box::new(|_| Ok(Some(Pixels { width: 1, height: 1, bytes_per_row: 4, data: vec![0; 4] })));
            let routing = Routing::new(mode, Box::new(move |_| { *a.lock().unwrap() += 1; Some((D, Box::new(Ready) as RouteFence)) }));
            let route = Arc::clone(&routing.route);
            exec.routing = Some(routing);
            let mut rec = reims_vgpu_vulkan::offload::PassRecord::default();
            rec.colors.push(RecAttachment { index: 0, texture: 5, load: 2, store: 1, clear: [0; 4] });
            let pass = PassView { record: Some(Arc::new(rec)), seq: 1, width: 64, height: 32, format: 70, bytes_per_pixel: 4 };
            assert!(exec.try_pass(&pass).unwrap().is_some());
            let mut m = GuestMem::new(W, 0x10_0000_0000, 0x100_0000, (0x8000_0000, 0x9000_0000)).unwrap();
            let (mut d, mut vk) = (Disp::default(), 0);
            let r = unsafe { present(&route, 5, &mut m, &mut d, || vk += 1) };
            if mode == Mode::Shadow {
                assert_eq!(r, Route::Vulkan("off".into()));
                assert_eq!((*asked.lock().unwrap(), d.0, vk), (0, 0, 1));
            } else {
                assert_eq!(r, Route::Direct);
                assert_eq!((*asked.lock().unwrap(), d.0, vk), (1, 1, 0));
                // a declined pass on the same surface: Vulkan's image is the one to present
                exec.run = Box::new(|_| Ok(None));
                exec.try_pass(&pass).unwrap();
                assert!(matches!(unsafe { present(&route, 5, &mut m, &mut d, || vk += 1) }, Route::Vulkan(_)));
                assert_eq!(vk, 1);
            }
        }
    }

    // ------------------------------------------------------------ the display pass's kept job

    use crate::objects::{BufferData, PvrBuffer, PvrRenderPipeline, PvrTexture, RenderPipelineData, TextureData};
    use smelt_cmd::snap::Snapshot;

    /// A display pass as the bridge gives it.
    #[derive(Clone)]
    struct Pass {
        /// Its objects' ids start here, its vertices lie at this offset, and every byte the job does not read has this value.
        ids: u64,
        offset: u64,
        junk: u8,
        format: u64,
        texture: (u64, u64, u64),
        pos: [f32; 16],
        uv: [f32; 8],
        count: u64,
        indexed: Option<Vec<u16>>,
        filter: u64,
        clear: f64,
        blends: Vec<(u64, crate::objects::Blend)>,
        function: &'static str,
    }

    fn pass() -> Pass {
        Pass { ids: 100, offset: 0, junk: 0, format: 70, texture: (80, 780, 1740), count: 4, indexed: None, filter: 1, clear: 0.0, blends: vec![],
            pos: [-1.0, -1.0, 0.0, 1.0, 1.0, -1.0, 0.0, 1.0, -1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 0.0, 1.0], uv: [0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0],
            function: crate::guest_tex::PRESENT_VERTEX }
    }

    impl Pass {
        fn list(&self) -> CommandList {
            let id = |k: u64| ObjId(self.ids + k);
            let mut l = list();
            let desc = |f, w, h| reims_vgpu_vulkan::core::platform::values::TextureDesc { pixel_format: f, width: w, height: h, ..Default::default() };
            l.refs.textures.insert(id(0), PvrTexture::make(TextureData { desc: desc(self.format, 780, 1740), bytes: Box::default() }));
            let (f, w, h) = self.texture;
            l.refs.textures.insert(id(1), PvrTexture::make(TextureData { desc: desc(f, w, h), bytes: vec![self.junk; 64].into() }));
            let buffer = |v: &[u8]| {
                let mut b = vec![self.junk; self.offset as usize];
                b.extend_from_slice(v);
                b.extend([self.junk; 40]);
                PvrBuffer::make(BufferData { bytes: Bytes::Own(b.into()), options: 0 })
            };
            let floats = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
            l.refs.buffers.insert(id(2), buffer(&floats(&self.pos)));
            l.refs.buffers.insert(id(3), buffer(&floats(&self.uv)));
            l.refs.buffers.insert(id(4), buffer(&[]));
            let f = |n: &str| FnRef { library_hash: [7; 32], function: n.into(), constants: vec![] };
            l.refs.render_pipelines.insert(id(5), PvrRenderPipeline::make(RenderPipelineData { vertex: f(self.function), fragment: Some(f("displayPresentFragment")),
                fragment_air: None, colors: vec![(0, self.format)], blends: self.blends.clone(), layout: None }));
            l.cmds = vec![
                Cmd::BeginRender { color0: Some(id(0)), load: 2, store: 1, clear: [self.clear; 4] },
                Cmd::SetRenderPipeline(id(5)),
                Cmd::SetVertexBuffer { buffer: id(2), offset: self.offset, index: 0 },
                Cmd::SetVertexBuffer { buffer: id(3), offset: self.offset, index: 1 },
                Cmd::SetFragmentBuffer { buffer: id(4), offset: self.offset, index: 0 },
                Cmd::SetFragmentTexture { texture: Some(id(1)), index: 0 },
                Cmd::SetFragmentSampler { filters: Some([self.filter; 3]), index: 0 },
            ];
            l.cmds.push(match &self.indexed {
                None => Cmd::Draw { primitive: 4, start: 0, count: self.count },
                Some(v) => {
                    l.refs.buffers.insert(id(6), buffer(&v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()));
                    Cmd::DrawIndexed { primitive: 3, count: v.len() as u64, index_type: 0, buffer: id(6), offset: self.offset }
                }
            });
            l.cmds.push(Cmd::EndEncoding);
            l
        }
    }

    /// What decides the job changes the key; what does not, does not.
    #[test]
    fn the_present_key_holds_what_the_job_reads() {
        let key = |p: &Pass| PresentKey::of(&p.list()).map(|k| k.0);
        let a = key(&pass()).unwrap();
        assert_eq!(key(&Pass { ids: 900, offset: 256, junk: 0xee, ..pass() }), Some(a.clone()), "other objects, offsets and unread bytes");
        let (mut pos, mut uv) = (pass().pos, pass().uv);
        pos[13] = 0.5;
        uv[7] = 0.25;
        for (what, p) in [
            ("position", Pass { pos, ..pass() }),
            ("texture coordinate", Pass { uv, ..pass() }),
            ("vertex count", Pass { count: 3, ..pass() }),
            ("indexed", Pass { indexed: Some(vec![0, 1, 2]), ..pass() }),
            ("target format", Pass { format: 80, ..pass() }),
            ("texture format", Pass { texture: (70, 780, 1740), ..pass() }),
            ("texture width", Pass { texture: (80, 640, 1740), ..pass() }),
            ("texture height", Pass { texture: (80, 780, 1700), ..pass() }),
            ("sampler", Pass { filter: 0, ..pass() }),
            ("clear", Pass { clear: 1.0, ..pass() }),
            ("blend", Pass { blends: vec![(0, pvrexec::PREMUL_OVER)], ..pass() }),
        ] {
            assert!(key(&p).is_some_and(|k| k != a), "{what}");
        }
        let indexed = |v: &[u16]| key(&Pass { indexed: Some(v.to_vec()), ..pass() });
        assert_ne!(indexed(&[0, 1, 2]), indexed(&[0, 2, 1]));
        assert_eq!(indexed(&[0, 1, 200]), None, "a vertex past the buffer");
        assert_eq!(key(&Pass { function: "other", ..pass() }), None);
        let mut two = pass().list();
        two.cmds.insert(8, two.cmds[7].clone());
        assert!(PresentKey::of(&two).is_none(), "two draws");
    }

    pub(crate) type Memory = BTreeMap<u64, Vec<u8>>;

    /// No GPU: smelt-kmd's `Recorder`, which also keeps every buffer's bytes at each kick and then writes into three of them,
    /// as the GPU does (HANDOVER 10, shadow118).
    struct Memories {
        inner: smelt_kmd::transport::Recorder,
        va: std::cell::RefCell<BTreeMap<u64, u64>>,
        maps: std::cell::RefCell<BTreeMap<u64, (usize, usize)>>,
        kicks: Arc<Mutex<Vec<(Memory, Vec<u8>, Vec<u8>)>>>,
        gpu: std::cell::RefCell<Gpu>,
    }
    /// What the kernel was told of the GPU's side.
    #[derive(Default)]
    struct Gpu {
        /// Memory by its handle: what it is, and where the CPU has it.
        memory: BTreeMap<u64, (String, Option<usize>)>,
        /// Reservations: handle -> address.
        reserved: BTreeMap<u64, u64>,
        mapped: Mapped,
    }
    /// Address -> bytes, mapping flags, what is there.
    type Mapped = BTreeMap<u64, (u64, u64, String)>;
    thread_local! {
        /// The GPU's mappings at each kick of this thread, in order.
        static MAPPED: std::cell::RefCell<Vec<Mapped>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    const GPU_WRITES: [u64; 3] = [0x80_0002_0000, 0x80_0002_1000, 0x80_0002_2000];
    const SCRIBBLE: u8 = 0xa7;

    impl smelt_kmd::Transport for Memories {
        fn drm_version(&self, v: &mut smelt_kmd::abi::DrmVersion) -> Result<(), i32> {
            self.inner.drm_version(v)
        }
        fn bridge(&self, call: &smelt_kmd::abi::Call, input: &[u8], output: &mut [u8]) -> Result<(), i32> {
            use smelt_kmd::abi::{InMap, InRender};
            use std::mem::offset_of;
            let u64_at = |at: usize| u64::from_le_bytes(input[at..at + 8].try_into().unwrap());
            let u32_at = |at: usize| u32::from_le_bytes(input[at..at + 4].try_into().unwrap());
            // SAFETY: live maps of `inner`, and the caller's command bytes, alive during the call.
            unsafe {
                if (call.group, call.func) == (6, 16) {
                    self.va.borrow_mut().insert(u64_at(offset_of!(InMap, pmr)), u64_at(offset_of!(InMap, addr)));
                }
                if (call.group, call.func) == (130, 10) {
                    let t = Instant::now();
                    let maps = self.maps.borrow();
                    let mem = maps.iter().map(|(va, &(p, n))| (*va, std::slice::from_raw_parts(p as *const u8, n).to_vec())).collect();
                    let cmd = |p, n| std::slice::from_raw_parts(u64_at(p) as *const u8, u32_at(n) as usize).to_vec();
                    self.kicks.lock().unwrap().push((mem, cmd(offset_of!(InRender, cmd_ta), offset_of!(InRender, size_ta)),
                        cmd(offset_of!(InRender, cmd_3d), offset_of!(InRender, size_3d))));
                    for va in GPU_WRITES {
                        std::ptr::write_bytes((maps[&va].0 + 0x40) as *mut u8, SCRIBBLE, 8);
                    }
                    MAPPED.with_borrow_mut(|m| m.push(self.gpu.borrow().mapped.clone()));
                    COPIED.set(t.elapsed().as_micros());
                }
            }
            let r = self.inner.bridge(call, input, output);
            self.gpu_side(call, input, output);
            if (call.group, call.func) == (11, 0) {
                // The screen's dma-buf: the test's descriptor is its row length.
                output[8..16].copy_from_slice(&(4 * 1740 * u32_at(offset_of!(smelt_kmd::abi::InImportDmaBuf, fd)) as u64).next_multiple_of(4096).to_le_bytes());
            }
            r
        }
        fn map(&self, pmr: u64, size: usize) -> Result<*mut u8, i32> {
            let p = self.inner.map(pmr, size)?;
            if let Some(m) = self.gpu.borrow_mut().memory.get_mut(&pmr) {
                m.1 = Some(p as usize);
            }
            if let Some(va) = self.va.borrow().get(&pmr) {
                self.maps.borrow_mut().insert(*va, (p as usize, size));
            }
            Ok(p)
        }
        unsafe fn unmap(&self, ptr: *mut u8, size: usize) {
            self.maps.borrow_mut().retain(|_, m| m.0 != ptr as usize);
            // SAFETY: the caller's contract.
            unsafe { self.inner.unmap(ptr, size) }
        }
        fn open_timeline(&self, name: &[u8; 32]) -> Result<i32, i32> {
            self.inner.open_timeline(name)
        }
        fn poll(&self, fd: i32, timeout_ms: i32) -> Result<bool, i32> {
            self.inner.poll(fd, timeout_ms)
        }
        fn close(&self, fd: i32) {
            self.inner.close(fd)
        }
    }

    impl Memories {
        fn gpu_side(&self, call: &smelt_kmd::abi::Call, input: &[u8], output: &[u8]) {
            use smelt_kmd::abi::{InAlloc, InHandle, InImportDmaBuf, InMap, InMapPages, InReserveRange, InWrapExtMem, OutAlloc, OutHandle, OutImportDmaBuf};
            use std::mem::offset_of;
            let i = |at: usize| u64::from_le_bytes(input[at..at + 8].try_into().unwrap());
            let i32 = |at: usize| u32::from_le_bytes(input[at..at + 4].try_into().unwrap());
            let o = |at: usize| u64::from_le_bytes(output[at..at + 8].try_into().unwrap());
            let mut g = self.gpu.borrow_mut();
            match (call.group, call.func) {
                (6, 8) => { g.memory.insert(o(offset_of!(OutAlloc, pmr)), (format!("ours {:#x}", i(offset_of!(InAlloc, flags))), None)); }
                (11, 0) => { g.memory.insert(o(offset_of!(OutImportDmaBuf, pmr)), (format!("dma-buf {}", i32(offset_of!(InImportDmaBuf, fd))), None)); }
                (22, 0) => { g.memory.insert(o(offset_of!(OutHandle, h)), (format!("wrap {:#x}", i(offset_of!(InWrapExtMem, flags))), None)); }
                (6, 16) => {
                    let (va, what) = (i(offset_of!(InMap, addr)), g.memory[&i(offset_of!(InMap, pmr))].0.clone());
                    g.reserved.insert(o(offset_of!(OutHandle, h)), va);
                    let end = va + i(offset_of!(InMap, len));
                    assert!(!g.mapped.iter().any(|(a, m)| *a < end && va < a + m.0), "{va:#x} is mapped twice");
                    g.mapped.insert(va, (end - va, i(offset_of!(InMap, flags)), what));
                }
                (6, 31) => { g.reserved.insert(o(offset_of!(OutHandle, h)), i(offset_of!(InReserveRange, base))); }
                (6, 33) => {
                    let va = g.reserved[&i(offset_of!(InMapPages, res))] + 0x1000 * i32(offset_of!(InMapPages, index)) as u64;
                    let (n, (what, cpu)) = (0x1000 * i32(offset_of!(InMapPages, count)) as u64, g.memory[&i(offset_of!(InMapPages, pmr))].clone());
                    if let Some(p) = cpu {
                        self.maps.borrow_mut().insert(va, (p, n as usize));
                    }
                    g.mapped.insert(va, (n, i(offset_of!(InMapPages, flags)), what));
                }
                (6, 17) => if let Some(va) = g.reserved.remove(&i(offset_of!(InHandle, h))) {
                    g.mapped.remove(&va);
                },
                _ => {}
            }
        }
    }

    /// The pictures where Vulkan copied them (`guest_tex::late_dmabufs`) against our own copies of them, through a kept session and job: at
    /// every kick the GPU has the same words in every buffer and in the texture-state heap, the same commands and the same mappings, but for
    /// the picture's memory and the word of its image entry that names it. So whatever was black on the phone in shadow128 is not in what the
    /// job says; what does differ is the memory and how it is mapped (`pvrexec::picture_flags`; our copy with 0x1833).
    #[test]
    fn a_dma_buf_frame_differs_from_a_copied_one_in_its_address_alone() {
        use reims_vgpu_vulkan::offload::{Late, LateBytes, LateDmaBuf};
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let (pm4, grab) = (PathBuf::from(&sp).join("ios3pm/pm4"), PathBuf::from(&sp).join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0"));
        if !pm4.join("tri.cmd").exists() || !grab.join("tri_va.bin").exists() { return println!("SKIP: no pm4 or shadow103") }
        let found = Arc::new(crate::vcown::find(&Snapshot::load_tri(&grab).unwrap()).unwrap());
        let mut keeps = Side::new(&pm4, &found);
        let ((mut copied, a), (mut placed, b)) = (kicker(&pm4), kicker(&pm4));
        let (row, rows) = (4 * 780usize, 1740usize);
        let bytes = Arc::new(vec![0u8; row * rows]);
        let mut kept = 0;
        // More buffers than addresses for them (8), as a new size brings, then the first again.
        for (i, id) in [1u64, 2, 3, 4, 5, 6, 1, 2, 7, 8, 9, 10, 3, 1].into_iter().enumerate() {
            REGION.set(i as u64 % 4);
            let k = i as u64 + 1;
            let job = keeps.frame(&Pass { ids: 1000 * k, offset: 16 * k, junk: k as u8, ..pass() }.list());
            let entry = job.changes[0].0;
            let late = Late::default();
            // The fake kernel takes a descriptor for the row length: 781 is a memory of 0x530000 bytes, as on the phone.
            let d = LateDmaBuf { id: 1000 + id, fd: 781, offset: 0, size: 0x53_0000 };
            late.recorded(LateBytes::new(bytes.as_ptr() as usize, bytes.len(), row, bytes.clone()).with_dmabuf(Some(d)));
            late.ready();
            let fill = crate::pvrexec::LateFill { late, row, rows, entry, format: smelt_cmd::texstate::Format::Bgra8 };
            // SAFETY: never mapped by the CPU: the picture's own memory is taken instead.
            let ring = unsafe { crate::pvrexec::HostRegion::new(std::ptr::null_mut(), 0, None) }.with_late(Some(fill));
            let (textures, changes) = crate::guest_tex::in_dmabufs(&[(job.textures[0].0, Arc::new(ring))], &job.changes).unwrap().unwrap();
            let own = crate::screen::Job { snap: job.snap.clone(), changes, textures, format: job.format };
            let go = |k: &mut crate::iosgpu::ReplayKicker, j: &crate::screen::Job| {
                use crate::iosgpu::Kicker;
                k.set_format(j.format).unwrap();
                k.set_screen(800, (780, 1740), 800).unwrap();
                assert_eq!(k.kick_screen(j).unwrap().fence.wait(Duration::ZERO), crate::sync::FenceWait::Signalled);
                MAPPED.with_borrow_mut(|m| m.pop().unwrap())
            };
            let (x, y) = (go(&mut copied, &job), go(&mut placed, &own));
            kept += (placed.reused > 0) as u32;
            let (a, b) = (a.lock().unwrap(), b.lock().unwrap());
            let ((ma, ta, d3), (mb, tb, d4)) = (a.last().unwrap(), b.last().unwrap());
            assert_eq!((a.len(), ta == tb, d3 == d4), (b.len(), true, true), "frame {i}: commands");
            assert_eq!(ma.keys().collect::<Vec<_>>(), mb.keys().collect::<Vec<_>>());
            assert!(ma.contains_key(&0xf0_0001_0000) && ma.contains_key(&0xf0_4000_f000), "the texture-state heap is among them");
            let differ: Vec<u64> = ma.iter().flat_map(|(va, w)| w.iter().zip(&mb[va]).enumerate().filter(|(_, (p, q))| p != q).map(move |(k, _)| (va + k as u64) & !3)).collect();
            assert!(!differ.is_empty() && differ.iter().all(|&at| at == entry + 8), "frame {i}: {differ:x?}, entry {entry:#x}");
            // The entry names the picture's mapping, which holds all its rows.
            let e: Vec<u32> = mb.range(..=entry).next_back().map(|(va, w)| w[(entry - va) as usize..][..32].as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()).unwrap();
            let at = e[2] as u64 | ((e[3] & 0xff) as u64) << 32;
            assert_eq!((at, y[&at].clone()), (own.textures[0].0, (0x53_0000, crate::pvrexec::picture_flags(), "dma-buf 781".to_string())), "frame {i}");
            assert!((e[3] >> 14 & 0xffff) as usize + 1 == 780 && y[&at].0 >= (row * rows) as u64);
            // The other mappings: the same, but for the pictures of other frames, which stay mapped.
            let rest = |m: &Mapped| m.iter().filter(|(va, _)| !crate::guest_tex::PLACES.contains(va)).map(|(a, b)| (*a, b.clone())).collect::<Vec<_>>();
            assert_eq!(rest(&x), rest(&y), "frame {i}");
            assert!(rest(&y).len() > 40 && rest(&y).iter().any(|m| m.1.2 == "dma-buf 800"));
            if i == 0 {
                println!("DMABUF the copy is mapped as {:x?}, the picture as {:x?}; {} other mappings, {} buffers equal", x[&job.textures[0].0], y[&at], rest(&y).len(), ma.len());
            }
        }
        assert_eq!(kept, 13, "every frame after the first is the job before it");
    }

    /// ring1's fault (2026-12-24): the draw is pushed the address of 16 zero bytes, which lie at the start of a block of 2 MiB of the runtime's (`ring.rs`). The grab
    /// of shadow103 could not read that block (it had a limit then), so the job had 16 pages of zeros there; the grab of today reads it. With the block put
    /// back into that recording the job must still have those pages alone, and the screen's session must take it.
    #[test]
    fn a_long_buffer_the_draw_is_pushed_comes_as_its_first_pages() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let (pm4, grab) = (PathBuf::from(&sp).join("ios3pm/pm4"), PathBuf::from(&sp).join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0"));
        if !pm4.join("tri.cmd").exists() || !grab.join("tri_va.bin").exists() { return println!("SKIP: no pm4 or shadow103") }
        const BLOCK: u64 = 0x80_0238_6000;
        let mut v = Snapshot::load_tri(&grab).unwrap();
        assert!(crate::vcown::pushed_pointers(&v).unwrap().contains(&BLOCK) && v.find(BLOCK, 1).is_none(), "the recording has not the block");
        // Zeros where the pointer points, other draws' data behind.
        let words = (0..0x8_0000u32).map(|i| if i < 0x4000 { 0 } else { i | 0x5000_0000 }).collect();
        v.bufs.push(smelt_cmd::snap::Buf { va: BLOCK, flags: 0xa900_0000_0000_0033, words });
        let found = crate::vendorgrab::read_recorded(&v, crate::vcown::find).unwrap();
        assert!(found.bufs.iter().all(|b| b.va != BLOCK));
        // All else is as in the recording without the block, whose pages were zeros too.
        let without = crate::vendorgrab::read_recorded(&Snapshot::load_tri(&grab).unwrap(), crate::vcown::find).unwrap();
        let (mut side, mut plain) = (Side::new(&pm4, &Arc::new(found)), Side::new(&pm4, &Arc::new(without)));
        let (mut k, kicks) = kicker(&pm4);
        for i in 1..4 {
            // A list each: a frame's bytes are taken out of it.
            let list = || Pass { ids: 1000 * i, offset: 16 * i, junk: i as u8, ..pass() }.list();
            let (job, same) = (side.frame(&list()), plain.frame(&list()));
            assert!(job.snap.bufs == same.snap.bufs && job.snap.parts == same.snap.parts && job.changes == same.changes, "frame {i}: the block changes the job");
            use crate::iosgpu::Kicker;
            k.set_format(job.format).unwrap();
            k.set_screen(800, (780, 1740), 800).unwrap();
            let r = k.kick_screen(&job).map(|x| x.fence.wait(Duration::ZERO));
            assert_eq!(r.unwrap(), crate::sync::FenceWait::Signalled, "frame {i}");
            let at: Vec<(u64, usize)> = job.snap.bufs.iter().filter(|b| (BLOCK..BLOCK + 0x20_0000).contains(&b.va)).map(|b| (b.va, 4 * b.words.len())).collect();
            assert_eq!(at, (0..16).map(|p| (BLOCK + 0x1000 * p, 0x1000)).collect::<Vec<_>>(), "the pages the pointer is known to need, no more");
        }
        assert_eq!(kicks.lock().unwrap().len(), 3);
    }

    /// A job with a buffer no session can hold is refused by name before there is a connection: the frame is Vulkan's, and the next job is drawn. (In ring1
    /// it was a fault, which ended the screen and the ring for good.)
    #[test]
    fn a_buffer_no_session_holds_is_a_refusal_and_no_fault() {
        use crate::iosgpu::Kicker;
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let (pm4, grab) = (PathBuf::from(&sp).join("ios3pm/pm4"), PathBuf::from(&sp).join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0"));
        if !pm4.join("tri.cmd").exists() || !grab.join("tri_va.bin").exists() { return println!("SKIP: no pm4 or shadow103") }
        let mut side = Side::new(&pm4, &Arc::new(crate::vcown::find(&Snapshot::load_tri(&grab).unwrap()).unwrap()));
        let (mut k, kicks) = kicker(&pm4);
        let good = side.frame(&pass().list());
        let mut go = |j: &crate::screen::Job| {
            k.set_format(j.format).unwrap();
            k.set_screen(800, (780, 1740), 800).unwrap();
            k.kick_screen(j).map(|x| x.fence.wait(Duration::ZERO))
        };
        for (len, flags) in [(0x20_0000usize, 0xa900_0000_0000_0033u64), (0x1800, 0x333), (0x1000, 0x303)] {
            let mut snap = (*good.snap).clone();
            snap.bufs.push(smelt_cmd::snap::Buf { va: 0x80_0238_6000 + 0x100_0000, flags, words: vec![0; len / 4] });
            let bad = crate::screen::Job { snap: Arc::new(snap), changes: good.changes.clone(), textures: good.textures.clone(), format: good.format };
            let Err(Step::Refuse(why)) = go(&bad) else { panic!("{len:#x} {flags:#x}: not a refusal") };
            assert!(why.contains("0x8003386000") && why.contains(&format!("{len:#x} bytes")), "{why}");
        }
        assert_eq!(kicks.lock().unwrap().len(), 0);
        assert_eq!(go(&good).unwrap(), crate::sync::FenceWait::Signalled);
        assert_eq!(kicks.lock().unwrap().len(), 1);
    }

    struct One(Arc<crate::vcown::VendorFound>);
    impl VendorCompiler for One {
        fn programs(&mut self, _: &ProgKey) -> Result<VendorPrograms, Step> {
            let p = Program { va: 0, words: vec![] };
            Ok(VendorPrograms { vertex: p.clone(), fragment: p, placed: Some(self.0.clone()), data_is_the_jobs: false })
        }
    }

    thread_local! {
        /// Time spent copying memory in the last kick, for the times printed.
        static COPIED: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
        /// Which region of the ring the next bound texture gets.
        static REGION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static RING: [Arc<crate::pvrexec::HostRegion>; 4] = std::array::from_fn(|_| Arc::new(page()));
    }

    fn page() -> crate::pvrexec::HostRegion {
        #[repr(align(4096))]
        struct Page(#[allow(dead_code)] [u8; 4096]);
        // SAFETY: leaked, so mapped for good, and used by nothing else.
        unsafe { crate::pvrexec::HostRegion::new(Box::leak(Box::new(Page([0; 4096]))) as *mut Page as *mut u8, 4096, None) }
    }

    /// `guest_tex::bind_draw_textures`' words, where that one binds nothing (not Linux).
    fn bind(snap: &mut Snapshot, draws: &[IosDrawPlan], vas: &[Option<u64>]) -> Vec<(u64, Arc<crate::pvrexec::HostRegion>)> {
        use smelt_cmd::texstate::{guest_linear_image, Format};
        let ([d], [Some(at)]) = (draws, vas) else { panic!("one draw with a texture") };
        assert_eq!(d.fragment_tex0_bytes.as_ref().map(|t| t.len()), Some(64), "the frame's own bytes");
        let (_, f, w, h) = d.fragment_textures[0];
        let va = crate::guest_tex::GUEST_TEX_BASE_VA + REGION.get() * 0x80_0000;
        let f = if f == 70 { Format::Rgba8 } else { Format::Bgra8 };
        let e = guest_linear_image(va, (4 * w * h).next_multiple_of(4096), 0, w as u32, h as u32, f, "rgba", 4 * w as u32, 1).unwrap();
        let (i, k) = snap.find(*at, 8).unwrap();
        snap.bufs[i].words[k..k + 8].copy_from_slice(&e);
        vec![(va, RING.with(|r| r[REGION.get() as usize].clone()))]
    }

    /// Two pipelines that differ in blending alone are two vendor compiles, and the refusal of one is not the other's.
    #[test]
    fn blending_is_part_of_the_compiles_key() {
        struct Asked(Arc<Mutex<Vec<ProgKey>>>);
        impl VendorCompiler for Asked {
            fn programs(&mut self, k: &ProgKey) -> Result<VendorPrograms, Step> {
                self.0.lock().unwrap().push(k.clone());
                Err(Step::Refuse("for good".into()))
            }
        }
        let asked = Arc::new(Mutex::new(Vec::new()));
        let mut ios = Ios { table: IosTable::open(), compiler: Box::new(Asked(asked.clone())), gpu: Box::new(NoGpuSide), limits: Limits::default(),
            refused: vec![], kept: None };
        let premul = vec![(0, pvrexec::PREMUL_OVER)];
        for (blends, asks) in [(vec![], 1), (premul.clone(), 2), (vec![], 2), (premul.clone(), 2)] {
            assert_eq!(ios.plan(&Pass { blends, ..pass() }.list()).err(), Some(Step::Refuse("vendor-compile: for good".into())));
            assert_eq!(asked.lock().unwrap().len(), asks);
        }
        let k = asked.lock().unwrap();
        assert_eq!((&k[0].blends, &k[1].blends), (&vec![], &premul));
        assert_eq!(ProgKey { blends: vec![], ..k[1].clone() }, k[0]);
    }

    /// The executor's side in screen mode with the job it queued last.
    struct Side {
        ios: Ios,
        queued: Arc<Mutex<Option<crate::screen::Job>>>,
    }

    impl Side {
        fn new(pm4: &std::path::Path, found: &Arc<crate::vcown::VendorFound>) -> Side {
            let mut base = crate::iosgpu::IosBase::load_pm4(pm4).unwrap();
            base.size = (780, 1740);
            let mut gpu = crate::iosgpu::IosExec::new(base, crate::iosgpu::NoKick);
            let queued = Arc::new(Mutex::new(None));
            let q = queued.clone();
            gpu.allow_vendor_data = true;
            gpu.bind = bind;
            gpu.queue = Some(Box::new(move |j| { *q.lock().unwrap() = Some(j); Step::Refuse("screen: queued".into()) }));
            Side { ios: Ios { table: IosTable::open(), compiler: Box::new(One(found.clone())), gpu: Box::new(gpu), limits: Limits::default(), refused: vec![], kept: None },
                queued }
        }
        fn frame(&mut self, list: &CommandList) -> crate::screen::Job {
            let e = self.ios.plan(list).and_then(|p| self.ios.submit(p)).err();
            assert_eq!(e, Some(Step::Refuse("kick: screen: queued".into())));
            self.queued.lock().unwrap().take().unwrap()
        }
    }

    pub(crate) type Kicks = Arc<Mutex<Vec<(Memory, Vec<u8>, Vec<u8>)>>>;
    fn kicker(pm4: &std::path::Path) -> (crate::iosgpu::ReplayKicker, Kicks) {
        kicker_into(pm4, page())
    }
    pub(crate) fn kicker_into(pm4: &std::path::Path, region: crate::pvrexec::HostRegion) -> (crate::iosgpu::ReplayKicker, Kicks) {
        use smelt_cmd::desc::{Desc, Format, Target, Tiling};
        let mut base = crate::iosgpu::IosBase::load_pm4(pm4).unwrap();
        base.size = (780, 1740);
        let kicks = Kicks::default();
        let k = kicks.clone();
        let mut exec = PvrExecutor::new(Box::new(move || Ok(Box::new(Memories { inner: smelt_kmd::transport::Recorder::new(false), va: Default::default(),
            maps: Default::default(), kicks: k.clone(), gpu: Default::default() }) as Box<dyn smelt_kmd::Transport>)), pm4.into(), Default::default(), region);
        (exec.hang_us, exec.total_us, exec.max_sessions) = (u64::MAX, u64::MAX, 4);
        let mut desc = Desc::new(Target { width: 780, height: 1740, tiling: Tiling::Linear, format: Format::Bgra8 });
        desc.layout.image = crate::iosgpu::ReplayKicker::target_va_for(&base);
        (crate::iosgpu::ReplayKicker::new(Arc::new(exec), desc, Default::default(), &base).unwrap(), kicks)
    }

    /// The whole of it: the same frames through one executor and kicker that keep the job, and through ones made anew for each frame
    /// (executor) or given a job of their own each time (kicker). At every kick the GPU's memory, TA and 3D command are the same,
    /// byte for byte. Between them come frames whose key differs, a frame that never reaches the kicker, and another row length.
    #[test]
    fn a_kept_job_is_the_full_paths_word_for_word() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: PVRSP unset") };
        let sp = PathBuf::from(sp);
        let (pm4, grab) = (sp.join("ios3pm/pm4"), sp.join("hybrid/shadow1/kick/shadow103/smelt-grab/1-displayPresentVertex-displayPresentFragment-0"));
        if !pm4.join("tri.cmd").exists() || !grab.join("tri_va.bin").exists() { return println!("SKIP: no pm4 or shadow103") }
        let find = || Arc::new(crate::vcown::find(&Snapshot::load_tri(&grab).unwrap()).unwrap());
        let found = find();
        let mut keeps = Side::new(&pm4, &found);
        let ((mut a, kicks_a), (mut b, kicks_b)) = (kicker(&pm4), kicker(&pm4));
        let mut pos = pass().pos;
        pos[12] = 0.5;
        let p = |k: u64| Pass { ids: 1000 * k, offset: 16 * k, junk: k as u8 + 1, ..pass() };
        // (pass, row length, kicked, executor keeps, kicker keeps)
        let frames = [
            (p(1), 800, true, false, false),
            (p(2), 800, true, true, true),
            (p(3), 800, true, true, true),
            (p(4), 800, true, true, true),
            (p(5), 800, false, true, false), // a present that was lost
            (p(6), 800, true, true, true),
            (Pass { pos, ..p(7) }, 800, true, false, false),
            (Pass { pos, ..p(8) }, 800, true, true, true),
            (Pass { pos, format: 80, ..p(9) }, 800, true, false, false),
            (Pass { pos, format: 80, ..p(10) }, 832, true, true, false), // the job kept, for another buffer
            (Pass { pos, format: 80, ..p(11) }, 832, true, true, true),
            (Pass { pos, format: 80, texture: (80, 640, 1700), ..p(12) }, 832, false, false, false), // the first of a job is lost
            (Pass { pos, format: 80, texture: (80, 640, 1700), ..p(13) }, 832, true, true, false),
            (Pass { pos, format: 80, texture: (80, 640, 1700), ..p(14) }, 832, true, true, true),
        ];
        let us = |t: Instant| t.elapsed().as_micros();
        let mut last: Option<Arc<Snapshot>> = None;
        let mut n = 0;
        for (i, (f, stride, kicked, exec_keeps, kicker_keeps)) in frames.iter().enumerate() {
            REGION.set(i as u64 % 4);
            let (la, lb) = (f.list(), f.list());
            let t = Instant::now();
            let ja = keeps.frame(&la);
            let ta = us(t);
            let mut fresh = Side::new(&pm4, &found);
            let t = Instant::now();
            let jb = fresh.frame(&lb);
            let tb = us(t);
            assert_eq!(last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &ja.snap)), *exec_keeps, "frame {i}: executor");
            last = Some(ja.snap.clone());
            assert_eq!((ja.format, ja.textures[0].0), (jb.format, jb.textures[0].0));
            assert_eq!(ja.changes, jb.changes, "frame {i}: the image entry");
            if !kicked {
                continue;
            }
            let go = |k: &mut crate::iosgpu::ReplayKicker, j: &crate::screen::Job| {
                use crate::iosgpu::Kicker;
                k.set_format(j.format).unwrap();
                k.set_screen(*stride as i32, (780, 1740), *stride).unwrap();
                let (r, t) = (k.reused, Instant::now());
                let x = k.kick_screen(j).unwrap();
                assert_eq!(x.fence.wait(Duration::ZERO), crate::sync::FenceWait::Signalled);
                (k.reused > r, us(t) - COPIED.get())
            };
            let ((ra, ka), (rb, kb)) = (go(&mut a, &ja), go(&mut b, &jb));
            println!("frame {i}: executor {ta} us (whole {tb}), kicker {ka} us (whole {kb}), kept {ra}");
            assert_eq!((ra, rb), (*kicker_keeps, false), "frame {i}: kicker");
            n += 1;
            let (x, y) = (kicks_a.lock().unwrap(), kicks_b.lock().unwrap());
            assert_eq!((x.len(), y.len()), (n, n));
            let ((ma, taa, d3a), (mb, tab, d3b)) = (&x[n - 1], &y[n - 1]);
            assert!(ma.len() > 40, "{} buffers", ma.len());
            assert_eq!(ma.keys().collect::<Vec<_>>(), mb.keys().collect::<Vec<_>>());
            for (va, w) in ma {
                assert!(*w == mb[va], "frame {i}: buffer {va:#x} differs");
            }
            assert!(taa == tab && d3a == d3b, "frame {i}: commands");
            for va in GPU_WRITES {
                assert_ne!(ma[&va][0x40..0x48], [SCRIBBLE; 8], "frame {i}: {va:#x} not written anew");
            }
            // And it is this frame's picture that is sampled, not the last one's.
            let (at, e) = &ja.changes[0];
            let (page, bytes) = ma.range(..=at).next_back().unwrap();
            let o = (at - page) as usize;
            assert_eq!(bytes[o..o + 32], e.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>(), "frame {i}");
        }
        // Other programs under the same key: the whole way.
        keeps.ios.compiler = Box::new(One(find()));
        let j = keeps.frame(&frames[13].0.list());
        assert!(!last.is_some_and(|l| Arc::ptr_eq(&l, &j.snap)));
    }
}
