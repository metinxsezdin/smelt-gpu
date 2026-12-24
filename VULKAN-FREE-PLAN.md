# iDroid without Vulkan: what is left, and in which order (2026-12-23)

Written from existing logs, one recording and the source. Nothing was built, run or changed for it. Smelt's `main` at 0ef5d86.

**[M run]** = counted in that run's log or in the recording. **[C file:line]** = read in the code. **[N file]** = taken from our notes.
**[G]** = guess. `run1` = the call recording `~/idroid-m0/run1` of 2026-12-17; its "UI part" is frames 1245 to 3121:
home screen pages, a folder, Control Center, Notification Center, Settings. It is one older recording; all2 is newer and wider but has counts only.
Paths: `rt/` = metal2vulkan `crates/metal2vulkan-runtime/src/`, `reims/` = reims-vgpu `crates/`, `host/` = iDroid `gpu/host/`.

## Answer in short
- If Vulkan were gone tomorrow, **everything on the screen would stop**. Every Metal object, command buffer, shader compile and shown frame goes through it. Smelt runs beside it.
- By GPU time the rest is small: backboardd is 98 % (all2), 95 % (all1), 92 % (own4) of the time counted for iOS processes.
- By calls it is not small. What blocks us is less the drawing than **who owns the memory, the order between jobs, and the shader compiler**.
- Two different goals, not to be mixed:
  1. **No Vulkan drawing**: reachable through today's hook. Vulkan still makes objects, submits hand-overs and presents.
  2. **No Vulkan call**: needs `PvrPlatform` in place of `RtPlatform` for the whole host process. The hook cannot lead there by itself.
     iDroid keeps one `RtPlatform` a process, for all iOS processes together [C reims/reims-vgpu/src/singleton.rs:5,17]. The door for another exists: `GraphicsDevice::with_platform` [C .../graphics.rs:950].

## 0. The list: everything between us and "no pass of iOS's goes to Vulkan" (2026-12-24, main 023d652)
**This table replaces the older ones:** section 1b's and 3's words on render passes, section 7's counts, "What is refused" in UI-PASSES-PLAN.md, and section 12 of pvr/UICAP-NOTES.md.

**Numbers are passes (or calls) for each displayed frame**, home / Settings. **Corrected after the first counts of 2026-12-24** (joint1: home, then Settings, 344,767 passes in 15,049 frames; joint2: home alone, 59,151 in 7,138): the logs before saw only what the hook offers, and it offers RGBA16F only with `SMELT_UI_HALF`.
In all, home has about 8.3 passes a frame (7.5 offered) and joint1's mixture 22.9 (19.5 offered); Settings alone was not counted. Sources: [P] our log on the phone, a class's count over the
frames of the run's `perf:` lines; [R] run1's UI part, 17,035 passes in 1,876 frames, all screens mixed, so neither home nor Settings; [S] supposed. A class counts passes by their FIRST reason only.
**State:** *shown* = on the phone, equal to Vulkan's picture; *code done* = built and tested on the Mac, not run; *code open*; *capture open*; *not offered* = iDroid's hook does not hand it to us.
Shown "in ours" = drawn beside Vulkan into our own memory. Only "in iOS's image" takes the pass away from Vulkan, and that is the larger half of the way.

