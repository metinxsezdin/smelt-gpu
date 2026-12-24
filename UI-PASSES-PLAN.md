# Moving iOS's own UI passes to Smelt: plan (2026-12-22)

From a read-only study by a helper agent. [V] verified in source, dumps or logs by it; [I] inferred; [C] needs a capture. Not re-checked line by line.

**The biggest risk is who owns the textures, not the shaders.** iOS's IOSurface and offscreen textures are Vulkan's own images in the vendor's compressed layout, not
shared memory [V]. Steps 1-6 make correct pictures but take almost no work from Vulkan, so no speed. **Do step 7's check first.**

## The push block (offline, 16 grabs of shadow103/104)
Rule: metal2vulkan `lower/push.rs` `tail_layout`. displayPresent [V]: +0, +8 buffers less 2^31; +0x10 `ZeroAddress` (16 zero bytes, was 0x8002386000);
+0x18, +0x38 `SlotBounds` {bind offset, length}; +0x40 texture {index, word}; +0x48 constexpr sampler; +0x64 `TailWord` 0.
- `SlotGuestBase`: buffer = address + offset - 2^31, texture or sampler = {our index, word}, nil = 0. Keep the scratch value of `ConstexprSampler`, `FetchedColor`,
  static `VertexBufferStride`, `StencilBit`. `ArgumentTableAddress`: a 16-aligned block with the spilled fields (past 248 bytes in the vertex stage, 256 in the fragment [C]).
- From the encoder or pass: `AlphaTestReference`, `ViewportCount`, `RenderTargetArrayLength`, `DepthRangeFold`, stride per bind. Everything else: a named refusal.

**State 2026-12-22 06:10.** Step 1 done (both bugs were real, `5459756`). Step 3 written and tested offline (`platform/src/pushbind.rs`): the push blocks of all 16 recorded
scratch draws come out word for word (296 words predicted, 41 kept from the scratch draw). Limit: those draws bind one buffer and one sampler to every slot, so
swapped slots would not show. Step 2 is three diffs in `$PVRSP/hybrid/pushbind/`, not applied yet (they go in after the shared-pictures diffs). Not wired: `vcown::scratch_texture` must
take several images and every sampler element; `RecPipeline.push` through `bridge::push()` to `IosDrawPlan`; then `pushbind::locate` + `write` in `IosExec::kick` in place of
`bind_present_vertices`. "nil = 0" below is wrong for buffers: an unbound slot is refused.

## Steps
1. Two bugs to fix: `ProgKey` (`hybrid.rs`) and `PhoneDraw` leave out blending, write masks and the vertex layout, so the cache can return a wrong program;
   `IosExec::layout` drops ISPA bit 25 and rebuilds it from c0's blend alone.
2. iDroid patch: `RecPipeline` gets the push fields, blocks, length and bindings; full sampler descriptors, texture word and swizzle.
3. A generic binder in place of `bind_present_vertices`; image and sampler elements per draw. Test: predict all 16 push blocks.
4. Vertex fetch: patch every address in the data (stride, {address, size}, control, extra addresses); real index records. **Built, see below.**
5. Several draws: through `draws::operands_from` and `layout_prog`, not `place_many`. The grabs hold iOS's own streams, up to 132 draws, to test against.
   **Built, see below** (not through `layout_prog`; the longest stream has 90 draws).
6. Shapes. Open [C]: viewport change with a pipeline change, 2-attachment LOAD, linear 780x1740 with 3 attachments, more than 3 pipelines a pass, RGBA16F c0, sRGB c0.
7. **Own the targets.** Candidate [I]: IOSurface and offscreen colour textures as linear dma-bufs (`new_exported_surface`) that both drivers use (our 11.0 import works).
   First ask the vendor's Vulkan whether it exports dma-bufs and takes such images in place; then measure the lost compression.
   The question to run and the route for each answer: `EXTERNAL-MEMORY.md`.
8. Other pipelines: the fixed pair covers 6 % of frames; with edr_scale, luma_boost and glass_background_cr 69 %; with glass_background_all 87 % (relative weights).

Smallest useful set: displayPresent, the final composite, every pass it samples from, and textures the CPU uploads.
`samples=` in the chain log counts bound textures, not MSAA (HANDOVER section 9 misreads it).

