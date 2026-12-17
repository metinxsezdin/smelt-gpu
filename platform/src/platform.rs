//! `PvrPlatform`: the class methods, services and associated types.

use crate::cmd::Executor;
use crate::prelude::*;
use reims_vgpu_vulkan::core::platform::values::RateMapDesc as RateMapDescValue;
use reims_vgpu_vulkan::os::{OsClock, OsThreads, OsVm};

/// Smelt's platform: one PowerVR device (Pixel 10 Pro's DXT), registry id [`PvrPlatform::REGISTRY_ID`].
pub struct PvrPlatform {
    dev: Arc<DeviceState>,
    vm: OsVm,
    clock: OsClock,
    threads: OsThreads,
}

impl PvrPlatform {
    /// The registry id our one device answers.
    pub const REGISTRY_ID: u64 = 0x5056_5200_0001; // "PVR" + 1

    pub fn new(executor: Arc<dyn Executor>) -> PvrPlatform {
        PvrPlatform {
            dev: Arc::new(DeviceState { caps: Arc::new(crate::caps::device_caps(Self::REGISTRY_ID)), executor }),
            vm: OsVm::new(),
            clock: OsClock::new(),
            threads: OsThreads::new(),
        }
    }
}

impl Platform for PvrPlatform {
    type Device = PvrDevice;
    type CommandQueue = PvrQueue;
    type CommandBuffer = PvrCmdBuf;
    type BlitEncoder = PvrBlitEnc;
    type ComputeEncoder = PvrComputeEnc;
    type RenderEncoder = PvrRenderEnc;
    type Buffer = PvrBuffer;
    type Texture = PvrTexture;
    type Heap = PvrHeap;
    type SamplerState = PvrSampler;
    type DepthStencilState = PvrDepthStencil;
    type Fence = PvrFence;
    type Event = PvrEvent;
    type SharedEvent = PvrSharedEvent;
    type SharedEventListener = PvrListener;
    type SharedTextureHandle = PvrSharedTextureHandle;
    type Library = PvrLibrary;
    type Function = PvrFunction;
    type ComputePipeline = PvrComputePipeline;
    type FunctionHandle = PvrFunctionHandle;
    type VisibleFunctionTable = PvrFnTable;
    type DynamicLibrary = PvrDynamicLibrary;
    type RenderPipeline = PvrRenderPipeline;
    type RateMap = PvrRateMap;
    type Icb = PvrIcb;
    type IndirectRenderCommand<'a> = PvrIcbRender<'a>;
    type IndirectComputeCommand<'a> = PvrIcbCompute<'a>;
    type TextureDescriptor = PvrTexDesc;
    type RenderPassDescriptor = PvrPassDesc;
    type RateMapDescriptor = PvrRateMapDesc;
    type RateMapLayerDescriptor = PvrRateLayerDesc;
    type Clock = OsClock;
    type DispatchVariant = u64;

    fn new_render_pass_descriptor(&self) -> PvrPassDesc {
        PvrPassDesc::make(PassData::default())
    }
    fn new_shared_event_listener(&self) -> PvrListener {
        // A listener is a plain object; no event is ever made to notify it (unsupported).
        PvrListener::make(())
    }
    fn render_pass_descriptor(&self) -> PvrPassDesc {
        PvrPassDesc::make(PassData::default())
    }
    fn texture_2d_descriptor(&self, _on: OnFault, pixel_format: u64, width: u64, height: u64, mipmapped: bool) -> RaiseResult<PvrTexDesc> {
        if mipmapped {
            return Err(unsupported("texture2DDescriptorWithPixelFormat:width:height:mipmapped:"));
        }
        Ok(PvrTexDesc::make(crate::caps::tex2d(pixel_format, width, height)))
    }
    fn new_rate_map_layer(&self, _on: OnFault, _sample_count: MtlSize) -> RaiseResult<Option<PvrRateLayerDesc>> {
        Ok(None) // Metal's nil: core reports "Failed to create layer descriptor"
    }
    fn texture_descriptor(&self, desc: &TextureDesc) -> PvrTexDesc {
        PvrTexDesc::make(*desc)
    }
    fn rate_map_descriptor(&self, _desc: &RateMapDescValue) -> PvrRateMapDesc {
        PvrRateMapDesc::make(()) // inert: new_rate_map answers unsupported
    }
    fn open_device(&self, registry_id: u64) -> Option<PvrDevice> {
        (registry_id == Self::REGISTRY_ID || registry_id == 0).then(|| PvrDevice(Arc::new(Node {
            id: ObjId(Self::REGISTRY_ID),
            d: parking_lot::Mutex::new(self.dev.clone()),
        })))
    }
    fn vm(&self) -> &dyn HostVm {
        &self.vm
    }
    fn clock(&self) -> &OsClock {
        &self.clock
    }
    fn threads(&self) -> &dyn Threads {
        &self.threads
    }
    fn quiesce(&self, _bound: std::time::Duration) -> bool {
        true // nothing runs on a GPU yet
    }
}