| What | A frame, home / Settings | State | Missing |
|---|---|---|---|
| **A. Passes whose shape we draw: where they land.** Shares of step4e's 36,253 passes [P], home only; for Settings not measured | | | |
| Blur chain: into an image of 4 (once 5) levels, not in shared memory | 2.4 (34 %; 27 to 46 % in the other long runs) | shown in ours; in iOS's image **code open** | the image made shareable in iDroid, the level's address and layout as a target |
| Into a shared image: the screen's targets | 2.4 (34 %) | **shown in iOS's image**: 567 of 567 dry (step3j), 100 and 39 in Vulkan's stead (step4d, step4e) | step4e stopped at a turn that was lost; the cure is in main (e1d35fb), **code done**. Then more than 500 in a row |
| Into a one-level BGRA8 image that is not shared | 1.2 (16 %) | shown in ours; in iOS's image **code open** | the same as the blur chain; which images these are nobody has looked up |
| The display's own pass (RGBA8), the host's and not iOS's | 1.0 (16 %) | **shown** in the display's buffer (shadow131, 132); out of a ring of ours: **code done**, ring1 showed no frame, cure 0f56b20 | a run with the user's yes (replace mode); see "Present" below |
| **B. Kinds of passes** (each is also one of A's; RGBA16F and what is not offered are not in A's shares) | | | |
| **Into RGBA16F (the blurs): the largest kind missing** | 0.71 [P joint2] / 3.4 [P joint1, mixed]: 9 and 15 % of all passes | **code done** (`SMELT_UI_HALF=also`); **shown by copies** (kinds1: 216 passes equal, 79 clearing, 137 loading, 32 sizes, 3 blur programs) | a run with `also`; then turns: `uishared` takes only BGRA8 as a shared target, and a turn compares 4 bytes a pixel (**code open**) |
| Over 1,000 triangles | none seen / 0.80 [P set7] | shown in ours up to 4,000 (tria1 to tria3, 42 of 42); in iOS's image refused by our own order (`turn-triangles`) | the runs of 1,000 to 4,000 dry; a partial render has never been seen |
| Format 542 (two planes) as a texture | 0.50 [P home1] / 0.12 [P set7] | shown in ours (planes1 to planes3, 17 of 17) | nothing but A |
| Into a part of the target (blur in RGBA16F, 3 sizes, loads) | 0 / 0 in every log [P]; 0.18 [R: 336 passes, 753 draws] | **code done** (`SMELT_UI_PART`), by copies only | a run on the screen that has them; which one is not known, Control or Notification Center [S]. Clearing ones are not for iOS's image yet |
| Colour 0 of format 542 | 0.024 [P joint2], 0.005 [P joint1]; 0.09 [R] | **not offered**; 171 and 80 a run | no code now. capui9 settled the clears; the runtime owns the RGBA16F picture it is drawn as, so it needs changes there |
| With a depth and stencil buffer (format 260) | 0.045 [P joint2] / 0.016 [P joint1]; once 0.29 (tria2) | **code done** (`SMELT_UI_DEPTH`), changed after joint2: it asked for a cleared stencil, iOS leaves it undefined | its run; then iOS's image |
| ASTC texture | 0.04 [P planes2] / 0.01 [P planes3] | **code done** (`SMELT_UI_ASTC`), changed after joint2: the check before the kick knew no ASTC and refused every job | its run; then iOS's image |
| Lines and points | none seen / 0.02 [P planes3], once 0.07 (tria2) | **shown in ours** (joint1, 10 of 10; all clearing, 170 to 188 by 292) | a loading one; then iOS's image |
| Format 554 as a texture | 1 pass in some Settings runs [P]; 0.013 [R: 24 passes, 267 draws] | **code done** (`SMELT_UI_XR`), needs one line in iDroid | a run that meets one |
| Colour 0 of format 65 (RG16Float) | 86 a run, the same in joint1 and joint2, so at the start [S] | **not offered** | no code now |
| Colour 0 of format 550 | 30 a run, the same in both | **not offered** | no code now; capui9 settled the clears |
| Colour 0 of format 90 (RGB10A2) | 10 a run, the same in both | **not offered** | no code now |
| Colour 0 of format 10 (R8) | 6 a run, the same in both | **not offered** | no code now |
| Colour 0 of format 554 | 2 and 0 a run | **not offered** | no code now; capui9 settled the clears |
| Into RGBA16F with RG32F and RGBA16F behind it | 20 passes in kinds1 (194x194, loading), none in the recording | **code open** | captured (capui10): 542's layout with a sixth tile word: pvr/UICAP-NOTES.md section 23 |
| The 3D wallpaper (sRGB, 2 samples) | 4 to 17 passes a start, none later as far as the logs show | **capture open** | our kick carries 64,082 triangles of 4 words a corner (many64b); the resolve is read (pvr/MSAA-NOTES.md section 4); in order: a resolve into rows, D16 with tests and culling, 48,000 triangles of 14 words, own vertex fetch, the bound: pvr/UICAP-NOTES.md section 22 |
| Empty pass, 4 samples, resolved | 1 or 2 passes a run | **code open** | a clear of the picture it resolves to |
| sRGB with 4 samples or with 1 | 2 each in 3 of 12 long runs | not known what they draw | a log line that keeps every form of `ui-target-format:81`, not only the first |
| No draw that draws | 4 passes [R]; 80 and 32 in two runs (tria1, own10) [P] | **code done** (`SMELT_UI_EMPTY`, commands from capempty) for those that clear; one that loads needs nothing | its run |
| A viewport that is not the part's | 3 passes [R] | refused | nothing urgent |
| **C. What every pass stands on** | | | |
| Programs: every one of iOS's programs we send is read back from Vulkan's compile | all; 845 new pipelines in all2's 240 s | kept on disk: **shown**. Our own: vertex **shown** (home1, set7: every draw), fragment 22.5 % of run1's binds **shown** (own10), 22 programs written | the other fragment programs; without them no new pipeline without Vulkan |
| The home of iOS's textures and buffers | 4.6 new textures [R: 8,597] | **code open**: Vulkan allocates all of them; we copy, or share the ones iDroid exports | step 1 of section 3 |
| Order: events between command buffers | 3.3 signals, 1.2 waits [R]; 2.2 command buffers | Vulkan waits for our fence on the GPU: **shown** (vkw3). We for Vulkan's: vkl1 to vkl3 gave no result | that test; then events of our own (step 2 of section 3) |
| **D. Vulkan's work that is no render pass; none of it is offered by the hook** | | | |
| Present: swapchain acquire and present | 1.0 | ring R1 **code done**; without the swapchain (R2) **code open** | section 6; replace mode, the user's yes each run |
| Blit, buffer to buffer | 0.065 [R: 122] | **code open** | a CPU copy once the order is ours |
| Blit, buffer to texture | 0.029 [R: 54, 40 of them ASTC]; 253 at boot | GPU words for small BGRA8 and RGBA16F: **code done**; ASTC, full screen: open | no GPU copy at all where our textures lie in rows |
| Blit, texture to buffer | 0.005 [R: 9]; 18 at boot | **code open** | the same |
| Compute: the two luma kernels | 0.005 encoders [R: 10]; in 2 of 52 runs [P] | iOS's own kernels as jobs of ours, iOS off: **shown** (luma1) | the hook has to offer compute |
| Compute and blits of cameracaptured | none; once a boot 401 compute and 242 blit encoders | **capture open** for 34 kernels, 3 do not convert | nothing if the camera stays off (section 8) |
| Blits between textures, mip chains | none; 114 and 7 at boot | **code open** | boot only; a draw a level |
| Fences inside a queue | 18 [R] | no device work | nothing |
| Fills, indirect, tile, mesh | none in run1 | - | nothing known |
| Video, games, other apps with Metal | never recorded | not known | a recording |

**Read from it.** (1) By kinds one large thing is left: RGBA16F, 9 % of home's passes and 15 % of joint1's, written and hardly shown. What else waits for a run is about 0.1 a frame; what the hook does not offer beside RGBA16F was 214 of 344,767 in joint1.
(2) By where they land nearly everything is left: two thirds of home's passes go into images that are not shared, 34 % of all being the blur chain. That is the next large piece, and it is iDroid's side first.
(3) No kind in B makes a frame free of Vulkan by itself: C and D stay under every one.
**Not known, and which run would say it:** the shares of A in Settings (a `dry` run there); Control and Notification Center, App Library, the lock screen (no run with a summary of their own).

## 1. What goes through Vulkan

**How to read the numbers.** all2 ran 240 s, the user using iOS. Rates are totals / 240 s; "busy" is the median and the 90th percentile of backboardd's 162 windows shorter than 1.6 s.
GPU time is start to end of a whole command buffer: it cannot be split into render, blit and compute, and it was measured with Smelt's jobs and copies on the same GPU.
"Smelt": **phone** = ran there and came out equal; **offline** = built and tested on the Mac only; **no** = refused or not there.