## Steps 4 and 5: built (2026-12-22, branch `many-draws`, offline, nothing wired in, nothing run on the phone)
Code: `smelt/smelt-cmd/src/multi.rs` (`build`, and `read` = a recorded stream as a draw list), `src/vfetch.rs` (vertex buffers), `platform/src/manydraws.rs`
(scratch compiles -> pipelines, programs placed once). Rules and score: `pvr/DRAWS-NOTES.md`, last section.

**Score** (`cargo test --test multi_grabs -- --nocapture` in `smelt/smelt-cmd`): 828 iOS streams, 3560 draws, up to 90 draws and 20 pipelines a pass; 826 streams equal in every
word. Of the 173,458 words our rules make, 39 differ, all in the first draw of two passes. The 855 vendor captures of other jobs: 855 equal. A scratch compile gives the same pipeline
as iOS's own passes hold for the same programs: 26 of 26 (13 compiles; `find` refuses the other 12 grabs).

**The study's claims:**
- Confirmed: the data holds the stride, {address, size to the end of the buffer} and one more address per attribute offset; the Metal offset is in the address
  (5963 bindings, 4 buffer ends, each on a page). Index records are real: 16-bit, address with the offset, first index 0, base vertex 0.
- Wrong: "control" is not patched. It names registers and the address pair, and belongs to the program.
- Wrong: 132 draws. The longest stream has 90. Likely cause: behind a stream's end word the buffer often holds the rest of an older one.
- Wrong: `draws::operands_from` / `layout_prog`. They know one topology, one instance, fixed ISPCTL / ISPA words, four state headers, and no scissor above 32x32.
- Answered without a capture: more than 3 pipelines a pass (up to 20 here).

**Calls to add** (in the live path, once per pass):
1. When a pipeline is compiled: `vcown::find` as today, then `Programs::add(&found)` on one `manydraws::Programs` kept for the session. Its `Arena` is PDS code, USC code and 0xed
   entries that the job maps and that nothing else uses. Keep the `Compiled` it returns: the pipeline, and the scratch draw's push block.
2. Per draw a `multi::Draw`: `push` = the words of `pushbind::write(description, bound, &compiled.push)`; `buffers` = one `vfetch::Buffer { stride, va: buffer + offset, size: length - offset }` per Vulkan binding in binding
   order; index buffer + offset; counts; scissor; `Viewport::flipped(w, h)` with the viewport's own size (3536 of iOS's 3560 draws; the 24 upright ones, `Viewport::of`,
   are helper draws without varyings). Refuse a viewport origin other than 0, 0. A base instance other than 0 must be refused by the caller: `Draw` has no field for it.
3. `multi::build(&pass, &place)`, then write `Programs::blocks` and `manydraws::writes(&built)`. `place`: the stream at 0xeb00002000, constants and PDS data in buffers of their own
   (`consts_bytes`, `pds_bytes` say how much was used), clear of the base pass's PDS data.
4. In the base: the TA +0x18 record's words 0 and 2 = `manydraws::state_record(&built)`; the two background DMA sources (3D +0x1c8 / +0x1e0 data) = `built.term + 4 * (count_word + 2)` and the
   pass's second word after it, as `vcown::place` step 5 does. **Never run `place`'s step 6 on such a pass**: it copies the base's words over
   the term block's first chunk entry, {stream offset / 8, length / 8}, and the base's length is that of one draw. Then `pass_words` = the pass's clear and end words; the ISPA slot = `built.states[0] + 8`.
5. Map `manydraws::needs(&pipeline)` with the compile's words (`VendorFound::bufs`), the guest's vertex and index buffers, the texture and sampler elements the push blocks name, and the
   compile's own sampler pages (`VendorFound::pages`).

**Named refusals left:** viewport and pipeline change together; a new scissor or viewport in a multisampled pass; strips with 32-bit indices; lines without 16-bit indices; a base
vertex without indices; more than 2 vertex bindings; buffers over 4 GiB; a pipeline without a shared program; a USC program over 2 KiB (`find` cuts it); empty draws and scissors.

