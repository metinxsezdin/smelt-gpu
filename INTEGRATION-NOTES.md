# Smelt inside iDroid, next to the Vulkan path (offline study, 2026-12-17)

Tags: **[code]** read from source (iDroid `gpu/`, and the patched upstream trees under `iDroid/work/src`:
reims-vgpu, metal2vulkan; paths below relative to `work/src` unless they start with `gpu/`); **[meas]** measured
(M0 recording `~/idroid-m0/run1`, phone runs in pvr/MEMSHARE-NOTES.md); **[guess]** estimate or inference.
Nothing in iDroid was changed. This is a proposal; every iDroid change needs the user's approval.

## 0. How the Vulkan path works today [code]
- Guest Metal -> `reims-graphics.bundle` -> IOKit -> ikernel (`gpu/../kernel/gpu.cpp`) -> AF_UNIX SEQPACKET -> `gpu/host/gpu-host.cpp`
  (recv ~506, `kPresent` 610) -> reims-vgpu `graphics/decode/cmdbuf.rs:1761 decode_command_buffer`: **one guest command
  buffer is the decoding unit**; encoders and draws inside it are replayed into metal2vulkan objects, then
  `command.rs:1006 CommandBuffer::commit` -> `submit.rs:3590 submit` (one timeline-semaphore signal per batch).
- Render encoder -> `render_encoder.rs:1132`, `cmd_begin_rendering` (dynamic rendering); two-subpass render pass
  (`render_pass.rs:886`) for in-place reads ("own inputs"). Pipelines: `render.rs:1322 new_render_pipeline_state`
  (AIR -> SPIR-V), `create_graphics_pipelines` at `render.rs:3306/3567/3575`, `own.rs:183` and `own.rs:283`.
  Checked by opening the files (metal2vulkan 3a385b9, reims-vgpu 15d8d38): render.rs lines and `cmdbuf.rs:1761
  decode_command_buffer` are right; the search agent missed `own.rs:283`. Per-pass point: `cmdbuf.rs:4556`
  `cb.render_encoder(ON, &pass)` (one call per guest render encoder); commit `cmdbuf.rs:1126 cb.commit(ON)`.
- Memory: surface RAM is a memfd made by gpu-host (`gpu-host.cpp:364`); imports are dma-buf and host pointer
  (`import.rs:71-73,1082`); exports dma-buf (`export.rs`). Textures are OPTIMAL tiling; images placed over guest
  memory are LINEAR (`surface.rs:114-143`, dma-buf with the linear DRM modifier `surface.rs:677`). Shared memory type:
  host-cached+coherent preferred; `M2V_SHARED_COHERENT` (`floor.rs:2272`) overrides; the M0 run used `=0` (cached).
- Completion to the guest: control ring + shared events (`kEventWait/kEventSignal`); waits via sync-file fd + eventfd
  (patch). Present: `kPresent` names an IOSurface; gpu-host draws it into an AHardwareBuffer (`display_out.hpp`),
  waits at most 50 ms (`gpu-host.cpp:3398-3407`).
- Switches: gpu-host `--env NAME=VALUE` (3756) before the library loads; `M2V_*`, `REIMS_VGPU_*` variables;
  `REIMS_VGPU_RECORD` records the stream. No picture dump exists.

## 1. The unit handed to one driver
Numbers [meas] (UI part, frames >= 1245, `pass_share.py`): 1876 frames, 18,911 render passes (~10 per frame),
161,500 draw calls (~86 per frame; M0-NOTES counts 148,818 with a narrower draw filter). Shape B (drawable +
memoryless RGBA16F + memoryless R32F) has 4,402 passes with ~28 draws each (M0-NOTES 6).
- **Single draw: no.** A tile GPU keeps the pass in on-chip tile memory. Handing one draw to the other driver ends the
  pass: store all attachments, the other driver loads them, draws, stores, and the first loads again. The memoryless
  attachments (RGBA16F, R32F) have no memory at all; they would have to become real images (12 B/px more). [guess] at
  1280x2856 (~3.7 Mpx) one split = store+load of 4+8+4 B/px twice ~= 117 MB of traffic, ~2-3 ms at ~50 GB/s, plus a
  cross-driver fence (section 2). A shape B pass with 28 draws split per draw would cost tens of ms: not viable.
- **Render pass: yes, the smallest sane unit.** Between passes the attachments already go through memory (store /
  load in the guest's own descriptor), so a whole pass on Smelt adds no traffic of its own, only ordering (fence)
  between passes of different drivers. Memoryless attachments stay inside Smelt's pass.
- **Command buffer**: same as pass plus fewer fence hand-offs; the decoder already works per command buffer, so this is
  the simplest place to choose. But one bad pipeline sends the whole buffer to Vulkan, so shares are lower than per pass.
- **Whole frame**: simplest sync, but section 3 shows 0 % of frames qualify for a long time.
Recommendation: decide **per render pass**, but start with "whole command buffer when all its passes qualify"
because that needs no fence between the two drivers inside a command buffer.

## 2. Sharing memory and ordering
- Our side [meas, MEMSHARE-NOTES 6]: 22.0 PhysmemWrapExtMem over gpu-host's own `MAP_SHARED` memfd mapping works
  (64 KiB test); the GPU does not snoop the CPU caches for us: cache op 13.1 clean before kick, invalidate after fence.
- Vulkan side [code]: imports dma-buf and host pointers, exports dma-buf; surfaces are placed over the memfd as LINEAR
  images. So both drivers can address the same memfd pages; that is the natural meeting point. [guess] the vendor
  Vulkan driver's host-pointer import ends up as the same kind of wrapped PMR.
- Layout: Vulkan textures are OPTIMAL (vendor twiddled/compressed layout, not known to us). **Only linear images and
  buffers can be shared** in step 1: the drawable/IOSurfaces (already linear over guest memory) and MTLBuffers.
  Private textures made by Vulkan cannot be read by Smelt; a pass that samples one must stay on Vulkan, or the
  texture must be created by whichever driver will use it (later step).
- Caches: Vulkan's shared type is host-cached (M2V_SHARED_COHERENT=0 in M0). Each driver must clean/invalidate
  around its own jobs; GPU-to-GPU hand-off between two contexts additionally needs the GPU cache flush at the end of
  each job (the firmware does this at job end for ours [guess]) .
- Ordering: two pvrsrv connections = two firmware contexts, no shared queue. Simplest correct rule [guess]: the CPU
  waits for the other driver's last fence before kicking (Smelt's fence wait was 0.5 ms [meas]; Vulkan: the existing
  sync-file fd). Better later: export a sync-file from Vulkan (`VK_KHR_external_semaphore_fd`, SYNC_FD) and pass it
  as Smelt's input fence, and the reverse via import; whether the DDK's fence fds are interchangeable: [unknown].

## 3. How many passes would qualify [meas, script `smelt/tools/pass_share.py`]
A pass qualifies if every pipeline bound in it compiles in smelt-shaderc (census.rs; scenario = refusal categories
treated as solved, cumulative). Compiler state at this commit.

frames 1876 (from frame 1245), render passes 18911 (4 without draws), draws 161500, specialised pipelines 302

| scenario (cumulative) | pipelines | passes | % | draws in those passes | % | frames all-Smelt | % |
|---|---|---|---|---|---|---|---|
| today | 0 | 4 | 0.0 | 0 | 0.0 | 0 | 0.0 |
| + matrix + second uniform buffer | 7 | 5 | 0.0 | 4 | 0.0 | 0 | 0.0 |
| + texture sampling | 7 | 5 | 0.0 | 4 | 0.0 | 0 | 0.0 |
| + tile reads | 15 | 5 | 0.0 | 4 | 0.0 | 0 | 0.0 |
| + saturate (unsupported intrinsic call) | 15 | 5 | 0.0 | 4 | 0.0 | 0 | 0.0 |
| + branches, 16/8-bit ints, 16-bit memory (all but "other") | 44 | 170 | 0.9 | 592 | 0.4 | 0 | 0.0 |

After the last scenario, categories still blocking (passes that have it):

| category | passes | % |
|---|---|---|
| vertex: attr * scale + offset (cap22 pending) | 16319 | 86.3 |
| fragment: other | 15214 | 80.5 |
| fragment: no library blob | 1876 | 9.9 |
| vertex: no library blob | 1876 | 9.9 |
| vertex: other | 1876 | 9.9 |
| fragment: extra colour outputs | 253 | 1.3 |
| vertex: depth / point-size output | 184 | 1.0 |
| fragment: point coordinate input | 184 | 1.0 |
| fragment: depth / point-size output | 56 | 0.3 |

Reading: today nothing qualifies (the 4 passes are draw-less). The IOS-SHADER-NEEDS scenarios alone do not move the
pass share, because almost every pass also contains a pipeline with a refusal outside them: the vertex
`attr * scale + offset` form (86 % of passes) and fragment "other" (80 %) dominate. Frames never qualify while the host
present pass (no library blob, ~10 % of passes, one per frame) has no Smelt version. A first run inside iOS makes sense
when the per-pass share is visible (a few %, i.e. one shape-B pass type); re-run this script after each compiler step.

## 3b. Which feature order opens passes [meas, script `smelt/tools/pass_greedy.py`]
The scenarios in section 3 open nothing, because every pass is blocked by several reasons at once. Here every pass
gets all its reasons: the refusals of all its pipelines, named more finely than census.py does (census.py's "other" is split up, and
its intrinsics are named), plus pass reasons:
- attachment shape or format not built;
- colour-0 size not in ATTACH-NOTES 13 `PASS_SIZES` (32, 64, 128, 100x36, 1080x2410);
- drawable of unknown size;
- textures bound;
- the host present pass.
Pass reasons are a model of smelt-cmd as it is written up, not a run [guess].

**Split of "other" [meas]:** "extractvalue from Val(N)" (a struct member read from a value that the
lowering keeps as a plain value) appears in 116 pipelines, 43 % of binds and 80 % of passes. In 105 of 106 specialised functions it comes with a
texture-form refusal, so it is almost surely the struct that a texture sample returns [guess on the cause; code
`compiler/src/lower.rs:895`]. The rest is small: local pointers (alloca), null struct constants, output undef, a local array and insertvalue.