### 1a. By iOS process [M all2; all1 and own4 beside it where they differ]
| Process | Command buffers | GPU | Work | Smelt |
|---|---|---|---|---|
| backboardd | 13,090 = 55/s (busy 67, 109) | 60.1 s = 250 ms/s (busy 310, 584; most 821) | 184,258 passes = 768/s (busy 893, 1,920); 1,028,288 draws = 4,285/s; 126 blit encoders = 0.5/s; 142 compute encoders = 0.6/s with 2 dispatches each | passes: phone, in shadow; blit, compute: no |
| cameracaptured, **once a boot** | 488 (389 to 490 in 7 runs) | 364 ms (269 to 411) | 0 passes; 255 blit, 423 compute encoders, 1,633 dispatches; one buffer of 431 dispatches takes 13 ms. Makes 8,358 compute pipelines | no |
| WidgetRenderer_ | 179 (all1: 431) | 371 ms (all1: 1,363), longest 18.8 | 721 passes, 3,336 draws; 1 blit (all1: 4,151 and 19,675; 3) | not known: the hook's log has no process name |
| iconservicesage | 106 | 169 ms, longest 12.7 | 566 passes, 2,200 draws, 12 blits; 761 render pipelines | the same |
| MercuryPosterEx | 33 | 79 ms | 18 passes, 108 draws, 12 blits | the same |
| GeneralMapsWidg (all1; sess7) | 138; 33 | 22 ms; 6 ms | 134 blits and 2 passes; 37 blits and no pass | no |
| Health | 6 | 1.3 ms | 5 passes, 5 draws | not known |
| SpringBoard, Photos, Spotlight, MobileNotes, Preferences, Stocks, MapKit, CoreLocation | no line | no line | they opened contexts and made fences, heaps, some pipelines. **No line is not "no work"** (section 2) | - |