**Captures needed** (vendor driver, iOS off, one 32x32 target unless said; designed, not built):
- *Viewport with pipeline change.* 3 jobs, 2 draws, 2 pipelines, the second draw with viewport 8,8,16,16: alone; with blending on; with a new scissor too. Expected: state header 0x981 / 0x983 / 0xd81 and
  the rectangles as today. iOS does not need it: none of its 2732 later draws changes the viewport.
- *Scissor in a multisampled pass.* 3 jobs (2, 4, 8 samples), 2 draws of one pipeline, the second with scissor 4,4,8,8. Question: the word after the last rectangle, 2 or the sample mask.
- *Partial render.* 3 jobs at 780x1740, one pipeline with one vec4 binding, 90 indexed draws of 1k, 8k and 64k triangles each. Dump the stream, the TA / 3D commands and the free lists' state. Question: does the
  driver change anything in the stream or commands, and which size first runs the SPM program. Until then keep `build` to passes no larger than what ran.
- *Term word 1.* 3 jobs with a 256x256 target and render areas 32x32, 64x32, 128x64. Question: does the word give the target's size or the render area's. The grabs do not tell (it is an input of `build`).
- *Restart with 32-bit indices*, only if a guest pass asks for it: 1 strip job, expected words 0xffa80080 0x06ffffff. *Base instance*: 3 jobs with 1, 2, 5 on a `gl_InstanceIndex` shader.

## What is refused, and what lifting it would give (2026-12-22, branch `ui-refusals`)
**Out of date:** the list that counts is section 0 of VULKAN-FREE-PLAN.md.

Counted by `platform/examples/ui_census.rs`: every pass of the recording `~/idroid-m0/run1` from frame 1245 is put to `uilive::plan`, each reason taken out in turn to see the next.
`cargo run --offline --features hybrid,ui --example ui_census -- ~/idroid-m0/run1 PROFILE.json` (PROFILE: metal2vulkan's `amd-780m-radv.json`; its 256 push bytes are the phone's).
**17,035 passes, 159,624 draws**, gpu-host's own present pass left out. An upper bound: what only the phone's compile tells, and what needs the buffers' bytes, is not in it.

| | passes | draws |
|---|---|---|
| taken before (`d42458a`) | 4,319 (25.4 %) | 23,579 (14.8 %) |
| taken now | 4,443 (26.1 %) | 26,281 (16.5 %) |
| of these CLEAR and DONTCARE (no switch) | 2,367 (13.9 %) | 3,361 (2.1 %) |
| of these LOAD (`SMELT_UI_LOAD=1`) | 2,076 (12.2 %) | 22,920 (14.4 %) |

The hook hands over 7,645 of the 17,035; of those 58 % are taken now. "Taken before" is what `plan` said yes to: none of them could have come out right, as the pass stored the wrong tile
word. The earlier "37 % of the CLEAR passes" is too high: its script did not look at an attachment's mip level. It is 2,040 of 9,577 (21.3 %).

| reason | passes | draws | alone | what is missing |
|---|---|---|---|---|
| `ui-mipmaps`: a shader's own sampler reads levels (blur, glass) | 7,902 (46.4 %) | 59,487 (37.3 %) | 1,397 / 25,652 | the hook copies level 0 only; images with several levels in rows: no capture |
| hook: colour 0 is a mip level (the blur chain) | 5,684 (33.4 %) | 5,684 (3.6 %) | 0 | iDroid: `color0()` and `offload_colors` take level 0 only. Every one also has `ui-mipmaps` |
| hook: colour 0 is RGBA16F, or 542, 550, 554 | 3,706 (21.8 %) | 8,355 (5.2 %) | 0 | iDroid: `offload::bytes_per_pixel`; and the target's words |
| `ui-limit`: over 1000 triangles | 476 (2.8 %) | 57,172 (35.8 %) | 462 / 55,722 | our own limit, until a partial render has been seen (above). iOS has up to 3,238 |
| attachments (80, 105, 80) with depth and stencil | 545 (3.2 %) | 2,103 (1.3 %) | 0 | the depth buffer, RG32F, the tile layout |
| `ui-texture-format:542` (two planes) | 516 (3.0 %) | 30,512 (19.1 %) | 101 / 5,829 | no copy of it in the hook, no entry of the second plane |
| `ui-size` | 270 (1.6 %) | 700 (0.4 %) | 0 | a target above 780x1740; nearly all RGBA16F |
| `ui-texture-format:30` (RG8) | 270 (1.6 %) | 1,508 (0.9 %) | 187 / 773 | one linear capture (`a_rg8_lin`, 16x16) in 2,484 dumps; two more sizes would do |
| `ui-primitive`: lines | 184 (1.1 %) | 2,319 (1.5 %) | 177 / 1,716 | one recorded form; ISPA and item 21 differ from triangles', and our compile draws triangles |
| `ui-texture-format:204` (ASTC) | 161 (0.9 %) | 6,936 (4.3 %) | 64 / 169 | no copy in the hook, no entry in rows |

