# smelt-platform: `PvrPlatform` (M4 skeleton)

`PvrPlatform` implements reims-vgpu core's `Platform` trait
(`reims_vgpu_vulkan::core::platform::Platform`) for Smelt. It sits beside `RtPlatform`, which is the Vulkan
implementation. So far it is only CPU-side objects. Command buffers record into our own `CommandList`, and
`commit` hands that list to an `Executor`. The one executor today, `RecordingExecutor`, only records. The
real executor will come from smelt-cmd: USC/PDS programs, then TA/3D/CDM kicks through smelt-kmd.

Offline build. Keep the target directory out of the iDroid tree:

    export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
    CARGO_TARGET_DIR=<scratch> cargo --offline test

- `.cargo/config.toml` sets `RVG_COMMITTED_METALLIBS=1`. With it, reims-vgpu-vulkan's build script takes its
  committed metallibs, so the build needs no Xcode Metal toolchain.
- `Cargo.lock` is a copy of reims-vgpu's, so the build resolves offline.
- Every path into iDroid is set in `Cargo.toml` and nowhere else: the reims-vgpu-vulkan dependency, plus the
  same `[patch]` to `work/src/metal2vulkan` that reims-vgpu itself uses.

## Structure

| file | what |
|---|---|
| `src/platform.rs` | `PvrPlatform`: the associated types, the class methods (`open_device`, descriptors), and the services. Services reuse reims-vgpu-vulkan's public `OsVm`, `OsClock` and `OsThreads`, which `RtPlatform` also uses. |
| `src/objects.rs` | One `Arc` node per object (`PvrDevice`, `PvrBuffer`, `PvrTexture`, …), with identity by `ObjId`. |
| `src/impls.rs` | Every object trait and every method: 245 methods in total. Generated once from the trait files, then the M4 methods were filled by hand. |
| `src/m4.rs` | The bodies of the M4 methods: buffers, textures, `replaceRegion`, pipelines, the pass, encoding, commit. |
| `src/cmd.rs` | `Cmd`, `CommandList`, the `Executor` trait, and `RecordingExecutor`. |
| `src/caps.rs` | What the device says about itself. |
| `tests/metaltri.rs` | metaltri's host call sequence, run on `PvrPlatform`; the test checks the recorded list. |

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
| `newBufferWith{Bytes,Length}` (Shared) | `GpuDevice::new_buffer(BufferDesc{length, [ResourceOptions], contents})` (via `new_buffer_or_cause`). The guest may send shared buffers as over-pages / host-memory buffers instead; that is unconfirmed. | yes (`new_buffer_over_host_memory`: later) |
| `[queue commandBuffer]` | at commit: `CommandQueue::command_buffer` | yes |
| render pass | `new_render_pass_descriptor`, `set_pass`, `set_color_attachment(0, {tex, load 2 Clear, store 1 Store, clear (0,0,1,1)})` | yes |
| render encoder | `CommandBuffer::render_encoder(pass)`, then `RenderEncoder::encode`: `SetRenderPipelineState`, `SetVertexBuffer{0,0}`, `SetFragmentBuffer{0,0}`, `DrawPrimitives{3,0,3}`, `EndEncoding` | yes |
| blit | `blit_encoder`, then `BlitEncoder::encode(CopyTextureToBuffer{slice 0, level 0, origin 0, size side x side x 1, bpr side*4})`, `EndEncoding` | yes |
| compute | `compute_encoder_for_pass({dispatch_type None})`, then `ComputeEncoder::encode`: `SetComputePipelineState`, `SetBuffers` or `SetBufferOffset`, `DispatchThreads{(4096,1,1),(64,1,1)}`, `EndEncoding` | yes (`SetBuffers`; `SetBufferOffset`: later) |
| `commit` | `add_submission_handler`, `add_completion_seen_handler`, `CommandBuffer::commit`. `part`/`commit_part` are used only when core splits a buffer. | yes (`part`: later) |
| `waitUntilCompleted`, `status`, `contents` | no platform call. The status reaches the guest through the completion handler's `CompletedInfo`. | yes |
| `replaceRegion` (16x16, bpr 64) | `Texture::replace_region` | yes |
| shared events (core's lane and signals) | `new_shared_event`, `CommandBuffer::encode_signal` | **later.** These answer nil or an error. They are the first thing to check once the decoder runs on us. |

Count: about 40 of the 245 methods are on M4's path. All of them are implemented. A few cheap neighbours are
also implemented, such as the texture-descriptor setters and the texture getters. Everything else is
unsupported, as described above.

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
- **Running core's real decoder on `PvrPlatform`: blocked.** `GraphicsDecoder` sits in a private module
  (`reims-vgpu` `mod graphics` -> `mod decode`). The only public entry point is
  `GraphicsDevice::with_platform`, which needs `P: ApiPlatform` and guest-ring emulation. Because of that,
  `tests/metaltri.rs` drives the trait directly, in the traced order. The smallest upstream change is a
  `pub use graphics::decode::GraphicsDecoder;` behind reims-vgpu's `testkit` feature. A test could then feed
  recorded `RGFX_*` messages from a real metaltri run.
- **gpu-host also needs `ApiPlatform` (reims-vgpu).** It is public. Its required methods are `process`,
  `metal_device` and `read_pixels`; the rest have defaults. That is the next step after this skeleton.

## How gpu-host would select it at run time, with Vulkan as the fallback

Today the platform is chosen at compile time: `reims-vgpu-c` has `type Plat = reims_vgpu::DefaultPlatform`.
The plan, smallest step first:

1. Build `reims-vgpu-c` once for each platform (`Plat = RtPlatform` or `Plat = PvrPlatform`) under a cargo
   feature `pvr`. gpu-host `dlopen`s the pvr library when the environment asks for it
   (`IDROID_GPU=pvr`) and `/dev/pvrsrvkm` opens. If the pvr device does not open, or the library is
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
