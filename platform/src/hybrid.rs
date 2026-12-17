//! Smelt as iDroid's offload executor (feature `hybrid`; INTEGRATION-NOTES.md §4, METAL-DESIGN.md
//! §4 option 1): reims-vgpu-vulkan's `offload` hook offers each render pass the Vulkan platform
//! commits; [`SmeltOffload`] answers it through [`PvrExecutor::plan`], a refusal of which is "not
//! ours". The hook is off unless gpu-host starts with `SMELT_HYBRID=shadow|replace`.
//!
//! **Not wired yet: the pass's commands.** The hook's `PassView` holds the target alone; a
//! `CommandList` of the pass (what `plan` reads) needs a bridge from rt's recorded pass, which
//! [`SmeltOffload::bridge`] stands for. Without one every pass is declined, so the hook is
//! harmless on: Vulkan runs and presents as always. A plan accepted from the hook is answered as a
//! fault (the run on the GPU from here is the next step), which turns the hook off.

use reims_vgpu_vulkan::offload::{self, OffloadExecutor, PassView, Pixels};

use crate::cmd::CommandList;
use crate::pvrexec::ExecError;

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
    /// Over a plan (`PvrExecutor::plan`): a refusal declines, an accepted plan is a fault for now.
    pub fn over_plan<P>(mut plan: P, bridge: Bridge) -> SmeltOffload
    where
        P: FnMut(&CommandList) -> Result<(), ExecError> + Send + 'static,
    {
        let run: Runner = Box::new(move |list| match plan(list) {
            Err(_) => Ok(None),
            Ok(()) => Err("plan accepted; running from the hook is not built yet".into()),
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

    #[test]
    fn shadow_calls_and_a_plan_refusal_declines() {
        let calls = Arc::new(Mutex::new(0));
        let c = Arc::clone(&calls);
        let plan = move |_: &CommandList| -> Result<(), ExecError> { *c.lock().unwrap() += 1; Err(ExecError::DrawCount(0)) };
        let h = hook(Mode::Shadow, SmeltOffload::over_plan(plan, Box::new(|_| Some(list())))).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(h.is_on());
    }

    #[test]
    fn an_accepted_plan_turns_it_off_for_now() {
        let h = hook(Mode::Shadow, SmeltOffload::over_plan(|_| Ok(()), Box::new(|_| Some(list())))).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Disabled);
        assert!(h.offer(1, 1, 80, 4).is_none());
    }

    #[test]
    fn the_default_declines() {
        let h = hook(Mode::Shadow, SmeltOffload::declining()).unwrap();
        let t = h.offer(1, 1, 80, 4).unwrap();
        assert_eq!(h.finish(t, &mut Vk), Outcome::Declined);
    }
}