### 1b. By kind of work
For render passes section 0 is newer and replaces this table's numbers and states.
| Kind | Where it reaches Vulkan | How often | Smelt today | Missing |
|---|---|---|---|---|
| Render passes | [C rt/render_pass.rs:886; rt/render_encoder.rs:1754,5229] | see 1a | **phone**: all1 303 of 304, all2 394 of 400 equal (the rest: pixels iOS leaves undefined) | **Only 400 of the 156,665 passes the hook saw in all2 were drawn**: 82,201 had shapes already checked enough, 56,917 waited for a compile, 17,107 (10.9 %) were refused; 7,834 of them for program room, since enlarged (offline). Then lines 1,748, mips 1,625, format 542 1,623, 554 1,166, over 1,000 triangles 959, format 110 831, ASTC 715, depth layout 315 |
| Pace | - | iOS asks for 450 to 660/s in the notes, 768/s in all2 | median 137 to 146/s (sess9, sess10) [N PHONE-RUNS] | texture copies; own agents work on it |
| Present | swapchain on an AImageReader's window [C reims/.../rt_platform/swapchain.rs:520,763; host/display_out.hpp:12] | 11,292 = 47/s [M all2] | our draw into the shown buffer: **phone** (shadow131, 132). Vulkan still acquires and presents | our own ring of buffers; the app only needs AHardwareBuffer handles and a fence [C host/display_out.hpp:263-285] |
| Shader compiles, render | vkCreateGraphicsPipelines [C rt/render.rs:3313] | 845 pipelines, 40.9 s of compile time (all2). 36 lines say the driver died in one | programs read back from Vulkan's own compile [C platform/src/vendorgrab.rs:1-8]; kept on disk: **phone**. Own fragment programs: **phone**, 81 of 133 draws (own4), 30 % of run1's binds by census | our vertex programs, the other 70 %. **Even a kept program was born in Vulkan** |
| Compute dispatch | [C rt/encoder.rs:2786] | backboardd 1.2/s; camera 1,633 a boot | own small programs on the bare GPU, iOS off: **phone** (`pvr/rawcompute.c`). Command builder: **offline** | see 1c |
| Blit: buffer to buffer, buffer to texture, texture to buffer or texture | [C rt/blit.rs:221,473,530,598] | backboardd 0.5 encoders/s; which kinds: only in run1 (1d) | GPU upload words for BGRA8 with sides 8 to 64 (powers of two) and RGBA16F 16x16, 32x16: **offline** [C smelt-cmd/src/upload.rs]. One GPU fill: **phone** (`rawfill`) | iOS's sizes and formats; or no GPU copy at all where textures lie in rows |
| Mip generation | a chain of vkCmdBlitImage [C rt/blit.rs:1106,1231] | run1: 7 at boot, 0 in the UI part. iOS's blur chains are render passes | no | a draw per level can do it [G]; drawing into a level: **phone** (mips2) |
| Buffer fill | [C rt/fill.rs:120-129] | 0 in run1; not visible in the logs | **phone** (`rawfill`, 4 KiB) | nothing urgent |
| Events | timeline semaphores [C rt/event.rs:144; reims/.../command.rs:2036,2093] | run1 UI part: 4,093 command buffers, 6,111 signals, 2,162 waits | CPU-side objects only; in a command buffer **no** [C platform/src/impls.rs:67-69] | signal and wait around our jobs; one process's event in another |
| Fences inside a queue | no device work: the barriers between encoders already order everything [C rt/fence.rs:2,13] | about one wait and one update a pass (17,027 and 17,202 for iOS's 17,035 passes) | tracker written [C platform/src/sync.rs]; `new_fence` **no** [C impls.rs:24]. In the UI session a job waits on the CPU for the one it reads | jobs that wait on the GPU for each other |
| Heaps, textures, buffers | vkAllocateMemory [C rt/memory.rs:3741], bind [C rt/texture.rs:6092] | run1 UI part: 4,157 textures from heaps, 4,440 from the device, for 1,876 frames | our own memory for jobs: **phone**. As iOS's textures: **no** [C impls.rs:42-43,130-133] | an allocator for all of iOS's textures, with aliasing |
| Guest memory copied in and out | host copies plus vkCmdCopyBuffer | 228 MB in, 1.7 MB back; 3,269 buffer-to-image copies, 224 MB [M all2]. Vulkan's import of guest pages is refused, 135 of 135 | Smelt can map host pages for the GPU (22.0): **phone** in probes and as a target (shadow79) [N MEMSHARE-NOTES 6] | in use for iOS's textures. **Here we can be better than Vulkan** |
| Surfaces between processes | a cache buffer per IOSurface, filled from its pages by the CPU [C reims/reims-vgpu/src/graphics/decode/surface_cache.rs:1-20] | 329 fills (838 MB), 270 downloads (562 MB) [M all2]; 161 shape downloads (514 MB) are probably among them [G] | turns with a shared picture: **phone**, 9 of 9 equal (turn6); never written into iOS's own image | the fill, download and generation rules, without Vulkan buffers |
| MSAA and resolve | part of the pass [C rt/pass.rs:11,28] | 16 resolves (all2), 10 (all1), 5 (own4); 2 and 4 samples, formats 80 and 81 | words for the sample count decoded, **not wired** [N MSAA-NOTES] | the 3D kick's words with samples (open there), the resolve program |
| Memoryless targets | not stored | in nearly every UI pass | **phone** | - |
| Two-plane pictures (542 and family) | extra draws that split or join the planes [C reims/.../device.rs:1104-1112] | 204 out, 40 in (all2); 740, 416 (all1) | no | entry of the second plane |
| Visibility queries | [C rt/visibility.rs:448,692] | not in run1's list | no | not known to be needed |
| Indirect commands | [C rt/indirect.rs; reims/.../rt_platform/render.rs:688] | not in run1's list; not visible in the logs | no | - |
| Tile dispatch, mesh draws | **Vulkan's side refuses them too** [C reims/.../rt_platform/render.rs:611-616; unbuilt.rs:95] | not in run1's UI part | no | nothing to replace |
| Argument buffers | descriptor arrays, buffer addresses | **unknown**: run1 has no `useResource:`, but 9,284 `gpuResourceID` and 1,887 escaped buffers | no [C impls.rs:185] | see section 2 |
| Video | on Android not seen; the code's arms are NVIDIA and VA-API [C reims/reims-vgpu/src/graphics/video_choice.rs:7-17] | never played in a run | no | not known |

### 1c. The compute, exactly
- **backboardd** has two kernels only, `compute_average_luma` and `compute_sum_luma` [M run1; all2 also makes 2 compute pipelines there]. Groups of 32x32 threads, 2x1 or 1x1 of them, then one group of one thread.
  Both use threadgroup memory: 16,384 bytes and 16 [M run1]. The first reads one picture; the second is bound to the buffer range the first wrote, so it needs its result [M run1].
- Our builder refuses all of that by name: a group's height other than 1 [C smelt-cmd/src/compute.rs:157], threadgroup memory (:171), a barrier between dispatches (:141). A picture read by a kernel was never captured. The package `capluma` asks for all of it (COMPUTE-NOTES.md).
- **cameracaptured** at boot: run1 bound 37 kernels of 814 distinct pipelines (COMPUTE-NOTES). Its 431-dispatch buffer matches two matrix kernels (216 + 215 in run1).
  Two of the 37 need imageblocks. What breaks without it is not known; the Camera app was opened in one run only (ui8), with no line of its own.
- Conflict: `docs/gpu/powervr.md` reports about 15 dispatches **a frame** in App Library drags on this phone (2026-12-12). No run of ours shows more than 12 a window. Another iOS or iDroid version, or nobody opened it [G].

### 1d. The blits, as far as run1 tells (UI part, all processes)
122 buffer to buffer, 54 buffer to texture (40 of them ASTC, mostly 162x162; 13 full screen, BGRA8 or 554), 9 texture to buffer (8 full screen). No fill, no mip generation.
At boot: 253 into textures, 114 between textures, 18 back, 12 between buffers, 7 mip chains.

### 1e. Frames, not passes: what blocks a whole one [M run1, UI part]
One frame = everything between two presents, all processes. 1,876 frames; 231 have no iOS pass, only the host's own. Of the 1,645 others:
| Allowed besides today's rules | Whole frames |
|---|---|
| nothing more | 822 = 50 % |
| passes over 1,000 triangles | 1,175 = 71 % |
| and format 542 as a source | 1,329 = 81 % |
| and RG8 and ASTC sources | 1,429 = 87 % |
| and lines, and targets above 780x1740 | 1,514 = 92 % |
| (frames without any blit or compute: the ceiling of a render-only driver) | 1,549 = 94 % |

**Upper bounds.** My script checks target and source formats, size, samples, depth, primitive kind and triangle count; its totals equal UI-PASSES-PLAN's census. It does not check mips, clear colours, push fields or compiles,
and it took 38 uses of format 554 through views as allowed.
Main now takes targets up to 832x1792 (half1's branch), so part of the last step is done.

## 2. What the logs cannot show
1. **Which blits, events, fences, indirect or tile commands.** The counter knows render, compute, blit encoders, draws and dispatches only [C host/gpu-host.cpp:2595-2790].
2. **Small processes.** "the GPU:" prints only when a completion comes a second or more after the first of its window (:2823). A process that draws once and ends leaves nothing, nor does the last window.
3. **Which process a pass of the hook belongs to**, so nobody can say how much of WidgetRenderer_ Smelt already takes.
   The sum fits, though: at all2's last summary the hook had seen 156,665 passes, and the counters 149,393 of iOS's plus about 9,600 presents. Nearly every pass reaches the hook.
4. **How GPU time divides** between render, blit and compute. For cameracaptured it is all blit and compute.
5. **No sign of it in any log:** video playback, a game, a third-party Metal app. The Camera app was opened once (ui8) and left no GPU line.

**The one line.** In `scan_posted<false>` count every `h.tag` in a small table of the client, and print it beside line 2825 and when the context closes (line 1450):
`gpu-host: the ops: <pid> <name>: 12288:4 12289:2 12301:1 5:40 6:12 4117:0 ...`. The numbers are the wire's own (`reims_graphics_wire.h`: 12288 to 12313 blits, 5 and 6 signal and wait, 4114 to 4118 tile and
indirect, 4171 to 4174 and 8209 to 8210 `useHeaps` and `useResources`, 16384 to 16387 video). It reads no contents and answers points 1, 2 and most of the argument-buffer question.

**Without any build:** gpu-host already has `--trace`. It names each compute kernel, its textures, group counts and memory, and events, per command buffer, but not the kind of a blit. It is slow and prints
the first values of kernels' uniforms: one short run, kept out of git. It is one more argument in `gpu-host.args`. It is the first thing to do with iOS on; M0 (section 4) is the first with iOS off. They do not depend on each other.

## 3. Order of work
Order by what blocks a whole frame, then a whole process, not by GPU time. One phone and one build slot: only "Mac" work is truly parallel.
| # | Step | Why here | Evidence missing | Needs |
|---|---|---|---|---|
| M0 | **The replay frame** of section 4 | Smallest proof of a frame without Vulkan; stands on nothing below, blocks nothing | none: the recorded jobs are here | a build; phone, iOS off |
| 0 | Counting: `--trace` once, then the ops line | Cheap; decides 6, 7 and 10 | an iOS-on run | phone (iOS on); a build for the line |
| 1 | **Memory: Smelt's rows as the home of iOS's textures.** Targets first, then sources. Linear textures over buffers (icons, glyphs) by mapping their pages; render targets in memory of ours | Everything after it stands on it; also the pace (jobs that copy many texels spend 5 to 11 ms on it [N PHONE-RUNS, sess9]) | sampling a wrapped guest page in a real job; a target not at the fixed address (refused: 14 bits known); iOS's mip chains in shared memory | Mac design, build, phone (iOS on, shadow) |
| 2 | **Order: events, fences, commit order around our jobs** | A frame has several command buffers that wait for each other; today every job is waited for on the CPU | whether a kick waits for another job's fence: all three kinds of kick have a field for a fence to check (`check_ta`, `check_3d`, `check_fence`), always -1 so far [C smelt-kmd/src/gpu.rs:166,288,328]; no other value in 621 logged kicks, and no log had two in flight (GFX-NOTES.md, end): a capture with two dependent submits, or one iOS-off test | Mac first; then iOS off |
| 3 | **Remaining render shapes**: over 1,000 triangles, 542, RG8, ASTC, lines, then depth + RG32F, 554, 110, 4 samples | Lifts whole frames from 50 to 92 % (1e) in this order | triangles: phone steps written in UI-PASSES-PLAN, no capture; 542, ASTC in rows, lines: a capture each; depth: capui2 | captures iOS off; the first by shadow runs |
| 4 | **Present without a swapchain**: own ring of AHardwareBuffers, handles sent by gpu-host | Needed for any frame without Vulkan; no new decoding, since drawing into such a buffer is proven | release fences from the app; what the screen's colour space needs | build, phone (iOS on, **replace: user's yes**) |
| 5 | **Drawing in Vulkan's stead** (turns, `instead`) | The first real relief for the GPU, and the test of 1 and 2 under iOS | runs 5 to 7 of SHARED-TARGETS.md; the zero where a `dontcare` pass draws nothing | phone, **user's yes each time** |
| 6 | **Blits** by the CPU where both sides lie in rows, else by a draw | 0.5/s in backboardd: speed hardly matters [G]. Needs 1 | sizes and kinds from step 0; ASTC entry from 3 | Mac, build |
| 7 | **The two luma kernels** | The last 0.6/s of backboardd; then it has no compute left | one capture package: group sizes 8x8, 16x16, 32x32; threadgroup memory of 3 sizes; two dispatches with and without a barrier; a kernel that reads a texture; at 1x1 and 2x1 groups | iOS off; depends on none of 1 to 6, but its run shares the phone |
| 8 | **Shaders without the vendor's compiler**: vertex programs, then the other 70 % of binds | Longest road. Not needed for the first milestones, as kept compiles do; needed for "no Vulkan" on a new phone or after an update | the learn loop as it runs (learn8 is read next) | Mac and iOS-off compiles; parallel to all |
| 9 | **`PvrPlatform` complete**: heaps, views, surfaces, events, depth state, parts; the real executor from the hook's | Turns "no drawing" into "no call". 1, 2, 4, 6, 7 are its parts; build them as such, not as hook-only code | `tests/guest_rings.rs` and run1 replayed against it | Mac; build slot |
| 10 | **cameracaptured**, then small processes, mips, queries | Once a boot, 0.4 s of GPU. Two kernels need imageblocks. First find out what happens if it is told "no" | a camera run; a run where its compute fails on purpose | later |

