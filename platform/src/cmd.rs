//! Our own small command list, and the `Executor` a commit hands it to.

use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::ObjId;
use reims_vgpu_vulkan::core::platform::types::NsErrorText;

/// One recorded command. Objects are named by their `ObjId`; what they hold (buffer bytes,
/// texture descriptor, pipeline functions) is looked up by the executor from the objects it keeps.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    /// A render pass: colour attachment 0's target, load/store actions and clear colour.
    BeginRender { color0: Option<ObjId>, load: u64, store: u64, clear: [f64; 4] },
    SetRenderPipeline(ObjId),
    SetVertexBuffer { buffer: ObjId, offset: u64, index: u64 },
    SetFragmentBuffer { buffer: ObjId, offset: u64, index: u64 },
    Draw { primitive: u64, start: u64, count: u64 },
    BeginBlit,
    CopyTextureToBuffer {
        texture: ObjId,
        slice: u64,
        level: u64,
        origin: [u64; 3],
        size: [u64; 3],
        buffer: ObjId,
        offset: u64,
        bytes_per_row: u64,
        bytes_per_image: u64,
    },
    BeginCompute,
    SetComputePipeline(ObjId),
    SetComputeBuffer { buffer: ObjId, offset: u64, index: u64 },
    DispatchThreads { grid: [u64; 3], group: [u64; 3] },
    EndEncoding,
}

/// One committed command buffer's commands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandList {
    pub command_buffer: ObjId,
    pub cmds: Vec<Cmd>,
}

/// Runs a committed list. `Ok` only when the GPU really ran it to the end.
pub trait Executor: Send + Sync + 'static {
    fn submit(&self, list: CommandList) -> Result<(), NsErrorText>;
}

/// Records each list and runs nothing: its answer is an honest error, so the guest's
/// command buffer ends in `MTLCommandBufferStatusError`, never a fake completion.
#[derive(Default)]
pub struct RecordingExecutor {
    pub lists: Mutex<Vec<CommandList>>,
}

impl Executor for RecordingExecutor {
    fn submit(&self, list: CommandList) -> Result<(), NsErrorText> {
        self.lists.lock().push(list);
        Err(NsErrorText {
            domain: "SmeltPvrPlatform".into(),
            code: 2,
            description: "recorded only: no GPU executor yet (smelt-cmd)".into(),
        })
    }
}
