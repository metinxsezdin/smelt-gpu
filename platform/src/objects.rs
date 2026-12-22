//! The CPU-side objects behind every associated type: one `Arc` node each, identity by `ObjId`.

use crate::cmd::{Cmd, Executor};
use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::caps::DeviceCaps;
use reims_vgpu_vulkan::core::platform::command::{CompletedHandler, ScheduledHandler};
use reims_vgpu_vulkan::core::platform::types::CommandBufferStatus;
use reims_vgpu_vulkan::core::platform::values::TextureDesc;
use reims_vgpu_vulkan::core::platform::{Handle, ObjId};
use reims_vgpu_vulkan::offload::Late;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub struct Node<D> {
    pub id: ObjId,
    pub d: Mutex<D>,
}

macro_rules! handle {
    ($($n:ident($d:ty);)*) => {$(
        pub struct $n(pub Arc<Node<$d>>);
        impl $n {
            pub fn make(d: $d) -> Self {
                $n(Arc::new(Node { id: ObjId(NEXT.fetch_add(1, Ordering::Relaxed)), d: Mutex::new(d) }))
            }
        }
        impl Handle for $n {
            fn clone_ref(&self) -> Self { $n(self.0.clone()) }
            fn id(&self) -> ObjId { self.0.id }
        }
    )*};
}

/// State shared by a device and everything made from it.
pub struct DeviceState {
    pub caps: Arc<DeviceCaps>,
    pub executor: Arc<dyn Executor>,
}

pub struct BufferData { pub bytes: Bytes, pub options: u64 }

/// A buffer's bytes: our own allocation, or (no-copy) host memory core lends, such as a block of
/// the guest's region for `BUFFER_OVER_HOST_MEMORY`. The lender's deallocator runs at the drop.
pub enum Bytes {
    Own(Box<[u8]>),
    Lent { ptr: *mut u8, len: usize, dealloc: Option<reims_vgpu_vulkan::core::platform::device::NoCopyDeallocator> },
}

// SAFETY: a lent span stays valid until its deallocator runs (core's contract for no-copy
// buffers); every access goes through the node's mutex.
unsafe impl Send for Bytes {}