**In parallel now:** 7's capture package, 2's reading of the call logs, 9's list against run1, and 8, none of which needs the build slot to begin. **Never two at once:** phone runs; library builds.
**Two traps.** The hook's code can grow around Vulkan's objects (`RecTexture`, turns) and then be thrown away at 9: write memory, order and present as modules that know no Vulkan type. And replies like
"pipeline refused" must reach iOS as an error, never as a black picture, once no Vulkan draws beneath.

## 4. The first milestone
**What the simplest frame is** [M run1]: 662 of the 1,645 frames (40 %) are one iOS pass plus the host's present pass, no blit, no compute, up to 276 frames in a row (all clean frames counted).
661 of them are the same shape, by its form backboardd's composite [G: the recording names no process]: 780x1740 BGRA8, colour 0 **loaded**, two memoryless colours behind it, mostly 12 to 18 draws, 10 to 13 textures; 11 pipelines in all, over 3 targets.
Sources: 163 textures in all; three quarters of the uses are linear textures over buffers (icons, glyphs), the rest are one full-screen picture
(a BGRA8 view of an sRGB texture) and small textures that iOS made on the device or in heaps.

**M0: one whole frame, iOS off, no Vulkan call at all. The smallest step.**
Composite, then the display's pass that samples it, two jobs in a row in one program, from recorded jobs (they hold their programs); the picture compared with Vulkan's.
- Already there: `replay1` sent one 88-draw composite that way, alone, in 2.9 ms after the kick; its source names no Vulkan call [C platform/examples/ui_replay.rs].
  Composites are recorded whole, with the earlier picture and Vulkan's result. Best is `shadow1/out/turn4/smelt-ui/equal-3` (Vulkan changed 295,216 pixels, in colour). Not ui9's `equal-3`:
  it changes no pixel, so it proves nothing. No new iOS run is needed. The display's pass came out equal on the phone (ui5, all1, all2), but
  the ones I looked at were the grey boot logo, where exchanged red and blue would not show.
