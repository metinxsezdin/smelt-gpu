# Can Vulkan and Smelt use the same picture? (2026-12-22)

**Answer of the run (memq1, 2026-12-22 06:01, as `shell`): row 3 holds, for BGRA8, RGBA8 and RGBA16F at 780x1740.** An AHardwareBuffer allocated with CPU use comes in rows
(800 pixels for the 8-bit formats, 784 for RGBA16F), is a dma-buf, and the vendor's Vulkan bound images on it for every set of uses asked, storage and input attachment
included; `runtime_lacks=nothing` (filtered sampling is there). R32F has no such format, but plain LINEAR R32F lacks nothing. LINEAR images of the other formats lack only
`filter_linear` (row 2). Buffers export through `opaque_fd`, and that fd is a dma-buf. There is no vendor modifier and no host-pointer import. Allocated and bound only: nothing was drawn.
Vulkan's timeline semaphores do not export; binary ones give and take a sync_fd.

Question of UI-PASSES-PLAN step 7. `pvr/memq.c` asks the vendor's Vulkan; this file says which way follows from each answer.
**The tool is compiled and was tried against a pretend driver on the Mac. It has not run on the phone.**

Tags: [meas] measured earlier on this phone, [code] read in source, [inf] concluded, [C] needs a capture, [Q] memq answers it.
Paths: `rt/` = iDroid `work/src/metal2vulkan/crates/metal2vulkan-runtime/src/`, `reims/` = `work/src/reims-vgpu/crates/`. Smelt paths are this repo's.

## Known before the run
1. **Linear RGBA8 lacks two features the optimal layout has** [meas, captri FORMATQ]: optimal `0x8000dd83`, linear `0xcd81`. Missing: linear *filtering* and
   storage. Colour attachment and blending are there. R32F lacks only storage and atomics. BGRA8, sRGB and RGBA16F: [Q].
2. **iDroid's runtime refuses such an image for anything that is sampled** [code]: `kept_features` (`rt/texture.rs:3771`) wants every feature optimal has,
   filtering included. `held_usage` (`rt/surface.rs:851`) and `linear_keeps` (`rt/texture.rs:3538`) use it. The result is not an error but a silent copy.
   So "the driver exports it" is not enough. A dma-buf uses the features of DRM modifier 0 instead of LINEAR's; those are unknown [Q].
3. **One shared picture already works** [meas, shadow117]: Vulkan and Smelt both drew into the screen's linear RGBA8 AHardwareBuffer (780x1740 in rows of
   800). Vulkan only drew into it there. Sampling it, input use and other formats are open.
4. Vulkan's linear 780x1740 image of 4 bytes a pixel has rows of 3120 bytes, no padding, 0x52e000 bytes [meas]. That is the form Smelt has words for.
5. iDroid already has a path that puts IOSurface textures over the guest's pages (`shape_image_in_place`, `reims/reims-vgpu/src/platform/rt.rs:210`). By
   point 2 it cannot take a sampled RGBA8 texture here [inf]. `docs/gpu/powervr.md` says the GPU cannot import the guest's pages at all; [Q], lines
   `HOST` and `RUNTIME way=over handle=host`.

## Running it
    export ANDROID_SERIAL=172.19.5.82:5555
    sh /Users/ecemnurerdem/smelt-wt-extmem/pvr/sh/run_query.sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/memq1
(branch `extmem`; after a merge, `pvr/sh/run_query.sh` of the main checkout.) iOS off. The script takes the lock, checks iOS and uptime, runs at most 120 s, saves `memq.txt`, and removes `/data/local/tmp/smeltmemq`. `--dry` shows the
phone commands. Exit 3 = STOP: do not repeat, tell the user. It fetches no queue and submits nothing, but it does make devices and allocations. Afterwards add
the entry to `PHONE-RUNS.md`.

It runs as `shell`; gpu-host runs as an app. Answers to questions should be the same there [inf]; allocations and fds must be confirmed inside gpu-host.
A case that ends in `signal:N` is the driver's crash (or the tool's) and answers nothing: that is not a "no".

