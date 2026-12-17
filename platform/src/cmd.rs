//! Our own small command list, and the `Executor` a commit hands it to.

use crate::objects::{PvrBuffer, PvrComputePipeline, PvrRenderPipeline, PvrTexture};
use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::Handle;
use std::collections::HashMap;
use reims_vgpu_vulkan::core::platform::ObjId;
use reims_vgpu_vulkan::core::platform::types::NsErrorText;

/// One recorded command. Objects are named by their `ObjId`; what they hold (buffer bytes,
/// texture descriptor, pipeline functions) is looked up by the executor from the objects it keeps.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    /// A render pass: colour attachment 0's target, load/store actions and clear colour.
    BeginRender { color0: Option<ObjId>, load: u64, store: u64, clear: [f64; 4] },
    /// Colour attachment `index` > 0 of the pass just begun (texture, load, store); they follow `BeginRender`.
    ColorAttachment { index: u64, texture: Option<ObjId>, load: u64, store: u64 },
    SetRenderPipeline(ObjId),
    SetFragmentTexture { texture: Option<ObjId>, index: u64 },
    /// A fragment sampler at `index`: its (min, mag, mip) filters.
    SetFragmentSampler { filters: Option<[u64; 3]>, index: u64 },
    /// `drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:` (index_type 0: u16, 1: u32).
    DrawIndexed { primitive: u64, count: u64, index_type: u64, buffer: ObjId, offset: u64 },
    SetVertexBuffer { buffer: ObjId, offset: u64, index: u64 },
    SetFragmentBuffer { buffer: ObjId, offset: u64, index: u64 },
    /// `setViewport:`: origin x, y, width, height, znear, zfar.
    SetViewport([f64; 6]),
    /// `setScissorRect:`: x, y, width, height.
    SetScissor([u64; 4]),
    /// `setCullMode:` (0 none, 1 front, 2 back).
    SetCullMode(u64),
    /// `setFrontFacingWinding:` (0 clockwise, 1 counter-clockwise).
    SetFrontFacing(u64),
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

/// One committed command buffer's commands, and the objects they name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandList {
    pub command_buffer: ObjId,
    pub cmds: Vec<Cmd>,
    pub refs: Refs,
}

/// The objects a command list names, by `ObjId`: the executor reads their state (buffer bytes,
/// texture descriptor, pipeline functions) from these handles at submit time.
#[derive(Default)]
pub struct Refs {
    pub buffers: HashMap<ObjId, PvrBuffer>,
    pub textures: HashMap<ObjId, PvrTexture>,
    pub render_pipelines: HashMap<ObjId, PvrRenderPipeline>,
    pub compute_pipelines: HashMap<ObjId, PvrComputePipeline>,
}

impl Refs {
    pub fn buffer(&mut self, b: &PvrBuffer) {
        self.buffers.entry(b.id()).or_insert_with(|| b.clone_ref());
    }
    pub fn texture(&mut self, t: &PvrTexture) {
        self.textures.entry(t.id()).or_insert_with(|| t.clone_ref());
    }
    pub fn render_pipeline(&mut self, p: &PvrRenderPipeline) {
        self.render_pipelines.entry(p.id()).or_insert_with(|| p.clone_ref());
    }
    pub fn compute_pipeline(&mut self, p: &PvrComputePipeline) {
        self.compute_pipelines.entry(p.id()).or_insert_with(|| p.clone_ref());
    }
    fn ids(&self) -> [Vec<ObjId>; 4] {
        fn sorted<T>(m: &HashMap<ObjId, T>) -> Vec<ObjId> {
            let mut v: Vec<ObjId> = m.keys().copied().collect();
            v.sort_by_key(|i| i.0);
            v
        }
        [sorted(&self.buffers), sorted(&self.textures), sorted(&self.render_pipelines), sorted(&self.compute_pipelines)]
    }
}

impl Clone for Refs {
    fn clone(&self) -> Self {
        fn c<T: Handle>(m: &HashMap<ObjId, T>) -> HashMap<ObjId, T> {
            m.iter().map(|(k, v)| (*k, v.clone_ref())).collect()
        }
        Refs {
            buffers: c(&self.buffers),
            textures: c(&self.textures),
            render_pipelines: c(&self.render_pipelines),
            compute_pipelines: c(&self.compute_pipelines),
        }
    }
}

/// Equal when they name the same objects.
impl PartialEq for Refs {
    fn eq(&self, other: &Self) -> bool {
        self.ids() == other.ids()
    }
}

impl std::fmt::Debug for Refs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [b, t, r, c] = self.ids();
        f.debug_struct("Refs").field("buffers", &b).field("textures", &t).field("render_pipelines", &r).field("compute_pipelines", &c).finish()
    }
}

/// What names a library: SHA-256 of its bytes (the metallib / AIR as the guest sent it).
pub fn library_hash(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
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