- Built since, not run: `ui_replay --chain` gives the earlier picture, compares, and lets the display's RGBA8 job sample the first job's target (`pvr/sh/run_replay.sh`). I see no new decoding in it [G].
- Needs: a small change to `ui_replay`, one build, one iOS-off run with GPU submits of ours (ask the user: the standing yes names shadow mode). It proves the GPU side only, not iDroid's.

**M1: a run of idle home-screen frames under iOS that Vulkan does not draw.** Hook, turns `instead`, our present.
- Vulkan still submits: each turn copies what is loaded, releases, signals and takes back (SHARED-TARGETS.md). So this is "no Vulkan draw", **not** "no Vulkan work".
- In the way: steps 1 (sources in place) and 5; `instead` never ran on the phone; Smelt has never written iOS's own image. Replace mode: the user's yes for each run.

**M2: the same run without a Vulkan submit.** The three targets and the display's buffers belong to Smelt; Vulkan draws into them only in frames we refuse.
- In the way: steps 1, 2, 4. The hand-back at every refused frame is the hard part: half of the frames are refused today, so M2 pays only after step 3.

**M3: no Vulkan call in the process.** `PvrPlatform` under iDroid, boot to home screen.
- In the way: step 9 with all of 1 to 4 and 6; kept compiles for every pipeline, or step 8; a plan for cameracaptured's boot work (refuse it, first [G]).

**Why not one whole small process first?** Health (5 draws) or GeneralMapsWidg (blits only) look easier. But the host has one platform for all processes, and what they draw is an IOSurface that backboardd
reads through Vulkan. So a small process brings the whole of steps 1 and 2 plus a way to run two platforms side by side, and gains almost none of the GPU's time.

## 5. Not found out
- Whether SpringBoard, Photos and the other processes without a line submit GPU work; which blits GeneralMapsWidg does.
- Whether iOS reaches textures through argument buffers. If it does, a pass can use a texture that no command names.
- Whether a kick of ours can wait for a fence on the GPU (step 2), and what the camera needs.
- How much of the GPU time in 1a is Smelt's own disturbance: no run with the same use and the hook off was compared.

