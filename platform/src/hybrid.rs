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

use reims_vgpu_vulkan::offload::{self, OffloadExecutor, PassView, Pixels};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use smelt_cmd::passes::{self, IosBlock, IosDraw, IosInputs, IosPlaces};

use crate::cmd::CommandList;
use crate::objects::FnRef;
use crate::pvrexec::{self, ExecError, IosJob, IosTable, PvrExecutor};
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
        let mut ios = Ios { table, compiler, gpu, limits, refused: Vec::new() };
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
        let r = self.try_pass_counted(pass);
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
    /// Pipelines (vertex, fragment) whose vendor compile was refused for good, with the refusal: a pass
    /// drawing with one is refused before translate (which copies every bound buffer) and the compile.
    refused: Vec<(FnRef, FnRef, String)>,
}

/// The one resource a lone pass writes (c0); the hook offers committed passes in order, so it has no
/// Vulkan dependency of its own to wait for here.
const C0: ResourceId = ResourceId(0);

/// A pass planned, placed and laid out, not yet submitted (the pre-submit verdict of [`Ios::plan`]).
struct Planned {
    job: IosJob,
    blocks: Vec<IosBlock>,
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
            if let Some((_, _, why)) = self.refused.iter().find(|(v, ff, _)| *v == pd.vertex && ff == f) {
                return Err(Step::Refuse(why.clone()));
            }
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
            let key = ProgKey { vertex: d.vertex.clone(), fragment: d.fragment.clone(), colors: colors.clone() };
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
                        && !self.refused.iter().any(|(v, f, _)| *v == key.vertex && *f == key.fragment)
                    {
                        self.refused.push((key.vertex.clone(), key.fragment.clone(), why.clone()));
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
        Ok(Planned { job, blocks })
    }

    /// Kicks a planned pass and waits for it (synchronous: nothing of ours is outstanding after it returns).
    fn submit(&mut self, p: Planned) -> Result<Pixels, Step> {
        let Planned { job, blocks } = p;
        let gpu = &mut self.gpu;
        let hung = std::cell::Cell::new(false);
        let k = {
            let mut sync = Sync::new(self.limits, Box::new(|_, _| false), Box::new(|| hung.set(true)));
            sync.before(&[], &[C0]).map_err(|e| Step::Fault(format!("sync: {e:?}")))?;
            let k = gpu.kick(&job, &blocks).map_err(|e| tag("kick", e))?;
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
mod tests {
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
        let k = ProgKey { vertex: f.clone(), fragment: f, colors: vec![(0, 80)] };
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
}