| reason | pipelines | binds | % binds | passes blocked | % passes |
|---|---|---|---|---|---|
| pass: colour-0 size not accepted by smelt-cmd | - | - | - | 14417 | 76.2 |
| pass: 1 texture bound | - | - | - | 13879 | 73.4 |
| fragment: control flow (branches) | 143 | 55160 | 40.7 | 9460 | 50.0 |
| vertex: attribute layout | 194 | 81347 | 60.0 | 7916 | 41.9 |
| fragment: 16/8-bit integers | 120 | 51330 | 37.9 | 7739 | 40.9 |
| fragment: any/all on bool vectors | 116 | 50987 | 37.6 | 7435 | 39.3 |
| fragment: texture sample offset, D2, lod bias | 88 | 49249 | 36.3 | 7303 | 38.6 |
| fragment: texture sample offset, D2, lod level | 7 | 6808 | 5.0 | 6807 | 36.0 |
| fragment: clamp / saturate | 68 | 19780 | 14.6 | 5412 | 28.6 |
| vertex: matrix form not captured | 26 | 13729 | 10.1 | 5239 | 27.7 |
| pass: 2+ textures bound | - | - | - | 4796 | 25.4 |
| fragment: colour attachment input (in-place read) | 99 | 39862 | 29.4 | 4684 | 24.8 |
| pass: colour 0 not created in stream (drawable), size unknown | - | - | - | 4402 | 23.3 |
| fragment: integer / conversion ops | 18 | 4652 | 3.4 | 3156 | 16.7 |
| fragment: fma / fmuladd | 31 | 3296 | 2.4 | 2862 | 15.1 |
| fragment: 16-bit memory | 2 | 10043 | 7.4 | 2730 | 14.4 |
| fragment: texture sample offset, D2, lod bias const | 20 | 2263 | 1.7 | 2013 | 10.6 |
| fragment: intrinsic air.fwidth | 18 | 2875 | 2.1 | 2005 | 10.6 |
| pass: host present pass (source library) | 1 | 1877 | 1.4 | 1877 | 9.9 |
| vertex: output undef / not plain | 1 | 1876 | 1.4 | 1876 | 9.9 |
| vertex: other | 4 | 1834 | 1.4 | 1584 | 8.4 |
| vertex: 16/8-bit integers | 48 | 26461 | 19.5 | 1375 | 7.3 |
| fragment: intrinsic air.dot | 28 | 1874 | 1.4 | 1168 | 6.2 |
| fragment: intrinsic air.mix | 24 | 1709 | 1.3 | 1101 | 5.8 |
| fragment: intrinsic air.fast_sqrt | 22 | 1614 | 1.2 | 1036 | 5.5 |
| fragment: null struct constant | 5 | 6436 | 4.8 | 830 | 4.4 |
| pass: attachment format RG32Float | - | - | - | 545 | 2.9 |
| pass: depth/stencil attachment | - | - | - | 545 | 2.9 |
| fragment: 64-bit integers | 4 | 256 | 0.2 | 256 | 1.4 |
| fragment: GEP index not 32-bit | 4 | 256 | 0.2 | 256 | 1.4 |
| fragment: load/GEP through a local pointer (alloca / threadgroup) | 4 | 256 | 0.2 | 256 | 1.4 |
| fragment: extra colour outputs | 8 | 405 | 0.3 | 253 | 1.3 |
| fragment: point coordinate input | 8 | 449 | 0.3 | 184 | 1.0 |
| vertex: depth / point-size output | 8 | 449 | 0.3 | 184 | 1.0 |
| fragment: intrinsic air.fast_floor | 4 | 229 | 0.2 | 181 | 1.0 |
| pass: attachment format fmt542 | - | - | - | 167 | 0.9 |
| fragment: intrinsic air.fmin | 7 | 146 | 0.1 | 146 | 0.8 |
| fragment: intrinsic air.fast_rsqrt | 10 | 258 | 0.2 | 129 | 0.7 |
| fragment: intrinsic air.rsqrt | 10 | 258 | 0.2 | 129 | 0.7 |
| fragment: texture query, D2, lod -, no coord | 2 | 84 | 0.1 | 84 | 0.4 |
| fragment: depth / point-size output | 4 | 84 | 0.1 | 56 | 0.3 |
| fragment: intrinsic air.fabs | 3 | 41 | 0.0 | 41 | 0.2 |
| fragment: intrinsic air.fract | 1 | 32 | 0.0 | 32 | 0.2 |
| fragment: struct member of a call result (texture sample / intrinsic returning a struct) | 1 | 14 | 0.0 | 14 | 0.1 |
| fragment: insertvalue into a value | 1 | 14 | 0.0 | 14 | 0.1 |
| fragment: local array type | 1 | 14 | 0.0 | 14 | 0.1 |
| pass: attachment format fmt550 | - | - | - | 5 | 0.0 |

**Greedy order.** Each step adds the feature that opens the most passes (ties broken by draws). Where no single feature opens a pass, the
best pair among the 15 most blocking is added; where no pair opens one either, the most blocking feature is added and the row
is marked. Cumulative:

| step | feature added | passes open | % | draws | % | frames all open | % |
|---|---|---|---|---|---|---|---|
| 1 | pass: colour-0 size not accepted by smelt-cmd | 2 | 0.0 | 0 | 0.0 | 0 | 0.0 |
| 2 | pass: colour 0 not created in stream (drawable), size unknown | 4 | 0.0 | 0 | 0.0 | 0 | 0.0 |
| 3 | vertex: matrix form not captured | 5 | 0.0 | 4 | 0.0 | 0 | 0.0 |
| 4 | fragment: 16-bit memory | 27 | 0.1 | 170 | 0.1 | 0 | 0.0 |
| 5 | pass: 1 texture bound + fragment: texture sample offset, D2, lod level | 5711 | 30.2 | 5854 | 3.6 | 0 | 0.0 |
| 6 | pass: host present pass (source library) | 7588 | 40.1 | 7731 | 4.8 | 232 | 12.4 |
|  | (full frames now 232: 232 hold nothing but the present pass; passes per full frame {1: 232}) |  |  |  |  |  |  |
| 7 | fragment: fma / fmuladd | 8668 | 45.8 | 9403 | 5.8 | 232 | 12.4 |
| 8 | fragment: control flow (branches) | 9416 | 49.8 | 10891 | 6.7 | 232 | 12.4 |
| 9 | fragment: colour attachment input (in-place read) | 9661 | 51.1 | 11564 | 7.2 | 232 | 12.4 |
| 10 | vertex: attribute layout | 9814 | 51.9 | 12477 | 7.7 | 232 | 12.4 |
| 11 | pass: 2+ textures bound | 9826 | 52.0 | 12545 | 7.8 | 232 | 12.4 |
| 12 | vertex: other | 10261 | 54.3 | 13796 | 8.5 | 232 | 12.4 |
| 13 | fragment: texture sample offset, D2, lod bias const | 10265 | 54.3 | 13800 | 8.5 | 232 | 12.4 |
| 14 | fragment: clamp / saturate | 10562 | 55.8 | 14097 | 8.7 | 232 | 12.4 |
| 15 | fragment: intrinsic air.fwidth | 10715 | 56.7 | 14556 | 9.0 | 232 | 12.4 |
| 16 | fragment: intrinsic air.dot + fragment: intrinsic air.mix | 10845 | 57.3 | 14686 | 9.1 | 232 | 12.4 |
| 17 | fragment: 16/8-bit integers (opens nothing alone: most blocking) | 10845 | 57.3 | 14686 | 9.1 | 232 | 12.4 |
| 18 | fragment: any/all on bool vectors + fragment: texture sample offset, D2, lod bias | 13111 | 69.3 | 26098 | 16.2 | 234 | 12.5 |
| 19 | fragment: integer / conversion ops | 15047 | 79.6 | 37867 | 23.4 | 286 | 15.2 |
| 20 | vertex: output undef / not plain | 16741 | 88.5 | 84667 | 52.4 | 1217 | 64.8 |
| 21 | fragment: intrinsic air.fast_sqrt | 17278 | 91.4 | 92362 | 57.2 | 1264 | 67.3 |
| 22 | fragment: extra colour outputs | 17307 | 91.5 | 93048 | 57.6 | 1264 | 67.3 |
| 23 | fragment: intrinsic air.fmin | 17314 | 91.6 | 93606 | 58.0 | 1266 | 67.4 |
| 24 | fragment: intrinsic air.fabs | 17323 | 91.6 | 93739 | 58.0 | 1268 | 67.6 |
| 25 | pass: attachment format fmt550 | 17328 | 91.6 | 93754 | 58.1 | 1268 | 67.6 |

**Rerun after fcb7906 (780x1740 accepted) and the compiler as of 5bf4e81**: the table above is that rerun (sizes are now read from smelt-cmd `passes.rs` PASS_SIZES, `size.rs` OPTIMAL_CAPTURED and USC_LINEAR_08). Earlier order (d026d34..8a190e0) had the present at step 6 too.
**Why full frames stop at 12.4 % [meas]:** all 232 open frames hold nothing but the present pass: they are idle frames where iOS redrew nothing. No frame with iOS content opens before its own passes do.

Reading [meas]:
- Steps 1-5 are cheap and open almost nothing.
- **Step 6, the host present pass, opens 10.8 % of passes and the first full frames.** It is 1 pipeline, 1 draw, once per frame.
- **The big jump is step 10: struct member + sample with lod level, to 48 % of passes but 7 % of draws.** It needs step 7 (`attr*scale+offset`) and
  textures (step 5) first. These are single-draw passes of one pipeline: a downsample/blur chain [guess from the shape].
- Draws stay low until the main shader pair opens. That takes branches, any/all, 8/16-bit integers, lod-bias sampling,
  in-place reads and the vertex "output undef" (steps 16-19). Only then do draws pass 50 % and frames 65 %.
- The step-1 size rule never decides alone: every size-blocked pass also has shader reasons.

Smallest pipeline sets (greedy cover, pass-level reasons assumed solved; "host present" pipelines included):

- 1 % of passes: 1 pipelines open 5679 passes: 020335d65f
  - 020335d65f: fragment: texture sample offset, D2, lod level
- 5 % of passes: 1 pipelines open 5679 passes: 020335d65f
  - 020335d65f: fragment: texture sample offset, D2, lod level
- 25 % of passes: 1 pipelines open 5679 passes: 020335d65f
  - 020335d65f: fragment: texture sample offset, D2, lod level

So for a first 1 %, 5 % and 25 % of passes, the answer is one pipeline: **020335d65f** (hash = sha256 of its key in pass_greedy.py,
first 10 hex digits). Alone it covers 5,679 passes (30 %), because each of those passes holds only it. It still needs vertex
`attr*scale+offset` (cap22), sample with lod level, the struct member, and the pass reasons (1 texture, its target size).