The largest steps after today's: RGBA16F and `ui-mipmaps` with the hook's two limits (to 86.3 % of the passes, 39.7 % of the draws), then the triangle limit (74.9 % of the draws), then 542 (91.5 %).
The captures for loading at tile word 2, mipmaps, RGBA8, the depth attachments and 4 samples are `$PVRSP/capui1`'s. Not in it: RG8 in rows, lines, a partial render.

**Lifted, and on what:**
- *Colour 0's tile word* (ui1's zeros). With RGBA16F behind it the vendor keeps colour 0 at word 2, alone at 0: 25 of 25 scratch passes, by their end-of-tile program and by the pixel program's last write.
  Ran on the phone: ui2, 5 of 6 equal.
- *Loading at word 2.* `reload2.bin`: iOS's own program, in 21 grabs of three boots, named by a descriptor with the captured second word; its fetch is the captured loader's. Offline only.
- *Instances.* The draw record's second word equals the instance data a draw reads / 16 bytes for 2, 3, 4, 5, 6 and 11. Five recorded passes with instanced draws read back the same. Offline only; no compile of
  `path_blit_vert_lph`, `path_cubic_vert_1_lph` or `path_rect_vert_lph` has been recorded, which 24,655 of iOS's 25,217 instanced draws use.
- *RGBA8, alone and dontCare* (the display's pass; live only, not in the table). Every word of the pass and the target equals shadow110's job, which drew right.
- *Buffers after the commit* (ui2, submit 1, and `ui-vertex`). The record reads the runtime's copy of iOS's pages, which a commit brings up to date.

## Over 1000 triangles: a partial render, and how far away it is (2026-12-22)
When the parameter memory is full in the middle of a pass, the GPU stores its tiles to a spill buffer, frees the memory, and loads them again. No capture we have shows one.

**What it needs, and what our job has** (vendor: capshare1 `p3_clr_64x64`, `p3_clr_780x1740`, `t_bgra8_780x1740`; ours: ui4's last job)
| part | vendor | ours |
|---|---|---|
| store program (3D +0x1e4) | for the pass's size and spill address | yes, by the captured rule (`pr_program`); never run |
| spill buffer | address range reserved (6.15), object made (130.1), 16 bytes a pixel of 1024x2048 at 780x1740 | address only, **no memory behind it** |
| image state of the spill buffer (0xf040010020) | `58180299 001b2c18` + its address | **pm4's**: 32x32, one word a pixel, another address |
| spill object in the kick (`hZSBuffer`), its filling (130.3) | 0, and never called, in every capture | 0, never called |
| loading program (3D +0x1e0) | same words | same words |

So a partial render of ours would store to unmapped memory: a fault or a hang. We stay away from it instead. (capui2, 2026-12-23: the vendor does hand the buffer over, as the kick's `hMSAAScratchBuffer` at +16, and its memory is backed on
demand: pvr/UICAP-NOTES.md section 13. Ours can be made the same way.)

**Refused before the submit** (`uipass::Load`, class `ui-parameters`), only over 1000 triangles: more than 912,261 bytes of corners (three a triangle, each with all output words of its pipeline; iOS's largest pass has at most 621,696), or draws
over more tiles than any pass of ours that came out equal (109,060). The submit line says both. A DIFFERENT pass over the lower bound ends the run.
(The first form of this guard also counted tiles, against 109,060, and would have refused all of run1's 466 large passes.)

**Dropped passes: solved (2026-12-23): the table of the pass's scissors was too short.** The fence comes in time and no pixel is touched. The GPU writes the scissors of a pass into a table that only it sees; the vendor
ends it 0x80 bytes further for every 16 changes (`pvr/UICAP-NOTES.md` section 15), ours always ended after 16. The rule is `kickopts::scissors_end`, used where a job is finished; `uipass::check` refuses a job without it.
- **Shown by:** seven jobs of 17 to 81 changes draw with that one address changed (`$PVRSP/hybrid/dropped/scis`), six of them dropped each time before; all3's real pass (133 draws, 19 changes) is then equal to Vulkan's in all 1,357,200 pixels.
- **How it was found:** 17 changes drew and 18 did not, with several kinds of draw, one of them without any constants (`iso1`, `iso2`, predictions written first). 100 copies of a draw under one scissor draw.
- **What it was not, each tried on the phone or against captures:** corners, tiles, draws, constants, stream words; the tail pointers, a spill buffer, larger free lists, the rounded size (`SMELT_KICK`); our kick (three of the vendor's own
  passes with up to 12,150 corners draw through it). `ui-corners` and `ui-tiles` are gone. `ui-scissors` refuses more changes than were captured: 130 for BGRA8 at 780x1740, 65 at other sizes and for RGBA16F, 33 where the viewport changes.
- **Not explained:** all3's last pass drew with 21 changes and the short table. Without its draw 65 it was dropped. [inf] What the 18th entry overwrites matters by its value.
- The other addresses in the TA and 3D commands follow size, format, samples or a depth buffer, not an amount (312 captures); the pass's own program data lies behind the draws' in the vendor's, in front of them in ours.

**How much fits before one happens**
- [cap] Our free lists have the vendor's sizes: 0x4a pages of the pass and 0x200 common ones at the start, 0x100 more at a time, at most 0x10000.
- [src] The firmware asks the kernel to grow a list (`RGXFWIF_FWCCB_CMD_FREELIST_GROW`) and counts partial renders apart. [inf] It grows first, and a page is 4 KiB: 2.3 MiB at the start, 256 MiB at most.
- [inf] iOS's largest pass (3,238 triangles, 6,654 corners, 139 draws) needs at most 0.41 MiB for its corners, at 16 words each (the most of a recorded pipeline), and its lists. That is
  about a fifth of what is there before the first growth. The page size, the lists' share and the growth are not measured on this phone, so the limit goes up in steps.

**Runs** (shadow, `SMELT_UI_LOAD=1`: 472 of iOS's 476 such passes load). `SMELT_UI_TRIANGLES=MIN-MAX` draws, after the first equal clear, only passes between the two. Default 1000, never above 4000.
| step | switch | such passes in run1 | draws |
|---|---|---|---|
| 1 | `1000-2000` | 42 | 3,383 |
| 2 | `2000-2500` | 120 | 12,570 |
| 3 | `2500-3000` | 96 | 11,405 |
| 4 | `3000-3300` | 218 | 29,814 |

`SMELT_UI_MAX=4` each. A step is good when at least two submits over its lower bound say EQUAL with more than one colour, `d3_us - kick_us` stays under 5 ms, and `ta_us - kick_us` grows no faster than the
triangles. Stop at DIFFERENT, a late or missing fence, or a jump of either time at the same kind of pass: that is what a growth or a partial render would look like from outside. No submit at all is no
result: these passes use `path_*` pipelines, whose compile has not been seen; look for `not compiled path_...`.

**Captures that would decide it** (extends "Partial render" above): 780x1740, one pipeline, 1k, 8k, 64k triangles in a log capture. Look at `hZSBuffer` and 130.3 of each kick, 0xf040010020, and the first
size at which any of them changes.

## The display's RGBA8 pass: ran, but on a grey picture
ui5 (EACH=2): `displayPresentVertex+displayPresentFragment dontcare atts=1`, 780x1740, 2 of 2 EQUAL, 225 colours, tile word 0. Both frames are the boot logo, and every colour of it is grey, so red and blue
exchanged would not show. What is left: one EQUAL of the same line with colours that are not grey (`equal-N/vulkan.bgra`: some pixel whose first and third byte differ). The logo uses
up the two submits of the shape: `SMELT_UI_FROM=3500` waits for that many passes (in ui5 the first coloured full picture was pass 3413). The log says `(all grey ...)` where it is. The same words drew colour right in shadow110 through the other path.

## Textures with levels, and passes that draw into one (2026-12-22, branch `ui-mips`)
**Reading levels ran on the phone: mips1, 2 of 2 equal. Drawing into a level has been tested offline only.**
Way (b) of `pvr/UICAP-NOTES.md` section 11: iDroid's hook copies every level's rows, Smelt places them in the vendor's layout (`platform/src/uimips.rs`). (a), iOS's own image in place, has the same
layout and entry and stays the goal.

| | iDroid (`$PVRSP/hybrid/mips/`) | Smelt | passes taken by the census | draws |
|---|---|---|---|---|
| before | - | - | 26.1 % | 16.5 % |
| 1. reading levels | `mips-reims-vgpu.diff`: `PassCopies::one` | feature `ui` | 34.9 % | 33.2 % |
| 2. drawing into a level | `levels-reims-vgpu.diff`, on top of 1: `PassRecord::level`, `offer_levels`; `color0`, `offload_colors`, `offer_pass` | feature `levels` | 66.2 % | 36.6 % |

Both diffs go on before or after `hybrid/turn`'s. Smelt with `ui` alone builds with and without diff 1; `levels` needs both.
- **Without diff 1** the copy is level 0 alone. That shows by its length: the first such pass is refused before a submit, and no other is asked for.
- **A view that starts at a later level** is a texture of its own, of that level's size: so Metal describes it and the hook copies it. `uimips::entry` can name a first level (captured), but nothing needs it.
- **Drawing into a level:** the job is one of the level's size into rows of ours, like any small pass. The hook is told to drop our answer, so it never writes such a level; Smelt compares with that level of the copy.
  In shadow mode only, and only where `SMELT_UI=1` asked for them.
- **"Samples its own target"** now means the same level. Which level a shader reads is in its code or its constants, so it is not checked: a pass is taken if the sampler may read others. The copy is made after the
  pass, so the drawn level in it is already the new one; a shader that did read it would show as DIFFERENT.
- **Refused by name:** formats other than BGRA8, a side over 512 (448x960, 448x768), chains whose last block has a side under 8 (32x88 with 4 levels), loading a level (`ui-target-level`; not in the recording).
  Compressed images are not a case here: we get rows and make a plain one.
- RGBA16F as colour 0 stays refused (`ui-target-format:115`; the hook does not offer it either). It needs its own target in `iosgpu.rs`, the format in `Reload`'s key and the words of UICAP-NOTES section 9.

**Tests:** all 7 capui1 images rebuilt byte for byte from their pattern, their entries word for word; the 1249 recorded draws unchanged; the hook's copy on MoltenVK (4 levels, odd sides), with one floor check of the
runtime switched off for that run.
Diff 2 on MoltenVK, the same way: passes that clear levels 0 to 3 of a 64x40 texture; not asked for, only level 0 is offered; asked for, level 2 comes as 16x10 with every level's bytes behind it.
All of iOS's passes into a level use one pipeline, `downsample_blur_vert_lph` + `variable_blur_downsample_frag_lph`: **if its grab is lost, a run shows none of them.** The smallest are 4x15 and 16x5 (the
smallest pass that ran on the phone: 42x46). Our target is always the 780x1740 one, so only viewport and scissor get that small; 4x15 and 16x5 pass the offline check.
**Placing the texels, measured on the Mac (M3, loaded), not on the phone:** about 3.5 GB/s: 512x224 with 6 levels 0.16 ms, 224x336 with 4 0.11 ms, 256x256 with 5 0.09 ms, 224x112 with 4 0.04 ms.

**Runs** (shadow): `LOAD=1 MIPS=1 EACH=2 sh $PVRSP/hybrid/shadow1/tools/ui.sh NAME 90 12`. `SMELT_UI_MIPS=1` draws only passes that read levels once a clearing pass came out equal. Good: EQUAL with more than one colour on
submits whose shape ends in `levels`, and for diff 2 in `levels into a level`.
