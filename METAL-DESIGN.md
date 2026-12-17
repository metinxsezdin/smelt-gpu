# Direct Metal driver for iDroid on the Pixel 10 Pro: design

Status: design only, written offline on 2026-12-17 from the sources on the Mac. Nothing was run, built or downloaded.
Markers: **[read]** = seen in the code or docs at the reference given; **[inf]** = inferred, not checked.
Paths: `iD/` = `/Users/ecemnurerdem/idroid-build/iDroid`, `RV/` = `iD/work/src/reims-vgpu`, `M2V/` = `iD/work/src/metal2vulkan`,
`DRV/` = this folder.

Decision taken by the user: Metal goes to our own PowerVR commands directly, with no Vulkan and no metal2vulkan
translation in the path. This document does not reopen that. Its costs are stated in "Risks".

## 1. How Metal reaches the GPU today

```
iOS process (SpringBoard, backboardd, apps)       ikernel (iOS side)             gpu-host (Android process of the app)
  Metal.framework (Apple's, unchanged)              IOKit user clients            libreims_vgpu.so
  reims-graphics.bundle  (the MTLDevice driver) --> kernel/gpu.cpp      --socket--> reims-vgpu-graphics: wire, rings
     records Metal calls into rings of the wire       maps host memory             reims-vgpu: GraphicsDevice<P: ApiPlatform>
                                                                                   reims-vgpu-vulkan: Platform = RtPlatform
                                                                                   metal2vulkan-runtime + metal2vulkan  --> Vulkan --> vendor driver --> pvrsrvkm
                                                                                   window: frame -> AHardwareBuffer --> display link --> Android app layer
```

