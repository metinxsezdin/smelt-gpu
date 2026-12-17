//! The CPU-side objects behind every associated type: one `Arc` node each, identity by `ObjId`.

use crate::cmd::{Cmd, Executor};
use parking_lot::Mutex;
use reims_vgpu_vulkan::core::platform::caps::DeviceCaps;
use reims_vgpu_vulkan::core::platform::command::{CompletedHandler, ScheduledHandler};
use reims_vgpu_vulkan::core::platform::types::CommandBufferStatus;
use reims_vgpu_vulkan::core::platform::values::TextureDesc;
use reims_vgpu_vulkan::core::platform::{Handle, ObjId};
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

pub struct BufferData { pub bytes: Box<[u8]>, pub options: u64 }
pub struct TextureData { pub desc: TextureDesc, pub bytes: Box<[u8]> }
#[derive(Default, Clone)]
pub struct ColorAtt { pub texture: Option<ObjId>, pub load: u64, pub store: u64, pub clear: [f64; 4] }
#[derive(Default)]
pub struct PassData { pub color0: ColorAtt }
pub struct CmdBufData {
    pub dev: Arc<DeviceState>,
    pub cmds: Vec<Cmd>,
    pub status: CommandBufferStatus,
    pub completed: Vec<CompletedHandler>,
    pub submitted: Vec<ScheduledHandler>,
    pub open_encoder: bool,
}
pub struct LibraryData { pub air: Vec<u8> }
pub struct FunctionData { pub name: String }
pub struct RenderPipelineData { pub vertex: String, pub fragment: Option<String>, pub colors: Vec<(u64, u64)> }
pub struct ComputePipelineData { pub function: String }

handle! {
    PvrDevice(Arc<DeviceState>);
    PvrQueue(Arc<DeviceState>);
    PvrCmdBuf(CmdBufData);
    PvrBlitEnc(PvrCmdBuf);
    PvrComputeEnc(PvrCmdBuf);
    PvrRenderEnc(PvrCmdBuf);
    PvrBuffer(BufferData);
    PvrTexture(TextureData);
    PvrTexDesc(TextureDesc);
    PvrPassDesc(PassData);
    PvrLibrary(LibraryData);
    PvrFunction(FunctionData);
    PvrRenderPipeline(RenderPipelineData);
    PvrComputePipeline(ComputePipelineData);
    // Never made by the M4 skeleton (their makers answer unsupported); present for the types.
    PvrHeap(());
    PvrSampler(());
    PvrDepthStencil(());
    PvrFence(());
    PvrEvent(());
    PvrSharedEvent(());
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

/// Lent ICB commands: never lent, as no ICB is ever made.
pub struct PvrIcbRender<'a>(pub PhantomData<&'a ()>);
pub struct PvrIcbCompute<'a>(pub PhantomData<&'a ()>);

impl PvrCmdBuf {
    pub fn push(&self, c: Cmd) { self.0.d.lock().cmds.push(c); }
}