**Rerun 2026-12-17 19:15 (compiler d966832: 7 pipelines accepted, 1.0 % of binds; sizes ade6ff9; pass_greedy now passes census.py's vertex formats, CENSUS_VFMT) [meas]:**
- Open today: 0 passes when pass reasons count. 5 passes (4 draws) have every pipeline accepted.
- Shortest feature lists (greedy over the reason sets of passes):
  - 10 % and 30 %: 3 features (sampling in the blur fragment, 1 bound texture, colour-0 size) give 30.1 % of passes but 3.5 % of draws.
  - 50 %: 9 features give 58.8 % of passes and 7.6 % of draws. The 9: those three, plus the present pass, fma, clamp/saturate, branches, any/all, 8/16-bit ints.
- Pipelines that alone complete the most passes, once every other pipeline in the pass is accepted:
  - 020335d65f, variable blur downsample: 30.0 %. Its refusal is a 2-component varying, since only float4 is captured.
  - 2bba8eacee, host present: 9.9 %.
  - 505d43e5bc and 01475ff319, the main fixed pair: 7.3 % and 6.3 %, but each needs 4 features.
  - a1009610b5 and 1b92785ec7, downsample 8 / 4: 2.8 % and 2.5 %, fma only.
  - 8683de7acf, clamp downsample: 1.6 %, clamp only.

## 3c. The present pass [meas + code]
- Measured: 1,877 passes, one per frame (9.9 % of passes), 1 draw each, 1 texture bound. Colour 0 is RGBA8Unorm 780x1740,
  private, load dontCare, store store. No depth, no blending. The library comes from source, so there is no blob in the recording.
- Code: the functions are reims-vgpu's own `displayPresentVertex` / `displayPresentFragment`
  (`reims-vgpu-vulkan/src/gpu/shaders.metal:19-36`, `core/display/pipeline.rs:13-18`); iDroid's code, not Apple's.
  - Vertex: position (float4) and texture coordinate (float2) are read from two constant buffers indexed by `vertex_id`;
    there are no vertex attributes.
  - Fragment: one 2D sample, normalized coordinates, clamp to edge, linear filter, implicit lod, output = the sample.
  - A second variant with a gamma table (1D-array texture) and a colour matrix exists (same file, :72). It was not bound in run1 [meas: 1 pipeline only].
- What a Smelt version needs:
  - buffer loads indexed by `vertex_id` in the vertex stage;
  - one linear clamped 2D sample;
  - an RGBA8 single target at 780x1740 (not in PASS_SIZES; optimal tile words for that size not captured);
  - the guest frame's texture readable by our GPU context: it is an IOSurface over the memfd, so linear and shareable (section 2).
- Because it is host code, Smelt can carry a hand-built version (fixed USC/PDS program), with no compiler needed. **This is
  the cheapest way to have full frames counted at all.** Without it no frame is all-Smelt.

## 3d. Smelt's own present pass (offline build plan, 2026-12-17)
**Reference [code]:** reims-vgpu `graphics/sink.rs:592-598, 1185-1210`. It is a triangle strip of 4 vertices with fixed
positions (-1,-1)(-1,1)(1,-1)(1,1) and texture coordinates (0,1)(0,0)(1,1)(1,0), from two vertex buffers (index 0 float4, index 1 float2).
The region comes from the viewport and scissor; it binds one fragment texture and has no blending. The sampler is linear, clamp to edge, normalized.

**Ours (written for Smelt, nothing copied).** Each piece and its state:
| Piece | What | Status |
|---|---|---|
| vertex | a normal vertex buffer, interleaved (x, y, z, w, u, v) per corner; 6 corners = two triangles (no strip needed); move-only program: attribute 0 -> position, attribute 1 -> one varying | "R4 drew nothing" is explained (VERTEX-NOTES 9-10.2): the patched word `8220253a` writes dst 2 (z), not w, so w stayed unwritten. It is not a fault of the move-only form. The proven path is the ccown6 one (7/7 PASS): compiler varyings in rawtri-form inputs, checked by ptrcheck.py and mkvary.py, with fetch rule V1' (pos R0-R3, uv from R4, TARGET4-NOTES 10) and output dst slots per VERTEX-NOTES 10.1 |
| assumption | the host's two `constant` arrays read by `vertex_id` hold exactly the 4 corners in strip order, so 4 vertex-buffer entries give the same vertices [code, sink.rs]; the second (gamma) fragment variant is not covered | |
| fragment | plain sample of the varying to the output: sample group `b388303e` (`sample::encode`, Form coord Varying, lod None, use Output, 1 texture), then tile write and end (SAMPLE-NOTES 5) | form measured blind 8/8 (cap23) |
| texture state | `texstate::guest_linear_image(.., Format::Rgba8 or Bgra8, "rgba", pitch)` in TextureStateHeap; sampler `texstate::sampler` linear, clamp | linear image, linear filter (t08), clamp (t09-t12) measured; guest-memory texture runs g1-g3 PASS (32x32) |
| target | RGBA8Unorm 780x1740, single colour, dontCare/store, optimal or linear | accepted in size.rs since fcb7906 (blind word for word) |
| draw | strip of 4 through `draws::layout_ext` | strips: [not captured; fallback: 6 vertices as two triangles, same result] |

**RGBA8 vs BGRA8** [read from smelt-cmd and the notes]:
- Render target, measured on s07 and s12 (TARGET-NOTES 6, held-out s12 right):
  - 3D +0xf8: bit 17 (RGBA8) becomes bit 11 (BGRA8);
  - target state +0: bit 7 becomes bit 13, and +0x10 = 0x100 for BGRA8;
  - FBC entry +0x04 bit 18 is set only for RGBA8 (build.rs:202-210, 321-329, 488).
- Shader side: the tile-write word is the same for both formats (`800076aa` / `8012686a`, ATTACH-NOTES 2). Pass formats share one code, 0x0080 (passes.rs:34).
- Sampled texture: BGRA8 has its own format code and channel map (t04, texstate `Format::Bgra8`); the fragment words stay the same.
- What no capture proves: RGBA8 at 780x1740 *optimal* with a textured draw (capsz had no texture), and an RGBA8 FBC entry at that size. Captures to ask for, at most 4, and only after ccown6 under the standing rules:
  (1) vendor textured quad 780x1740 RGBA8 optimal, linear filter, clamp, linear source;
  (2) the same with a BGRA8 target;
  (3) the same at 32x32 RGBA8 as the control;
  (4) a 4-vertex triangle strip of (1) (strip VDM words).

**Example `phone_present` (prepared as a plan; not built).** The platform layer has no texture binding yet; ae16bf2dca0d1639a is joining it.
`platform/` belongs to that agent, so the example waits for the join. It will be a copy of phone_tri's frame:
- a MAP_SHARED memfd source holding `present_ref.py picture SW SH` (wrapped with 22.0, clean 13.1 op 1);
- a memfd target TW x TH RGBA8, linear so the CPU can read it;
- the pass above;
- then every pixel checked with `present_ref.py check` (1:1 needs `--tol 0`, scaled needs `--tol 2`);
- `--dry` (Mac: build everything, no device), and `--dump DIR` writing a rawtri-form `tri.cmd`/`tri_va.bin` so that `pvr/tools/ptrcheck.py DIR` checks the PDS/USC pointers before any run.
- Tool, ready and tested: `smelt/tools/present_ref.py` (selftest: picture asymmetric under flip, turn and R/B swap; 1:1 reference is an exact copy).

**Run list (proposal, standing rules, iOS off, stop on a hang; small sizes first):**
1. `phone_present --dry --dump d32` on the Mac, then `ptrcheck.py d32`; the same for 780x1740.
2. 32x32 target, 32x32 source (1:1), tol 0.
3. 32x32 target, 13x9 source (scaled, linear filter), tol 2.
4. 780x1740 linear target, 780x1740 source (1:1), tol 0.
5. 780x1740 linear target, 390x870 source (scaled), tol 2.
6. 780x1740 BGRA8 source, RGBA8 target (1:1), tol 0.
7. Only after captures (1) and (2): 780x1740 optimal target, read back by the copy job, tol 0.

## 3e. 8/16-bit integer operations by operation [meas, script `smelt/tools/int_ops.py`]
Every specialised function was dumped with airdump (IR stays in the scratchpad). An instruction counts when its result or an operand is
i8/i16, or when an operand comes from such an instruction. Binds and passes are those of the pipelines that contain the operation
(UI part, from frame 1245). Sources: literal = a number or a constant cN; argument = stage input; buffer load = value of a load;
computed = anything else.

vertex stage: binds 135490, passes 18911

| operation | functions | pipelines | binds | % | passes | % | instructions | operand sources (instructions) |
|---|---|---|---|---|---|---|---|---|
| shift | 3 | 4 | 6276 | 4.6 | 645 | 3.4 | 3 | argument 3, literal 3 |
| mask | 15 | 38 | 7637 | 5.6 | 1148 | 6.1 | 23 | computed 13, literal 11, argument 10 |
| add | 1 | 1 | 10 | 0.0 | 10 | 0.1 | 1 | argument 1, literal 1 |
| multiply | 0 | 0 | 0 | 0.0 | 0 | 0.0 | 0 | - |
| compare | 15 | 37 | 1445 | 1.1 | 545 | 2.9 | 52 | literal 52, computed 26, argument 23, buffer load 3 |
| convert | 11 | 20 | 6696 | 4.9 | 837 | 4.4 | 12 | computed 11, buffer load 1 |
| bit reinterpret | 0 | 0 | 0 | 0.0 | 0 | 0.0 | 0 | - |
| extract/insert | 2 | 3 | 155 | 0.1 | 97 | 0.5 | 6 | literal 6, buffer load 4, computed 4 |
| 8/16-bit load | 3 | 4 | 165 | 0.1 | 97 | 0.5 | 9 | literal 9, computed 9 |
| store | 0 | 0 | 0 | 0.0 | 0 | 0.0 | 0 | - |
| select/phi | 15 | 37 | 1445 | 1.1 | 545 | 2.9 | 19 | computed 19, buffer load 1, literal 1 |
| min/max/other call | 2 | 2 | 20 | 0.0 | 10 | 0.1 | 2 | buffer load 2 |

fragment stage: binds 135490, passes 18911

| operation | functions | pipelines | binds | % | passes | % | instructions | operand sources (instructions) |
|---|---|---|---|---|---|---|---|---|
| shift | 28 | 29 | 11415 | 8.4 | 4347 | 23.0 | 155 | literal 155, computed 155 |
| mask | 39 | 44 | 6924 | 5.1 | 3293 | 17.4 | 91 | computed 91, literal 89 |
| add | 5 | 5 | 320 | 0.2 | 304 | 1.6 | 5 | literal 5, computed 5 |
| multiply | 0 | 0 | 0 | 0.0 | 0 | 0.0 | 0 | - |
| compare | 193 | 206 | 82917 | 61.2 | 8714 | 46.1 | 534 | literal 534, computed 76, buffer load 10 |
| convert | 37 | 42 | 16591 | 12.2 | 5541 | 29.3 | 183 | computed 157, buffer load 26 |
| bit reinterpret | 57 | 62 | 13192 | 9.7 | 5191 | 27.4 | 152 | computed 152, literal 78 |
| extract/insert | 45 | 47 | 24250 | 17.9 | 5317 | 28.1 | 182 | computed 182, literal 170 |
| 8/16-bit load | 30 | 35 | 14615 | 10.8 | 5111 | 27.0 | 38 | literal 38, computed 38 |
| store | 0 | 0 | 0 | 0.0 | 0 | 0.0 | 0 | - |
| select/phi | 43 | 52 | 9522 | 7.0 | 4965 | 26.3 | 88 | computed 88, literal 42, buffer load 2 |
| min/max/other call | 195 | 205 | 80705 | 59.6 | 8536 | 45.1 | 470 | computed 451, literal 19, buffer load 2 |

Reading:
- **Folding first:** 448 of the 534 fragment compares are `icmp ne <N x i8> cN, zeroinitializer`, a constant vector against zero. They feed the
  any/all calls (min/max/other row, 59.6 % of binds). Both sides are constants, so specialisation/SCCP should fold them away before
  selection. That is a compiler fix with no new hardware form [guess: why they are not folded today].
- **Real register forms:** in the fragment stage, i16 shifts and masks of computed values by literals (155 / 91 instructions, 23 % / 17 % of passes), conversions
  (zext/trunc of computed values, 29 % of passes), half-to-i16 bit reinterpret (27 %), and 8/16-bit buffer loads (27 %). In the vertex stage, masks,
  shifts and conversions of attributes (about 5 % of binds).
- **Never used by iOS in run1:** multiply (both stages), store of 8/16-bit values; in the vertex stage also bit reinterpret.
  add is almost absent (5 fragment functions, 1 vertex function).

## 4. Proposed first step (small, switchable, cannot break iOS) [proposal]
Step 0, **shadow mode, no picture from Smelt reaches the screen**:
- Switch: `SMELT_SHADOW=1` via gpu-host `--env` (off = unset = no Smelt code runs, no library loaded).
- Files (checked, see section 0): metal2vulkan `render.rs:1322` (`new_render_pipeline_state`): ask Smelt's compiler too, record accept/refuse per
  pipeline (log only). reims-vgpu `decode/cmdbuf.rs` at `render_encoder` (4556) to note the pass, after `commit` (1126): for a pass whose pipelines all were accepted,
  record the pass (descriptor, draws, bound buffers) and replay it on Smelt **into Smelt's own private target**
  after the Vulkan command buffer completed, never into guest memory. As a git patch in `gpu/patches/` (iDroid's way).
- Comparison: read back the Vulkan pass's colour 0 (a copy to a host-visible buffer, `readback.rs`) and Smelt's
  target; compare per channel with a tolerance (e.g. 2/255 for BGRA8, relative 1e-3 for RGBA16F), log counts only
  (no pictures in git). Sample one pass in N to keep cost low.
- Fallback: any Smelt error, refusal or fence timeout (5 ms limit as in our tools) turns Smelt off for the rest of the
  boot (sticky flag) and logs once; Vulkan's result is always the one used, so iOS is never affected. A GPU hang in our
  context: the firmware resets that context [guess]; Vulkan's context should survive, which step 0 itself measures.
- Order of the first passes to shadow (section 3b): first the present pass (hand-built), then the single-pipeline passes of
  020335d65f.
- Step 1 (only after step 0 shows zero mismatches): let Smelt write the real attachment for whole command buffers
  that qualify, with the CPU-wait ordering of section 2, same sticky fallback.
Needs from iDroid: one patch in metal2vulkan, one in reims-vgpu, `--env` use only; nothing in ikernel or the guest.

## State at handover 2026-12-17 (present path)

Data: everything below lives in /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17 (see /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/INDEX.md). Before the tests, run `. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh`.
Tests skip when their data variable is unset.

**Works (checked on the Mac, cargo tests):**
- smelt-cmd present_job (src/present.rs) assembles the textured present input from our own parts:
  build.rs, fixed::all_blocks, size, the draw block from layout_prog_opt, the draw state, the state record,
  and the texture-state indices at 0x8000020c00. Only blocks named "(capture)" are vendor.
  - tests/present_job_local.rs compares it with a reference dump, per buffer, using the PRESENT_* variables.
  - The optional Fetch (vertex buffer) variant needs PRESENT_VS_JSON=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/vtex/vp_tex.json and supports stride 32 and 3 vertices only.
- term_extent (consts+0x194) now comes from draws.rs.
- RGBA16F sizes: tests/rgba16f_sizes.rs.
- phone_present --input DIR / --pattern 2 (platform pvrpresent::use_assembled):
  - takes an assembled input; the texture comes from the memfd;
  - drops the PM meta page 0xfa00002000;
  - refuses buffers in 0x8040000000..0x8080000000 other than the texture.
- On the Mac, the dump of the wt input fed through --input reproduces wt word for word.

**Seen once, or only fitted:**
- On the phone, the vertex-buffer input (vb_32x32) drew nothing under phone_present (all 0xdeadbeef). The cause is NOT known.
- Best candidate: the vertex buffer placed inside the import window, which is now refused.
- vb_rawtex was invalid (no PM meta page); pvrpresent::dump now adds that page.

**Refused, by name:**
- RGBA16F: the SPM +0x20 word at sizes other than 32x32 optimal, and any run without force
  (half clear, 8-byte readback, PDS data +0x88 differs from cap28).

**Next steps (phone; each needs the user's yes, iOS off, no /Users/ecemnurerdem/idroid-build/PHONE-STOP):**
1. `sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/sep/sepA.sh`: rawtex with the vertex buffer at 0x8000373000.
   - The input is frozen in sep/A; verify with `shasum -c /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/sep/A/input.sha256`.
   - A pass means the vertex buffer and the shaders are fine, and the fault is in phone_present.
2. If A passes, run `sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/sep/sepF.sh`: phone_present --input on sep/A_asm, using binF/phone_present.
   - Exit codes: 0 = ok, 2 = only the picture is wrong, 1 = anything else.
3. If A fails, run `sh /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/vbtex2/vbtex2.sh` instead: it tests the vertex program form.

**Result (2026-12-17 20:51):** step 1 (sepA) and step 3 (vbtex2) ran: both draw nothing (0 of 1024 pixels, no fault, no hang). So neither the
import window nor the PM meta page is the cause, and the statement "best candidate" above is out of date. sepF was not run. Continue with
`HANDOVER.md` section 5 and `pvr/TARGET4-NOTES.md` 14.2; do not rerun these inputs.
- Known failure: smelt-cmd draw_tri (draw_32_equals_tri: 334 vs 330 packets; draw_matches_phone_version). It has failed since 6efee4f
  (SPM buffer allocated at layout.spm); it passes at 174bd89. Not yet fixed. Details are in /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/INDEX.md.

## 2026-12-18: guest memory without the copy, and the present host (offline, fakes only)
- `platform/src/guestmem.rs` `GuestMem`: each guest allocation (buffer, linear image/IOSurface: offset+len in
  `idroid-surfaces`) wrapped once with 22.0 (`KmdWrapper` = smelt-kmd `wrap_host`, `WRAP_FLAGS`), GPU VA cached by
  guest id, shared wraps refcounted, unwrapped + VA freed on `release` (caller: only after the job's fences). Sub-page
  offsets kept in the VA. Refuses with a reason: empty, outside the memfd, twiddled/tiled/compressed, bad pitch,
  partial overlap with another wrap, id reused for another range, no VA, wrap error. Caches stay with the executor.
- `platform/src/present_host.rs` `PresentHost`: per surface a bound target (memfd linear RGBA8 = proven present job
  target; or AHardwareBuffer dma-buf via 11.0, linear modifier only), present = import source IOSurface + submit
  present job + fence handoff: `CpuWaited` within gpu-host's 50 ms, else frame dropped and target kept busy;
  `SyncFile` only if the device can export one (not decoded, default none).
- Needs phone runs: `KmdWrapper` over the real `idroid-surfaces` mapping inside gpu-host; 11.0 dma-buf import of an
  AHB (never run; AHB stride/modifier/compression unknown); pvr_sync fence -> sync_file export; wiring `Job` to
  smelt-cmd's present job and to `idroid-display`. Not wired into pvrexec.rs/hybrid.rs (other agents' files).

## 2026-12-18: synchronisation layer (platform/src/sync.rs)

`Tracker` keeps per resource the last writer and readers since (our jobs and Vulkan's opaque fences); a pass
waits on RAW/WAR/WAW deps, untracked resources are skipped (Metal's hazard tracking). `Sync` waits Vulkan deps
through a hybrid-provided CPU callback, and finishes our jobs under `Limits` (default 5 ms after the kick,
20 ms in total, configurable). A hang (late, never, or failed fence) poisons the layer, runs the executor's
cleanup once (device poisoned, nothing freed, fence leaked, mappings kept) and every later call answers
`SyncError::FallBack`: Vulkan for the rest of the session. Unit-tested with fakes; not yet wired into
hybrid.rs/pvrexec.rs, and the limits are not yet checked against real kicks on the phone.

## 2026-12-18: step (c), a real render-server pass planned offline (platform `plan_ios`)

- **No queue-33 pass of run1 is made of the drawable variant alone** (`fixed_vert_lph_spc` + `fixed_frag_lph_cph`,
  c0 BGRA8 premul blend, c1 RGBA16Float, c2 R32Float; 18,189 binds). Every pass that holds it has other draws:
  most often 1 of 12 or 1 of 4 draws (frames from 1245). Taken: frame 1245, encoder 44446: 780x1740, c0 load + store,
  c1/c2 not stored, 16 indexed draws (u16, 6 or 54 indices). Its draw 13 is the only drawable one (6 indices,
  4 vertices, scissor 448,800,64,96, an A8 89x43 texture + a 32x32 BGRA8 one, one linear sampler, fragment
  buffers 1/2/5, vertex buffers 1/2/3, all in one 256 KiB buffer).
- **Test** (`platform/tests/ios_rings.rs`): a private fixture (scratchpad `hybrid/`, made from run1 by a scratchpad
  extractor; never in git) is sent as wire messages through core's decoder on `PvrPlatform` (library by
  LIBRARY_FROM_REGION, pipelines with their constants and vertex descriptors, 3-target pass, indexed draws).
  Draw 13 alone is accepted and its planned job equals the prediction frozen before the code (SHA-256 `6678c72a...`);
  draws 0 + 13 are refused naming draw 0's pipeline (not in the iOS table: c0 blend off). Without the fixture the
  tests print SKIP.
- **Platform**: function constants, vertex descriptors and blending kept on pipelines; samplers (filters),
  fragment textures, indexed draws and colour attachments 1-7 recorded; RGBA16Float / R32Float / A8 textures kept
  and described (`caps::kept_bpp`). `pvrexec::plan_ios(list, &IosTable)` plans; it builds and runs nothing.
- **Placeholders**: programs are `TODO(a)` (our vertex program, the specialised fragment compile); the pass blocks
  are `TODO(b)`: `passes::ios_pass` takes 32x32 + c0 clear only, this pass is 780x1740 with c0 load. Left out of the
  wire: the queue's fence pair, texture pixels, and c0 is a plain texture (the recording's is a surface view).

## 2026-12-18: vendor compiler over the whole recording; program cache
- All queue-33 render pipelines of run1 (since frame 1245; 268 distinct full descriptors = census's 262 split by blend
  factors/write masks; 131,857 binds) through metal2vulkan (runtime-floor profile) with their function constants,
  vertex descriptors and colour/blend state: 216 convert (119,199 binds = 90.4 %), every SPIR-V passes NDK spirv-val
  vulkan1.2 (432 modules). 52 refused, all on attachment formats of the floor profile, not shaders: A2R10G10B10 colour
  (50) and R32Float blend (2). The phone's real format support decides those. p000 equals the phone-PASS fixed3 bytes.
  Outputs private in $PVRSP/vcomp/all (jobs.tsv, results.tsv, val.tsv, out/); driver m2vws/drv/src/bin/drvall.rs.
- platform/src/progcache.rs: ProgramKey (library hash, functions, constants, vertex layout, colour formats/blend,
  depth/stencil, samples) -> opaque vendor handle (VendorCompiler trait, for hybrid), SPIR-V from SpirvSource
  (metal2vulkan), on-disk index dir/index.txt + <id>.<stage>.spv; refusals remembered. 6 unit tests with fakes.

## 2026-12-18: hook wired to plan_ios, programs adapter, Android build of hybrid-lib (offline)

- `platform/src/hybrid.rs` `SmeltOffload::ios(bridge, IosTable, VendorCompiler, IosGpu, Limits)`: offered pass ->
  bridge `CommandList` -> `plan_ios` -> `pvrexec::ios_buildable` -> `VendorCompiler::programs(ProgKey)` per draw ->
  `IosGpu::layout` -> `passes::ios_pass` -> `IosGpu::kick` under `sync::Sync` (Limits; a hang poisons and runs the
  GPU side's `poison_keep`, = `PvrExecutor::poison_keep`) -> `pixels`. `Step::Refuse` declines (not ours),
  `Step::Fault`/hang is `Err` (hook off for the session). An accepted plan is no longer an error (`over_plan` removed).
- Refused with reasons for now: c0 load and A8 fragment textures (`ios_buildable`, being measured), c0 clear word
  other than 0 (BGRA8 word order vs `clear_abgr` not pinned). The run1 fixture's draw 13 is refused by c0 load
  (asserted in tests/ios_rings.rs; the frozen prediction is unchanged).
- TODO(a) adapter: `ProgKey` (vertex, fragment, colours) until platform/src/progcache.rs lands; `VulkanCompiler`
  refuses. **Measurement missing**: in a captrim2v job (vcomp out/m2v_fixed.va*, PASS 02:21), which VA ranges hold
  the vertex/fragment USC code and their PDS programs, and whether those words run unchanged at our addresses
  (one phone run with them relocated into our job). `VK_KHR_pipeline_binary` is no help: feature=0 on the device.
- `PvrExecutor` as `IosGpu` refuses at `layout`: assembling `IosBlock`s + places/ISPA words into a job is not built.
- Android: `iDroid/gpu/env.sh` finds NDK 29 in ~/dev/env/android-sdk, ~/Android/sdk (this Mac) or
  ~/Library/Android/sdk unless ANDROID_NDK is set. hybrid-lib builds for aarch64-linux-android (soname
  libreims_vgpu.so, 161 MB with line tables; kept at platform/hybrid-lib/target/aarch64-linux-android/release/).
  reims-vgpu-vulkan's own tests do not build on this Mac (Metal toolchain missing; no download).

## 2026-12-18: gap (c), the iOS GPU side (platform `iosgpu.rs`), offline

- `iosgpu::IosBase`: the only iOS-layout job that ran (pm4 rawtex input, `$PVRSP/ios3pm/pm4`, read at run time) as the
  base our blocks go over. Places `IosPlaces::rawtex_pm4()`, the 37 input words read from the base at them, ISPA from
  pm2's slot 0x8000397128 (bit 25 cleared). `assemble` writes `ios_pass` blocks + the caller's opaque program ranges,
  refusing any block outside the base's buffers or overlapping another. `IosExec<K: Kicker>` implements hybrid's
  `IosGpu`; `ReplayKicker` = `PvrExecutor::run_replay` (synchronous: its fence is decided, a hang maps to TimedOut so
  `Sync` poisons and runs `poison_keep`); `PvrExecutor::target_bytes` reads c0. Not wired into hybrid.rs (no edit there).
- Refused with reasons: target size / draw count other than the base's (32x32, one draw), and at the kick the job's
  own data (vertex/index/fragment buffers, textures: where the vendor programs' PDS DMAs read them is not measured),
  unless `base_data_is_the_jobs` (a replay of the base's own draw). guestmem is not used yet (only the target is
  wrapped, by run_replay).
- Tests: `ios_rings::ios_draw13_job_words_against_ios_pass_and_pm4`: ios_pass with pm4's arguments assembled into
  the base changes 0 of 69 words; run1 draw 13 is refused by `layout` (780x1740); its 780x1740 blocks with the base's
  places and fake programs assemble (70 words, 7 differ from pm4) and read back word for word. 5 unit tests with a
  fake kicker: signalled -> pixels, timed out / failed -> poison once, hung -> layout faults, outside/overlap refused.
- Note: `cargo test` without `--features hybrid` fails right now in reims-vgpu-vulkan (`crate::offload` used in
  rt_platform/library.rs outside the feature): the bridge agent's in-progress edit, not this change.

## 2026-12-18: gap (a) bridged: the hook's recorded pass as the CommandList; refusal counter (offline)

- **reims** (patch `offload-the-render-encoder-records-the-offered-pass-.patch`, iDroid smelt-hybrid ba1a6fc): the
  offer used to go to the executor at `renderCommandEncoderWithDescriptor:`, before any draw. Now `offer_recorded`
  takes the pass there, the encoder records each command core sends (`rt_platform/offload_rec.rs`) and
  `endEncoding` hands `PassView::record` (`offload::PassRecord`: attachments, pipeline facts with the library's
  SHA-256 hashed at `newLibraryWithData:`, function names + constants, vertex layout, colours/blends; buffers read on
  demand; texture descriptors) to the executor (busy or never ended: `Skipped`). Draw batches go one at a time while
  recording. `offload` is always built now (the platform wires it only with `smelt-hybrid`).
- **platform/src/bridge.rs**: `PassRecord` -> `CommandList`, accepting only what m4.rs records; anything else is a
  named refusal (bridge-command/-pipeline/-library/-buffer/-attachment), never a default. Buffers are read last.
- **Test** (tests/ios_rings.rs `the_bridged_record_plans_as_the_decoded_list`): the run1 fixture fed as a
  `PassRecord` gives the same commands and the same `plan_ios` result (accept and refuse) as core's decoder on
  `PvrPlatform`, up to object-id renaming. **Unverified link**: the record is built by the test, not by rt's encoder
  (reims' own tests need the Metal toolchain, missing here); the first shadow run checks it.
- **Refusal counter** (hybrid.rs `Refusals`): per class (bridge/shape classes, `ExecError::name()`, clear-word,
  vendor-compile, layout, kick, pixels, fault, accepted) passes and draws, first detail kept; log summary every
  `SMELT_HYBRID_SUMMARY_S` (30) s; `SMELT_HYBRID_DUMP=<path>`: create `<path>` and the next pass writes
  `<path>.out` (removes `<path>`); the table is logged at a fault. `install()` now runs record bridge -> iOS path
  with an empty IosTable, `VulkanCompiler` (refuses) and no GPU side: declines all, counts why.
- **progcache not used**: `ProgramKey` needs vertex step function/rate per layout, which neither the record nor
  `RenderPipelineData` carries; `ProgKey` stays until they do.
- Follow-up: the queue's fence pair (`waitForFence:`/`updateFence:`) is skipped by the bridge (passes come in commit
  order); other unrecorded commands are classed `bridge-command:<selector>`, shader refusals `Shader <vertex>+<fragment>`;
  the summary (log warn level) starts with `unseen` (hook passes the executor never got: busy or never ended). Tested
  in hybrid.rs: record reaches the executor only at `endEncoding`, a never-ended pass is `Skipped`.
  **Unverified**: `RecBuffer` reads rt's buffer right after `endEncoding`; guest writes until commit, or guest pages
  reims syncs into rt buffers at commit (copied.rs merge), would be missed. Harmless while the table is empty; check
  before index ranges/pixels matter.

## 2026-12-18 vcown v2 in the driver (offline)
- platform/src/vcown.rs: `find` (vendor side: the VDM-stream draw roots of gfxreach.py ported, 28 ranges equal to
  gfxreach on vcomp m2v_fixed) and `place` (pm4 base + vendor draw at its own VAs, PDS shared data moved, background
  DOUT D sources moved, TA +0x18 record repointed, overlapping base buffers dropped, SPM / image-state cuts checked zero).
  hybrid.rs: `VendorPrograms.placed/data_is_the_jobs`, `DumpCompiler` (vendor dump -> find, one key only);
  `IosGpu::layout` takes the programs. iosgpu.rs `IosExec`: places in `layout` (ISPA = vendor state block + 8, pass
  places follow the moved sources), kick lifted only when the job's data is the vendor job's own.
- Test (iosgpu `vcown_v2_job_words_through_the_vendor_draw_path`, $PVRSP inputs): 447488 v2 words equal, 0 differ,
  0 unmapped, via DumpCompiler -> IosExec::layout -> ios_pass -> fake kicker.
- Still refused / one dump only: any vendor dump whose buffer list is not vcomp's (`VCOMP_BUFS`): which buffers to
  bring, vendor background slots (+0xb0/+0xc0), vendor TA record 0x8000020d80, 0xda0001f080. Guest data not placed.
- **Needs a phone run**: reading the vendor job's GPU memory from inside gpu-host after Vulkan's job (VulkanCompiler
  still refuses); the 2x2 texture page missing from the dump (test synthesises it as mkvcown did); a second vendor
  capture with shifted allocation to generalise the one-dump rules; a kick of this snapshot through ReplayKicker.

## 2026-12-18: COUNT run 1 prepared (hybrid hook, shadow, iOS on; not run)
- Counters: reims patch 3 (iDroid smelt-hybrid, `offload::perf`): commits/s and CPU us per commit,
  copy-in of guest memfd pages to Vulkan copies (MB/s, us/commit), presents/s and interval
  avg/max, hook record ns (encoder thread) and executor ns (bridge + plan); only while the hook is
  on; a log line every `SMELT_HYBRID_PERF_S` s (10). hybrid.rs: bridge/run us per pass in the
  refusal summary.
- Library sha256 27324325b7d683a72067e30621c45424f326676e41e8b10c6c10da51dd533212 (stripped);
  scripts and README in the scratchpad `hybrid/count1/`. Deploy is an APK re-sign (nativeLibraryDir
  is read-only), env via `files/gpu-host.args --env`; scripts kill nothing, require iOS shut down.

## 2026-12-18 vcown: layout rules from vcomp2 (five dumps)
- vcomp + vcomp2 tex0/pad1/pad2/pad5: only 0x80 allocations move. Lifted (checked at run time, else refused):
  buffer list (non-0x80 VAs fixed), state block = draw-state buffer +0x150, TA record at fixed 0x8000020d80 with
  targets +0x1e0/+0x1f0, background slots (PDS data +0xb0/+0xc0) at +0x200/+0x210, 0xda0001f080 = the 0x20000
  vertex-output buffer VA. USC programs and all non-VDM draw words identical across layouts; the only USC words that
  move (0xe000249488..90, an absolute VA) are outside the draw ranges, not placed.
- Texture page: dumped in all four vcomp2 jobs (record at image state +8, 4 texels 0xff2060a0); the NOREAD lines
  0x8000023000/0x8000024000 that remain are other buffers, not the texture. vcomp's own dump still lacks it.
- Still not from a pointer: vcomp 0x800037a000 (v2 carried it; no word in any dump names it) is taken by allocation
  order (first non-zero 0x1000 app buffer); whether the GPU reads it is unknown.
- 2026-12-18 (offline): vcomp 0x800037a000 is the device-address buffer captri pushes (BDA line in each .out; matrix/texcoord/A/B
  at +0/+0x100/+0x200/+0x300). The state buffer (state block - 0x150, DMA source of the shared PDS program) starts with
  the push constants: +0 = BDA - 0x80000000 (shader reads ptr + 0x80000000), in all five dumps. vcown now takes it from
  that pointer (refused otherwise); the allocation-order rule is gone. Test data_buffer_is_the_pushed_bda.
- pad1 is refused: its draw-state buffer 0x80003bb000 starts inside pm4's SPM 0x80003b8000+0x4000. tex0/pad2/pad5
  place through the driver path (tests read $PVRSP, skip if absent); vcown v2 447488 words still equal.

## 2026-12-18 Direct present in replace mode (platform/src/present_route.rs, feature `hybrid`)

- `PresentRoute`: off unless `SMELT_HYBRID=replace`. A drawable our executor drew (recorded with its fence) is
  imported through `GuestMem` (no memfd->Vulkan copy), our fence waited at most 50 ms (`PRESENT_DEADLINE`), then
  `Display::show`. Every refusal (not drawn by us, import refused, fence late, display error) answers
  `Route::Vulkan(reason)` and the caller does today's AHB+fence present. Late fence: drawable busy until it
  signals. Failed fence: poisoned, Vulkan for the rest of the session. Offline tests: fake display, fences late/never/failed.
- Wiring left (hybrid.rs is another agent's): after a replaced pass whose colour target is a drawable,
  `route.drew(surface, Drawable{..}, fence)`; on a Vulkan pass writing it, `route.vulkan_drew(surface)`; in the
  present hook, `if route.present(surface, &mut guestmem, &mut display) == Route::Direct { return }` before the Vulkan present.
- Needs a phone run (not provable offline): (1) a `Display` impl over idroid-display that shows a GPU-written
  memfd range without the AHB copy (gpu-host side; does display accept a non-AHB buffer at all?); (2) that the
  drawable is linear RGBA8 in `idroid-surfaces` (tiled/compressed are refused by GuestMem); (3) cache clean/
  invalidate between our write and the display scan-out; (4) real fence latency vs 50 ms and that a late-fence
  fallback shows the guest copy without tearing; (5) a hang under replace falls back with the UI alive.

## 2026-12-18 — why COUNT run 1's hook was silent; iDroid v0.10
- Cause: gpu-host links libreims_vgpu.so as DT_NEEDED, so our `.init_array` initializer runs before
  gpu-host's `main` parses `--env NAME=VALUE` and `setenv`s it. `offload::install` read no `SMELT_HYBRID`,
  installed Off (first install wins), and nothing else ran: no summaries, perf lines or dump. The `log`
  logger is also not up at load, so even an On install's `warn!` line would be dropped. Symbol export,
  `.init_array` (present, 8 bytes), stripping and the `smelt-hybrid` feature were all fine.
- Fix (hybrid-lib/src/lib.rs): the initializer takes the loader's `argc, argv, envp`, applies gpu-host's
  `--env SMELT_*` pairs itself, then installs, and prints one unconditional stderr line
  `smelt-hybrid: mode=… (lib loaded, N SMELT_ value(s) from --env)`. Rebuilt (NDK 29, nightly-2026-11-03,
  stripped): sha256 3a13d72f…24d4 in count1/SHA256SUMS. A cleaner later fix is gpu-host-side (apply `--env`
  and re-exec, or dlopen the library after parsing).
- count1 scripts: LIBDIR = `pm path`'s dir + /lib/arm64 with a 30 s wait; they never touch PHONE-STOP.
- iDroid v0.10 (smelt-hybrid-v010, local only, worktree ../iDroid-v010wt): #2648 local apply dropped
  (upstream), proc.cpp and series conflicts mechanical; the 3 offload patches apply on v0.10's reims-vgpu
  series (one Cargo.toml feature-list conflict), re-exported. Not built yet.
- v0.10 meaning for Smelt: f3c5dd0 defers secondary render passes to the first draw (no pre-draw restarts) —
  the hook sees fewer, fuller passes, so pass counts drop vs v0.9 baselines; c614361/#1835 lets a pass's
  vertex work overlap the previous pass's fragments (barriers now track texture-only writes) — any pass we
  take must keep those dependencies, and our wait-on-previous sync is stricter than upstream now;
  d70510f merges fills/shares barriers (fewer passes/commands); #2608 exposes Vulkan call wall time and
  coherence ranges (use it for the baseline instead of our perf counters where it overlaps); #2747
  `--trace-pipelines` maps pipeline IDs to shader names (refusal tables by shader); 3823e89 quiets default
  verbose logs (our warn lines still pass); ce8e7bf/78a8b1d change completion wake-ups and hidden-display
  pacing. Rebaseline perf on v0.10 before comparing.

## 2026-12-18: iOS pass plan accepts c0 alone and c0 RGBA8 (count1 refusal table)

- count1's two plan-side blockers: 1 colour attachment (1223 passes) and c0 format 70 (958). 70 = MTLPixelFormatRGBA8Unorm
  (smelt/tools/m0_census.py table; pvrexec RGBA8 = 70, BGRA8 = 80).
- run1 (census.txt) records no render-server pipeline with c0 RGBA8 and no c0-alone pipeline other than TC_vertex (RG8 +
  depth), colorCube (fmt540) and displayPresent: the home passes' pipelines are not in run1, so metal2vulkan's
  vcomp/all results cannot be matched to them; they need a home-screen recording.
- `pvrexec::plan_ios` / `ios_buildable`: c0 BGRA8 or RGBA8, alone or with the c1/c2 layout; anything else refused with the
  reason. smelt-cmd `passes::ios_pass_atts`: the same shapes; c0 alone writes only the blocks pm2 (one BGRA8 c0,
  ran on the phone) confirms word for word (tile mask, EOT descriptor, clear values, bg DMA 1, second DMA word, 0xed word,
  PR program except its SPM words); RGBA8 = BGRA8 pass words (one tile word, store 0x0080 [meas]); c0 LOAD alone refused
  (build_load shape). Tests: smelt-cmd tests/ios_pass_one.rs; platform tests/ios_rings.rs variants of the run1 pass.
- Still blocking these passes live: hybrid.rs `record_bridge` pre-filters c0 != 80 and != 3 attachments (owned by the
  bridge/hybrid agent; relax to 70/80 and 1 or 3); c0 LOAD in the iOS pass is being measured.

## 2026-12-18: count2's blockers through the bridge, stderr summary/perf (offline)
- Record (iDroid smelt-hybrid patch `offload-record-offset-only-buffer-setters-instanced-`, also on smelt-hybrid-v010):
  `RecCmd::{VertexBufferOffset, FragmentBufferOffset, DrawInstanced, DrawIndexedInstanced, DepthStencil{disabled}}`;
  `disabled` = nil or Metal's default descriptor (depth Always, no write, default stencil).
- bridge.rs: offset-only setters rebind the buffer this pass last bound at that index as `SetVertexBuffer`/`SetFragmentBuffer`
  (none bound: `bridge-buffer-offset`); disabled depth-stencil skipped, else `bridge-depth-stencil`; instanced draws with 1
  instance become `Draw`/`DrawIndexed` (smelt's Cmd has no instance count), others `bridge-instances`. m4.rs takes the same
  forms on the decoder path (nil depth-stencil only: PvrPlatform makes no state).
- hybrid.rs: record_bridge shape check now c0 70|80 with 1 or 3 attachments (plan_ios 738d03e gives the finer reasons);
  refusal summary and the perf line print with eprintln (count2 lost the log::warn lines), still every *_S seconds.
- Tests: ios_rings `bridge_count2_commands`, `count2_forms_bridge_as_the_run1_record` (run1 fixture re-expressed in the new forms).
- count1 library now fc415ec6 (previous kept as backup/libreims_vgpu.so.count2-3a13d72f).

## 2026-12-18: vendorgrab — vendor programs from inside gpu-host (platform/src/vendorgrab.rs, offline)
- Option (a) taken: one vendor scratch draw per new pipeline (captrim2v-style), its GPU memory read as pvr/vadump2.c
  does — follow the vendor's own bridge ioctls (0xc0206440: 6.8/6.16/6.31/6.33, vadump2 offsets verbatim) and at
  130.10 read the CPU-readable PMRs (flag 0x10 checked first) -> Snapshot -> vcown::find, cached per ProgKey
  (refusals cached too). (b) rejected: vendor heaps live in the vendor's device context, and find needs the job's
  whole reach, not just the heaps. progcache.rs not used (its key/handle shape differs; a Vec cache suffices).
- Offline: the five vcomp/vcomp2 dumps replayed as ioctl events + PMR reads give byte-identical snapshots and the
  same VendorFound as DumpCompiler; vcown v2 still 447488 words equal.
- Wiring (hybrid.rs owner): `Box::new(crate::vendorgrab::GrabCompiler::new(None))` in place of `VulkanCompiler`
  (refuses identically until a VendorDraw exists).
- Needs the phone: an ioctl interposer inside gpu-host calling IoctlLog::on_call (vendor lib's ioctl -> our hook;
  in-process, not LD_PRELOAD of the whole iDroid), a PmrMem doing mmap(vendor fd, pmr<<12, PROT_READ), and the
  VendorDraw runner (scratch target). Only m2v_fixed's layout passes find; data_is_the_jobs=false, so guest data
  placement is still refused at the kick. Cost: one extra vendor draw + ~MBs of PMR reads per new pipeline.

## 2026-12-18: vcown find() over every scratchpad dump (offline)
Test `vcown::tests::census_over_scratchpad_dumps` runs find() over all 1297 `.va.ta3d` in $PVRSP: 5 accepted (vcomp m2v_fixed,
vcomp2 tex0/pad1/pad2/pad5), 1292 refused, all at the first gate ("vendor memory: not vcomp m2v_fixed's fixed-VA layout").
Only those five are home shaders on the vendor path, and they are one pipeline (fixed_vert_lph_spc + fixed_frag_lph_cph);
vcomp/all holds SPIR-V for 216 pipelines but no GPU dumps. capmix*/capfmt/cap* are vendor-compiled test shaders from other
drivers' layouts, not home shaders. So no field has >=3 dumps with varied values from other home pipelines: find() is not
generalized (no guessed rules). Missing capture: vcomp-style m2v jobs (captrim2v, va att=3) for >=3 further home pipelines
from vcomp/all, chosen to vary one thing each: a textured pipeline (sampler/texture state), one with a larger push/BDA
block, one with a second colour attachment or different varyings count (e.g. by bind count p001, p002, p003).

## 2026-12-18: vendorgrab phone side (platform/src/vgrab_phone.rs, PhoneDraw in vendorgrab.rs; offline-built)
- Interposer: GOT slots (JUMP_SLOT/GLOB_DAT) for `ioctl` in loaded objects under `/vendor/` (or `SMELT_GRAB_LIBS`
  substrings) -> `hook`, which calls libc's `ioctl` (dlsym) with the same args, same return; errno restored after
  logging; bridge calls go to an `IoctlLog` per fd. Installed from `offload::before_device` (iDroid patch
  offload-scratch-draw-…: called just before `rt::Device::new`, only while the hook is on = SMELT_HYBRID set).
  Packed (DT_ANDROID_RELA) GLOB_DAT slots are not patched; JUMP_SLOTs are.
- PmrMem: `FdPmrMem` maps `pmr << 12` PROT_READ only when the 6.8/6.16 flags hold 0x10, munmaps after.
- VendorDraw: iDroid registers per made pipeline a scratch draw (16x16 colour targets, clear/store, 3 vertices,
  wait); `PhoneDraw` matches ProgKey (fn hash/name/constants + colours), arms, draws, takes the one 130.10
  snapshot. 0 or >1 kicks in the window, no slots patched or no live pipeline -> `retry:` refusal, not cached.
- hybrid.rs install: `GrabCompiler::new(phone_draw())` (phone_draw is None unless SMELT_HYBRID set).
- Tests: pass-through (result, errno, args, no callback re-entry) and PmrMem flag refusal (no mmap). count1 .so
  now 27900a21 (previous backup/libreims_vgpu.so.count3-fc415ec6).
- Phone must check: stderr "vendorgrab: N ioctl slot(s) in <lib>" (N>0, which libs); no hang/timeout from the draw on
  the offload thread; snapshot cost (all readable PMRs ever mapped, 6.34 unmaps not followed: stale entries).

## 2026-12-18 vcown find() over eight m2v dumps (vcomp, vcomp2, caphome1)
caphome1 (3 home pipelines, PHONE-RUNS 04:21) against the five vcomp/vcomp2 dumps. Same in all eight: non-0x80 buffer set
(except the USC tail below), pushed BDA at state buffer +0 (all 0x800037a000 in caphome1), vertex-output word, image state.
Generalised (three values each, explained by all eight): state block at its buffer +0x150/+0x160/+0x170 = end of the
shared PDS program's DOUT D source (the fragment PDS data before it grows with the shader); TA record targets and
background slots at state block +0x90/+0xa0/+0xb0/+0xc0 (were +0x1e0.. from the buffer); the 0x11000 USC heap tail
buffer at 0xe00024a000 + 0/0x2000/0x3000 (blurds/afford give the per-pixel program its own buffer at 0xe00024a000; the
moved tail is unreached). New refusal: a draw range outside the heaps and taken buffers. Result: 7 of 8 accepted;
luma refused by name (fragment PDS program at 0xe000245680, below the USC heap window, data at 0xf04000fff0: one dump,
not explained). place() not yet run on blurds/afford (its programs at 0xe00024a000.. may need base mappings).
Census 1300 dumps, 7 accepted. vcown v2 447488 words still equal.
Next capture (minimal): two more pipelines with luma's fragment shape (std_vert1_lph + a fragment using ImageFetch,
e.g. vcomp/all rows with luma_boost-like push 44..92) to see if the 0xe000245680/0xf04000fff0 placement is a rule.

## 2026-12-18 present_route wired into hybrid.rs (feature `hybrid`)
- `SmeltOffload.routing: Option<Routing>` (`None` in `install()`, so today's behaviour is unchanged). `Routing::new(mode, target)`
  is inert unless mode is `Replace`: shadow never calls `target`, never records, and `hybrid::present` always answers
  `Route::Vulkan("off")` and runs the Vulkan present (test `shadow_mode_never_presents_directly_and_replace_does`).
- Replace: a pass we drew -> `target(pass)` gives `(Drawable, fence)` -> `route.drew(surface)`; declined/faulted pass (or
  no drawable) -> `route.vulkan_drew(surface)`. Surface = colour attachment 0's texture id. `hybrid::present(route, surface,
  mem, disp, vulkan)` returns early on `Route::Direct`, else calls `vulkan()`.
- Still open: a real `target` (drawable + fence from the GPU side) and the call of `hybrid::present` from reims' present hook.
  Tests need the nightly toolchain (stable fails in reims-vgpu-vulkan os/macos.rs).

## 2026-12-18 vcown find() over twelve m2v dumps (+ caphome2): 11/12 accepted
- USC_LOW: luma, pblit and vblur put a fragment USC program at 0xe000245680, inside the fixed 0xb000 buffer
  0xe00023b000 (just below the 0xe000246000 heap); copied like the heaps (three dumps). luma is now accepted; its draw
  words are all mapped in pm4.
- USC chain: from 0xe00024a000 the USC allocations are contiguous and end in the 0x11000 tail; tail at +0, +0x1000
  (edr), +0x2000, +0x3000, +0xb000 (vblur), +0x14000 (glass, chain 0x9000/0x1000/0x9000/0x1000). Unreached tail not taken.
- Larger push blocks (glass/vblur fpe=124): shared PDS data ends 0x10 later, background DOUT D slots move with it: the
  slots are at shared-data end +0x10/+0x20 in all eleven accepted dumps. State block = shared DOUT D end, now any
  offset >= 0x150 (0x150 edr, 0x1a0 vblur, 0x250 glass).
- Refused: pblit (vpe=56): state block +0x130 but shared DOUT D ends at +0x124 (one dump; not explained).
- glass's second fragment USC page 0xe00025d000 is not mapped in pm4: find() takes it, place() would refuse it.

## 2026-12-18 Replace mode wired end to end (hybrid.rs `drawn_target`/`install`; reims patch offload-a-present-route-…)
- `hybrid::install` builds `Routing` only when `SMELT_HYBRID=replace` and `SMELT_HYBRID_DIRECT` is not `0`
  (`direct_on`); shadow keeps `routing: None` and sets no present route (byte-identical; test unchanged).
- `drawn_target(locate)`: colour attachment 0 of a pass we drew, RGBA8 (70/71) only and matching the pass size,
  where `locate` proves its `idroid-surfaces` range; the default locator proves nothing (no guessed layout).
  Fence: `Finished` — the iOS run already waited its smelt-kmd sync_file fence via `Sync::finish` before pixels
  came back, so any present after it waits on our job by construction.
- reims patch: `offload::set_present_route(fn(u64)->bool)`; `RtSwapchain::present` asks it with the image's
  `texture.id().0` (= the record's texture id) and then does its `vkQueuePresentKHR` regardless: skipping it
  would leave the image acquired with a signalled semaphore and stall acquire. Hook unset/off/panic -> false.
  `DIRECT_PRESENTS` counts true answers.
- Platform side: `decide` (catch_unwind, poisoned lock -> false). Today's presenter is `unbound_presenter`
  (no GuestMem/Display in gpu-host yet): always Vulkan, drops route state. `bound_presenter` is ready for both.
- Phone run (replace): mode line + no crash; frames identical to SMELT_HYBRID_DIRECT=0; no acquire stall;
  then, once a locator/Display exist: surface ids match record vs swapchain, format 70 vs 80, fence-wait latency.
- v0.10 cherry-pick (smelt-hybrid-v010) is untested against v0.10's swapchain.rs context.

## Replace-mode target ownership (2026-12-18) [code]

`platform/src/target_owner.rs` (not yet wired; hybrid.rs untouched). Within a frame, passes are chained by shared
colour target, by loading a target, or by sampling a texture written earlier in the frame; a chain is Smelt only if
every pass in it is accepted. The hook answers each pass at `endEncoding` (offload.rs PassRecording worker), so a
whole frame cannot be held: `FrameOwner` (buffered, decide at present; cost = one frame of latency) is for study and
tests only, and the hook uses `LearnedOwner::new(N)`: a target is Smelt only after N previous all-accepted frames of
its chain; a decline mid-frame makes its chain vendor until present (`Route::VendorAfterFlush` once = wait for the
chain's submitted Smelt work, then vendor only; never vendor -> Smelt within a frame). Tests: 6 unit, plus
`target_owner_on_run1_and_count2_passes` in tests/ios_rings.rs (fixtures: accepted + refused pass share a target ->
the frame goes vendor as a whole). Note: builds here need `cargo +nightly-2026-11-03` (stable 1.100 fails in
reims-vgpu-vulkan os/macos.rs:73).

Wiring in hybrid.rs (replace mode only; shadow keeps today's behaviour):
1. `SmeltOffload` gets `owner: Option<Mutex<target_owner::LearnedOwner>>` (Some only for `Mode::Replace`, N from
   `SMELT_HYBRID_OWNER_N`, default 3).
2. In `try_pass`, `Ok(list)` arm, before `(self.run)(&list)`: the pre-submit verdict must exist without submitting,
   so split `Ios::run` into `plan(&list) -> Result<Planned, Step>` (plan_ios + find + place, plus the
   verified-in-shadow check) and `submit(Planned)`. Then
   `let info = PassInfo::from_record(pass.record.as_deref().unwrap(), planned.is_ok());`
   `match owner.route(&info) { Route::Smelt => submit, Route::Vendor => return Ok(None),
   Route::VendorAfterFlush => { wait Smelt's last fence (Sync limits; Fault on timeout); return Ok(None) } }`.
3. `Err(r)` (bridge refusal) arm: `owner.route(&PassInfo::from_record(rec, false))`; on `VendorAfterFlush` wait as in 2.
4. A refusal from `submit` after `Route::Smelt` (late): call `owner.route(&PassInfo { accepted: false, ..info })`
   (it then answers `VendorAfterFlush`: flush, return Ok(None)).
5. `present_hook(surface)`: first line `owner.present()` (end of frame), whatever the route.

## 2026-12-18: target owner wired; smelt-surface measurement (lib 89809e68)

- hybrid.rs: `Ios::run` split into `plan` (plan_ios + vendor programs + layout + ios_pass blocks; nothing kicked)
  and `submit` (kick + Sync::finish + pixels). `SmeltOffload.gate` holds `LearnedOwner` only in replace mode
  (`SMELT_HYBRID_OWNER_N`, default 3); the runner routes on the plan verdict: Vendor/VendorAfterFlush -> declined
  (class `owner-vendor` if the plan was accepted). No flush wait is needed: our submits are synchronous. A late
  `submit` refusal re-routes the pass as not accepted (declined). Bridge refusals route as not accepted. In replace,
  `present_hook` is set (even with SMELT_HYBRID_DIRECT=0) and calls `owner.present()` first. Shadow: no owner,
  no present route (existing shadow tests unchanged). No verified-in-shadow check exists yet to include in `plan`.
- Measurement for the replace locator (`surface_log.rs`, on whenever SMELT_HYBRID is on): new reims-vgpu patch
  `offload-a-present-observer-...` (`offload::present_seen(texture, VkFormat raw, w, h)` before `present_route`;
  iDroid 92ab538, cherry-picked to v010wt 0946b50, untested on v0.10's swapchain.rs). Once per distinct image (max
  16): `smelt-surface: image tex=.. vkformat=.. extent=WxH rgba8_bytes=.. c0_passes[tex=..]=fmtFxN`, other c0
  textures seen, and per vendor fd the newest 6.16 maps / 6.8 allocs >= w*h*4 bytes (candidates by size only,
  never linked to the image). Lib rebuilt (count1 + shadow1, sha256 89809e68..., previous in
  count1/backup/libreims_vgpu.so.count4-7d42f76e).

## 2026-12-18: shadow1 (first iOS-on shadow run) findings and fixes
- Shader refusals (fixed_vert_lph_spc+fixed_frag_lph_cph 162 passes, sdf_filter+glass_background_sdf 13, variable_blur+glass_background 1):
  cause from code, not logs (the reason was cut at 300 chars inside the Debug dump): `install()` passed an empty `IosTable`, so
  `plan_ios` refused every pipeline "is not in the iOS table" before the vendor compiler; no scratch draw could ever run.
  Fix: `IosTable::open()` (any pipeline with a fragment function; the vendor grab compiler decides), default in `install()`,
  `SMELT_HYBRID_TABLE=closed` restores the old empty table. Refusal text is now "class: cause", cause first, max 160 chars.
- bridge-pipeline 370/370: the hook installs from `.init_array` before gpu-host's main, so "made before the hook" was not the cause.
  Code gap: `render_pipeline::of_value` (the display's/cursor's value pipelines) never set offload facts. Fixed in reims-vgpu patch
  `offload-the-display-s-value-pipelines-record-their.patch` (iDroid aa9f332): colour 0 only, blending off, no vertex descriptor.
  These passes will now refuse later (blend off is not premultiplied over) with a named cause. Not proven on the phone that the 370
  were all value pipelines; the reason text now says "nil, or no recorded descriptor".
- Perf (exec 12 ms/pass, 58 % of a core, present gap max 4.3 s): `translate::translate` snapshots each bound buffer and clones the
  buffer list per draw (O(draws x buffer bytes)), on every pass. Fixes: draw limit checked before translate; per-frame cap
  `Budget` (SMELT_HYBRID_BUDGET_US, default 2000 us per 16.7 ms window; 0 = off) declines further passes as "budget" without
  bridging; vendorgrab retry refusals cached after 3 tries (each retry was a vendor scratch draw). Not yet measured on the phone.
- PassLimit: 64 draws was our judgment (ATTACH-NOTES 16, no partial-render program). `ios_pass` writes that program (ATTACH-NOTES
  17), so the iOS path now allows `MAX_IOS_DRAWS_PER_PASS` = 300 (cap17: 300 draws, measured, no partial render); 1000 triangles kept;
  own-code paths keep 64.
- Surface: 10 window images, vkformat 37 (RGBA8), 780x1740, 5428800 bytes each; each had one c0 pass of MTL format 70 (or none).
  Other c0 targets seen: two textures of format 80. Candidate maps by size only (fd 9: 6.16 maps of len 0x53a000, pmr 0xb7..0xbb);
  fd 33 none. Nothing links a map to an image; which map holds the image is unmeasured.
- Single-element replace target: not rankable from shadow1. All passes stopped at the table gate (or earlier), so no pass reached
  find/place, and the logs hold no per-chain data (only class totals). Needed from the next shadow run: per-chain verdicts
  (target_owner chain id + first refusal per pass). Best candidate by shape: an offscreen fmt-80 target (not a window image) drawn by
  fixed_vert_lph_spc+fixed_frag_lph_cph, 1 attachment, no depth-stencil; it reaches the screen only through the vendor composite
  pass (fmt 70 into the window image), so Direct present is not needed. Missing for it: an accepted plan (now possible with the
  open table), a GPU side (`NoGpuSide` refuses at layout), and sync: our submit is synchronous (fence waited) before the hook
  returns, so the later vendor pass reads finished pixels if the hook blocks the vendor submit until then (to check).
- Added after shadow1: `chain_log.rs`, stderr lines "smelt-chain: frame= chain= pass= c0=tex:fmt atts= samples= pipes=[v+f] -> accepted|class".
  The chain rule is target_owner's (shared target/load/sample within a frame); the chain id is the chain's first pass index in that frame.
  Frames start at each present. Limits: SMELT_HYBRID_CHAIN_MAX 64 lines/frame, SMELT_HYBRID_CHAIN_FRAMES 300.
  How far shadow goes now: bridge -> plan_ios -> vendor grab (scratch Vulkan draw + vcown::find). Then `NoGpuSide` refuses as class
  "shadow-planned" (plan + find OK). place/kick are our own GPU submits and need the user's yes; shadow never makes them. So
  "accepted" stays 0 in shadow by design, and "shadow-planned" counts the passes that passed plan and find. Lib aa303696.

## 2026-12-18: shadow2 (second iOS-on shadow run, lib aa303696) findings and fixes
- Perf: exec ~10-13 ms a pass was the declined passes' full path: bridge reads every bound buffer, then `plan_ios` runs
  `translate` (copies each bound buffer per draw) and only then refuses the pipeline (c0 blend / vertex layout) or the
  per-draw viewport/scissor. Offline bench (test `a_refused_pipeline_is_declined_before_any_buffer_is_read`, Mac
  release, 23 draws over a 4 MB vertex buffer): old path 12.3 ms, new `hybrid::Precheck` 0.2 us (cached pipeline).
  `Precheck` runs in the record bridge before any buffer is read: MSAA ("samples"), c0 load/store (LoadAction, Target:
  load != clear), and per draw its pipeline's own verdict (no fragment, c0 blend not premultiplied over, not one vertex
  layout; cached by pipeline id + descriptor) and viewport/scissor, under the plan's own classes ("Shader v+f").
  The budget was checked before the work already, but one pass's 10+ ms cannot be cut by it.
- "samples=N" in smelt-chain lines is the number of SAMPLED textures (PassInfo.samples), not MSAA. The atts=3 samples=2
  passes are the iOS 3-target layout sampling 2 textures. The new "samples" class is real MSAA (colour texture
  sample_count > 1 or pipeline raster_sample_count > 1); none is known in shadow2.
- Shader refusal cause was missing because the summary prints classes only and the table dump never came back.
  Now each class's first cause is printed once ("smelt-hybrid: refusal <class>: <cause>"). refusals.tsv was empty:
  SMELT_HYBRID_DUMP=smelt-dump is relative to gpu-host's working directory, while collect.sh touched/read
  files/gpu/smelt-dump; gpu-host now logs the absolute trigger path at start and writes `<path>.out` at every summary.
  Fix collect.sh/install.sh to that logged path after the next run (not guessed here).
- Single-pass chain candidates (477 of 566 chains in 794 lines; none reached the vendor grab, so none is find-accepted):
  1. displayPresentVertex+displayPresentFragment, fmt70, 1 att, 1 sampled texture: 289 chains (247 bridge-command:value,
     42 budget). Missing: the value command the bridge refuses (cause printed next run), then plan/find.
  2. downsample_blur_vert_lph+variable_blur_clamp_downsample_frag_lph, fmt80, 2 atts: 38 (27 budget, 11 shape-attachments).
     Missing: a 2-attachment layout (only c0 alone or 3 are taken).
  3. fixed_vert_lph_spc+fixed_frag_lph_cph, fmt80, 2 atts: 34 (23 budget, 11 shape-attachments); same pipeline in 3-att
     passes is refused as Shader (cause printed next run). Missing: 2-att layout and that Shader cause.
  Only #1 meets "1 att"; it is the next target.
- Lib rebuilt (sha256 ab5f68a3..., previous in shadow1/backup-lib/libreims_vgpu.so.shadow2-aa303696).

## 2026-12-18: shadow run 3 refusals primitive_image and c0 format 81 (offline)
(a) primitive_image_vertex + primitive_image_fragment (lib 88b0364afbfa, RenderBox RB::Shader): the vertex function is
attribute-less vertex pulling. Its metallib metadata (run1 blobs/88b0364a...) has only air.vertex_id (ushort vid) plus
air.buffer args RB::Shader::PrimitiveGlobals (view_matrix, edges, corner_radii, inner_insets, unit_w, depth, stroke_radius,
distance_param, alpha) and RB::Shader::Globals/ImageGlobals; outputs position, primitive_position, image_coord (+image_w under
function constant image_needs_w). No MTLVertexDescriptor, so vertex_layout = None is the truth, not a recording gap.
Gap (not implemented): (1) these shaders are not in vcomp/all (no m2v SPIR-V; 0 rows of 268), so plan_ios has nothing to grab;
(2) pvrexec.rs:1075 and hybrid.rs:134 require one index-fetched vertex buffer layout. An attribute-less path needs the globals
bound as uniform/storage + VertexIndex in the m2v SPIR-V and a pvrexec branch with no vertex fetch: no measured capture covers
either. Wiring when it exists: hybrid.rs pipeline() accept `p.vertex_layout.is_none()` only when the m2v row for the pair is
marked attribute-less; pvrexec.rs skip the `layout`/vbs block for that case. Next step: add the 88b0364a functions to vcomp/all.
(b) c0 format 81 = MTLPixelFormat BGRA8Unorm_sRGB (smelt/tools/m0_census.py; run1 census c0 BGRA8Unorm_sRGB/memoryless/
clear/resolve/x2). Never measured (capfmt is a2r10/a2b10/r32f). Prepared, NOT run: $PVRSP/capfmt81 (4 jobs, README one-line run,
runcap --list 0 problems), generator pvr/tools/gencapfmt81.py, captri19 fmt0=bgra8srgb (B8G8R8A8_SRGB, tol per byte).
After a PASS: passes::ios_pass_atts / hybrid.rs:51 may admit 81 with the Vulkan target B8G8R8A8_SRGB (single-sample only;
the 2x MSAA+resolve variant stays refused until measured).

## 2026-12-18 vcown place() on every accepted m2v dump; caphome3 prepared (offline)
- `VendorFound::pages`: every 0x1000 page the copied draw ranges span, with the dump's words; place() maps those the
  pm4 base lacks (refuses a page the base maps only in part). Only glass needs one (0xe00025d000, its second fragment
  program). Test `place_over_pm4_for_every_accepted_dump`: vcomp, vcomp2 tex0/pad2/pad5, caphome1 blurds/afford/luma,
  caphome2 edr/glass/vblur all place over pm4 (10), every non-stream draw word equal in the placed snapshot; pad1
  refused (SPM, as before). vcown v2 test still equal.
- pblit (state block +0x130 vs shared DOUT D end +0x124): vcomp/all has only rows 4, 6, 54, 71 with a vertex push
  block > 44 (all 56, all path_blit_vert_lph; 71 = 54's pair). caphome3 (pvr/tools/gencaphome3.py, NOT run):
  m2v_h_pclear (row 4) and m2v_h_aclear (row 54), vpe=56 fpb=56 fpe=60; runcap --list 0 problems; run line in its README.

## 2026-12-22: a grab reads the draw's own kick, and only what the draw reaches
- **Losses came with the age of the process, not with the load.** The snapshot at a kick read at most 64 MiB of the driver's memory: every
  mapping ever made counted, also those the CPU cannot read, and small ones came oldest first. Past that the scratch draw's own, the newest,
  were left out. Phone (tries whose 16x16 kick was in the snapshots): ui4 16 of 16, then 0 of 10; ui7 10 of 10, then 0 of 18; ui8 23 of 23,
  then 1 of 70. Offline: the 25 recorded grabs, all good, with 64 MiB of older mappings before the draw's last ones: 13 lost, with ui7's and
  ui8's words ("0 streams name the kick's state block", "1 words at ... not mapped"); readable or not made no difference. That the process
  did reach 64 MiB in those runs follows from the counts of ui7's first grab (8,990 page records, 35 MiB at the least) but was not logged.
- "no 16x16 kick among the snapshots": iOS's kicks could take all four places before ours came. (From the code; not logged.)
- Now: of iOS's kicks only the size is looked at. Our kick is read as `vcown::find` asks (`vcown::find_reading`): 0.6 to 1.2 MiB in the 25
  grabs, with 512 MiB of older mappings too, and the same pipelines (24 through `uipass::Pipes::add`) as from the whole memory. The single-pass
  path (`vcown::find`) reads long buffers whole, 0.7 to 9.2 MiB, and places the same (13), but for a page its scan took along and nothing names.
- Unmaps and frees are followed, so a handle or an address given out again never reads as what it was. Read off 207 captures: 6.17 {what 6.16
  gave}, 308 of 308; 6.7 {PMR}, never while it is mapped; 6.34 {reservation u64, page count u32, page index u32}, 18 calls, three pairs, all
  explained (pvr/TEXTURE-NOTES 13.10 had guessed index before count); 6.32 {reservation}, 12 of 12.
- The draw's stream starts a stream buffer (25 of 25), so of the others only the first 136 bytes are read.
- ui9 (the first of these commits): 43 grabs, 43 usable, up to 4,427 records and more than 800 MiB mapped; the kick held 12.8 ms at the median.
- A vertex program can end in 0x80000f1c too (`vcown::USC_LAST`). Refused before as "no end word" where it lies at its buffer's end: ui8's fits
  that (0x100 bytes to a page end, as a recorded one). ui9's, 0x180 bytes to a page end, can be that or a page not read on, which is mended too.
- At most four grabs a second (`SMELT_GRAB_GAP_MS`, 250), and after each a rest of 20 times as long as it held the driver's kick.
- `SMELT_GRAB_DUMP` still keeps all of the memory of its eight grabs: those hold the kick long.

## 2026-12-22: the vendor's compiles of UI pipelines on disk (platform/src/uicache.rs), and what is compiled first (uiqueue.rs)
- `SMELT_UI_CACHE=dir`: each pipeline's compile in a file of its own (at most 44 KiB for the 24 recorded ones; 64 MiB in all, the oldest go
  first). Vendor code: phone and $PVRSP only. `SMELT_UI_CACHE_CHECK=1`: a kept compile that is used is also made anew and compared;
  one that differs goes.
- The key, in full in the file: all of `RecPipeline`, a hash of the translator's sources (`platform/build.rs`: metal2vulkan, reims-vgpu's
  `rt_platform`, `hybrid-lib/Cargo.lock`, and our `vcown.rs`, `vendorgrab.rs`, `uicache.rs`), the variables `M2V_*` and `REIMS_*`, the bytes of the loaded driver libraries, the vendor image's
  fingerprint. So most rebuilds of Smelt keep the cache; a change in one of
  those files, in iDroid's translator or an update of the phone starts it anew.
  `RecPipeline` lacks alpha to coverage and to one, rasterization off, input topology, amplification, linked functions, private state and
  tessellation: such pipelines are one to `uilive` today as well.
- Boots: of the recorded compiles 21 pairs of two boots have the same programs, constants, samplers and tile word. Not the same: the element
  of a shader's own sampler (0xf1b, 0xf31, 0xf99 for two samplers). A kept one names an element of 0x800 to 0xdff that goes by the sampler.
- `manydraws::Programs` took a block as known by its address and words. A descriptor at an address used again names another program with the
  same words, so the key now holds the blocks it names too. The recorded grabs have no such case; a made one ran the wrong pixel program.
- Order of the queue: a pass in hand before any compile; then pipelines with a file; then the one that alone holds up the most passes.
