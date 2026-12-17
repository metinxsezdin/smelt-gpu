// Generated from the trait files (scratchpad gen/emit.py), then the M4 methods filled by hand.
// Every method not filled answers the honest "unsupported" (Err / nil / zero), never a panic.
#![allow(unused_variables, clippy::all)]
use crate::prelude::*;
use crate::m4::*;
use crate::cmd::Cmd;

impl GpuDevice<P> for PvrDevice {
    fn allow_foreign_libraries(&self) {}
    fn argument_layout(&self, arguments: &[ArgumentDesc]) -> RaiseResult<Option<ArgumentLayout>> { Err(unsupported("argument_layout")) }
    fn function_argument_layout( &self, function: &<P as Platform>::Function, buffer_index: u64, ) -> RaiseResult<Option<ArgumentLayout>> { Err(unsupported("function_argument_layout")) }
    fn heap_texture_size_and_align(&self, desc: &<P as Platform>::TextureDescriptor) -> RaiseResult<SizeAndAlign> { Err(unsupported("heap_texture_size_and_align")) }
    fn new_buffer_over_host_memory( &self, on: OnFault, bytes: HostRange<'_>, options: u64, deallocator: Option<NoCopyDeallocator>, ) -> RaiseResult<Option<<P as Platform>::Buffer>> { Err(unsupported("new_buffer_over_host_memory")) }
    fn new_buffer_of_length( &self, on: OnFault, length: u64, options: u64, ) -> RaiseResult<Option<<P as Platform>::Buffer>> { Ok(make_buffer(length, options, None)) }
    fn new_command_queue(&self) -> Option<<P as Platform>::CommandQueue> { Some(PvrQueue::make(self.dev())) }
    fn new_command_queue_unshared(&self) -> Option<<P as Platform>::CommandQueue> { Some(PvrQueue::make(self.dev())) }
    fn new_command_queue_with_max_command_buffer_count( &self, max_command_buffer_count: u32, ) -> Option<<P as Platform>::CommandQueue> { Some(PvrQueue::make(self.dev())) }
    fn new_command_queue_unshared_with_max_command_buffer_count( &self, max_command_buffer_count: u32, ) -> Option<<P as Platform>::CommandQueue> { Some(PvrQueue::make(self.dev())) }
    fn settle( &self, bounds: SettleBounds, waiting: &mut dyn FnMut(usize), ) -> Result<Settled, String> { Err(UNSUPPORTED.into()) }
    fn copies_guest_ram(&self) -> bool { false }
    fn new_compute_pipeline_state_for_function( &self, compute_function: Option<&<P as Platform>::Function>, ) -> Result<Option<<P as Platform>::ComputePipeline>, NsErrorText> { Err(ns_unsupported("new_compute_pipeline_state_for_function")) }
    fn new_shader_library(&self) -> Result<Option<<P as Platform>::Library>, NsErrorText> { Err(ns_unsupported("new_shader_library")) }
    fn new_event(&self, on: OnFault) -> RaiseResult<Option<<P as Platform>::Event>> { Err(unsupported("new_event")) }
    fn new_fence(&self) -> RaiseResult<Option<<P as Platform>::Fence>> { Err(unsupported("new_fence")) }
    fn new_library(&self, data: &[u8]) -> RaiseResult<Result<Option<<P as Platform>::Library>, NsErrorText>> { Ok(Ok(Some(PvrLibrary::make(LibraryData { air: data.to_vec() })))) }
    fn new_dynamic_library( &self, library: &<P as Platform>::Library, ) -> RaiseResult<Result<Option<<P as Platform>::DynamicLibrary>, NsErrorText>> { Err(unsupported("new_dynamic_library")) }
    fn new_rate_map(&self, descriptor: &<P as Platform>::RateMapDescriptor) -> RaiseResult<Option<<P as Platform>::RateMap>> { Err(unsupported("new_rate_map")) }
    fn new_shared_event(&self) -> Option<<P as Platform>::SharedEvent> { None }
    fn new_shared_texture( &self, descriptor: &<P as Platform>::TextureDescriptor, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_shared_texture")) }
    fn open_shared_texture( &self, handle: Option<&<P as Platform>::SharedTextureHandle>, resource_index: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("open_shared_texture")) }
    fn new_texture( &self, on: OnFault, descriptor: &<P as Platform>::TextureDescriptor, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Ok(make_texture(&descriptor.0.d.lock())) }
    fn reserve_resource_indices(&self, resource_type: u64, indices: &[u64]) -> RaiseResult<()> { Ok(()) } // no resource table yet: nothing to reserve, nothing claimed
    fn pixel_format_info(&self, format: u64) -> PixelFormatInfo { crate::caps::pixel_format_info(format) }
    fn texture_level_info(&self, q: &TextureLevelQuery) -> TextureLevelInfo { Default::default() }
    fn caps(&self) -> Arc<DeviceCaps> { self.dev().caps.clone() }
    fn identity_caps(&self) -> IdentityCaps { crate::caps::identity_caps() }
    fn takes_private_render_state(&self) -> bool { false }
    fn own_memory_budget(&self) -> u64 { 0 }
    fn memory_heaps_total(&self) -> u64 { 0 }
    fn makes_opencl_mode_pipelines(&self) -> bool { false }
    fn new_buffer(&self, desc: BufferDesc<'_>) -> RaiseResult<Option<<P as Platform>::Buffer>> { buffer_from_desc(&desc) }
    fn new_heap(&self, desc: &HeapDesc) -> RaiseResult<HeapMade<P>> { Err(unsupported("new_heap")) }
    fn new_heap_over_host_memory( &self, bytes: HostRange<'_>, desc: &HeapDesc, deallocator: Option<NoCopyDeallocator>, ) -> RaiseResult<HeapMade<P>> { Err(unsupported("new_heap_over_host_memory")) }
    fn new_sampler_state(&self, desc: &SamplerDesc) -> RaiseResult<Option<<P as Platform>::SamplerState>> { Err(unsupported("new_sampler_state")) }
    fn new_depth_stencil_state( &self, desc: &DepthStencilDesc, ) -> RaiseResult<Option<<P as Platform>::DepthStencilState>> { Err(unsupported("new_depth_stencil_state")) }
    fn new_indirect_command_buffer( &self, desc: &IcbDesc, max_count: u64, options: u64, ) -> RaiseResult<Option<<P as Platform>::Icb>> { Err(unsupported("new_indirect_command_buffer")) }
    fn new_render_pipeline_state( &self, desc: &RenderPipelineDesc<'_, P>, ) -> Result<Option<<P as Platform>::RenderPipeline>, NsErrorText> { Err(ns_unsupported("new_render_pipeline_state")) }
    fn new_render_pipeline_state_full( &self, desc: &FullRenderPipelineDesc<'_, P>, ) -> Result<Option<<P as Platform>::RenderPipeline>, NsErrorText> { render_pipeline(desc) }
    fn new_mesh_render_pipeline_state_full( &self, desc: &FullMeshRenderPipelineDesc<'_, P>, ) -> Result<Option<<P as Platform>::RenderPipeline>, NsErrorText> { Err(ns_unsupported("new_mesh_render_pipeline_state_full")) }
    fn new_compute_pipeline_state_full( &self, desc: &FullComputePipelineDesc<'_, P>, ) -> Result<Option<<P as Platform>::ComputePipeline>, NsErrorText> { compute_pipeline(desc) }
}

impl CommandQueue<P> for PvrQueue {
    fn command_buffer(&self, on: OnFault) -> RaiseResult<Option<<P as Platform>::CommandBuffer>> { Ok(Some(PvrCmdBuf::make(CmdBufData { dev: self.0.d.lock().clone(), cmds: Vec::new(), status: CommandBufferStatus::NOT_ENQUEUED, completed: Vec::new(), submitted: Vec::new(), open_encoder: false }))) }
    fn set_label(&self, label: &str) {}
}

impl CommandBuffer<P> for PvrCmdBuf {
    fn add_completed_handler(&self, on: OnFault, block: CompletedHandler) -> RaiseResult<()> { self.0.d.lock().completed.push(block); Ok(()) }
    fn add_scheduled_handler(&self, on: OnFault, block: ScheduledHandler) -> RaiseResult<()> { self.0.d.lock().submitted.push(block); Ok(()) }
    fn add_submission_handler(&self, on: OnFault, block: ScheduledHandler) -> RaiseResult<()> { self.0.d.lock().submitted.push(block); Ok(()) }
    fn add_completion_seen_handler(&self, on: OnFault, block: CompletedHandler) -> RaiseResult<()> { self.0.d.lock().completed.push(block); Ok(()) }
    fn blit_encoder(&self, on: OnFault) -> RaiseResult<Option<<P as Platform>::BlitEncoder>> { self.push(Cmd::BeginBlit); Ok(Some(PvrBlitEnc::make(self.clone_ref()))) }
    fn commit(&self, on: OnFault) -> RaiseResult<()> { commit(self); Ok(()) }
    fn compute_encoder(&self, on: OnFault) -> RaiseResult<Option<<P as Platform>::ComputeEncoder>> { self.push(Cmd::BeginCompute); Ok(Some(PvrComputeEnc::make(self.clone_ref()))) }
    fn device(&self) -> Option<<P as Platform>::Device> { None }
    fn encode_signal(&self, event: Option<EventRef<'_, P>>, value: u64) -> RaiseResult<()> { Err(unsupported("encode_signal")) }
    fn encode_signal_when_scheduled( &self, signal_event_scheduled: Option<&<P as Platform>::SharedEvent>, value: u64, ) -> RaiseResult<()> { Err(unsupported("encode_signal_when_scheduled")) }
    fn encode_wait(&self, event: Option<EventRef<'_, P>>, value: u64) -> RaiseResult<()> { Err(unsupported("encode_wait")) }
    fn error(&self) -> Option<NsErrorText> { (self.0.d.lock().status == CommandBufferStatus::ERROR).then(|| ns_unsupported("commit")) }
    fn render_encoder( &self, on: OnFault, render_pass_descriptor: &<P as Platform>::RenderPassDescriptor, ) -> RaiseResult<Option<<P as Platform>::RenderEncoder>> {
        let c = render_pass_descriptor.0.d.lock().color0.clone();
        self.push(Cmd::BeginRender { color0: c.texture, load: c.load, store: c.store, clear: c.clear });
        Ok(Some(PvrRenderEnc::make(self.clone_ref())))
    }
    fn set_protection_options(&self, on: OnFault, options: u64) -> RaiseResult<()> { Err(unsupported("set_protection_options")) }
    fn status(&self) -> CommandBufferStatus { self.0.d.lock().status }
    fn wait_until_completed(&self, on: OnFault) -> RaiseResult<()> { Err(unsupported("wait_until_completed")) }
    fn wait_until_scheduled(&self) -> RaiseResult<()> { Err(unsupported("wait_until_scheduled")) }
    fn compute_encoder_for_pass( &self, desc: &ComputePassDesc, ) -> RaiseResult<Option<<P as Platform>::ComputeEncoder>> {
        if desc.dispatch_type.is_some_and(|t| t != 0) { return Ok(None); } // concurrent: nil, unsupported
        self.push(Cmd::BeginCompute); Ok(Some(PvrComputeEnc::make(self.clone_ref())))
    }
    fn part(&self, on: OnFault) -> RaiseResult<Option<<P as Platform>::CommandBuffer>> { Err(unsupported("part")) }
    fn commit_part(&self, on: OnFault) -> RaiseResult<PartCut> { Err(unsupported("commit_part")) }
    fn fold(&self, later: <P as Platform>::CommandBuffer) {}
}

impl BlitEncoder<P> for PvrBlitEnc {
    fn encode(&self, on: OnFault, cmd: BlitCmd<'_, P>) -> RaiseResult<Encoded> { Ok(blit(&self.0.d.lock(), cmd)) }
    fn copy_from_guest_ram( &self, on: OnFault, runs: &[Range<u64>], destination: &<P as Platform>::Buffer, destination_offset: u64, ) -> RaiseResult<bool> { Err(unsupported("copy_from_guest_ram")) }
    fn copy_from_guest_ram_at( &self, on: OnFault, runs: &[(u64, Range<u64>)], destination: &<P as Platform>::Buffer, ) -> RaiseResult<bool> { Err(unsupported("copy_from_guest_ram_at")) }
    fn copy_to_guest_ram( &self, on: OnFault, source: &<P as Platform>::Buffer, runs: &[(u64, Range<u64>)], ) -> RaiseResult<bool> { Err(unsupported("copy_to_guest_ram")) }
}

impl ComputeEncoder<P> for PvrComputeEnc {
    fn encode(&self, on: OnFault, cmd: ComputeCmd<'_, P>) -> RaiseResult<Encoded> { Ok(compute(&self.0.d.lock(), cmd)) }
    fn update_fence(&self, on: OnFault, fence: &<P as Platform>::Fence) -> RaiseResult<Encoded> { Err(unsupported("update_fence")) }
    fn encode_end_do_while( &self, buffer: Option<&<P as Platform>::Buffer>, offset: u64, comparison: u64, reference_value: u32, ) -> RaiseResult<bool> { Err(unsupported("encode_end_do_while")) }
    fn encode_end_if(&self) -> RaiseResult<bool> { Err(unsupported("encode_end_if")) }
    fn encode_end_while(&self) -> RaiseResult<bool> { Err(unsupported("encode_end_while")) }
}

impl RenderEncoder<P> for PvrRenderEnc {
    fn encode(&self, on: OnFault, cmd: RenderCmd<'_, P>) -> RaiseResult<Encoded> { Ok(render(&self.0.d.lock(), cmd)) }
    fn tile_height(&self) -> u64 { 0 }
    fn tile_width(&self) -> u64 { 0 }
}

impl GpuResource<P> for PvrBuffer {
    fn device(&self) -> Option<<P as Platform>::Device> { None }
    fn resource_options(&self) -> u64 { self.0.d.lock().options }
    fn set_label(&self, label: &str) -> RaiseResult<()> { Err(unsupported("set_label")) }
    fn set_purgeable_state(&self, state: u64) -> RaiseResult<u64> { Err(unsupported("set_purgeable_state")) }
    fn storage_mode(&self) -> u64 { (self.0.d.lock().options >> 4) & 0xf }
}

impl Buffer<P> for PvrBuffer {
    fn contents(&self) -> HostPtr { HostPtr::from_ptr(self.0.d.lock().bytes.as_ptr() as *mut u8) }
    fn did_modify_range(&self, on: OnFault, range: NsRange) -> RaiseResult<()> { Err(unsupported("did_modify_range")) }
    fn gpu_address(&self) -> u64 { 0 }
    fn length(&self) -> u64 { self.0.d.lock().bytes.len() as u64 }
    fn new_linear_texture( &self, descriptor: &<P as Platform>::TextureDescriptor, offset: u64, bytes_per_row: u64, bytes_per_image: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_linear_texture")) }
    fn new_texture( &self, on: OnFault, descriptor: &<P as Platform>::TextureDescriptor, offset: u64, bytes_per_row: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture")) }
    fn new_tiled_texture( &self, descriptor: &<P as Platform>::TextureDescriptor, offset: u64, bytes_per_row: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_tiled_texture")) }
    fn new_texture_over_surface_plane( &self, on: OnFault, descriptor: &<P as Platform>::TextureDescriptor, plane: SurfacePlane, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture_over_surface_plane")) }
}

impl GpuResource<P> for PvrTexture {
    fn device(&self) -> Option<<P as Platform>::Device> { None }
    fn resource_options(&self) -> u64 { self.0.d.lock().desc.resource_options.unwrap_or(0) }
    fn set_label(&self, label: &str) -> RaiseResult<()> { Err(unsupported("set_label")) }
    fn set_purgeable_state(&self, state: u64) -> RaiseResult<u64> { Err(unsupported("set_purgeable_state")) }
    fn storage_mode(&self) -> u64 { (self.0.d.lock().desc.resource_options.unwrap_or(0) >> 4) & 0xf }
}

impl Texture<P> for PvrTexture {
    fn array_length(&self) -> u64 { self.0.d.lock().desc.array_length }
    fn depth(&self) -> u64 { self.0.d.lock().desc.depth }
    fn did_modify_data(&self) {}
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn height(&self) -> u64 { self.0.d.lock().desc.height }
    fn is_shareable(&self) -> bool { false }
    fn mipmap_level_count(&self) -> u64 { self.0.d.lock().desc.mipmap_level_count }
    fn new_shared_texture_handle(&self) -> RaiseResult<Option<<P as Platform>::SharedTextureHandle>> { Err(unsupported("new_shared_texture_handle")) }
    fn new_texture_view(&self, pixel_format: u64) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture_view")) }
    fn new_texture_view_at_index( &self, pixel_format: u64, resource_index: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture_view_at_index")) }
    fn new_texture_subview( &self, pixel_format: u64, texture_type: u64, level_range: NsRange, slice_range: NsRange, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture_subview")) }
    fn new_swizzled_texture_subview( &self, pixel_format: u64, texture_type: u64, level_range: NsRange, slice_range: NsRange, swizzle: Swizzle, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_swizzled_texture_subview")) }
    fn new_swizzled_texture_subview_at_index( &self, pixel_format: u64, texture_type: u64, levels: NsRange, slices: NsRange, swizzle: Swizzle, resource_index: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_swizzled_texture_subview_at_index")) }
    fn new_texture_subview_at_index( &self, pixel_format: u64, texture_type: u64, levels: NsRange, slices: NsRange, resource_index: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture_subview_at_index")) }
    fn pixel_format(&self) -> u64 { self.0.d.lock().desc.pixel_format }
    fn protection_options(&self) -> u64 { 0 }
    fn replace_region( &self, region: MtlRegion, level: u64, slice: u64, pixel_bytes: HostRange<'_>, bytes_per_row: u64, bytes_per_image: u64, ) -> RaiseResult<()> { replace_region(self, region, level, slice, pixel_bytes, bytes_per_row) }
    fn resource_index(&self) -> u64 { 0 }
    fn sample_count(&self) -> u64 { self.0.d.lock().desc.sample_count }
    fn texture_type(&self) -> u64 { self.0.d.lock().desc.texture_type }
    fn unique_identifier(&self) -> u64 { 0 }
    fn usage(&self) -> u64 { self.0.d.lock().desc.usage }
    fn width(&self) -> u64 { self.0.d.lock().desc.width }
}

impl Heap<P> for PvrHeap {
    fn gpu_address(&self) -> u64 { 0 }
    fn new_buffer_of_length( &self, length: u64, options: u64, offset: u64, ) -> RaiseResult<Option<<P as Platform>::Buffer>> { Err(unsupported("new_buffer_of_length")) }
    fn new_texture( &self, descriptor: &<P as Platform>::TextureDescriptor, offset: u64, ) -> RaiseResult<Option<<P as Platform>::Texture>> { Err(unsupported("new_texture")) }
    fn resource_options(&self) -> u64 { 0 }
    fn set_purgeable_state(&self, state: u64) -> RaiseResult<u64> { Err(unsupported("set_purgeable_state")) }
    fn storage_mode(&self) -> u64 { 0 }
}

impl SamplerState for PvrSampler {
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn resource_index(&self) -> u64 { 0 }
}

impl DepthStencilState for PvrDepthStencil {
    fn gpu_resource_id(&self) -> RaiseResult<u64> { Err(unsupported("gpu_resource_id")) }
    fn resource_index(&self) -> RaiseResult<u64> { Err(unsupported("resource_index")) }
}

impl SharedEvent<P> for PvrSharedEvent {
    fn set_signaled_value(&self, signaled_value: u64) -> RaiseResult<()> { Err(unsupported("set_signaled_value")) }
    fn signaled_value(&self) -> u64 { 0 }
    fn wait_until_signaled_value(&self, value: u64, milliseconds: u64) -> bool { false }
    fn notify_listener( &self, listener: &<P as Platform>::SharedEventListener, value: u64, block: Notification, ) -> RaiseResult<()> { Err(unsupported("notify_listener")) }
}

impl Library<P> for PvrLibrary {
    fn function_names(&self) -> Vec<String> { Default::default() }
    fn new_function(&self, on: OnFault, function_name: &str) -> RaiseResult<Option<<P as Platform>::Function>> { Ok(Some(PvrFunction::make(FunctionData { name: function_name.into() }))) }
    fn new_function_with_constants( &self, on: OnFault, function_name: &str, constants: &[FunctionConstant], ) -> RaiseResult<Option<<P as Platform>::Function>> { if constants.is_empty() { self.new_function(on, function_name) } else { Err(unsupported("newFunctionWithName:constantValues:error:")) } }
    fn new_function_with_options( &self, on: OnFault, function_name: &str, constants: &[FunctionConstant], options: u64, specialized_name: Option<&str>, ) -> RaiseResult<Option<<P as Platform>::Function>> { Err(unsupported("new_function_with_options")) }
}

impl ComputePipeline<P> for PvrComputePipeline {
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn function_handle(&self, function: &<P as Platform>::Function) -> RaiseResult<Option<<P as Platform>::FunctionHandle>> { Err(unsupported("function_handle")) }
    fn new_visible_function_table( &self, function_count: u64, ) -> RaiseResult<Option<<P as Platform>::VisibleFunctionTable>> { Err(unsupported("new_visible_function_table")) }
    fn imageblock_memory_length(&self, imageblock_dimensions: MtlSize) -> RaiseResult<u64> { Err(unsupported("imageblock_memory_length")) }
    fn max_total_threads_per_threadgroup(&self) -> u64 { 64 }
    fn resource_index(&self) -> u64 { 0 }
    fn static_threadgroup_memory_length(&self) -> u64 { 0 }
    fn support_indirect_command_buffers(&self) -> bool { false }
    fn thread_execution_width(&self) -> u64 { 32 } // USC: 32 instances per task (ISA-NOTES)
    fn unique_identifier(&self) -> u64 { 0 }
    fn finish(&self) -> Result<(), String> { Ok(()) }
}

impl RenderPipeline for PvrRenderPipeline {
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn imageblock_memory_length(&self, imageblock_dimensions: MtlSize) -> RaiseResult<u64> { Err(unsupported("imageblock_memory_length")) }
    fn imageblock_sample_length(&self) -> u64 { 0 }
    fn max_total_threads_per_threadgroup(&self) -> u64 { 0 }
    fn max_total_threads_per_object_threadgroup(&self) -> u64 { 0 }
    fn max_total_threads_per_mesh_threadgroup(&self) -> u64 { 0 }
    fn object_thread_execution_width(&self) -> u64 { 0 }
    fn mesh_thread_execution_width(&self) -> u64 { 0 }
    fn max_total_threadgroups_per_mesh_grid(&self) -> u64 { 0 }
    fn resource_index(&self) -> u64 { 0 }
    fn support_indirect_command_buffers(&self) -> bool { false }
    fn threadgroup_size_matches_tile_size(&self) -> bool { false }
    fn unique_identifier(&self) -> u64 { 0 }
    fn finish(&self) -> Result<(), String> { Ok(()) }
}

impl VisibleFunctionTable<P> for PvrFnTable {
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn allocated_size(&self) -> u64 { 0 }
    fn resource_options(&self) -> u64 { 0 }
    fn set_functions( &self, functions: &[Option<&<P as Platform>::FunctionHandle>], range: NsRange, ) -> RaiseResult<()> { Err(unsupported("set_functions")) }
}

impl RateMap<P> for PvrRateMap {
    fn copy_parameter_data(&self, buffer: &<P as Platform>::Buffer, offset: u64) -> RaiseResult<()> { Err(unsupported("copy_parameter_data")) }
    fn layer_count(&self) -> u64 { 0 }
    fn physical_to_screen( &self, physical_coordinates: MtlCoordinate2D, layer_index: u64, ) -> RaiseResult<MtlCoordinate2D> { Err(unsupported("physical_to_screen")) }
    fn screen_to_physical( &self, screen_coordinates: MtlCoordinate2D, layer_index: u64, ) -> RaiseResult<MtlCoordinate2D> { Err(unsupported("screen_to_physical")) }
    fn mutability(&self) -> u64 { 0 }
    fn parameter_buffer_size_and_align(&self) -> SizeAndAlign { Default::default() }
    fn physical_granularity(&self) -> MtlSize { Default::default() }
    fn physical_size(&self, layer_index: u64) -> RaiseResult<MtlSize> { Err(unsupported("physical_size")) }
    fn screen_size(&self) -> MtlSize { Default::default() }
    fn reset(&self, descriptor: &<P as Platform>::RateMapDescriptor) {}
}

impl IndirectCommandBuffer<P> for PvrIcb {
    fn gpu_resource_id(&self) -> u64 { 0 }
    fn compute_command( &self, command_index: u64, ) -> RaiseResult<Option<<P as Platform>::IndirectComputeCommand<'_>>> { Err(unsupported("compute_command")) }
    fn render_command( &self, command_index: u64, ) -> RaiseResult<Option<<P as Platform>::IndirectRenderCommand<'_>>> { Err(unsupported("render_command")) }
    fn reset_with_range(&self, location: u64, length: u64) -> RaiseResult<()> { Err(unsupported("reset_with_range")) }
    fn resource_index(&self) -> u64 { 0 }
    fn size(&self) -> u64 { 0 }
    fn unique_identifier(&self) -> u64 { 0 }
}

impl IndirectRenderCommand<P> for PvrIcbRender<'_> {
    fn encode(&self, cmd: IcbRenderCmd<'_, P>) -> RaiseResult<()> { Err(unsupported("encode")) }
    fn command_type(&self) -> u64 { 0 }
    fn fragment_buffer_address(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("fragment_buffer_address")) }
    fn pipeline_state_unique_identifier(&self) -> u64 { 0 }
    fn vertex_attribute_stride(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("vertex_attribute_stride")) }
    fn vertex_buffer_address(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("vertex_buffer_address")) }
    fn has_barrier(&self) -> bool { false }
    fn draw_args(&self) -> Option<DrawArgs> { None }
    fn draw_indexed_args(&self) -> Option<DrawIndexedArgs> { None }
    fn draw_patches_args(&self) -> Option<DrawPatchesArgs> { None }
    fn draw_indexed_patches_args(&self) -> Option<DrawIndexedPatchesArgs> { None }
    fn tessellation_factor_args(&self) -> Option<TessellationFactorArgs> { None }
}

impl IndirectComputeCommand<P> for PvrIcbCompute<'_> {
    fn encode(&self, cmd: IcbComputeCmd<'_, P>) -> RaiseResult<()> { Err(unsupported("encode")) }
    fn command_type(&self) -> u64 { 0 }
    fn kernel_attribute_stride(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("kernel_attribute_stride")) }
    fn kernel_buffer_address(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("kernel_buffer_address")) }
    fn pipeline_state_unique_identifier(&self) -> u64 { 0 }
    fn stage_in_region(&self) -> MtlRegion { Default::default() }
    fn threadgroup_memory_length(&self, index: u64) -> RaiseResult<u64> { Err(unsupported("threadgroup_memory_length")) }
    fn has_barrier(&self) -> bool { false }
    fn dispatch_threadgroups_args(&self) -> Option<DispatchThreadgroupsArgs> { None }
    fn dispatch_threads_args(&self) -> Option<DispatchThreadsArgs> { None }
    fn image_block_args(&self) -> Option<ImageBlockArgs> { None }
}

impl TextureDescriptor<P> for PvrTexDesc {
    fn set_resource_options(&self, resource_options: u64) { self.0.d.lock().resource_options = Some(resource_options); }
    fn set_rotation(&self, rotation: u64) { self.0.d.lock().rotation = Some(rotation); }
    fn set_usage(&self, usage: u64) { self.0.d.lock().usage = usage; }
    fn set_width(&self, width: u64) { self.0.d.lock().width = width; }
    fn set_height(&self, height: u64) { self.0.d.lock().height = height; }
    fn set_depth(&self, depth: u64) { self.0.d.lock().depth = depth; }
    fn set_texture_type(&self, texture_type: u64) { self.0.d.lock().texture_type = texture_type; }
    fn set_pixel_format(&self, pixel_format: u64) { self.0.d.lock().pixel_format = pixel_format; }
    fn rotation(&self) -> u64 { self.0.d.lock().rotation.unwrap_or(0) }
    fn storage_mode(&self) -> u64 { (self.0.d.lock().resource_options.unwrap_or(0) >> 4) & 0xf }
    fn pixel_format(&self) -> u64 { self.0.d.lock().pixel_format }
    fn texture_type(&self) -> u64 { self.0.d.lock().texture_type }
}

impl RenderPassDescriptor<P> for PvrPassDesc {
    fn set_sample_positions(&self, positions: &[MtlSamplePosition]) -> RaiseResult<()> { Err(unsupported("set_sample_positions")) }
    fn set_pass(&self, set: &PassSet<'_, P>) {} // M4 sets nothing on the pass itself; its fields are defaults
    fn set_color_attachment( &self, on: OnFault, index: u64, set: &ColorAttachmentSet<'_, P>, ) -> RaiseResult<()> { set_color(self, index, set) }
    fn set_depth_attachment(&self, set: &DepthAttachmentSet<'_, P>) {}
    fn set_stencil_attachment(&self, set: &StencilAttachmentSet<'_, P>) {}
    fn color_attachment_state(&self, index: u64) -> RaiseResult<AttachmentState> { Ok(color_state(self, index)) }
    fn depth_attachment_state(&self) -> AttachmentState { Default::default() }
    fn stencil_attachment_state(&self) -> AttachmentState { Default::default() }
}

impl RateMapDescriptor<P> for PvrRateMapDesc {
    fn set_layer( &self, on: OnFault, layer: &<P as Platform>::RateMapLayerDescriptor, layer_index: u64, ) -> RaiseResult<()> { Err(unsupported("set_layer")) }
    fn layer_count(&self) -> u64 { 0 }
    fn layer( &self, on: OnFault, layer_index: u64, ) -> RaiseResult<Option<<P as Platform>::RateMapLayerDescriptor>> { Err(unsupported("layer")) }
}

impl RateMapLayerDescriptor for PvrRateLayerDesc {
    fn horizontal_sample_storage(&self) -> HostPtr { Default::default() }
    fn sample_count(&self) -> MtlSize { Default::default() }
    fn vertical_sample_storage(&self) -> HostPtr { Default::default() }
}

