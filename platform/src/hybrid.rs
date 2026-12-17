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
//! **Not wired yet: the pass's commands.** The hook's `PassView` holds the target alone; a `CommandList`
//! of the pass needs a bridge from rt's recorded pass ([`Bridge`]); [`install`] has none, so every pass
//! is declined and the hook is harmless on.

use reims_vgpu_vulkan::offload::{self, OffloadExecutor, PassView, Pixels};

use std::time::Instant;

use smelt_cmd::passes::{self, IosBlock, IosDraw, IosInputs, IosPlaces};

use crate::cmd::CommandList;
use crate::objects::FnRef;
use crate::pvrexec::{self, ExecError, IosJob, IosTable, PvrExecutor};
use crate::sync::{GpuFence, Limits, ResourceId, Sync};

/// What runs a pass's commands: `Ok(None)` declines.
pub type Runner = Box<dyn FnMut(&CommandList) -> Result<Option<Pixels>, String> + Send>;
/// A pass's commands as Smelt's `CommandList`, where the bridge has them.
pub type Bridge = Box<dyn FnMut(&PassView) -> Option<CommandList> + Send>;

/// Smelt's executor of the offload hook.
pub struct SmeltOffload {
    /// The pass's commands.
    pub bridge: Bridge,
    /// Their run.
    pub run: Runner,
}

impl SmeltOffload {
    /// The iOS render-server path (module doc). `limits`: the hang limits of `Sync`.
    pub fn ios(bridge: Bridge, table: IosTable, compiler: Box<dyn VendorCompiler>, gpu: Box<dyn IosGpu>, limits: Limits) -> SmeltOffload {
        let mut ios = Ios { table, compiler, gpu, limits, last_refusal: None };
        let run: Runner = Box::new(move |list| match ios.run(list) {
            Ok(px) => Ok(Some(px)),
            Err(Step::Refuse(why)) => {
                ios.last_refusal = Some(why);
                Ok(None)
            }
            Err(Step::Fault(e)) => Err(e),
        });
        SmeltOffload { bridge, run }
    }

    /// One that declines every pass (no bridge yet).
    pub fn declining() -> SmeltOffload {
        SmeltOffload { bridge: Box::new(|_| None), run: Box::new(|_| Ok(None)) }
    }
}