impl Bytes {
    pub fn ptr(&self) -> *mut u8 {
        match self {
            Bytes::Own(b) => b.as_ptr() as *mut u8,
            Bytes::Lent { ptr, .. } => *ptr,
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Bytes::Own(b) => b.len(),
            Bytes::Lent { len, .. } => *len,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The bytes as they are now (the guest may write a lent span at any time).
    pub fn snapshot(&self) -> Vec<u8> {
        // SAFETY: as for `Send` above.
        unsafe { std::slice::from_raw_parts(self.ptr(), self.len()) }.to_vec()
    }
}

impl Drop for Bytes {
    fn drop(&mut self) {
        if let Bytes::Lent { dealloc, .. } = self
            && let Some(d) = dealloc.take()
        {
            d();
        }
    }
}
pub struct TextureData { pub desc: TextureDesc, pub bytes: Box<[u8]> }

/// How a texture's CPU copy is laid out: linear, rows top down, no padding. This is the layout of
/// our CPU memory only; the GPU's own (twiddled/compressed) layout is not decoded and is the
/// executor's business when it uploads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureLayout { pub bytes_per_pixel: u64, pub row_pitch: u64, pub len: u64 }

impl TextureData {
    pub fn layout(&self) -> TextureLayout {
        let bpp = crate::caps::bpp(self.desc.pixel_format).unwrap_or(0);
        TextureLayout { bytes_per_pixel: bpp, row_pitch: self.desc.width * bpp, len: self.bytes.len() as u64 }
    }
}
#[derive(Default, Clone)]
pub struct ColorAtt { pub texture: Option<ObjId>, pub load: u64, pub store: u64, pub clear: [f64; 4] }
#[derive(Default)]
pub struct PassData { pub color0: ColorAtt, pub color0_texture: Option<PvrTexture>, pub more: Vec<(u64, ColorAtt, Option<PvrTexture>)> }
pub struct CmdBufData {
    pub dev: Arc<DeviceState>,
    pub cmds: Vec<Cmd>,
    pub status: CommandBufferStatus,
    pub completed: Vec<CompletedHandler>,
    pub submitted: Vec<ScheduledHandler>,
    /// The encoder now open on this buffer (its `ObjId`), if any. Metal allows one at a time.
    pub open_encoder: Option<ObjId>,
    pub refs: crate::cmd::Refs,
    /// Every command or call this buffer refused (its selector and why). A buffer with any
    /// refusal is not handed to the executor: its commit ends in an error naming them.
    pub refused: Vec<String>,
    /// The error the commit ended with (the executor's, or the refusals').
    pub error: Option<reims_vgpu_vulkan::core::platform::types::NsErrorText>,
}
/// A shared event on the CPU: its value, and the notifications waiting for a value.
#[derive(Default)]
pub struct SharedEventData {
    pub value: u64,
    pub pending: Vec<(u64, reims_vgpu_vulkan::core::platform::event::Notification)>,
}
pub struct LibraryData { pub air: Arc<Vec<u8>> }
/// A shader function by what names it: the SHA-256 of its library's bytes, and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnRef { pub library_hash: [u8; 32], pub function: String, pub constants: Vec<FnConstant> }
/// A function constant as `newFunctionWithName:constantValues:` set it: index, `MTLDataType`, the value's bytes.
pub type FnConstant = (u32, u32, Vec<u8>);
/// `air`: the library's bytes, kept so that an executor can compile the function.
pub struct FunctionData { pub name: String, pub library_hash: [u8; 32], pub air: Arc<Vec<u8>>, pub constants: Vec<FnConstant> }
/// `fragment_air`: the fragment function's library bytes (for the executor's compiler).
pub struct RenderPipelineData { pub vertex: FnRef, pub fragment: Option<FnRef>, pub fragment_air: Option<Arc<Vec<u8>>>, pub colors: Vec<(u64, u64)>, pub blends: Vec<(u64, Blend)>, pub layout: Option<VertexLayout> }
/// A blending colour attachment: source/destination RGB factor, RGB op, source/destination alpha factor, alpha op, write mask.
pub type Blend = [u64; 7];
/// The pipeline's vertex descriptor: (buffer index, stride) per layout, (attribute, format, offset, buffer index) per attribute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VertexLayout { pub layouts: Vec<(u64, u64)>, pub attributes: Vec<(u64, u64, u64, u64)> }
/// A sampler as the executor needs it today: min, mag and mip filter.
pub struct SamplerData { pub filters: [u64; 3] }
pub struct ComputePipelineData { pub function: FnRef }

handle! {
    PvrDevice(Arc<DeviceState>);
    PvrQueue(Arc<DeviceState>);
    PvrCmdBuf(CmdBufData);
    PvrBlitEnc(PvrCmdBuf);
    PvrComputeEnc(PvrCmdBuf);
    PvrRenderEnc(PvrCmdBuf);
    PvrBuffer(BufferData);
    PvrTexDesc(TextureDesc);
    PvrPassDesc(PassData);
    PvrLibrary(LibraryData);
    PvrFunction(FunctionData);
    PvrRenderPipeline(RenderPipelineData);
    PvrComputePipeline(ComputePipelineData);
    // Never made by the M4 skeleton (their makers answer unsupported); present for the types.
    PvrHeap(());
    PvrSampler(SamplerData);
    PvrDepthStencil(());
    PvrFence(());
    PvrEvent(());
    PvrSharedEvent(SharedEventData);
    PvrListener(());
    PvrSharedTextureHandle(());
    PvrFunctionHandle(());
    PvrFnTable(());
    PvrDynamicLibrary(());
    PvrRateMap(());
    PvrIcb(());
    PvrRateMapDesc(());
    PvrRateLayerDesc(());
}

/// A texture's node, and its pixels to come where they are not in `bytes` yet: the screen's frame, which Vulkan's
/// command buffer copies out after the job is planned (`offload::Late`).
pub struct PvrTexture(pub Arc<Node<TextureData>>, pub Option<Late>);

impl PvrTexture {
    pub fn make(d: TextureData) -> Self {
        Self::make_late(d, None)
    }
    pub fn make_late(d: TextureData, late: Option<Late>) -> Self {
        PvrTexture(Arc::new(Node { id: ObjId(NEXT.fetch_add(1, Ordering::Relaxed)), d: Mutex::new(d) }), late)
    }
}

impl Handle for PvrTexture {
    fn clone_ref(&self) -> Self { PvrTexture(self.0.clone(), self.1.clone()) }
    fn id(&self) -> ObjId { self.0.id }
}

/// Lent ICB commands: never lent, as no ICB is ever made.
pub struct PvrIcbRender<'a>(pub PhantomData<&'a ()>);
pub struct PvrIcbCompute<'a>(pub PhantomData<&'a ()>);

impl PvrCmdBuf {
    pub fn push(&self, c: Cmd) { self.0.d.lock().cmds.push(c); }
    /// Notes a refusal; the commit will fail naming it.
    pub fn refuse(&self, what: impl Into<String>) { self.0.d.lock().refused.push(what.into()); }
    /// Keeps what a recorded command names, for the executor.
    pub fn refs(&self, f: impl FnOnce(&mut crate::cmd::Refs)) { f(&mut self.0.d.lock().refs) }
}
