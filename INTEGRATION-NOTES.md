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
  (AIR -> SPIR-V), `create_graphics_pipelines` at `render.rs:3306/3567/3575`, `own.rs:183`.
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

## 4. Proposed first step (small, switchable, cannot break iOS) [proposal]
Step 0, **shadow mode, no picture from Smelt reaches the screen**:
- Switch: `SMELT_SHADOW=1` via gpu-host `--env` (off = unset = no Smelt code runs, no library loaded).
- Files: metal2vulkan `render.rs` (`new_render_pipeline_state`): ask Smelt's compiler too, record accept/refuse per
  pipeline (log only). reims-vgpu `decode/cmdbuf.rs` after commit: for a pass whose pipelines all were accepted,
  record the pass (descriptor, draws, bound buffers) and replay it on Smelt **into Smelt's own private target**
  after the Vulkan command buffer completed, never into guest memory. As a git patch in `gpu/patches/` (iDroid's way).
- Comparison: read back the Vulkan pass's colour 0 (a copy to a host-visible buffer, `readback.rs`) and Smelt's
  target; compare per channel with a tolerance (e.g. 2/255 for BGRA8, relative 1e-3 for RGBA16F), log counts only
  (no pictures in git). Sample one pass in N to keep cost low.
- Fallback: any Smelt error, refusal or fence timeout (5 ms limit as in our tools) turns Smelt off for the rest of the
  boot (sticky flag) and logs once; Vulkan's result is always the one used, so iOS is never affected. A GPU hang in our
  context: the firmware resets that context [guess]; Vulkan's context should survive, which step 0 itself measures.
- Step 1 (only after step 0 shows zero mismatches): let Smelt write the real attachment for whole command buffers
  that qualify, with the CPU-wait ordering of section 2, same sticky fallback.
Needs from iDroid: one patch in metal2vulkan, one in reims-vgpu, `--env` use only; nothing in ikernel or the guest.
