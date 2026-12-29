//! PvrPlatform: reims-vgpu core's `Platform` for Smelt, the direct-Metal PowerVR driver (M4
//! skeleton). Plain CPU-side objects; command buffers record into our own [`CommandList`], and a
//! commit hands that list to an [`Executor`]. `RecordingExecutor` records; `TranslateExecutor`
//! describes the list for smelt-cmd/smelt-compute and lists what they lack. Both fail every commit
//! (no GPU). The real one (smelt-cmd programs, kicks through smelt-kmd) comes later. With feature
//! `api`, `PvrPlatform` is also reims-vgpu's `ApiPlatform` (core's `GraphicsDevice::with_platform`).
//!
//! Every trait method is present. Those M4 does not need answer core's honest "unsupported":
//! `Err(Raise)` / `Err(NsErrorText)` where the signature has an error, nil (`None`), zero or
//! `Encoded::REFUSED` where it does not. Nothing panics across the boundary.

#[cfg(feature = "api")]
mod api;
pub mod caps;
#[cfg(feature = "hybrid")]
pub mod hybrid;
pub mod bridge;
pub mod cmd;
mod impls;
mod m4;
pub mod objects;
pub mod platform;
pub mod progcache;
pub mod kickopts;
pub mod pvrexec;
pub mod pvrtex;
pub mod pvrpresent;
pub mod guestmem;
pub mod guest_tex;
pub mod pushbind;
#[cfg(feature = "hybrid")]
pub mod uimips;
#[cfg(feature = "hybrid")]
pub mod uilevels;
#[cfg(feature = "hybrid")]
pub mod uipass;
pub mod uisession;
pub mod uipool;
pub mod ways;
#[cfg(feature = "hybrid")]
pub mod uikeep;
#[cfg(feature = "hybrid")]
pub mod uirings;
#[cfg(feature = "hybrid")]
pub mod uiown;
#[cfg(feature = "hybrid")]
pub mod uivert;
#[cfg(feature = "ui")]
pub mod uicache;
#[cfg(feature = "ui")]
pub mod uilive;
#[cfg(feature = "ui")]
pub mod uiqueue;
#[cfg(feature = "ui")]
pub mod uichain;
#[cfg(feature = "ui")]
pub mod uirow;
#[cfg(feature = "ui")]
pub mod uiclock;
#[cfg(feature = "ui")]
pub mod uilike;
#[cfg(feature = "ui")]
pub mod uireplay;
#[cfg(feature = "ui")]
pub mod uifence;
#[cfg(feature = "ui")]
pub mod uitwo;
#[cfg(feature = "ui")]
pub mod uishared;
#[cfg(feature = "ui")]
pub mod turn;
pub mod iosgpu;
pub mod manydraws;
pub mod vcown;
#[cfg(feature = "hybrid")]
pub mod vendorgrab;
#[cfg(feature = "hybrid")]
pub mod vgrab_phone;
pub mod present_host;
#[cfg(feature = "hybrid")]
pub mod present_route;
#[cfg(feature = "hybrid")]
pub mod surface_log;
#[cfg(feature = "hybrid")]
pub mod shared_log;
#[cfg(feature = "hybrid")]
pub mod chain_log;
#[cfg(feature = "hybrid")]
pub mod cpu;
#[cfg(feature = "hybrid")]
pub mod screen;
#[cfg(feature = "hybrid")]
pub mod ring;
pub mod sync;
pub mod target_owner;
#[cfg(test)]
#[cfg_attr(not(feature = "hybrid"), allow(dead_code))]
pub(crate) mod testdumps;
pub mod translate;

pub use cmd::{Cmd, CommandList, Executor, RecordingExecutor, Refs};
pub use translate::TranslateExecutor;
pub use pvrexec::{ExecError, Fragment, HostRegion, KnownShaders, KnownVertex, PvrExecutor, Replay};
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
    seen(sel);
    Raise::platform(sel).with_detail(UNSUPPORTED)
}

/// The NSError an unsupported maker answers with.
pub fn ns_unsupported(sel: &'static str) -> NsErrorText {
    seen(sel);
    NsErrorText { domain: "SmeltPvrPlatform".into(), code: 1, description: format!("{sel}: {UNSUPPORTED}") }
}

static SEEN: parking_lot::Mutex<std::collections::BTreeMap<&'static str, u64>> =
    parking_lot::Mutex::new(std::collections::BTreeMap::new());

/// Notes a call that got an "unsupported" raise or NSError, or a method that answers a plain
/// default (nil, false, zero, refused). Process-wide; for finding what core really calls.
pub fn seen(name: &'static str) {
    *SEEN.lock().entry(name).or_insert(0) += 1;
}

/// Every name [`seen`] so far, with its count.
pub fn seen_calls() -> Vec<(&'static str, u64)> {
    SEEN.lock().iter().map(|(k, v)| (*k, *v)).collect()
}
