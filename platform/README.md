# smelt-platform: `PvrPlatform` (M4 skeleton)

`PvrPlatform` implements reims-vgpu core's `Platform` trait
(`reims_vgpu_vulkan::core::platform::Platform`) for Smelt. It sits beside `RtPlatform`, which is the Vulkan
implementation. So far it is only CPU-side objects. Command buffers record into our own `CommandList`, and
`commit` hands that list, with the objects it names (`Refs`), to an `Executor`. Two executors exist, and
both fail every commit honestly (no GPU): `RecordingExecutor` only records; `TranslateExecutor`
(`src/translate.rs`) describes the list for smelt-cmd/smelt-compute and returns the precise list of what
today's builders lack. The real executor will come from smelt-cmd: USC/PDS programs, then TA/3D/CDM kicks
through smelt-kmd.

`PvrPlatform` also implements reims-vgpu's `ApiPlatform` (`src/api.rs`, cargo feature `api`, on by
default), so core's real decoder runs on it through `GraphicsDevice::with_platform`
(`tests/guest_rings.rs`).

Offline build. Keep the target directory out of the iDroid tree:

    export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
    CARGO_TARGET_DIR=<scratch> cargo --offline test

- `.cargo/config.toml` sets `RVG_COMMITTED_METALLIBS=1`. With it, reims-vgpu-vulkan's build script takes its
  committed metallibs, so the build needs no Xcode Metal toolchain.
- `Cargo.lock` is a copy of reims-vgpu's whole lock file, so the build resolves offline. Re-copy it from
  `work/src/reims-vgpu/Cargo.lock` if a new dependency fails offline: a pruned copy made cargo try to fetch
  metal2vulkan from git.
- Every path into iDroid is set in `Cargo.toml` and nowhere else: reims-vgpu-vulkan, reims-vgpu (with
  `default-features = false`, so no SDL) and reims-vgpu-graphics (tests: the wire structs), plus the same
  `[patch]` to `work/src/metal2vulkan` that reims-vgpu itself uses.
- Tests: 17 (4 in `tests/metaltri.rs`, 2 in `tests/guest_rings.rs`, 5 in `tests/lifecycle.rs`, 6 in `tests/pvrexec.rs`;
  the pvrexec runs need `SMELT_TRI_DATA` = a folder with rawtri's 32x32 tri.cmd and tri_va.bin, refusals do not). The first build of reims-vgpu takes
  about 90 s; the target directory is about 6 GB (set `CARGO_INCREMENTAL=0` to keep it there).

## PvrExecutor (src/pvrexec.rs, 2026-12-17)

The first executor that runs a list: one render pass with a clear, one draw of 3N non-indexed triangles, a
uniform colour and a linear RGBA8/BGRA8 target becomes a smelt-cmd `Desc` and runs through smelt-kmd exactly as
smelt-cmd's `draw` (its examples/draw.rs is included), with the colour target a 22.0 wrap of a host mapping
(`HostRegion`, a memfd on the phone) made through smelt-kmd's `import` layer (GPU address allocator, page
rounding, one wrap per region, 13.1 clean before / invalidate after). Fences signalled within 5 ms give
`Completed`; anything else is a named `ExecError` and `Error` status. A fence over 5 ms or none in 1 s is a hang:
nothing is freed and the executor refuses everything after.

Stand-ins: no shader is compiled. A run-time table (`KnownShaders`) maps a (vertex, fragment) pair to the vendor's
tri.vert/tri.frag, fed with corners read from the guest's vertex buffer (Metal NDC, y flipped) and the colour from
its fragment buffer; N triangles must be one shape in N horizontal bands (what tri.vert draws). Vendor bytes come
from tri.cmd/tri_va.bin at run time. Only measured targets run (`Desc::check`: linear 32x32 and 100x36).

Still blocking M4: our own USC/PDS for the guest's AIR (compiler), vertex fetch and fragment buffer reads by the GPU
at the guest's addresses, the guest's own texture memory as the target (core gives a Box today), optimal targets,
more than one draw/pass, blits/compute, and a phone run of examples/phone_tri.rs.

## Structure