impl OffloadExecutor for SmeltOffload {
    fn try_pass(&mut self, pass: &PassView) -> Result<Option<Pixels>, String> {
        match (self.bridge)(pass) {
            Some(list) => (self.run)(&list),
            None => Ok(None),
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

fn refuse(e: ExecError) -> Step {
    Step::Refuse(format!("{}: {e:?}", e.name()))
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
}

/// Step (a): the Vulkan side (hybrid) compiles the pipeline's metal2vulkan SPIR-V through the vendor Vulkan
/// driver (as pvr/captrim2v.c does; vcomp PASS 2026-12-18) and hands back the compiled program words.
/// `Err(Step::Refuse)` when it cannot (the pass stays on Vulkan).
pub trait VendorCompiler: Send {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step>;
}

/// Today's Vulkan side: it can compile, but taking the compiled words out of the vendor pipeline is not
/// measured (INTEGRATION-NOTES 2026-12-18 "hook wired"): which VA ranges of a captrim2v-style job hold the
/// vertex/fragment USC code and their PDS programs, and whether those words run unchanged at our addresses.
/// Until then every pass is refused here.
pub struct VulkanCompiler;

impl VendorCompiler for VulkanCompiler {
    fn programs(&mut self, key: &ProgKey) -> Result<VendorPrograms, Step> {
        Err(Step::Refuse(format!("{} + {}: extracting the vendor-compiled programs is not measured", key.vertex.function, key.fragment.function)))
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
}

/// The GPU side of the iOS path.
pub trait IosGpu: Send {
    /// The job's layout, or a refusal.
    fn layout(&mut self, job: &IosJob) -> Result<IosLayout, Step>;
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
    fn layout(&mut self, _job: &IosJob) -> Result<IosLayout, Step> {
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
    last_refusal: Option<String>,
}

/// The one resource a lone pass writes (c0); the hook offers committed passes in order, so it has no
/// Vulkan dependency of its own to wait for here.
const C0: ResourceId = ResourceId(0);

impl Ios {
    fn run(&mut self, list: &CommandList) -> Result<Pixels, Step> {
        let job = pvrexec::plan_ios(list, &self.table).map_err(refuse)?;
        pvrexec::ios_buildable(&job).map_err(refuse)?;
        // ios_pass takes the BGRA8 clear word; its byte order against `clear_abgr` is not pinned, so only the
        // order-free all-zero clear goes on.
        let clear = match job.clear_abgr {
            Some(0) => 0,
            c => return Err(Step::Refuse(format!("c0 clear word {c:?}: only 0 (transparent black) until the BGRA8 word order is pinned"))),
        };
        let mut colors = vec![(0, job.target.format)];
        colors.extend(job.more.iter().map(|a| (a.index, a.format)));
        let mut progs = Vec::new();
        for d in &job.draws {
            let key = ProgKey { vertex: d.vertex.clone(), fragment: d.fragment.clone(), colors: colors.clone() };
            progs.push(self.compiler.programs(&key)?);
        }
        let lay = self.gpu.layout(&job)?;
        if lay.ispa.len() != job.draws.len() {
            return Err(Step::Fault(format!("layout: {} ISPA words for {} draws", lay.ispa.len(), job.draws.len())));
        }
        let draws: Vec<IosDraw> = lay.ispa.iter().zip(&progs).map(|(&(ispa_va, ispa), p)| IosDraw {
            ispa_va,
            ispa,
            blend: true, // plan_ios accepts premultiplied over only
            programs: vec![(p.vertex.va, p.vertex.words.clone()), (p.fragment.va, p.fragment.words.clone())],
        }).collect();
        let (w, h) = (job.target.width as u32, job.target.height as u32);
        let blocks = passes::ios_pass(w, h, lay.linear, None, clear, &draws, &lay.places, &lay.inputs)
            .map_err(|e| Step::Refuse(format!("ios_pass: {e}")))?;
        let gpu = &mut self.gpu;
        let hung = std::cell::Cell::new(false);
        let k = {
            let mut sync = Sync::new(self.limits, Box::new(|_, _| false), Box::new(|| hung.set(true)));
            sync.before(&[], &[C0]).map_err(|e| Step::Fault(format!("sync: {e:?}")))?;
            let k = gpu.kick(&job, &blocks)?;
            let j = sync.submitted(k.fence, k.kick_start, k.kicked, &[], &[C0]);
            sync.finish(j)
        };
        if hung.get() {
            gpu.poison_keep();
        }
        k.map_err(|e| Step::Fault(format!("sync: {e:?}")))?;
        gpu.pixels(&job)
    }
}

/// Installs Smelt as the process's offload executor (off unless `SMELT_HYBRID` says on).
pub fn install() {
    offload::install(Box::new(SmeltOffload::declining()));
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
    fn off_never_calls_the_bridge() {
        let calls = Arc::new(Mutex::new(0));
        let c = Arc::clone(&calls);
        let exec = SmeltOffload { bridge: Box::new(move |_| { *c.lock().unwrap() += 1; None }), run: Box::new(|_| Ok(None)) };
        assert!(hook(Mode::Off, exec).is_none());
        assert_eq!(*calls.lock().unwrap(), 0);
    }

    fn ios(bridge: Bridge) -> SmeltOffload {
        SmeltOffload::ios(bridge, IosTable::default(), Box::new(VulkanCompiler), Box::new(NoGpu), Limits::default())
    }

    struct NoGpu;
    impl IosGpu for NoGpu {
        fn layout(&mut self, _: &IosJob) -> Result<IosLayout, Step> { Err(Step::Fault("unreachable".into())) }
        fn kick(&mut self, _: &IosJob, _: &[IosBlock]) -> Result<Kicked, Step> { Err(Step::Fault("unreachable".into())) }
        fn pixels(&mut self, _: &IosJob) -> Result<Pixels, Step> { Err(Step::Fault("unreachable".into())) }
        fn poison_keep(&self) {}
    }

    #[test]
    fn shadow_calls_the_bridge_and_a_plan_refusal_declines() {
        let calls = Arc::new(Mutex::new(0));
        let c = Arc::clone(&calls);
        let h = hook(Mode::Shadow, ios(Box::new(move |_| { *c.lock().unwrap() += 1; Some(list()) }))).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(h.is_on());
    }

    #[test]
    fn a_runner_fault_turns_it_off() {
        let exec = SmeltOffload { bridge: Box::new(|_| Some(list())), run: Box::new(|_| Err("hang".into())) };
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
}
