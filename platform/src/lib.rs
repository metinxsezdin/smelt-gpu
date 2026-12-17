//! PvrPlatform: reims-vgpu core's `Platform` for Smelt, the direct-Metal PowerVR driver (M4
//! skeleton). Plain CPU-side objects; command buffers record into our own [`CommandList`], and a
//! commit hands that list to an [`Executor`]. The only executor so far records; the real one
//! (smelt-cmd: USC/PDS programs and firmware kicks through smelt-kmd) comes later.
//!
//! Every trait method is present. Those M4 does not need answer core's honest "unsupported":
//! `Err(Raise)` / `Err(NsErrorText)` where the signature has an error, nil (`None`), zero or
//! `Encoded::REFUSED` where it does not. Nothing panics across the boundary.

pub mod caps;
pub mod cmd;
mod impls;
mod m4;
pub mod objects;
pub mod platform;

pub use cmd::{Cmd, CommandList, Executor, RecordingExecutor};
pub use platform::PvrPlatform;

/// What an unsupported method says.
pub const UNSUPPORTED: &str = "unsupported by Smelt's PvrPlatform (M4 skeleton)";

pub(crate) mod prelude {
    pub use crate::objects::*;
    pub use crate::{UNSUPPORTED, ns_unsupported, unsupported};
    pub use reims_vgpu_vulkan::core::host::HostPtr;
    pub use reims_vgpu_vulkan::core::platform::os::threads::*;
    pub use reims_vgpu_vulkan::core::platform::os::vm::*;
    pub use reims_vgpu_vulkan::core::platform::{
        blit::*, caps::*, command::*, compute::*, descriptor::*, device::*, event::*,
        function_table::*, icb::*, rate_map::*, render::*, resource::*, types::*,
        values::*, *,
    };
    pub use reims_vgpu_vulkan::core::raise::OnFault;
    pub use std::ops::Range;
    pub use std::sync::Arc;
    pub type P = crate::PvrPlatform;
}

use reims_vgpu_vulkan::core::platform::{Raise, types::NsErrorText};

/// The raise an unsupported method answers with: a platform raise naming its selector.
pub fn unsupported(sel: &'static str) -> Raise {
    Raise::platform(sel).with_detail(UNSUPPORTED)
}

/// The NSError an unsupported maker answers with.
pub fn ns_unsupported(sel: &'static str) -> NsErrorText {
    NsErrorText { domain: "SmeltPvrPlatform".into(), code: 1, description: format!("{sel}: {UNSUPPORTED}") }
}