| file | what |
|---|---|
| `src/platform.rs` | `PvrPlatform`: the associated types, the class methods (`open_device`, descriptors), and the services. Services reuse reims-vgpu-vulkan's public `OsVm`, `OsClock` and `OsThreads`, which `RtPlatform` also uses. |
| `src/objects.rs` | One `Arc` node per object (`PvrDevice`, `PvrBuffer`, `PvrTexture`, …), with identity by `ObjId`. |
| `src/impls.rs` | Every object trait and every method: 245 methods in total. Generated once from the trait files, then the M4 methods were filled by hand. |
| `src/m4.rs` | The bodies of the M4 methods: buffers, textures, `replaceRegion`, pipelines, the pass, encoding, commit. |
| `src/cmd.rs` | `Cmd`, `CommandList`, `Refs` (the objects a list names), `library_hash` (SHA-256 of a library's bytes), the `Executor` trait, and `RecordingExecutor`. |
| `src/api.rs` | `ApiPlatform`: `process` (one process-wide platform over a `RecordingExecutor`), `metal_device` (= `open_device`), `read_pixels` (the texture's CPU copy). Everything else keeps reims-vgpu's defaults. |
| `src/translate.rs` | `TranslateExecutor`, `FrameDesc` (passes: target, load/store, clear and its ABGR word, draws with their functions by library hash + name and the bytes of their bound buffers; readbacks; dispatches) and `Missing`, the gaps against today's builders. |
| `src/pvrexec.rs` | `PvrExecutor`, `KnownShaders`, `HostRegion`, `ExecError`; the render half of smelt-cmd's `draw` job with a wrapped target. |
| `tests/pvrexec.rs` | Recording transport: packets equal to `draw --linear --bgra8` up to the kick (only the wrap and the 13.1 clean differ), command bytes equal; clean-up order; unsignalled and slow fences are hangs; every refusal named, no packet sent. |
| `examples/phone_tri.rs` | Phone run (not run yet): platform API draws into a wrapped memfd, every pixel checked. |
| `src/caps.rs` | What the device says about itself. |
| `tests/metaltri.rs` | metaltri's host call sequence, run on `PvrPlatform` through the trait; the test checks the recorded list. Also the CPU shared events. |
| `tests/lifecycle.rs` | metaltri's whole call order (device to `waitUntilCompleted`) replayed end to end against `RecordingExecutor` and then `TranslateExecutor`; encoder lifecycle (one open encoder, use after `endEncoding`, commit with an encoder open, second commit, wait before commit); refusals that name the selector; render state the translator reports; buffer/texture CPU memory. |
| `tests/guest_rings.rs` | metaltri's first pass as wire messages, through core's real decoder (`GraphicsDevice::with_platform`) on `PvrPlatform`, with a minimal stand-in for the guest's control ring and one queue ring. Checks the committed list, then runs the same frame into `TranslateExecutor`. |

### What "unsupported" means

A method M4 does not need answers the way the trait allows for refusals:

- `Err(Raise::platform(sel).with_detail(UNSUPPORTED))` where the signature returns a `RaiseResult`.
- `Err(NsErrorText)` for makers that report an NSError.
- nil, zero or `false` where there is no error channel. Metal's own refusal is nil.
- `Encoded::REFUSED` for an encoder command that is not in M4.

No method fakes a success, and nothing panics.

The commit is honest too. `RecordingExecutor` returns an error, so the command buffer ends in
`MTLCommandBufferStatusError` with an NSError, not `Completed`.

## Trace: what metaltri causes on the platform, in call order

Read from `tests/guest/metaltri.m` and from reims-vgpu's `graphics.rs` and `graphics/decode/*`. Encoder calls
travel in one wire message, `RGFX_CMD_COMMAND_BUFFER`, and are replayed at commit.

| metaltri | Platform method (args) | M4 |
|---|---|---|
| device open (`GraphicsDevice::with_platform`) | `open_device`, `GpuDevice::reserve_resource_indices`, `Platform::texture_descriptor`, `identity_caps`, `memory_heaps_total`, `caps`; also `clock`/`threads`/`vm`, `copies_guest_ram`, `takes_private_render_state`, `own_memory_budget`, `new_shared_event_listener` | yes |
| `newLibraryWithData` | `GpuDevice::new_library(bytes)` | yes. Kept as bytes; AIR -> USC comes later. |
| `newCommandQueue` | `new_command_queue_with_max_command_buffer_count(n)` (or `_unshared_`) | yes |
| `newFunctionWithName` x9 | nothing on its own. At pipeline create: `Library::new_function_with_constants(name, [])` / `new_function` | yes |
| `newRenderPipelineState` x4 | `new_render_pipeline_state_full({vertex, fragment, colors[0]=BGRA8(80)})` | yes |
| `newComputePipelineState` | `new_compute_pipeline_state_full({function: triple_plus_one})` | yes |
| `newTextureWithDescriptor` x5 | `Platform::texture_descriptor(TextureDesc{BGRA8, 64x64 or 16x16, usage 5 or 1, Private or Shared})` -> `GpuDevice::new_texture` (via the default `new_texture_or_cause`) | yes |
| `newBufferWith{Bytes,Length}` (Shared) | The guest bundle places Shared buffers in a region block granted to its context and sends `BUFFER_OVER_HOST_MEMORY`. Core (`managed.rs` `buffer_over_block`) calls `GpuDevice::new_buffer(BufferDesc{no_copy: true, contents: the region span, deallocator})`, then `gpu_address`. | yes: a no-copy buffer over the lent span (`Bytes::Lent`); the deallocator runs at the drop. `new_buffer_over_host_memory` too. A pinned GPU address: unsupported (no GPU VA allocator yet). |
| `[queue commandBuffer]` | at commit: `CommandQueue::command_buffer` | yes |
| render pass | `new_render_pass_descriptor`, `set_pass`, `set_color_attachment(0, {tex, load 2 Clear, store 1 Store, clear (0,0,1,1)})` | yes |
| render encoder | `CommandBuffer::render_encoder(pass)`, then `RenderEncoder::encode`: `SetRenderPipelineState`, `SetVertexBuffer{0,0}`, `SetFragmentBuffer{0,0}`, `DrawPrimitives{3,0,3}`, `EndEncoding` | yes |
| blit | `blit_encoder`, then `BlitEncoder::encode(CopyTextureToBuffer{slice 0, level 0, origin 0, size side x side x 1, bpr side*4})`, `EndEncoding` | yes |
| compute | `compute_encoder_for_pass({dispatch_type None})`, then `ComputeEncoder::encode`: `SetComputePipelineState`, `SetBuffers` or `SetBufferOffset`, `DispatchThreads{(4096,1,1),(64,1,1)}`, `EndEncoding` | yes (`SetBuffers`; `SetBufferOffset`: later) |
| `commit` | `add_submission_handler`, `add_completion_seen_handler`, `CommandBuffer::commit`. `part`/`commit_part` are used only when core splits a buffer. | yes (`part`: later) |
| `waitUntilCompleted`, `status`, `contents` | no platform call. The status reaches the guest through the completion handler's `CompletedInfo`. | yes |
| `replaceRegion` (16x16, bpr 64) | `Texture::replace_region` | yes |
| shared events | `new_shared_event` (twice at device start), `new_event` (once) | yes, on the CPU: value, `setSignaledValue`, `waitUntilSignaledValue` (polled), `notifyListener` (run on a thread of its own once the value is reached). `CommandBuffer::encode_signal`/`encode_wait`: not called by this frame; still unsupported. |

### What core really calls (measured, `tests/guest_rings.rs`)

`seen_calls()` counts every call that got a plain default answer (nil, false, 0, refused) or an
"unsupported" raise. For device start plus metaltri's first pass through the real decoder:

| method | count | answer now |
|---|---|---|
| `new_shared_event`, `new_event` | 2, 1 | implemented (CPU), see above |
| `gpu_resource_id` | 17 | 0: no GPU resource ids yet |
| `gpu_address` (buffers) | 3 | 0: no GPU VA for guest buffers yet |
| `heapBufferSizeAndAlignWithLength:options:` | 1 | unsupported (no heaps) |
| `memory_heaps_total`, `own_memory_budget` | 1, 1 | 0: not measured |
| `resource_index`, `unique_identifier` | 1, 1 | 0 |
| `takes_private_render_state`, `makes_opencl_mode_pipelines`, `support_indirect_command_buffers`, `threadgroup_size_matches_tile_size` | 1 each | false |
| `imageblock_sample_length`, `max_total_threads_per_threadgroup` | 1, 1 | 0 |

No over-pages buffer (`BUFFER_OVER_PAGES`) is needed: that path needs a guest memory map, which a test
device without one does not take. `part`/`commit_part` were not called.

### M4 method count (2026-12-17)

58 of the 245 methods are on M4's path (the trace above plus what core calls around it):

| state | n | methods |
|---|---|---|
| implemented and tested | 41 | `open_device`, `reserve_resource_indices`, `texture_descriptor`, `identity_caps`, `caps`, `pixel_format_info`, `new_shared_event_listener`, `new_library`, `new_command_queue_with_max_command_buffer_count`, `new_function`, `new_function_with_constants`, `new_render_pipeline_state_full`, `new_compute_pipeline_state_full`, `new_texture`, `new_buffer`, `Buffer::length`, `did_modify_range`, `replace_region`, `command_buffer`, `new_render_pass_descriptor`, `set_color_attachment`, `render_encoder`, `blit_encoder`, `compute_encoder`, `compute_encoder_for_pass`, `RenderEncoder::encode`, `BlitEncoder::encode`, `ComputeEncoder::encode`, `add_submission_handler`, `add_completion_seen_handler`, `commit`, `status`, `error`, `wait_until_completed`, `wait_until_scheduled`, `CommandBuffer::device`, `new_shared_event`, `set_signaled_value`, `signaled_value`, `wait_until_signaled_value`, `notify_listener` |
| implemented, untested (only exercised, nothing asserted) | 8 | `new_buffer_over_host_memory`, `new_event`, `Buffer::contents`, `copies_guest_ram`, `takes_private_render_state`, `clock`, `vm`, `threads` |
| missing (answer 0 or an explicit unsupported error) | 9 | `Buffer::gpu_address`, `gpu_resource_id`, `memory_heaps_total`, `own_memory_budget`, `heapBufferSizeAndAlignWithLength:options:`, `part`, `commit_part`, `encode_signal`, `encode_wait` |

All 9 missing ones need GPU knowledge or kmd plumbing we do not have yet: a GPU VA allocator
(addresses, resource ids, heaps), measured memory, or GPU-side events. Inside `encode`, `SetBufferOffset`
(compute) is still refused.

What this round added (all CPU bookkeeping, no GPU knowledge):

- Encoder lifecycle: one open encoder per command buffer. Opening a second one, or any encoder after commit,
  is an error naming why; a command on an encoder after its `endEncoding` is refused.
- Refusals are never silent: every refused command (by its Metal selector) and every lifecycle fault is
  noted on the command buffer. Such a buffer is not handed to the executor; its commit ends in
  `Error` with an NSError listing each one. A commit with an encoder still open does the same.
- A second `commit` is refused. `error` returns the executor's real error. `waitUntilCompleted` and
  `waitUntilScheduled` return at once after commit (the executor is synchronous) and are an error before it.
- Render state recorded: `setViewport:`, `setScissorRect:`, `setCullMode:`, `setFrontFacingWinding:`
  (`Cmd::SetViewport`, `SetScissor`, `SetCullMode`, `SetFrontFacing`). `TranslateExecutor` accepts the
  defaults (whole-target viewport/scissor, no culling) and reports anything else as
  `Missing::RenderState`, since the ISP/PPP words that carry them are not decoded.
- `computeCommandEncoderWithDescriptor:` with concurrent dispatch is now an error, not nil.
- `did_modify_range` checks bounds on our CPU copy. `TextureData::layout()` states the CPU copy's
  layout (linear, rows top down, no padding); the GPU's own layout stays the executor's job.

Presentation: `Platform` has no present or drawable method; presentation is core's, so there is no
platform bookkeeping to add for it.

Everything else is unsupported, as described above.

## Capabilities (`src/caps.rs`): what we claim

Core reads `DeviceCaps` (name, registry id, limits, flags, sample counts, primitive types, families, heap
sizes) and `IdentityCaps` (families, feature sets, formats, sizes). It builds the guest's capability blob
from these in `graphics/device_info.rs`. Today we claim only what M4 handles:

| claim | value |
|---|---|
| Apple families, feature sets, optional feature flags | none, all false (identity: unknown) |
| primitive types | triangle only |
| sample counts | 1 only |
| formats | BGRA8Unorm, RGBA8Unorm; other formats give a nil texture |
| buffers per stage | 8 |
| textures, samplers, threadgroup memory, tiles | 0 |
| 2D texture size | 4096 |
| threads per threadgroup | 64 |
| `gpu_core_count` | `None` (not measured) |
| heap sizes | unsupported |

Each claim grows only once a test on the phone shows it.

## Blockers and the smallest upstream changes

- **Implementing the trait from outside the workspace: no blocker.** Every trait, value and associated type
  is `pub`. Nothing is sealed.
- **Running core's real decoder on `PvrPlatform`: done, no upstream patch.** `ApiPlatform` is public, and
  `GraphicsDevice::with_platform`, `region_base` and `mmio_write` are enough for a test guest. core's own test
  guest (`graphics/tests.rs`: `Guest`, `QueueRing`, the message builders) is `#[cfg(test)]` inside the private
  `graphics` module and written against `super::*`, so it cannot be used by path; `tests/guest_rings.rs`
  restates the smallest part of it over the public wire structs. A `testkit`-gated public test guest in
  reims-vgpu would remove that copy; it is not needed now, so `platform/upstream/` has no patch.
- **What metaltri's first frame still lacks, in order** (`TranslateExecutor`'s list for it, `Missing`):
  1. USC code for `tri_vertex_buffer` and `tri_fragment_buffer` from their AIR (compiler).
  2. Our own render PDS programs (vertex, shared, fragment, per-render, background); smelt-cmd takes the
     vendor's from tri.cmd.
  3. Vertex fetch from a bound buffer (`setVertexBuffer` index 0): outside smelt-cmd's model (r09).
  4. A fragment uniform read from a bound buffer (`setFragmentBuffer` index 0): smelt-cmd only DMAs its own
     colour word.
  5. Guest memory import: the three Shared buffers are the guest's region pages; smelt-kmd only allocates its
     own PMRs.
  6. The readback into the guest's buffer: smelt-cmd's 137.4 copy writes its own linear buffer at the vendor
     layout's address.
  7. Submission: this crate does not link smelt-kmd yet (kicks, fence -> command buffer status).

  Already covered for this frame: 64x64, BGRA8 (`Format::Bgra8`), Clear load action, the clear colour as an
  ABGR word, one draw of 3 vertices.
- **Not on this frame's path yet:** metaltri's compute pass (2 buffers; smelt-compute measures one),
  `replaceRegion` upload, the other three pipelines.

## How gpu-host would select it at run time, with Vulkan as the fallback

Today the platform is chosen at compile time: `reims-vgpu-c` has `type Plat = reims_vgpu::DefaultPlatform`.
The plan, smallest step first:

1. Build `reims-vgpu-c` once for each platform (`Plat = RtPlatform` or `Plat = PvrPlatform`) under a cargo
   feature `pvr`. gpu-host `dlopen`s the pvr library when the environment asks for it
   (`IDROID_GPU=pvr`) and smelt-kmd's device opens: `Ioctl::open()` opens the DRM render node
   `/dev/dri/renderD128` (plus `/dev/pvr_sync` for timelines), then checks the DRM version, the BVNC and the
   DDK version (`smelt-kmd/src/transport.rs`, `src/lib.rs`). smelt-kmd does not open `/dev/pvrsrvkm`.
   If the pvr device does not open, or the library is
   missing, it loads the Vulkan library. Nothing generic changes.
2. Later, one library holding both platforms: `GraphicsDevice::<RtPlatform>` or
   `GraphicsDevice::<PvrPlatform>`, chosen at the device's start. The device is already generic, so
   that is a choice made at the device's construction, not a new trait.

Either way the fallback is per process and happens at start. A device never switches platform while it is
live.

## Licence

reims-vgpu and metal2vulkan are `GPL-2.0-or-later OR LGPL-3.0-or-later`. This crate implements their traits
and links reims-vgpu-vulkan, so a binary that contains it must meet one of those two licences. Under
LGPL-3.0, our own code can keep its own licence as long as the LGPL parts stay replaceable. Smelt's own
licence is **still open**, so this crate states none yet (`Cargo.toml` has no `license` field). Decide
before anything is published.