- **What is replaced on iOS:** not Metal.framework and not AGX. iOS's own Metal loads a driver bundle,
  `reims-graphics.bundle` (reims-vgpu's guest Metal driver, built for iOS), placed in `/System/Library/Extensions`,
  for the accelerator `RgfxAccelerator` that ikernel's registry shows **[read]** `iD/gpu/README.md:7-25`.
  It links a stub of the private IOGPU framework **[read]** `iD/gpu/README.md:52,129-130`.
- **The kernel side:** ikernel answers two user clients: Apple's IOGPU device client (type 1) and reims-vgpu's own
  `RGFX` client, wire version 3 **[read]** `iD/kernel/gpu.cpp:46-70`. It carries the bundle's calls over a socket
  (`--gpu SOCKET`) to the host; 32 contexts, each a 2^41 slice of guest GPU address space from 1<<46 **[read]**
  `iD/kernel/gpu.cpp:69-77`. Per-program filters exist: `--gpu-only PROG`, `--gpu-not PROG` **[read]**
  `iD/kernel/main.cpp:179-180`, `iD/kernel/gpu.cpp:97-102`.
- **Who owns the GPU:** one Android process, `gpu-host` (`iD/gpu/host/gpu-host.cpp`, 3863 lines), started by the app as
  `libgpuhost.so`; it holds the library's one graphics device **[read]** `iD/gpu/README.md:22-25,114-121`,
  `iD/gpu/host/gpu-host.cpp:8-13`. All iOS processes share it.
- **The wire:** `RV/crates/reims-vgpu-graphics/include/reims_graphics_wire.h` (9517 lines, 89 `RGFX_CMD_*`): e.g.
  `LIBRARY_CREATE` 524 (metallib/AIR bytes), `RENDER_PIPELINE_CREATE` 525, `SHARED_EVENT_CREATE` 528,
  `LIBRARY_LOOKUP` 531 (by content key), `SURFACE_PAGES` 758, `COMMAND_BUFFER` 768 **[read]** lines 2471-2501, 2989, 3046.
- **Memory:** the guest's IOSurface memory is a memfd `idroid-surfaces` created by gpu-host and mapped by ikernel's
  processes **[read]** `iD/gpu/host/gpu-host.cpp:360-370`; the device region is another memfd of the library's
  (`gpu-host.cpp:854`). Heaps/buffers "over host memory" are separate wire commands (`gpu-host.cpp:2356-2364`).
  The Vulkan GPU cannot import guest pages, so reims-vgpu keeps a GPU copy of each piece of guest memory and syncs it at
  every commit (scan ~1.4 ms per commit after optimisation) **[read]** `iD/docs/gpu/powervr.md:80-97`. Pixel 10 has no
  `VK_EXT_external_memory_host` **[read]** `DRV/HANDOVER.md:13`.
- **Presentation:** gpu-host draws each presented surface into an AHardwareBuffer (a Vulkan swapchain image) and sends
  its handle plus acquire fence over a SEQPACKET socket (`idroid-display`); the app gives it to SurfaceFlinger as a layer
  and returns release fences **[read]** `iD/kernel/display_link.h:3-31`.
- **What the system UI is kept from** (so: what it would otherwise need) **[read]** `iD/scripts/boot-gpu.sh:45-69`:
  CA precompiled pipelines (one reads its own framebuffer's alpha plane), compressed CG images kept in GPU layout
  (`newTextureWithBytesNoCopy`), compute blurs/backdrops/downsample (imageblock tiles 32x32, 16x32), RenderBox on GPU
  (framebuffer fetch), GPU for cameracaptured. These env switches are our friends: they shrink the first target.

## 2. Metal features: implemented by the existing path vs. needed by the system UI

- metal2vulkan's coverage table: 655 API items implemented, 1056 missing, 424 out of scope, of 2135 **[read]**
  `M2V/docs/METAL-COVERAGE.md:9-18`. Per-header detail follows in that file.
- reims-vgpu's `Platform` (the Metal-shaped interface core calls) names everything the guest can send
  **[read]** `RV/crates/reims-vgpu-vulkan/src/core/platform.rs:60-100` and `core/platform/*.rs`:
  ~369 trait methods (device 69, resource 100, stage 35, command 31, icb 32, values 23, descriptor 22, rate map 16, ...),
  and encoder command enums: `RenderCmd` 96 variants, `ComputeCmd` 34, `BlitCmd` 28, `IcbRenderCmd` 11 (counted with grep).
  Includes tile dispatch (`dispatchThreadsPerTile`, also SPI `...inRegion:`) **[read]** `core/platform/render.rs:30-50`.
- What iOS system UI needs at least, from the patch series and boot flags **[read]** names in
  `iD/gpu/patches/metal2vulkan/` and `boot-gpu.sh`; the exact list is **[inf]**:
  - Pixel formats: BGRA8Unorm(/sRGB), RGBA8, R8/RG8, R16F/RGBA16F, BGR10_XR, RGB10A8_2P_XR10 (two-plane extended range,
    alpha plane), R32Float, depth32/stencil8, packed R10/RG10, plus YCbCr two-plane for video/camera.
  - Render passes: load/store/clear/dontCare, memoryless attachments, MSAA with resolve, several colour attachments,
    in-place reads of the colour attachment (`[[color(n)]]`, programmable blending), blending incl. on XR10 formats.
  - Tile/imageblock: needed by CA compute blurs only, which boot flags turn off; RenderBox's framebuffer fetch is also off.
  - Argument buffers: yes (Metal 2/3 tier on iOS; CA and SwiftUI use them) **[inf]**.
  - Compute: CA's blur kernels (switchable off), CoreImage; the first milestone can live without.
  - Blits: buffer<->texture copies, texture copies, fill, mipmap generation, synchronize.
  - Events/fences: MTLSharedEvent across processes (app -> backboardd), MTLFence/MTLEvent inside a queue,
    command-buffer completion handlers.
- Recommendation: before writing the backend, record what SpringBoard and backboardd actually call. reims-vgpu already
  has counters and a degradation ledger (`rt_platform/unbuilt.rs`, `docs/accuracy-ledger.md`) **[read]**
  `RV/docs/architecture.md` 2.2/4.6; a per-selector count on the phone gives the real list. **This is the first
  offline-to-phone task, and needs no raw GPU submit.**

## 3. Shaders

- **Form on arrival:** metallib or AIR bitcode bytes, sent by `LIBRARY_CREATE` / `LIBRARY_FROM_REGION`, looked up by
  content key with `LIBRARY_LOOKUP` **[read]** wire.h:2471-2501. (iOS's Metal compiles MSL to AIR in the guest, the
  host only sees AIR **[inf]**; reims-vgpu's own shaders are committed metallibs **[read]** `RV/docs/architecture.md` 4.7.)
- **metal2vulkan's translator** **[read]** `M2V/docs/ARCHITECTURE.md:7-45`: its own reader (no LLVM): parse container ->
  decode bitcode to a typed AIR IR -> specialize/canonicalize (inline, function constants, SCCP, unrolling, generic
  pointers, linking) -> MemoryPlan -> select -> structurize -> emit SPIR-V -> tidy -> verify -> serialize; then
  link/relocate per pipeline. Sizes: `metal2vulkan-air` 110k lines, `metal2vulkan` 459k, `-runtime` 256k (wc of .rs).
- **Reusable as our front end** (the stages before SPIR-V):
  - `metal2vulkan-air` crate whole: `container`, `bitstream`, `bitcode::decode`, `ir`, `intrinsics`, `abi`
    (`AirAbi`: argument/binding metadata), `canon` (all specialization) **[read]** `M2V/crates/metal2vulkan-air/src/lib.rs:44-68`.
    It is a separate crate the translator uses through its public API **[read]** ARCHITECTURE.md "Where each piece lives".
  - `graph` (RPO, dominators, loops), `budget`.
  - `structurize` is written for SPIR-V's structured form; PowerVR's USC branches are not yet decoded, so whether we want
    structured control flow is open **[inf]**. `memory`/`select` are SPIR-V-specific (crate-private), adapt not take.
  - `bind/`: argument-buffer layouts, ASTC/ETC/PVRTC decoders, indirect-command records, Metal draw/dispatch maths; it
    "never calls Vulkan" **[read]** ARCHITECTURE.md module table. Take as is.
  - `reflection/` (Metal-shaped reflection) and `metal/` (enums, format facts): take as is.
  - Back end to write new: AIR IR -> our IR -> register allocation -> USC instruction groups + PDS programs
    (`DRV/pvr/tools/dis.py`, `asm.py`, `pds.py` are the seed). Mesa's PowerVR compiler `src/imagination/pco` is a
    reference for structure and encoding ideas **[inf: not on this Mac, not read]**.
- **Caches:** guest-side by content key (`LIBRARY_LOOKUP`), translator output keyed by `FunctionCompileKey` and cached by
  the caller, and a disk `VkPipelineCache` blob per driver header **[read]**
  `M2V/crates/metal2vulkan-runtime/src/cache.rs:1-40`. We need our own on-disk cache of USC/PDS binaries keyed by AIR hash +
  pipeline key + our compiler version; the key scheme in `metal2vulkan/src/cache` (`PipelineKey`, `SEMANTICS_VERSION`) can
  be copied **[inf]**.

## 4. The seam

**Found:** core of reims-vgpu is generic over a `Platform` trait, one associated type per Metal object, one typed method
per Metal selector; two implementations exist, `RtPlatform` (Vulkan via metal2vulkan-runtime) and the testkit's
`FakePlatform` **[read]** `RV/docs/architecture.md` §4.1-4.4, `RV/crates/reims-vgpu-vulkan/src/core/platform.rs:60`,
`RV/crates/reims-vgpu-vulkan/src/rt_platform.rs:205,445`. The API layer is `GraphicsDevice<P: ApiPlatform = DefaultPlatform>`
**[read]** `RV/crates/reims-vgpu/src/graphics.rs:698`, with `pub type DefaultPlatform = RtPlatform` **[read]**
`RV/crates/reims-vgpu/src/lib.rs:60`. Core itself uses only parking_lot, zerocopy, log **[read]** architecture.md 2.2.

So our driver is a third implementation, **`PvrPlatform`**, of the same traits. Everything above it stays: the bundle on
iOS, ikernel, the wire, rings, contexts, region, IOSurface bookkeeping, shared events, the display link protocol.

- **Vulkan calls are not spread through reims-vgpu's core**; they live in `rt_platform/` (58.7k lines) over
  metal2vulkan-runtime, plus the window/presenter and `os/linux` (dma-bufs) **[read]** architecture.md 2.2.
  metal2vulkan-runtime itself uses about 160 distinct Vulkan entry points (grep of `ash` method calls, noisy, ±10):
  `vkCmd*` 56 (draw/indexed/indirect 6, mesh 2, dispatch 2, copies/blit/clear/fill/update 9, render pass/rendering 5,
  barriers 2, ~22 dynamic state setters, binds 5, queries/timestamps 4, push constants, execute commands);
  create 22 / destroy 21 (buffers, images, views, samplers, pipelines and layouts, descriptor pools/sets/layouts,
  render passes, framebuffers, query pools, semaphores, fences, swapchain); physical-device queries 17;
  memory 10 (allocate/free/map/flush/invalidate/bind); external memory/fence fd 6 (`get_memory_fd`, `get_fence_fd`,
  `get_semaphore_fd`, DRM-modifier props); queue 4 (submit, submit2, present, bind_sparse); sync ~6. None of this is ours
  to reimplement: `PvrPlatform` implements the Metal-shaped trait, not Vulkan.
- **Switch granularity.** `P` is a compile-time type parameter. Options:
  1. *Per host process* (smallest change): build libreims_vgpu a second time with `DefaultPlatform = PvrPlatform`
     (a cargo feature), giving a second gpu-host binary. gpu-host's `--driver/--adapt` already show the pattern of
     starting the host differently and falling back when it fails **[read]** `gpu-host.cpp:3682-3712`,
     `iD/gpu/README.md:131-139` (retries the next driver; `files/gpu-driver` remembers the last good one).
     Fallback = the app starts the Vulkan host. Recommended.
  2. *Per device, inside one process:* an enum platform `Either<RtPlatform, PvrPlatform>` forwarding every method. Large
     boilerplate (~369 methods + handle types), and the handles of the two cannot meet in one command buffer. Later, if ever.
  3. *Per iOS process:* two hosts on two sockets, ikernel routing by program name like `--gpu-only`. Needs an ikernel
     change (iDroid, not ours to edit now) **[inf]**.
- **Unimplemented methods** are already a supported state: RtPlatform answers "as Metal's call answers where it fails",
  counted as `rt-unbuilt-<piece>` **[read]** architecture.md 4.6. PvrPlatform can start with almost every method
  unbuilt and grow; iOS then sees nil pipelines / failed command buffers, not a crash (backboardd aborts on a failed
  pipeline though **[read]** boot-gpu.sh:45-48).
- **Reuse of RtPlatform's non-Vulkan parts:** format tables, argument handling, ICB decoding, hazard logic. Its file list
  (`rt_platform/{argument,format,icb,descriptor,state,...}.rs`) shows where; how much is Vulkan-free must be checked file
  by file **[inf]**.

## 5. Coexistence and the kernel interface

- **Two GPU users at once** is normal for pvrsrvkm (every Android app's Vulkan does it). Our host and the vendor-driver
  host (or the Android UI) can run together **[inf, matches rawtri running beside nothing else only]**. Our raw tests
  were all run with iOS shut down **[read]** HANDOVER.md "START HERE"; running beside the vendor driver is untested.
- **Shared images between the two:** Vulkan side exports dma-bufs (`get_memory_fd`, DRM modifier queries **[read]** in
  the runtime grep). The pvrsrvkm side would need the DMABUF bridge group (`PhysmemImportDmaBuf` / export in
  Imagination's kernel source) **[inf: not captured, not decoded]**. Images also need the same layout on both sides:
  tiled/twiddled and FBCDC-compressed layouts are not decoded **[read]** GFX-NOTES.md:100,137; rawtri's colour target is
  "compressed layout (header at 0xec00000000)" **[read]** rawtri.c:44.
- **A cheaper coexistence for the first visible result** [inf]: keep the Vulkan host for everything and the present;
  our code renders into a *linear* buffer that gpu-host already copies/uploads (an IOSurface in `idroid-surfaces`), i.e.
  CPU-visible memory. No dma-buf import, no compression, no cross-process fence: the GPU writes, we wait for our fence,
  the CPU-side sync picks it up. Slow, but it is ours on screen.
- **What rawtri.c covers** **[read]** `DRV/pvr/rawtri.c:1-89` and GFX-NOTES.md:44-100: DRM version, connect with build
  check, memory context, 16 heaps, PMR alloc + reserve/map (6.x), sync primitive blocks (2.x), render context 130.13,
  free lists 130.12, HWRT data sets 130.11, render kick 130.10 (TA+3D, two fences, two `/dev/pvr_sync` timelines),
  sync_file poll/info, transfer copy 137.4 to linear readback, FBSC invalidation 6.21. Compute: 129.0/129.8 in rawcompute.
- **Missing:** dma-buf import/export (for AHardwareBuffer/gralloc and IOSurface pages), waiting on foreign fences as kick
  inputs (`check_ta/check_3d` fds exist in the struct but are -1 in all runs **[read]** GFX-NOTES.md:166), exporting a
  fence to SurfaceFlinger (the 3D fence fd is a sync_file, so probably usable **[inf]**), user-memory wrap (memfd pages as
  GPU memory, would remove reims-vgpu's copy entirely **[inf]**), free-list growth / out-of-memory partial renders
  (PR command size 0 in all runs), ZS buffers (130.1/130.3), texture/sampler descriptor words, all formats other than
  RGBA8 32x32, MSAA, compression on/off, context reset/robustness handling, and every command word we still copy.

## 6. Architecture

```
gpu-host (pvr build)
  reims-vgpu core + wire                         take as is
  PvrPlatform : Platform                          new (Rust), one module per trait family
    objects:  buffers, textures, heaps -> PMRs in pvrsrvkm heaps; GPU VA allocator per context
    encoders: record Metal commands into our own command list (CPU side)
    render:   pass -> one 130.10 kick: VDM control stream (TA), 3D command, PDS state, USC programs, clear/EOT programs
    compute:  encoder -> 129.8 KickCDM, CDM control stream
    blit:     137.4 transfer kicks where the TQ can do it, else a compute or render program
    sync:     sync_file fds from kicks; MTLSharedEvent as timeline values; completion via poll thread
  pvr-kmd  (crate, new)  bridge ioctls: connect, heaps, PMR, map, sync prims, contexts, kicks  <- rawtri.c/rawcompute.c
  pvr-cmd  (crate, new)  encoders for FW commands, VDM/CDM streams, PDS data/code, texture/sampler words
  pvr-compiler (new)     metal2vulkan-air front end -> our IR -> USC + PDS; disk cache
  presenter               phase 1: Vulkan host keeps presenting; phase 2: our own copy into the AHardwareBuffer
```

Licences: if `PvrPlatform` is built into libreims_vgpu and links metal2vulkan-air, the result is
GPL-2.0-or-later OR LGPL-3.0-or-later code combined with ours **[read]** `M2V/LICENSE:1-15`, `M2V/Cargo.toml:21`,
`RV/LICENSE`, `RV/Cargo.toml:20`. iDroid itself is GPL-3.0 **[read]** `iD/LICENSE`, SPDX GPL-3.0-or-later in
`kernel/*.cpp`. This folder has no licence file yet **[read]**: pick one compatible with LGPL-3.0/GPL (e.g. LGPL-3.0-or-later
or GPL-3.0-or-later) before reusing any of it. Mesa's `pco` is MIT **[inf, from memory, not on disk]**; Imagination's
pvrsrvkm sources are dual MIT/GPL-2.0 **[inf]**. Vendor bytes (va.bin, tri.cmd) must never ship; every milestone that
still uses them is a test only.

### Reuse table

| Part | Source | Licence | Verdict |
|---|---|---|---|
| iOS guest bundle, ikernel IOKit clients, socket link | reims-vgpu `guest/`, iDroid `kernel/gpu.cpp` | GPL-2.0+/LGPL-3.0+; GPL-3.0+ | take as is |
| Wire, rings, contexts, region, surfaces, shared events | `reims-vgpu-graphics`, `reims-vgpu` | GPL-2.0+/LGPL-3.0+ | take as is |
| `Platform` traits, FakePlatform tests | `reims-vgpu-vulkan/src/core` | same | take as is (the seam) |
| `RtPlatform` | `reims-vgpu-vulkan/src/rt_platform` | same | adapt: copy its non-Vulkan logic per file |
| gpu-host, display link, fallback logic | `iD/gpu/host`, `display_link.h` | GPL-3.0+ | take; add a start option for the pvr build |
| AIR container/bitcode/IR/canon/ABI | `metal2vulkan-air` | GPL-2.0+/LGPL-3.0+ | take as is |
| `bind/` (arg buffer layouts, ASTC/ETC/PVRTC, ICB, draw maths), `reflection/`, `metal/` | `metal2vulkan` | same | take as is |
| structurizer, graph | `metal2vulkan` | same | adapt if USC wants structured flow |
| select/memory/spirv emit | `metal2vulkan` | same | not reused (SPIR-V-specific) |
| metal2vulkan-runtime | | same | not reused at run time; read for Metal semantics (hazards, memoryless, load/store rules, patches' driver lessons) |
| Kernel calls | `DRV/pvr/rawtri.c`, `rawcompute.c`, `rawfill.c` | ours | adapt into `pvr-kmd` |
| Assembler/disassembler/PDS | `DRV/pvr/tools/*.py` | ours | port to Rust inside the compiler |
| Conformance probes (`.m` files) | `M2V/crates/metal2vulkan-conformance/probes` | GPL-2.0+/LGPL-3.0+ | take as tests |
| Shader compiler back end, command encoders, VA allocator | | | write new |

## 7. Milestones (each: observable result; what must be decoded first)

Each one ends in an all-pixels / all-words check like rawtri's, never "the fence signalled" **[read]** HANDOVER.md.

| # | Result you can see | Decode / build first |
|---|---|---|
| M0 | Selector census: per-selector call counts of SpringBoard + backboardd to the boot screen and a page drag (Vulkan host, no raw submits) | nothing on the GPU; logging in RtPlatform or the wire (a build of a copy, not an iDroid commit) |
| M1 | rawtri with **our** USC vertex+fragment code, PDS programs and VDM stream, no vendor bytes in those buffers; other sizes, positions, 2+ triangles | loads/stores, float ops, start/end groups, vertex fetch, varyings/iterators, PDS vertex/fragment programs, VDM words, tile size |
| M2 | Uncompressed linear (or known twiddled) RGBA8/BGRA8 target of any size, readback without 137.4 | target layout words in the 3D command, FBCDC off, stride/size fields |
| M3 | `pvr-kmd` + `pvr-cmd` crates replay M1/M2 from Rust; FakePlatform-style tests | port of rawtri/rawcompute; GPU VA allocator |
| M4 | PvrPlatform in a gpu-host build runs the guest test `metaltri` (`iD/gpu/tests`, `scripts/test-gpu.sh`) and reads back right | AIR -> USC for that one shader pair (via metal2vulkan-air), render pass clear/store, one vertex buffer, constants |
| **M5 (first of ours on screen)** | a test app (or `metaltri` in a window) whose frame is drawn by our GPU commands into a linear IOSurface, presented by the unchanged Vulkan-host path (or by a pvr host that copies into the AHardwareBuffer with the CPU) | M4 + IOSurface pages as GPU memory (copy or wrap), fence wait. No dma-buf import needed |
| M6 | textured quad from an IOSurface; blits (copy, fill); compute `metaltri`'s compute pass | texture state words, sampler words, formats BGRA8/RGBA8/R8, TQ copies, CDM from our own stream |
| M7 | backboardd composites the Home Screen with **wallpaper + icons** on our host, CA's env switches on as today | blending, scissor/viewport, multiple draws/pass, argument buffers, index buffers, MTLSharedEvent across processes, BGR10_XR / RGB10A8_2P_XR10 or a host-side refusal that falls back |
| M8 | Full Home Screen, page drag, folders, Control Center without blurs | MSAA/resolve, memoryless, `[[color(n)]]` in-place reads (PowerVR tile memory: likely native), depth/stencil, mip generation, many pipelines -> on-disk cache |
| M9 | present without the Vulkan host: dma-buf import of the AHardwareBuffer, acquire/release fences to SurfaceFlinger | DMABUF bridge calls, gralloc layout/compression the display accepts, fence import into kicks |
| M10 | Blurs/backdrops as compute or tile shaders; CA precompiled pipelines on | imageblocks/tile dispatch on USC, compute shared memory, barriers |

**Order changed 2026-12-17 (user decision, after the M0 recording):**
- Work for the shader pair `fixed_vert_lph_spc` / `fixed_frag_lph_cph` first (67 % of UI binds, M0-NOTES section 6): textures,
  blending, several colour attachments, in-place reads. In-place reads and memoryless attachments move from M8 to before M7.
  MSAA, mipmaps and most compute wait.
- Undecoded values that never vary may be fixed constants, labelled as such. M1 therefore no longer has to be free of them.
- Captures are collected into one large session (vertex cap5, texture cap6, float batch).

## 8. Main risks (plainly)

- **Scale.** The existing Vulkan path is ~0.8M lines of Rust between the runtime and translator, plus a long patch
  series of driver lessons. We keep the Metal semantics side (reims-vgpu core) but rewrite what metal2vulkan-runtime and
  the SPIR-V back end do, plus a full shader compiler that Imagination's driver currently provides for free. This is the
  largest single cost of the direct choice.
- **Opaque firmware commands.** TA/3D/CDM command bodies are not in the kernel source **[read]** GFX-NOTES.md:84-86,128.
  Every field we cannot explain stays a copied constant; wrong ones can hang the firmware or reset the GPU, taking iOS down.
- **Kernel ABI is tied to DDK build 6967606** **[read]** HANDOVER.md; a Pixel update can break everything.
- **Silent failures**: missing buffers give signalled fences and no fault **[read]** HANDOVER.md.
- **Shader compiler quality**: system UI frame rate is shading-bound in places (App Library blur at ~940 ms GPU per
  second **[read]** powervr.md:73-77); a naive compiler is slower than the vendor's.
- **Display buffers**: gralloc layout/compression for SurfaceFlinger is unknown; M9 depends on it.
- **Coexistence untested**: our kicks beside the vendor driver in other processes have not been run.
- **One host for all iOS processes**: a GPU fault in our host takes all of iOS's graphics with it; fallback to the
  Vulkan host is at boot, not live.

## 9. What the GPU reverse-engineering should prioritise now

1. Finish the instruction set needed by a trivial vertex+fragment pair: loads/stores (open items in ISA-NOTES.md),
   float add/mul/mad (12 fragment variants already captured), conversions, the start/end groups. Without these nothing
   of M1 is ours.
2. PDS programs for vertex and fragment (data layout as in PDS-NOTES.md for compute), and the VDM control stream words:
   it is the step from "patched vendor triangle" to "our triangle".
3. Colour target layout: an uncompressed target, its words in the 3D command; this unlocks M2/M5 without FBCDC.
4. Texture and sampler state words (capture a textured quad with varied formats/filters).
5. Variation of TA/3D command words per GFX-NOTES.md plan (sizes, depth, multiple tiles) to shrink the copied set.
6. Then the kernel side for M9: capture a vendor Vulkan app that imports an AHardwareBuffer and passes fence fds, to see
   the DMABUF import bridge calls and fence inputs.
Not now: branches/loops optimisation, compute shared memory, imageblocks (blurs are switched off).