## 6. Design for step 4: a ring of our own buffers instead of the swapchain (2026-12-23; R1 is built and tested offline, not run)
**In short.** The app needs no change. gpu-host needs none for the first step either: it touches its pictures only through eight `AImageReader_*`/`AImage_*` calls, and our library is first in its
link order, so all eight can be ours, as two of them are today [C hybrid-lib/src/reader.rs; `readelf` of the built gpu-host: the eight are unversioned; the `AHardwareBuffer_*` ones are versioned and stay the platform's].
We hand gpu-host an image that is really a buffer of our ring; it sends, holds and releases it like any other. One small patch in reims comes only with the second step.

### 6a. What each side does today
| Side | What it needs from a picture | Where |
|---|---|---|
| The app | `kDisplayBuffer` {id, width, height} and the handle, once per buffer; then `kDisplayFrame` {id, sequence, flags} with an acquire fence or none. It keeps 16 buffers by id, sets sRGB itself on each frame, and answers `kDisplayReleased` with the sequence and perhaps a release fence | kernel/display_link.h; app/jni/display.c:536-592, 636-700 |
| gpu-host | On the reader's callback: acquire the image and its fence, take its buffer and the buffer's id, send. Holds at most 8 images by sequence; a release goes to `AImage_deleteAsync(image, fence)`. No link, no surface or a hidden layer: the image goes straight back | gpu/host/display_out.hpp:215-309, 365-374 |
| gpu-host, link lost with pictures out | makes a new reader, clears what it holds, deletes the old reader (which deletes its images) | display_out.hpp:127-157 |
| reims | acquires a swapchain image, draws the display's pass, presents. The guest's present is answered when that draw is scheduled, and gpu-host waits up to 50 ms for the "copied" notice (IDCP), which says the surface has been read | rt_window.rs:233-308; graphics.rs:2792, 3318; gpu-host.cpp:3398 |
| Smelt | with `SMELT_SCREEN=1` draws over Vulkan's picture in the reader's buffer, inside the acquire call; the source is the picture Vulkan copied to linear memory | platform/src/screen.rs |

So the answer to "what the screen's colour space needs" is: nothing from us, the app says sRGB for every buffer. Release fences: they come back through `AImage_deleteAsync`.

### 6b. The ring
- **Buffers:** `AHardwareBuffer_allocate`, 780x1740, RGBA8, the usage the reader's buffers have now (`0x100 | 0x800 | screen::USAGE`): the same linear layout with rows of 800 pixels that shadow117 to 132 drew into.
  The layout is read from each buffer and refused by name if it differs. About 5.6 MB each.
- **How many:** 6 at most. gpu-host's comment names 5 to 6 pictures out at once at 120 Hz. Ring and swapchain together must stay within the app's 16 ids, or the app throws out a buffer that is still in use. How many the swapchain has is
  the driver's to say (more than the 8 gpu-host may hold) and in no log I can read, so the ring counts them from the first frame, waits until 60 frames brought no new one, and takes what is left of 16.
- **A slot** is free, being drawn, or out (with gpu-host). `AImage_deleteAsync` on our image makes it free and leaves its release fence in the slot. Before we draw into the slot again that fence must have signalled; nobody waits for it, another slot is taken;
  a kick of ours that waits for a fence is not decoded (step 2).
- **No free slot:** never wait. That frame goes the way it goes without the ring.
- **The fence to the app:** none (-1), as our kick is waited for before the picture is handed over, as today. Handing over our own fence unwaited is a later gain, not needed here.
- **A deleted reader:** its slots that are still out are not used again. Their buffers are released and new ones allocated, so no id the app may know comes back with another picture.
- **Our images** are pointers into our own table, looked up by address; anything else goes to the platform's call unchanged.

### 6c. Steps
| Step | What changes | What Vulkan still does | What it proves | Needs |
|---|---|---|---|---|
| **R1, the smallest** | hybrid-lib only: the acquire call takes Vulkan's image as now, draws our job into a ring buffer **instead of over it**, gives Vulkan's image back at once, answers with ours. Any refusal: Vulkan's image as it came | everything, and its picture is thrown away | buffers we allocated on the glass; ids, sequence, release fences, reuse; link loss | a library build, one iOS-on run. No iDroid change |
| **R2** | one reims patch, at the place where the Linux direct route already leaves the draw early (`rt_window.rs`, before `swapchain.acquire`): ask the hook "do you show this one?". Yes: no acquire, no draw, no present; the draw's answers go as `shown_on_plane` lets them go, `notify_copied` when our kick has ended, and our library calls gpu-host's image listener itself | only the copy of the source into linear memory | presents without the swapchain. This is where time is saved | R1; the patch in `gpu/patches/reims-vgpu`; a run |
| **R3** | the source is iOS's own target in Smelt's rows (SHARED-TARGETS) | nothing for these frames | M2's display half | steps 1 and 2 of section 3 |

R2's open points, to settle before its patch is written:
- Where the source copy is recorded once the display's pass is not: today it hangs on that pass's command buffer.
- The order of mixed frames: the listener must be called in the order of the presents, so a Vulkan frame still on its way has to be waited for or counted (`screen::State::frames` does the counting today).
- `queued` surfaces are let go of at scheduling because Vulkan's one queue orders the guest's next write after the draw. Our kick is not in that queue, so the answers must wait for our fence. Letting them go early would tear.
- Pictures with a cursor, an overlay, a colour table or another size: refused, Vulkan draws them (the direct route refuses the same ones by name).

### 6d. Switches and safety
- `SMELT_RING=1`, only together with `SMELT_SCREEN=1`; off by default. R2 has its own, `SMELT_RING_ALONE=1`, and starts after 30 frames in a row as `SMELT_ALONE` does.
- **Both need the user's yes for each run: this is replace mode**, since what is on the glass is ours.
- One wrong thing turns the ring off for the session, with its reason in the log: a hang or a fault, a buffer of another layout, a release for a slot that is not out, a release fence that has not come 100 ms after the release.
  Vulkan's swapchain stays alive throughout, so the next frame is simply its own.
- The log each 100 frames: frames from the ring, frames without a free slot, buffers beside the window's (whose number we then know), out now and at most.
- **R1 as built:** the table is `platform/src/ring.rs`, tested on the Mac against a fake platform (1,000 frames, releases out of order, twice and late, a reader deleted with buffers out, no free slot, another size or layout,
  a fault). `hybrid-lib/src/reader.rs` answers five of the eight calls (new reader, acquire, buffer, delete image, delete reader); the other three need nothing. `AHardwareBuffer_allocate` gives the reader's layout (ring1:
  780x1740, rows of 800, format 1, usage 0xb03, as the window's). Still open: how many buffers the window has, and how the app and the compositor take two families of buffers in turn.
- **ring1 (2026-12-24, 35 s): no fault of the ring's, and no frame.** The first kick ended the screen's session: `session: buffer 0x8002386000`, a buffer of 2 MiB where a session holds 1 MiB at most.
  It is a block of the runtime's ring, 32 chunks of 64 KiB of different command buffers; our draw is pushed the address of its first one, "the zero range", of which no load reads more than 16 bytes
  [C metal2vulkan-runtime/src/ring.rs, module text and CHUNK, BLOCK]. In shadow131 and 132 it came as that chunk's 16 pages. Since 14b7022 (2026-12-22 21:54, after both) the grab reads all of a long buffer that `vcown` asks for, and `vcown` then took the block whole.
  `SMELT_SCREEN` without the ring would fail the same way since then; ring1 is the first screen run after it (of 94 with kept arguments). The placing notes agree: 130 in ring1, 145 in shadow131: 16 pages for one record. Cure: a buffer above 256 KiB in the general heap never comes whole, only the draw's own ranges and the pushed chunk; and what a session cannot hold is refused by
  name before there is a connection, so such a frame is Vulkan's and the ring stays on. The session's check itself is as strict as before.
- **The first run:** `ALONE=0 MARK=1`, so that any frame the ring misses is a whole picture of Vulkan's. It must show:
  500 frames in a row from the ring, 0 unknown releases, 4 screenshots with iOS's picture and the green mark, crash 0; then the app closed and opened once with pictures out.

No diff is attached: R1 needs none in iDroid, and R2's open points above decide what its patch looks like.

## 7. What is left beside the render passes (2026-12-23)
The states are section 0's now; what follows is where they come from.
**Counts.** "Tonight" = gpu-host's own lines in the 52 logs of 2026-12-23, 01:48 to 06:06, most of them short Smelt runs from a boot on. They count encoders by process, not what a blit does. "run1" = the recording, all processes
together: boot = frames before 1245, UI = after. Processes that draw once and end are missing from tonight's lines (section 2).
**Under iOS Smelt takes none of this today:** the hook offers render passes only [C reims-vgpu-vulkan/src/offload.rs has no blit and no dispatch]. "Proven" below means as a job of ours, iOS off.

| Work | How often | Smelt | What is missing |
|---|---|---|---|
| **The two luma kernels** (backboardd) | tonight 163 encoders, 326 dispatches, **all in 2 of 52 runs** (all1 21, all2 142). run1: 10 encoders, all UI | **proven**: iOS's own kernels, three jobs with every word right on the phone (l_16f, l_16f_big, l_8b) | the hook does not offer compute; the kernels' programs still come from Vulkan's compile |
| **cameracaptured's boot work** | tonight in 50 of 52 runs, a boot: 401 compute encoders, 1,566 dispatches, 242 blits, 351 ms of GPU. run1: 37 kernels from 4 libraries, 2,083 dispatches with the luma ones | **refused**: 3 of the 37 do not convert (2 need imageblocks, 1 a storage texture), the other 34 were never captured. The builder also stops at 3 dispatches a kick; one buffer here has 431 | nothing, if the camera stays off: only the camera needs it (section 8). With the camera: 37 kernels |
| **Buffer to texture** | run1: 253 at boot, 54 in the UI (40 ASTC, mostly 162x162; 13 full screen, BGRA8 or 554). Boot: 180 RGBA16F of 7x8 and 2x64, 32 R16F, 14 larger RGBA16F (mostly 174x174 and 192x192), 27 others; no mip level by itself | **offline only**: words for BGRA8 with sides 8 to 64 and RGBA16F 16x16 and 32x16. ASTC and full screen refused: never captured | no GPU copy at all where our textures lie in rows: the CPU writes them (step 6). Else a capture for ASTC blocks and large sizes |
| **Buffer to buffer** | run1: 12 at boot, 122 in the UI | not built. One GPU fill proven (`rawfill`) | a CPU copy, once the order around it is ours (step 2) |
| **Texture to buffer** | run1: 18 at boot, 9 in the UI (8 full screen) | words exist for reading our own targets back, not for iOS's textures | the same as buffer to buffer |
| **Texture to texture** | run1: 114 at boot, 0 in the UI | not built | boot only. 69 come from the queue that also makes the 7 mip chains: they copy those chains level by level (R8, BGRA8). 45 are R16F 160x120 on the camera's own queues or unnamed ones, gone with the camera |
| **Mip chains** | run1: 7 at boot, 0 in the UI | not built as a blit. Drawing into a level: proven in shadow (mips2) | a draw per level; not urgent |
| **Passes that only clear** | run1: 6 of 21,569 (4 in the UI) | clears are taken with a draw; without one not tried | nothing urgent |
| **Buffer fill, indirect, tile, mesh** | run1: none | - | nothing to do |
| **Events between command buffers** | run1, UI: 6,111 signals, 2,162 waits | on the CPU only | **needed by every line above** (step 2) |

Blit encoders tonight by process: cameracaptured 12,102; backboardd 1,489 beside 1,115,177 passes (0.13 %; the most in one run 132, step4c); GeneralMapsWidg 975 in 14 runs; MercuryPosterEx 600 (12 a boot); iconservicesage 61; WidgetRenderer_ 53.

**What comes after the UI passes, by this count**
1. **Order and memory (steps 1 and 2)**, not another kind of work: every blit above becomes a CPU copy or disappears once the textures lie in our rows and we know when they are ready.
2. **Luma in the hook** is ready to be built but saves little: it ran in 2 of 52 runs. It is worth it for "no Vulkan in this frame", not for speed.
3. **The camera's boot work is the largest block nobody has** (99 % of tonight's compute encoders), and only the camera needs it (section 8): with the app's setting "iPhone camera" off it is gone.