## Reading the answer: take the first row that holds
`RUNTIME` repeats the runtime's decision for a 780x1740 picture; read the lines with `use=plain` (drawn, sampled, copied). `linear` below means a line with
`tiling=drm_linear` or `tiling=linear` and `way=surface` or `way=modifier`; either handle will do. Check BGRA8, RGBA8 and RGBA16F each; they may land in
different rows. "Allocates" means: `ALLOC ... result=ok call=all`, then `FD ... is_dma_buf=1`, then `REIMPORT ... step=bind result=ok`, for the same id.

| | Lines in `memq.txt` | Route |
|---|---|---|
| **1** | a linear line has `in_place=1`, and its image allocates (`drm_dma_*` for dma_buf, `lin_opq_*` for opaque_fd) | Exported linear images, runtime unchanged. If only `way=modifier` says 1: with `SurfaceSpec::modifiers = &[0]` |
| **1b** | a linear line has `in_place=0`, `feature_lacks=nothing`, `query=ok export=1 import=1`, and its image allocates | The driver can, a check of the runtime refuses. It is the one that is not 1: `foreign_ok` (`rt/surface.rs:1193`), `buffers_ok` (`Exports::offers`, `rt/export.rs:201`), or `dedicated_only=1` (`tiling_verdict`, `rt/surface.rs:891`). Then as route 1 |
| **2** | as 1b, but `feature_lacks=filter_linear` | Linear images, plus a Vulkan copy wherever Vulkan samples with filtering |
| **3** | for `ahb_*_read` or `_rw`: `AHBIMG use=plain result=ok`, `rows_match=1`, `FD` size at least `packed`, `is_dma_buf=1`, no `NOTE` line | AHardwareBuffer in rows |
| **4** | `RUNTIME way=modifier tiling=drm:0x...` has `in_place=1` and `drm_vendor_bgra8` allocates; or `opt_dma_bgra8` / `opt_opq_bgra8` allocates | Only the vendor's own layout can be shared |
| **5** | `buf_dma_buf` (or `buf_opaque_fd`) has `ALLOC result=ok` and `FD is_dma_buf=1`; or `AHBIMG id=ahb_blob_* use=buffer result=ok` | Buffer copies only |
| **6** | none | No sharing through Vulkan |

Control: `ahb_rgba8_read` is what worked inside gpu-host (shadow117). If it fails here, the `shell` user is the reason, and row 3 is still open.
Expected [inf]: row 2 for RGBA8 through LINEAR (point 1), unless DRM modifier 0 lists filtering; then row 1.

`opaque_fd` counts for Smelt only if its `FD` line says `is_dma_buf=1`: 11.0 takes dma-bufs. If only `import=1` holds, turn it round: Smelt allocates and
exports (`export_dmabuf`, `smelt/smelt-kmd/src/mem.rs:422`, [meas] works) and Vulkan imports.

## What each route needs
**Hook points in iDroid, the same for routes 1 to 4.** Textures are born in two places:
- IOSurface: `Caches::shape` (`reims/reims-vgpu/src/graphics/decode/surface_cache.rs:10371`) -> `shape_image` (`platform/rt.rs:171`) ->
  `image_for_views` (`reims/reims-vgpu-vulkan/src/rt_platform/texture.rs:1250`) -> `new_texture_for_views` (`rt/texture.rs:1662`).
- Offscreen: `RGFX_CMD_TEXTURE_CREATE` (`reims/reims-vgpu/src/graphics/decode/mod.rs:5843`) -> `make_or_cause` (`rt_platform/texture.rs:827`) ->
  `Device::new_texture` (`rt/texture.rs:1641`). Textures in a heap (`mod.rs:5835`) have no memory of their own to export: refuse them at first.

Only 2D, one level, one layer, one sample can move. Memoryless c1 (RGBA16F) and c2 (R32F) need no sharing: they never reach memory.
`RecTexture` (`reims/reims-vgpu-vulkan/src/offload.rs:130`) must carry fd, offset, pitch and layout, so that Smelt imports instead of asking for a copy.