**The camera's 2,069 boot dispatches of run1 against our builder, by group shape alone:** 1,211 are taken. Refused: 582 for the size of their threadgroup memory (540 of them one kernel with 2,048 bytes, 41 with 2,176, 1 with 8,704), 186 for more groups than
captured, 89 for a group taller than 32 or 160 and 224 threads, 1 for more than 16 bytes a thread. 366 of the 1,211 are the three kernels that do not convert, so 845 are left. Of the 360 command buffers 130 have at most 3 dispatches, the most a kick of ours
may have; the largest has 431. All this matters only if the camera is to run without Vulkan.

## 8. Prepared, not run: one boot without the camera's GPU work (2026-12-23)
**It needs no code.** iDroid has the switch, and the installed app has it too [read in the APK's `libikernel.so` and `classes.dex`]:
- `--gpu-not cameracaptured`: the program finds no accelerator, so Metal gives it no device, "as in a boot without a GPU" [C kernel/gpu.h:39]. No command fails halfway: there are none.
- With it ikernel leaves the camera out of the hardware iOS sees, because a camera without a GPU made the service abort again and again (iDroid #1672) [C kernel/iokit.cpp:508-517; the comparison is in the installed library].
- The app's own setting **"iPhone camera"** gives the same option: "Turn off to reduce memory and GPU use when you don't need the camera. Takes effect the next time iOS starts." It is on by default [C Gpu.java serviceOptions; Kernel.java:139].
- iDroid's development boots always run this way [C scripts/boot-gpu.sh:53,69].

**So half of the question is answered without a run:** iOS boots and works without this GPU work, and the camera does not. What only a run shows is what we gain on this phone and whether anything else misses it.

**Two ways**
1. The setting in the app, by the user: off, start iOS, later on again. Nothing to install. It is the way to keep, if the camera is not needed.
2. For one run by a script: `pvr/sh/nocamera.sh on OUTDIR` (iOS off), the usual **shadow** run, `report OUTDIR` while iOS is on, iOS off, `off OUTDIR`. It adds two lines to the app's `files/ikernel.args`, keeps the old file and puts it
   back. Tried against a fake `adb` only.

**What could go wrong for iOS**
| What | How likely | What to do |
|---|---|---|
| No camera in that boot: Camera app, QR codes, video calls, any app that takes a picture | **certain**, that is the switch | tell the user before; the next boot without it has the camera again |
| cameracaptured aborts and is started again without end: heat, battery, a slow phone | unlikely: the installed app leaves the camera out | `report` looks twice, 30 s apart: a new process number each time means STOP, iOS off, `off` |
| An app that expects a camera on an iPhone behaves badly or closes | possible [G] | note which one; nothing lasts |
| iOS remembers "no camera" somewhere (a control, a permission, an icon) | possible, not found in the sources [G] | after `off`: open the Camera app once and look |
| The file is left behind, so the camera stays away | only if `off` is forgotten or fails | `off` checks what it wrote; `state` in OUTDIR says a kept file is still waiting |
| A "safe" start of the app ignores `ikernel.args` | possible | `report` then shows cameracaptured with a GPU: the run says nothing |

The picture on the screen, Smelt's mode and our GPU submits are not touched by it. Vulkan draws as before.

**What the run answers.** Good: 0 lines of cameracaptured in gpu-host's log (1 in all 52 runs of 2026-12-23), one process number, the home screen, Photos, Control Center and the lock screen as always, crash 0.
Then about 1,566 dispatches, 401 compute and 242 blit encoders and 351 ms of GPU a boot are gone, and with them all compute but luma. Also worth reading: seconds to the home screen, since it makes 8,358 compute pipelines at boot (run1).
**What it does not answer:** the camera with our driver. Whoever wants the camera without Vulkan still needs its 37 kernels.