| Route | iDroid | Smelt |
|---|---|---|
| **1, 1b** | Call `new_exported_surface` (`rt/surface.rs:1164`) with one plane at both hook points. Today only two-plane video caches do (`decode/surface_cache/exported.rs:1012`). The caller sets the guest's index (`PlaneSpec::index`; `rt_platform/surface.rs:209` passes none). Before Smelt's first use: `wait_until_ready` (`rt/surface.rs:2120`); after its writes: `external_writes_done` (`:2149`) | Import each texture once (`mem.rs:394`) and keep it by dma-buf. Target: as `set_screen` (`platform/src/iosgpu.rs:302`) for any texture. Source: `bind_draw_textures` (`platform/src/guest_tex.rs:35`) with the import's address, no copy. Formats and sizes: next section |
| **2** | As 1, and a deliberate exception in `held_usage` / `Query::plane` (`rt/surface.rs:851`, `:595`) that keeps SAMPLED without the filter bit. A filtering sampler on such a view is not allowed in Vulkan, so a Vulkan pass that filters must read an optimal copy, made after each write. This only pays when Smelt draws most of the readers | As 1. Smelt is not bound by the flag. Filtering on linear memory was right at 1:1 (shadow108, shadow110); **scaled filtering was never checked: test that first** |
| **3** | New code: the runtime has no AHardwareBuffer import. Add a handle to `ExportHandle` (`rt/export.rs:25`) or an import beside `rt/import.rs:681`, and an image maker beside `make_image` (`rt/surface.rs:992`). `feature_lacks` appears here as `AHBVK runtime_lacks`; if it says `filter_linear`, route 2's rule applies too. No public format for BGRA8 or R32F; memq tries format 5 for BGRA8 | Import exists and ran (`platform/src/pvrexec.rs:127`). Rows are padded (800 for 780): draw as wide as the row, as `set_screen` does |
| **4** | With a vendor modifier: pass it in `SurfaceSpec::modifiers` (`rt/surface.rs:195`, `modifier_in_place` `:1826`; the code exists). Without: export the ordinary image, `VkExternalMemoryImageCreateInfo` in `image_info` (`rt/texture.rs:5762`) and an allocation of its own instead of a place in a block (`make`, `:5890`). Keeps the compression | Target: decoded for BGRA8/RGBA8 at 19 sizes, 780x1740 among them (`smelt/smelt-cmd/src/size.rs:94`). Sampling: BGRA8 8, 16, 32 only, larger sizes [C]. The GPU packs and unpacks, so the block compression itself need not be decoded, but the CPU cannot look inside. An AHardwareBuffer without CPU use may have another layout (the screen's is 0x53a000 bytes) [C] |
| **5** | `new_exported_block` (`rt/export.rs:259`); no image is ever bound in it (`memory_cause`, `rt/texture.rs:3588`). Copy image to buffer before Smelt's pass and back after, in the frame's own command buffer (the `Late` copies in `offload.rs` do the first half) | Linear buffer in and out, words as in route 1. Two copies per picture that changes driver, so give Smelt whole chains of passes (`platform/src/target_owner.rs`), not single ones |
| **6** | Smelt owns every texture of a chain, or CPU copies as today | Untested idea: call the kernel's own export (11.1) on the *vendor's* connection for memory it already made. Needs the user's yes and a design first |

**Order between the drivers.** memq's `SEM` / `FENCE` `sync_fd` lines say whether Vulkan gives and takes sync files. The runtime's import of a sync file
(`rt/export.rs:121`, `rt/surface.rs:1282`) is compiled for `target_os = "linux"` only, so not for Android: it must be opened there. Screen mode already waits
for Vulkan's fence before Smelt draws; the other direction (Vulkan waits for Smelt) does not exist yet.

## What linear costs iOS's passes
- **Compression of colour targets is lost** (more memory traffic). How much: **not measured**; `linear_ab.sh` measures it for the screen buffer only.
  It may be less than feared: a mutable image without a format list was already uncompressed at 32x32 [meas s11, TARGET-NOTES 6.3], and the runtime makes
  BGRA8 and RGBA8 images mutable for their sRGB twin, with a list (`view_formats`, `rt/texture.rs:4467`). Whether the list keeps the compression: [C].
- Refused when linear, RGBA8 [meas]: storage (shader writes) and filtered sampling. Allowed: colour attachment, blending, copies, unfiltered sampling.
  Input attachment, attachment feedback, mutable: [Q], `IMG tiling=linear use=...`, one use at a time.
- IOSurface textures that shaders write take a storage image (`decode/surface_shapes.rs:85`), so they stay on Vulkan or need a copy.
- Mipmaps, arrays, cubes, MSAA and depth stay in Vulkan's layout.

## Words Smelt has for linear pictures
| | Linear target | Linear source |
|---|---|---|
| **BGRA8 / RGBA8** | Yes. 32 exact sizes, 780x1740 among them (`size::USC_LINEAR_08`). BGRA8 also in rows longer than its width: `Desc::with_rows` [meas capshare1, 3 sizes]; RGBA8 that way refused until capshare2 ran, today only as a wider target (`iosgpu.rs` `set_screen`, ran at 800x1740). Other sizes refused: [C] | Yes (`texstate.rs`), any row length [meas capshare1], nearest and linear filter at other scales than 1:1 right |
| **BGRA8 sRGB** | Alone, CLEAR, 64x64, 512x224, 780x1740 (`passes::SRGB_SIZES`, `build_with_pass`) [meas capshare1]. `ios_pass_atts` refuses it linear: 3D +0xf8 bit 5 is needed and is not among its blocks | Yes, linear (`texstate::Format::Bgra8Srgb`) [meas capshare1] |
| **RGBA16F** | Alone, 32x32, 104x32, 780x1740 (`passes::RGBA16F_SIZES`) [meas cap30, capshare1], not as an iOS c0 (`platform/src/hybrid.rs` takes 70, 80, 81). Longer rows: 1 of 3 sizes, refused until capshare2 ran | Yes, any row length [meas capshare1] |
| **R32F** | Not as colour 0: `desc::Format` has no R32F. As a memoryless c2 it works and needs no sharing. [C] | Yes [meas capshare1, rows = width] |
| **3 attachments, c0 linear BGRA8** | 32, 64, 100x36, 780x1740, 1080x2410, CLEAR and LOAD (`passes::PASS_SIZES`, `PASS_SIZES_IOS3`) [meas cap21, capshare1]. Longer rows: 1 of 3 sizes, refused until capshare2 ran | - |

An AHardwareBuffer whose rows are its width gives the same words as plain linear memory, all of them [meas capshare1: 3 pairs]. With longer rows, 3D +0x10c and
the stride of the image states that name the target follow the row; everything else, viewport and tiles included, follows the width.

**Packages.** capshare1 ran on 2026-12-22 (44 of 44 pictures right). capshare2 (prepared, not run, 12 small jobs) closes the cells marked "until capshare2 ran".
Both from `pvr/sh/gencapshare.py` (`BATCH --cells` lists the cell of each job); the reader `pvr/tools/capshare-read/read.sh` (command in the package's README)
prints CONFIRMED, CONTRADICTED or OPEN per cell. Plain LINEAR images cannot have rows longer than their width, nor be filtered: those jobs use AHardwareBuffers.
Not in them: R32F as colour 0.

## Next step per row
1, 1b or 2: one offscreen BGRA8 texture through `new_exported_surface` in shadow mode.
2 also: Smelt's scaled filtering over a linear source against a known picture. 3: the captures are there (capshare1), next is the import in the runtime. 4: optimal BGRA8 sources at
780x1740. 5: measure the two copies at 780x1740 before writing anything else. 6: back to the user, the direction needs another plan.
