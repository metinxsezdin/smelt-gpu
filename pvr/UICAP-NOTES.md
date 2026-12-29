# Captures for iOS's own UI passes: package capui1 (2026-12-22)

**Ran 2026-12-22: 32 PASS, 1 QUERY, 2 SKIP. The results are sections 6 to 11; sections 1 to 5 were written before the run** and are corrected where a line says so.

Generator `sh/gencapui.py`, program `captri20.c`, reader `tools/uicap_read.py`; package `$PVRSP/capui1` (35 jobs, 3 to 4 minutes at capshare2's speed, 6 to 7 at capshare1's).
Labels: [grabs] recorded passes of iOS's runtime (shadow101 to 104), [cap] captri captures, [rec] the call recording `~/idroid-m0/run1`, [src] metal2vulkan's source,
[mesa] a hint from open source, not a measurement. Pass counts: the census in UI-PASSES-PLAN.md (17,035 recorded passes). They are upper bounds, and most passes have several reasons.

## 1. What existing captures already settle (no job for it)
- **Loading colour 0** [grabs]. A loader is named by a descriptor {program / 4, mask << 16 | n}; the mask holds the tile words the loader writes: 1, 3, 4, f, 1f, 3f seen, and the first word each of
  12 loaders writes is in its mask (`uicap_read.py --mask`). For BGRA8 at word 2 there are two programs: `000f0004` loads it and clears the rest (reload2.bin), `00040002` loads it and leaves the
  rest alone. For RGBA16F at word 0: `000f0002` with a second RGBA16F cleared, `00030002` without. Each in 3 boots.
- **The image entry of a texture with levels** [grabs]. +0xc bit 29: it has levels. +0x10 bits 10-13: levels - 1 (3, 4, 7, 9, 10 seen; 224x112 has 4 levels in the recording, so it is not the full chain).
  +0x10 bits 0-3: the view's first level (0, 1, 2, 3 on one 8x8 RGBA16F image). Width, height and address stay the image's. Bit 29 lies inside what texstate.rs calls the 18-bit row length.
  Not seen: first level above 0 together with more than one level (job m_512x224_6_from1).
- **Tile layout of a VkRenderPass** [cap]. Right in all of capshare1, capshare2, capmix2, cap6 (74 jobs) and, but for pictures that were not checked, cap10, cap14, cap19, cap21.
- **RGBA8, 780x1740, alone**: shadow110 (the UI agent). **RG8 in rows**: one capture, capst `a_rg8_lin`; two sizes are missing.
- **Lines**: the grabs hold line draws; what is missing there is a compile for lines, not a capture of a pass.

## 2. Why colour 0 lies at tile word 2
The rule for iOS's passes [grabs]: the two-word formats first, then the others, each in slot order. BGRA8 + RGBA16F + R32F: 2, 0, 3 (11 grabs); BGRA8 + RGBA16F: 2, 0 (3). The other 11 grabs fit slot order
as well, which is what a VkRenderPass has (0, 2, 1). So the rule rests on two format lists; for BGRA8 + RG32F + BGRA8 it is a guess that `z_32x32_all` tests first.
- Not the shaders, the descriptor layout, the blending or the write masks: captrim2v draws `fixed_vert_lph_spc` + `fixed_frag_lph_cph` with all of these as iOS has them, and gets word 0.
- Not storing the attachments: 29 captri passes store all three and keep word 0.
- What is left [src]: the runtime renders dynamically (`vkCmdBeginRendering`, the pipeline knows formats only); no captri ever did. **Likely, not shown**: the r jobs add the runtime's settings one at
  a time (dynamic rendering, feedback loop, tile image, pipeline libraries, 17 dynamic states, the general layout for every image). A CONTRADICTED T cell can still be the answer: the job's tile words
show at which step they change. The g, h and z jobs have all six.
Two more things the package copies [src, `pass.rs`]: a colour Metal does not load is **cleared to zero**, not DONT_CARE; and a memoryless colour is not TRANSIENT, only not stored. 
**Corrected by the run:** what was
concluded here about 3D +0x4c / +0x50 bit 6 is wrong, see section 9.

## 3. What the package decides
| jobs | question | prediction (pred.txt) | passes |
|---|---|---|---|
| q_mips | how many levels may an image have in rows, exported, or in an AHardwareBuffer | none | all with levels |
| m_* (6) | where each texel of each level lies, uncompressed optimal; 5 of iOS's sizes | level 0 first, each level the padded size halved, no gaps [mesa]; Morton order [cap, sides 8 to 64] | 7,902, 1,397 of them alone |
| m_*_exp, _lin, _ahb | the same in exported memory, rows, an AHardwareBuffer | exported: the same. The others may be SKIP | the same |
| g_* (5) | a level as colour 0: its state, the address its store names, where the pixels land | tile word 2, mask 7, the level's place as above | 5,684, all with the m reason too |
| h_* (5) | RGBA16F + RGBA16F in rows, 4 loaded, 1 cleared; 2 with a side of 20 or less | word 0, mask f, the state's words | 3,528 of the hook's 3,706 |
| z_* (7) | BGRA8 + RG32F + BGRA8: tile words, RG32F's store code; what D32S8, its clear and a stencil test change | words 2, 0, 3 | 545, none alone |
| s_rg8_* (2) | RG8 in rows, sizes 2 and 3 | the entry | 270, 187 alone |
| r_* (6) | section 2 | words 2, 0, 3 from the first step on (a guess) | none by itself |

A CONFIRMED z cell speaks of the tile words and the loader. The depth and stencil words have no prediction: `--pair z_478x243_col z_478x243_ds`, `.._ds .._dsclr`, `.._dsclr .._sten` print what each step
changes. D32S8 alone has three sizes; its clear and the stencil test have one each, below the decoding rule, so those stay refusals after this run.

## 4. How far it was tried
- Every option on the Mac: SwiftShader and KosmicKrisp from the Android emulator. All pictures right, but in changed copies of captri20: neither has compression control or renders to linear images, KosmicKrisp has
  no pipeline libraries, and SwiftShader draws nothing with a dynamic viewport count (KosmicKrisp does). Exported memory and the AHardwareBuffer were never tried. Nothing ran on the phone.
- captri20 prints the same as captri19 for 61 jobs of 6 older packages (SwiftShader).
- The reader: older packages as above. Made to be wrong it says so: capshare1 `p3_ld_780x1740` taken as iOS's (`--as-dyn`), one flipped bit in a texture dump, a dump in another driver's layout (it then
  names that layout). Missing, FAIL and SKIP jobs leave a cell OPEN.

## 5. Open even if every job passes
- Writing levels: Smelt would have to place the texels itself, and the hook copies level 0 only. The mip fields are proven on BGRA8, R8, RG8 and RGBA16F entries, the texel places on BGRA8 only.
- Sides over 512, and a level as target in rows (the driver may not make one).
- Depth and stencil: more sizes, references, depth values. Format 542 (two planes), 204 (ASTC), 550, 554; 4 samples.
- **capui2**, the next package (list: section 12): depth and stencil to 3 values each; a partial render (57,172 draws are behind the 1000-triangle limit, a design is in UI-PASSES-PLAN.md); 542 once the runtime's second plane is understood.

## 6. The run, and two faults of the reader
Every frozen prediction held (pred.txt unchanged). `$PVRSP/capui1/read.txt` said CONTRADICTED three times; `read2.txt` is the mended reader's output.
- **"0 texels found" (M1, exported M2):** the .tex dumps are empty (0 bytes). captri20 read its own mapping through the kernel (`process_vm_readv`), which reads no mapping of the driver's. The logger's
  `.va.ta3d` holds the same memory, so nothing has to be repeated. Neither compression nor another layout was the cause: entry +0x1c is 0 and the texels lie there in the clear.
- **"level at 0x70000, predicted 0x80000" (G):** the prediction is a GPU address, captri printed the place in the CPU's mapping. They differ because the image has holes (section 7). The address the
  end-of-tile program names is the predicted one in 5 of 5.
- h_200x440_clr "no image state": a colour 0 that is cleared has none before the copy back; only a loading pass needs it.
- Left OPEN: linear images and AHardwareBuffers with levels do not exist (SKIP, q_mips); exported memory has one size, equal in all 152,880 texels.
The reader was mended after seeing the data. The offsets, entries and tile words it checks were frozen before; the rule of the holes was not.

## 7. Where the texels of an image with levels lie [cap, 5 sizes, 366,000 different texels, every one]
Uncompressed optimal BGRA8. With Wp, Hp the sides rounded up to powers of two:
- Level l begins at the sum over k < l of max(Wp >> k, 1) * max(Hp >> k, 1) * 4 bytes. No gaps, no alignment (level 5 of 512x224 begins at 0xaa800).
- In it texel (x, y) lies at `twiddle(x, y)` of a block max(Wp >> l, 1) x max(Hp >> l, 1): the rule of `upload::twiddle_index`, now seen for sides 8 to 512 and for sides that are no power of two.
- **Holes:** the vendor backs only the 4 KiB pages that hold a texel, exactly those (155 of 171 for 512x224x6, 109 of 170 for 224x336x4; none are missing for 256x256x5). The memory, as the CPU maps it, holds the
  backed pages in address order. `uicap_read.level_pages` gives the list.
- The image entry is the one of section 1 for all of it; with first level 1 and 4 levels +0x10 is 0xd01, so the two fields are independent.
- **A level as colour 0** (5 levels of 3 images): the end-of-tile program names the level's address (words as in rows; address bit 11 is bit 8 of word 1). 3D +0xf8 = clog2 W << 24, clog2 H << 29 and 0x00582900,
  +0x100 / +0x104 / +0x10c = H-1, W-1, Wp-1 of the level, render size exact. Tile word 2, mask 7. As a plain target of the level's size.
- Compressed or not: with the attachment feedback loop's usage (r_dyn2 on) the driver leaves compression off (3D +0xf8 bit 3 goes from 1 to 0). iOS's render targets have that usage, and its blur chains in
  the grabs (224x112, 68x72, 152x148) are plain. Its 512x512 images with a full chain are compressed (+0xc bit 13); those are only sampled.

## 8. Why tile word 2: dynamic rendering alone
r_dyn1 (vkCmdBeginRendering, nothing else of the runtime) already has 2, 0, 3; the five further settings change no tile word. BGRA8 + RG32F + BGRA8 has 2, 0, 3 too, so the rule of section 2 now rests on three format lists.
What else the settings change in the 3D command: r_dyn2 clears bit 3 of +0xf8, +0x110 and +0x128 (compression); r_dyn4 moves programs. RG32F's store group has format code 0x2020 (word B 2020019c at tile word 0; one capture).

## 9. RGBA16F as colour 0, with RGBA16F behind it, in rows [cap, 4 loaded sizes, 1 cleared]
Beside our BGRA8 pass of 4 tile words (3D +0x10 = 1 in both) these change; all else follows the size as before:
| what | BGRA8 at word 2 | RGBA16F at word 0 |
|---|---|---|
| end-of-tile program, words 2 and 4 | 0090019c, 0000419c | 0400019c, 0000019c |
| 3D +0xf8 (rows) | 00182900 | 001a2100 |
| 0xf040011000 +0 (loading), +0x10 | (W-1 & 31) << 27 and 0x0006221c, 0x100 | the same and 0x000e029c, 0 |
| the same +4, +0xc | (W-1) >> 5 and (H-1) << 10; 0x40000000, (row-1) << 14, address bits 32 to 39 | the same, row in texels of 8 bytes |
| background descriptor's mask, LOAD | 000f0004 | 000f0002 |
| clear values, LOAD | 04001100 and the other 3 words | 04001100 and 2 words of zeros (3 words) |
| clear values, CLEAR | 4 words | 2 words of halves (0.1, 0.5, 2.5, -1 is 38002e66 bc004100), then 2 zeros |
| loading program | reload2.bin | 15 words, sha c4355c1824e5, the same as in the grabs and in cap21: `$PVRSP/capui1/reload0_rgba16f.bin` (vendor code, not in git) |
- `uipass::Reload` is keyed by tile word alone. reload3.bin also loads word 0, but for BGRA8: the key needs the format too.
- The render size is exact here (3D +0x68 to +0x88, TA +0x84), also with 2 or 3 attachments. It was rounded up to 8 in the older captures, whose attachments behind colour 0 were compressed. Our UI jobs send it exact.
- **3D +0x4c / +0x50 bit 6** is set when an attachment is cleared **and stored**: 143 of 143 log captures. `passes::bit6_4c` asks "cleared and not memoryless", which is wrong for the 10 that clear a colour
  they neither store nor call transient. For our passes both give the same: clear when colour 0 is loaded, set when it is cleared. So iOS-like passes and ours agree, as the 31 equal pictures say. Nothing to change in a job.
- **A difference that will matter once a partial render happens:** with more than one attachment, colour 0 alone stored and the others not transient (16 jobs), the vendor has 3D +0x1f0 =
  08000001, +0x220 = 0x80000, and one common reloading program for partial renders with descriptor 00010004. With transient attachments, and in our job, they are 10000001, 0, and a program of the pass. The grabs
  hold that common program (same sha, 4 boots), so iOS's own passes have this form. What +0x220 bit 19 does is not known. It bears on UI-PASSES-PLAN's triangle limit, not on today's pictures.

## 10. Depth and stencil D32S8 (not stored, 3 sizes): what the 3D command gains
+0xb8, +0xc0, +0xc8, +0xd0: the image's address. +0xe0 / +0xe4: clog2 W at bits 24 to 27, clog2 H at bits 29 to 32, and 0x400000. +0xe8 = H-1, +0xec = W-1. +0x224 = +0x228 = Wp * Hp * 8 bytes. +0x60 = 0x460000 and +0x220 bits 7
and 8: constant in the 3. Clearing depth to 1.0 writes 3f800000 at +0x34 and nothing else (one value). The stencil test and its reference change no word of the TA or 3D command: they are in the stream, where `multi.rs` keeps them.

RG8 in rows is settled (3 sizes): `texstate` builds it, `uipass` and `uilive` refuse it by a list, and `uilive::bytes_of` needs `30 => 2`.

## 11. A way for textures with levels
No memory both drivers can share in rows has levels (q_mips), so a level can only be read in the layout of section 7.
| | (a) iOS's own image, exported, in place | (b) the hook copies every level, we place the texels | (c) Vulkan copies the levels into a pool of exported images of our own making |
|---|---|---|---|
| proven | layout and entry of an exported image equal to a plain one (1 size); a level as target: tile words, the store's address, size words (5) | layout, holes irrelevant (we map every page), entry, sampler words are the process's own | as (a) for the layout |
| not proven | our import mapped page by page around the holes (6.33; imports so far were whole and in one piece); that each of iOS's chains is uncompressed; the hand-over between the drivers | our job sampling it: no job of ours read a texture with levels yet | our import, as (a); that Vulkan may make them uncompressed with our usage (it did here) |
| cost a frame | no copy. A wait on each side for the hand-over | recording, frames that sample levels: 1.6 MB at the median, 7.4 MB at the 90th percentile, 37 MB at most, counted per binding. The straight copy of 5.4 MB cost 1.1 ms; twiddling costs more, not measured | the same bytes, copied by the GPU; no CPU work |
| iDroid must | make these images with exportable memory, give the descriptor and size, and the turns of SHARED-TARGETS.md | `PassCopies::one`: a loop over the levels, `Late` with an offset and row length for each | make and keep the pool, copy into it, hand the descriptors over once |

**Recommended: (b) now, (a) as the goal.** (b) needs one small change in iDroid and no shared memory, everything it stands on is measured, and shadow mode compares its picture with Vulkan's. The entry and the layout are those
of (a), so (a) later changes only the address and the mapping. (b) must not become the fast path: at the 90th percentile its copy alone is over a millisecond. (c) is the way out if iDroid's images cannot be made exportable.
Each frees nothing alone: of the 7,902 passes 1,397 have no other reason, 5,684 also draw into a level, which the hook does not offer (`color0`, `offload_colors`: level 0 only) and `uilive` refuses as "samples its own
target": it must compare the level as well as the texture. In shadow mode such a pass can go into rows of ours; its target words matter for (a) only.
Refuse until seen: compressed images (+0xc bit 13), other formats' levels, sides over 512, and a level that begins off a multiple of 0x800 as target (address bit 11 was seen once, lower bits never).

## 12. What the live run still refuses, and what capui2 must capture (mips1, 2026-12-22)
**Out of date:** the list that counts is section 0 of VULKAN-FREE-PLAN.md.

| refused in mips1 | settled by captures we have | still to capture |
|---|---|---|
| texture format 542, 1,759 passes | It is **two images**, plane 0 R8 and plane 1 RG8, both 4:4:4 [src: `plane_formats`]; both entries in rows are settled (`uipass::image`; RG8: section 10) | The **second descriptor set**: the shader takes plane 1 from set 2, binding 0, the same index as in set 1 [src: `arrays.rs`]. No job of ours ever bound a third set; the grabs of iOS's runtime were not searched for one. Three indices, so that its address and stride are seen; then once more with set 2 bound and not read |
| attachments (80, 105, 80), 210 | Tile words 2, 0, 3 (4 sizes) and loading colour 0 (3 sizes): the z jobs; D32S8's words at 3 sizes (section 10); the stencil test is in the stream | Clearing depth to 3 values (seen: 1.0) and stencil to 3; the test with 3 references; RG32F's store group a second and third time (seen once). Without them: only depth cleared to 1.0, and RG32F not stored |
| texture format 204 (ASTC 4x4), 129 | The entry's format code, sizes in texels: cap6 `r01_astc` 16x16, `r02_astc8` 8x8, optimal: word 0 is (W-1 & 31) << 27 and 0x310299, word 1 and 3 as for an uncompressed one | A third size, and the **order of the blocks** with a different colour in each: 780x1740, 162x162 and 342x162 are iOS's. (cap6's two are square, 4 and 2 blocks a side.) And whether +0xc bit 13 can be set for it |
| target format 81 (BGRA8 sRGB), 8 | Alone, cleared, stored, in rows: 64x64, 512x224, 780x1740 (capshare1 `t_srgb_*`), `passes::SRGB_SIZES` | Nothing for that form. Loaded, blended in rows, or with a second attachment: not seen. **Which form the 8 are is not known:** the log gives only the size, and the format is refused before the samples are looked at. The recording's own (INTEGRATION-NOTES) is memoryless, cleared, **2 samples with resolve**; that form has no capture. A log line with samples, load and store action and attachments would tell |

None of the four is freed by capui1 alone. **Order by passes: 542, the depth pass, ASTC.** 81 needs a log line first, not a capture.
For 542 and 204 the hook also has to copy: 542 plane by plane, 204 in blocks (`copied_bytes_per_pixel` knows neither).
Beside these capui2 keeps its older items: a partial render, and levels with a side over 512 or a last block under 8 (448x960 with 5, 32x88 with 4: 434 passes of the recording).

## 13. capui2, 62 jobs (2026-12-23, in two parts: the Wi-Fi link broke at `l_126`, the rest ran over the cable)
Package `$PVRSP/capui2` (`sh/gencapui2.py`, `capcover.c`), reader `tools/uicover_read.py`, its output `read.txt`. All 62 pictures PASS; the predictions were frozen first (pred.sha256 a64f0592...). One of them failed.

**Levels (11): 10 as predicted, every texel and entry word.** 32x88, 28x128, 32x400 with 4 levels (last blocks 4x16, 4x16, 4x64), 100x12 with 3 (32x4), 448x960, 448x768, 384x576 with 5; RGBA16F 224x112/4, 64x48/3,
256x256/5 (8 bytes a texel, the same places; code 0x1c, word 4 without 0x100). **The one against it: 20x40 with 4.** Its last level, 2x5, starts where the rule says (0x2a00), but its texels are in the order of a 2x8 block (its own
size rounded up), not of the halved 4x8 one. The two are the same unless a level is no more than half its block on a side. iOS has such chains: 36x124, 36x128 and 68x128 with 4 levels, 25 passes of the
recording, which `uimips` accepted before and would have placed wrong. **capui3** (`sh/gencapui3.py`, 10 images, 2026-12-23): the rule "a level is in the order of its own size" was frozen first and is right for all ten, also with two and three
such levels in a row (36x128 with 6) and in RGBA16F. `uimips` has it.

**The second plane (format 542; 7): decoded.**
- Set 2's array holds plane 1's entry at + 0x20 x the element plane 0 has in set 1's (elements 5, 300, 40000): RG8 in rows, as `texstate` builds it.
- A set has a block of one word a binding, the binding's array >> 4 (set 2: one word, padded to 0x10 bytes), in four copies. The fragment's PDS data loads one word of set 2's block behind set 1's, only if the shader reads it:
  {address, 0x80, 00092520 ...}; without it the DMA before carries the end bit (9000a003 for 1000a003).
- Set 2's array moves with other sets made before it (0xf040c70000, 0xf040e70000, 0xf041070000): read it from the block. At 0xf000010000 lies the driver's own copy of every view's entry; no program reads it.

**Depth and stencil (11, and the 4 of 542's target, 3 with D16): decoded.** The 3D words are section 10's at 8 more sizes; +0x34 is the clear depth (0, 0.25, 0.5, 1.0). The clear stencil value is the low byte of +0x38 (0, 1, 90, 255; 0x200 above it always). Each draw's state, right for 218 of 218 draws:
| item | bits |
|---|---|
| 0 | 18: stencil test on |
| 1 | 0-7 reference (0 without the test); 17-19 depth comparison (7 without the test); 21 depth is **not** written |
| 2 front, 4 back | 0-7 write mask; 8-15 read mask; 16-18 pass; 19-21 depth fail; 22-24 stencil fail; 25-27 comparison. Without the test item 2 is 0e000000 and item 4 is absent |
Comparisons and operations are Metal's (and Vulkan's) numbers: all 8 comparisons of each kind, all 8 operations in each place. A change of item 1 brings items 0 and 1, and 2 and 4 with the test on; a change of 2 or 4 alone brings 0, 2 and 4.

**Lines (5):** without indices the draw is an indexed line list's (`00080080 06000000`) with a record of 0x10 bytes for 0x20 (`00800010 ... 01000020`); 76, 126 and 314 corners.
Their state differs from a triangle draw's of the same program in two bits: bit 28 of item 1 and bit 15 of item 21 (`tex/flat`: all 226 states of triangle draws have both off, all 5 of line draws both
on). That is not all: see capui7 below for the word of the 0xed entry, which the comparison of the state items did not show. Not captured: lines with 32-bit indices.

**Textures (9):** A2R10G10B10 in rows (554): code 0x0e, swizzle as BGRA8, word 4 0x100. RGBA16Unorm in rows (110): code 0x1d, swizzle as RGBA8, word 4 0. ASTC 4x4: code 0x62, sizes in texels, word 7 0x10000, blocks of 16 bytes twiddled
in ceil(w/4) x ceil(h/4) rounded up to powers of two. Three sizes each.

**Colour 0 as 542 (RGBA16F + RG32F + BGRA8, 4) and as 554 / 550 (A2R10G10B10, 5):** at tile word 0, store codes 0x400 and 0x2480, tile masks 0x1f and 0x1f (0xf with RGBA16F alone behind). A clear of A2R10G10B10 is given as two halves a word.

**2 and 4 samples (6):** the stream's first rectangle carries 3 and 0xf; with D16, 3D +0x60 = 00440000, bit 3 of +0xe0 and bit 19 of +0x220 (the latter also without depth). What the resolve needs beside is not read out.

**1,000, 4,000, 16,000, 64,000 triangles (4):** the TA and 3D commands differ in two addresses only, which the vertex buffer moves; 130.3 is never called.

**The spill buffer reaches the kick at +16.** UI-PASSES-PLAN looked for it at +40 (`hZSBuffer`), which is 0 in all 300 log captures. The object of 130.1 is the kick's `hMSAAScratchBuffer` (+16) in 42 of them, in capui1 and capui2 exactly
the passes with a colour that is not stored, as all of iOS's have. It is made from memory that is backed on demand: 6.8 with flags 0x8303, 6.15 (the address only), 130.1 {flags, memory, reservation}. Its size is padded width x height x the pixel's
tile bytes rounded up to a power of two (16 for iOS's three colours: 32 MiB at 780x1740). Ours is 0. Its image states are at 0xf040011c20: 16 bytes a pixel, the pass's exact size.

## 14. capui4, 10 jobs (2026-12-23): many corners with a vertex program like iOS's
All pictures PASS. In every older capture with more than 900 corners the vertex program passes on the position alone; TA +0x5c is 0 there. With constants and a varying it is 0x10000 (10 of 10, predicted), and from 1,014 to 12,150 corners, in one
draw or 130, only addresses change, as in capui2. All ten have the spill buffer at the kick's +16 and 3D +0x1f0 = 08000001, +0x220 bit 19.
**Predicted wrong (4 jobs):** that transient colours do without it. They do not. What the 56 older captures with +0x1f0 = 10000001 and no spill buffer have in common (pm4, the base of our jobs, is of that kind) is not known.

## 15. capui5 (12 jobs) and capui6 (28), 2026-12-23: many scissors in one pass
338 triangles in up to 130 draws, each with a scissor or viewport of its own that cuts nothing off. All 40 pictures PASS.
**Decoded: the table of the scissors.** It starts at 0x800011f080 (TA +0x48, 3D +0x98; the same in every capture with a logged kick) and ends at TA +0x50 = 3D +0xa0 = 3D +0xa8 = start + 0x80 x (changes / 16, rounded up), so 8 bytes a change:
| changes | end |
|---|---|
| 1, 2, 9, 16 | 0x800011f100 |
| 17, 18, 19 | 0x800011f180 |
| 33, 40 | 0x800011f200 |
| 65 | 0x800011f300 |
| 130 | 0x800011f500 |

- capui5: 780x1740 with three colours like iOS's. capui6, predicted first and right 16 of 16: 832x1792, 352x352, 390x102, and RGBA16F alone at 780x1740, each with 16, 17, 33 and 65.
- **A change is a draw with `0a000000` in the stream**, the first draw included. A viewport's rectangle is one like a scissor's (`view_N`), and both at one draw are one (`both_17` ends where 17 do). A range of depth alone puts no rectangle into the
  stream and takes no room (`depth_33` ends where 1 does).
- The table lies in GPU-only memory: what is written there was not seen. Nothing else in the two commands follows the number of changes but where the pass's own program data lies (3D +0x54, +0x1d0), behind the draws'.

## 16. capui7, 30 jobs (2026-12-24): points, line strips, lines with a varying (30 of 30 pictures right, every prediction held, guesses included)

iOS's recording (`ui_census`): 235 draws of points, 249 of line lists, all without indices, one instance, one vertex function (`fixed_vert_lph_spc` with constant 3), which
states a point's size of 1.0. No line strip.

One program drawn as triangles (2 captures), lines (3) and points (4) differs in these words and no other of the memory but addresses:

| Word | triangles | lines | points |
|---|---|---|---|
| stream, primitive in bits 19 to 21 | 4 (`00200080`) | 1 (`00080080`) | 0 (`00000080`) |
| stream, behind the record | `00fc0020` | `01000020` | `01000020` |
| item 1, bits 28 to 31 | 0 | 1 | 4 |
| item 21, bit 15 | 0 | 1 | 0 |
| 0xed entry, word 2, bits 8 and 9 | 1 | **2** | 1 |

- The entry's field over all captures up to here: 2 in 20 of lines and strips (3 programs), 1 in triangles and points of one sample, 0 in 6 passes of 2 and 4 samples; our own compiler's notes
  have 2 for programs that sample with a bias. So a line's is known where the triangle's is 1, and nowhere else.
- **A point's size** (1, 2, 3.5, 8, 64, 511) is in no word of the state or the stream: it is an output of the vertex program (item 17 bit 18). The state is the same for points whose
  middle is outside the target; the part that is inside is drawn (the driver clips by user planes only).
- **Line strips** (12): `00100080 06000000 .. 00fc0020`, with 16-bit indices the same with the longer record; restart on: `ff900080 060000ff`, whether an index 0xffff occurs or
  not. The state is the lines'.
- How this is checked: `hybrid/cover/vendordiff.py` compares two of the vendor's jobs word for word, `platform/src/uiwhole.rs` a job of ours with the vendor's.

## 17. capui8, 19 jobs (2026-12-24): triangles, lines and points in one pass (19 of 19 pictures right)

**The vendor's driver splits a pass where lines begin or end.** Each run of lines is a render of its own, with its own TA and 3D command and its own stream (the next 2 KiB of the
same buffer); triangles, strips and points stay together. 19 passes, 37 renders, no exception: iOS's four shapes (3, 3, 5 and 2 renders), two kinds in each order, one line behind 300
triangles, 1,000 lines behind two, with a depth buffer and without. iOS's recording has no pass of lines alone: triangles stand before them, mostly points and triangles behind.

- **3D +0x44 and +0x48** say what the render draws: `00784000` lines, `00787000` all else (capui2, capui7: the same). A render with both does not exist. (Older jobs that only clear
  have `00784000` too, and D16 or 2 samples `00787800`.)
- **Between the renders** the vendor stores and loads the whole tile, all attachments, through its buffer for partial renders: 3D +0x4c and +0x50 bit 6, +0xf8, +0xfc, +0x10c, the store
  program, and from the second on the loader (start word `00010004`, 11 words of data). Of depth, 3D +0x60 differs (`00063000`, `00460300`). Not decoded: ours are passes of their own.
- **Each render** has a table of scissors of its own (+0x100 for each), and TA +0xa4 counts them in twos (0, 0, 2, 2, 4); 0 in every pass of one render (153 captures).
- **From triangles to points and back** items 0, 1 and 8 come again, as with any change of pipeline; item 0 at every bind of a pipeline.

**Ours** (`uipass::parts`): as many jobs as the vendor has renders, each but the first loading colour 0, which is the form of any pass that loads. The rest of the tile is not carried, so
a pass in parts is refused if a draw reads another attachment, if it has a depth buffer, or into RGBA8. `whole_jobs_are_the_vendors` holds each part against its render.

## 18. The passes with 2 and 4 samples, and 554 as a texture (2026-12-24, offline)

What iOS draws in the passes whose colour target has several samples, read from run1's own calls (all 6 there are). Refused by name, and still to be done if no pass is to go to Vulkan:

- **The 3D wallpaper** (`celosia main`; 5 passes alike in run1; `ui-target-format:81`, 4 to 17 passes at a start on the phone). 780x1740, BGRA8 sRGB, 2 samples, memoryless, cleared, resolved;
  6 indexed draws, 143,826 corners = 47,942 triangles. It needs, beside what `s2_*` (capui2) shows of the attachments:
  - parameter memory for 48,000 triangles in one pass: `uipass::Load`'s bound does not admit it. Our kick has carried 64,000 triangles since (section 22, with the order of what is left);
  - a D16 depth buffer, cleared, less-or-equal, written, not stored (our depth is format 260), with cull mode 2 beside it;
  - a program that fetches its own vertices (no vertex descriptor), with 6 textures;
  - the resolve of 2 samples, and an sRGB target.
- **An empty pass with 4 samples** (1 in run1; `ui-samples`, 1 or 2 a run on the phone): BGRA8, 396x396, memoryless, cleared, resolved, no draw. It needs a clear of the picture it resolves to.

- **Not known, sRGB with 4 samples and sRGB with 1:** 2 passes each in 3 of the 12 long runs with turns (step3j, step4, step4c: `targets not shared`), none in run1. `ui-target-format:81` counts them
  with the wallpaper, and the log keeps only that class's first detail. What they draw is not recorded.

That the phone's passes of the first two kinds are the same as run1's is supposed: size, format, load and store agree, more the log does not say.

**554 (`BGR10_XR`) as a texture:** in rows as A2R10G10B10 (capui2 `t10_*`, 780x1740, 195x435, 116x116): the entry's code 0x0e, channels as BGRA8's, word 4 0x100. metal2vulkan's view gives an
alpha of one; the captures' entries, capcover's own view, have the texture's. The programs take a texel for a code of the extended range where the texture's word names the format, so a word
that names another one is refused. Behind `SMELT_UI_XR=1`, by copies only; iDroid's hook has to copy it.

## 19. Passes into a part of their target (2026-12-24, offline; `SMELT_UI_PART=1`)

336 passes and 753 draws of run1; none in any phone log so far, so home and Settings do not have them. 294 load RGBA16F (686 draws: 370x802 of 384x832, 409x889 of 448x896, 799x1759 of 832x1792), 24 clear it (8 sizes),
15 leave BGRA8 undefined (125x125 and 165x115 of 192x128, 165x165 of 192x192), 3 more clear it with a viewport that is not the part's and stay refused (`ui-viewport`).

- **One that loads** is the job of the whole target with every draw's scissor cut to the part; the loading rectangle is not cut, so the rest is stored as it was loaded.
- **One that does not load** is a job as large as the part, and is compared in the part only: what Vulkan leaves outside is not ours to say.
- Neither goes into iOS's own image (`turn-part`): storing the untouched rest could meet another writer.
- No recorded grab of a phone run has such a pass. In its place the test takes a recorded pass that loads, cuts it, and holds the job against the whole pass's: only the scissors differ. A draw that reaches beyond the part is cut,
  one wholly outside draws nothing.

**Bar of its run, written before it:** at least 10 passes with ` part` that load are EQUAL, from at least 2 sizes, and at least 3 that do not load; each changed the picture; none DIFFERENT. Only a run that opens screens with such
passes can meet it. If the summary has none, the run says nothing about them.

## 20. capui9, 11 jobs (2026-12-24 10:30): clears into what 542, 554 and 550 are drawn as (11 of 11 pictures right, bad=0, near=0)

Predictions frozen before (pred.txt 3a3e8fd5...). **None was wrong**, the guesses from one capture included; the open question (which word holds which channel) is answered by `f_mixed`, `f_small`, `b_mixed`.
With capui2's three clears there are 14, counted by layout below.

| | 542 (RGBA16F, RG32F, BGRA8, depth) | 554 (A2R10G10B10, RGBA16F, R32F) | 550 (A2R10G10B10, RGBA16F) |
|---|---|---|---|
| clears seen | 6, sizes 64x64, 352x352, 704x352; 5 colours | 4, sizes 195x435, 780x1740; 4 colours | 4, sizes 116x116, 164x164, 294x294, 782x1742; 4 colours |
| values fetched (count in the background's data) | 5 | 5 | 4 |
| background descriptor | 00092560 001f0006 | the same | 00092540 000f0004 |
| background program | one for 542 and 554 | the same | another, one word fewer |
| 3D +0x4c, +0x50 | 00037540 | 00037540 | 00047540 |

- **The clear colour is the first two values, in all three layouts:** value 0 = red in the low half, green in the high half; value 1 = blue low, alpha high; each a 16-bit float. A ten-bit target gets the same two halves
  as RGBA16F, not a packed word: the end-of-tile program makes the ten bits of them. (0.25, -1, 2, 0.5) is bc003400 38004000; (0.75, 0, 0.25, 1) is 00003a00 3c003400.
- **The colour is in nothing else:** at one size `f_ones`, `f_mixed` and `f_zero2` differ in these two words of all commands and memory, and so do `b_ones` and `b_mixed`.
- **The values of the attachments behind colour 0 were 0 in every one of the 14,** as capcover clears them to 0. That values 2 to 4 are theirs, in the order of the slots, is supposed (RG32F two, BGRA8 one; RGBA16F two,
  R32F one; the counts fit) and not shown. iOS does not keep them and leaves them undefined, so a job of ours may write 0.
- **A load** (capui2, six): descriptor ...0004 / ...0002, one value fewer, value 0 is the target's state 04001300, 3D bit 6 of +0x4c off.
- **Not seen:** a ten-bit clear of a colour that a half does not hold exactly. By arithmetic a colour that is a ten-bit code comes back as that code (the half is off by a quarter of a step at most); one between two codes is
  rounded twice and can end a code beside Vulkan's direct rounding, if the vendor rounds differently from us. A job of ours that takes the vendor's halves has no such question.

## 21. A pass that draws nothing (2026-12-24; `SMELT_UI_EMPTY=1`; capempty, 12 jobs, 12 of 12 pictures right)

iOS has such passes: 4 in run1's UI part (all clear BGRA8 to 0: 780x1740 with three colours, 812x164 and 758x110 with two), and up to a few hundred in some phone runs (all2 274, ui8 127, tria1 80). One that loads
or leaves its target undefined has nothing to do; `uilive` says `ui-nothing`. One that clears becomes a job.

**Decoded, 13 captures:** capempty's eight `e_*` (780x1740 cleared to 0 and to a colour, 812x164, 64x64, RGBA16F 832x1792, 4 and 2 samples resolved at 396x396, one that loads), all as predicted, the guesses for several samples and for the load
included; tri `r05_clear`; and for the stream alone cap27h1 `h1_clr`, cap28 `s2_92x20_clr`, `s4_832x1792_clr`, cap29 `f1_102x222_clr`.
- The stream is the end word alone, `term >> 2, 0100c020`; the term block is as always, with one chunk of 8 bytes. The clear colour lies behind it as in every pass.
- No table of scissors: TA +0x48, +0x50 and 3D +0x98, +0xa0, +0xa8 are 0 (both words). TA +0x5c is 0. 3D +0x44 and +0x48 are 00784000, as for lines, also with 2 and 4 samples (with a draw 00787000, 4 samples too).
- Beside the same pass with a draw (four pairs) nothing else in the commands differs but where the data of the end of tile, the background and the partial render lie (3D +0x54, +0x1d0, +0x1e8).
- **The vendor sends a pass that loads and draws nothing, too.** It need not be sent: the picture stays as it is.

**Predicted wrong, by me, about the passes WITH a draw** (`g_*`, 4 of 4): TA +0x5c is 0 there as well, not 00010000. capui4 had said it already: the word is 0 where the vertex program gives the position alone, as capcover's `flat` does,
and 00010000 with constants and a varying. So it is no "has geometry". Our jobs with draws keep 00010000, as iOS's programs all have varyings.

- **The empty pass with 4 samples** still goes to Vulkan: iDroid's record has the memoryless picture of 4 samples and not the one it is resolved into. A pass without a draw could be offered as a clear of that one; it is a change in
  the hook (`color0`, `offload_colors`) and waits for the count of such passes.

## 22. The wallpaper's parameter memory, on paper (2026-12-24)

**Where our bound comes from.** `uipass::CORNERS_MOST` = 912,261 bytes = 0x200 pages x 4096 x 0.87 / 2: half of what the common free list holds at the start, less the 13 % the firmware keeps ready. It is ours, chosen so that no
growth and no partial render is needed; no capture says that anything ends there. The page of 4 KiB is inferred (0x41000 bytes of list for 0x10000 pages of 4 bytes).

**What the wallpaper asks.** 6 draws, 47,942 triangles, 143,826 indices over 24,810 vertices. Its vertex function gives 14 words (position 4, three outputs of 3 floats, one half) [read from the library's names; the vendor's count may differ].
| how the corners are kept | bytes |
|---|---|
| none shared (our bound's way of counting) | 8.05 million = 8.8 times our bound, 4.4 times what the list holds at the start |
| every vertex once | 1.39 million: fits the start, not our bound |
Behind the camera, outside the screen and turned away (cull mode 2, about half of a closed body) nothing need be kept. The lists of the tiles come on top; their size is not known.

**What the vendor allocates for that many: nothing more.** capui2's `x_1000` to `x_64000` (1,058, 4,050, 16,200, 64,082 triangles, none shared, position alone) make the same four free lists, the same sets, the same spill object, with the same
numbers, and never fill the spill object by themselves (130.3). `x_64000` has 192,246 corners, more than the wallpaper; at 16 bytes each that is 3.08 million, 1.7 times what the list holds at the start. Its picture is right, and from the kick to
the signalled fence it takes 6.0 ms against 4.0 to 5.4 of the smaller three. So one of three things happens under the driver, and nothing we captured tells them apart:
1. the list grows: the firmware asks the kernel (`RGXFWIF_FWCCB_CMD_FREELIST_GROW` [src]), 0x100 pages at a time up to 0x10000 = 256 MiB. For 8.05 million bytes that would be about seven times;
2. partial renders, into the spill memory the vendor always hands over (kick +16, backed on demand);
3. the corners are kept smaller than we count.
**For us 1 and 3 need nothing:** our lists are made with the vendor's numbers (0x100, 13, 0x200, 0x10000) and the growth is the kernel's. **2 would be a fault:** in the session's jobs there is no memory behind the address the partial-render program stores to. The
vendor's spill buffer is written (`kickopts::spill`, tried in the kick series of 2026-12-23) for 780x1740 with one sample, not in the sessions. [Corrected: the wallpaper's is as large, 0x2000000 bytes: it has one colour, 8 bytes a pixel and sample, where iOS's three-target passes have 16 a pixel. The store program is another.]

**Run: our kick carries 64,082 triangles** (2026-12-24, iOS off, the vendor's own jobs through our kick with the vendor's kind of spill buffer, one submit each):
| job | triangles | corners | bytes at 16 a corner | picture | us after the kick's return: TA, 3D |
|---|---|---|---|---|---|
| `x_4000` (many, 12:29; again in many64, 14:44) | 4,050 | 12,150 | 0.19 million | right, twice | 370, 913; 530, 931 |
| `x_16000` (many) | 16,200 | 48,600 | 0.78 million | right | 511, 939 |
| `x_64000` (many64b, 15:00) | 64,082 | 192,246 | 3.08 million | right, 1,357,200 of 1,357,200 pixels | 1,067, 1,708 |

many64 did not send `x_64000`: pvrexec.rs makes no prepared buffer over 1 MiB, and its vertices are 2.9; many64b has them in three. (The library's own jobs are held to the same 1 MiB a buffer; the wallpaper's 24,810 vertices will have to be
read where iOS has them, or in pieces.)

**What it shows:** the free lists, sets and contexts we make hold a pass with more corners than the wallpaper has (143,826), and with more bytes than the list holds at the start (1.82 million) as long as a corner takes 16. So our bound of 912,261 bytes is not where
anything ends.
**What it does not show:**
- **How.** The kernel gives 28 counts for the process (bridge call 1.14, `SMELT_KICK=stats`, branch param-stats); none moved between the kick and 5 ms after the last fence, with 4,050 triangles or with 64,082. Whether the list grew, something was rendered in part, or the
  corners are kept smaller than 16 bytes stays open: this kernel might not count any of it.
- **That it goes without the spill buffer.** All four submits had one. The session's jobs have none.
- **The wallpaper's bytes.** Its corners have 14 words, not 4: up to 8.05 million bytes if none are shared, 2.6 times what ran here; 1.39 million if every vertex is kept once. Which of the two it is, is not known.

**What is left for the wallpaper, in order.** The first needed no phone, 2 to 4 are one package, the last two are code.
1. **Read `s2_*` to the end: done** (2026-12-24, MSAA-NOTES section 4). The resolve, the samples' places, sRGB's background and the spill buffer's size are read, with nine jobs; most of it follows rules we have. Left over: one bit of 3D +0x44 (D16's or the 2 samples') and
   the store program of a partial render at 2 samples.
2. **The resolve into a picture in rows.** `s2_*` resolve into an optimal picture; the memory of iOS's target that we can reach has rows. The end-of-tile program already names the resolved picture as it does a target in rows, so
   one capture should confirm words we can predict. capcover makes an optimal one only: a small change to it. The same job without depth settles the bit of +0x44.
3. **D16 with draws that test and write, and culling.** The three D16 captures have one draw without a test. Less-or-equal and writing are decoded for format 260 only. Cull mode was never captured with another value than none, nor the front face: capcover has no option for
   them. Each takes both of its values, beside a pass that differs in nothing else.
4. **The size:** 48,000 triangles in 6 indexed draws, 24,810 vertices of 14 words, with 1 to 3 together, with and without shared vertices. Then the same job through our kick, as here, with the spill buffer and once without: this alone answers the bytes.
5. **The vertices the program fetches itself.** No vertex descriptor, so no fetch of ours beside the program: the vendor's compile of iOS's own pipeline should show buffers read by address, as pixel programs read theirs. Not looked at; if so, it is a rule in `pushbind` and `uilive::plan`
   and no capture.
6. **The bound, and the spill buffer for sessions:** from corners to the list at its most, as measured in 4, and a spill buffer in every job over the old bound.

What it is worth: 4 to 17 passes at a start of iOS, none later as far as the logs show. It is needed for a phone without Vulkan, not for speed.

## 23. capui10, 9 jobs (2026-12-24 15:13): RGBA16F with RG32F and RGBA16F behind it, 24 bytes a pixel

Why: 20 passes of kinds1, 194x194, all loading, refused as `ui-target-format:115`. The recording has none. Predictions frozen before (pred.txt 6466377c...).

**Pictures: 6 right, 3 "FAIL", and those three are the checker's fault, not the driver's.** The three are the jobs without a depth buffer (`h_*_plain`); the three that load with depth and the three that clear are right. capcover's scene `ios` tests stencil, and its
check goes on testing stencil where the pass has no depth buffer; Vulkan then lets every draw through. Calculated: the pixels in which "stencil alone" and "no test" give the same draw are 21,049, 69,696 and 1,728, exactly the counts of right pixels in the three captures, and the
pixels printed have the colour of the last draw. My prediction "every job: PASS" was wrong for them; a job without `ds` must not take `scene=ios`. Their words are read below all the same: they are the pass's, not the scene's.

| | this set | 542's (RGBA16F, RG32F, BGRA8: capui2, capui9) |
|---|---|---|
| background's second word, load / clear | 003f0004 / 003f0006 | 001f0004 / 001f0006 |
| so the tile words | six (mask 0x3f), 3 sizes | five (0x1f) |
| values fetched, load / clear | 5 / 6 | 4 / 5 |
| clear colour | the first two values, as halves (bc003400 38004000 for 0.25, -1, 2, 0.5), 3 colours | the same |
| value 0 of a load | 04001300 | 04001300 |
| end-of-tile program | word for word the same: colour 0 alone is stored, at tile word 0 | |
| background and partial render, first words of the descriptors | 00092560; 00091860 00110008 | the same |
| 3D +0x10, +0x4c and +0x50 | 2; 00037500 load, 00037540 clear | the same |

- **With and without depth:** end-of-tile, background and partial render are the same (3 pairs). What differs are the words of the depth buffer: 3D +0x60, +0xb8 to +0xd4, +0xe0 to +0xec, +0x220, +0x224, +0x228, all by the rules of section 13.
- **Right of the predictions:** colour 0 at tile word 0, six clear values with the colour in the first two, one end-of-tile program with and without depth. The tile does not shrink: no other word says so.
- **Not shown:** that RG32F lies in the words 2 and 3 and the second RGBA16F in 4 and 5. Only the number is; neither is stored, and both were cleared to 0. A job that keeps neither does not need it, as long as the pixel program is the vendor's compile for this set.
- The background's program is another than 542's, for loads and for clears; not taken apart.

**For us:** a pass into this set needs the layout above (`uilive::plan`, `passes`) and nothing that is not known. 20 of 298,645 passes; no code yet. Whether iOS's 20 have a depth buffer the refusal does not say; both are captured.

## 24. A chain of levels put into this order by the GPU (2026-12-29, on the Mac; off, in no row, NOT on the phone; `platform/src/uilevels.rs`)
For SHARED-TARGETS.md 18 (groups): where a pass reads several levels that its own row drew, the CPU waits, reads, places (`uimips::place`) and writes them while Vulkan waits.

**One picture.** The levels lie one behind the other, each a power of two long, and a square of 2^m by 2^m at a multiple of 4^m has the same inner order wherever it lies. So the whole chain is ONE picture in the texture unit's
order, and each level is one rectangle of it or a few. A pass that copies those rectangles into a target of that order writes `place`'s bytes. No program has to know the order, and one pass does all levels.

**The target.** Held word for word against the 5 captures of a level as colour 0 (section 7, `g_*`): cleared and uncompressed, its job is the one into rows but for the 3D command's +0xf8 and +0xfc: log2 of the width (bits 24 to 27)
and of the height (bits 29 to 32), both rounded up, and bit 22. +0x10c is the rounded width less one, which rows have too where the width is a power of two; other widths are refused. 5 widths and 5 heights captured
(`Desc::in_texture_order`, `tests/capshare.rs`). Its memory is that of both sides rounded up, so that no order the GPU could take leaves it.

**The program.** None of ours: iOS's own pipeline for a picture as it is, opaque (`70bf2a68`), with the nearest texel. Our compiler lacks nothing for it.

**What is needed** [rec, run1: 1,887 readings of a chain that the row itself drew, 127 chains, all levels read, 3 of them with a level that something else drew]
| | readings | |
|---|---|---|
| BGRA8 | 1,882, 123 chains | taken: 3 to 21 rectangles, targets of 32 to 512 by up to 1,504 |
| of them 104x32 with 3 levels, 512x224 with 6 | 434, 411 | the two of every row of Settings: 12 rectangles each |
| RGBA16F | 5, 4 chains | refused, `levels-format`: as a target it was captured in rows and compressed, never uncompressed in this order. The CPU's way stays for them |

**Drawn straight into this order by the row's own passes?** Not as cheap. The words are there for a level that clears, but iDroid's copy into iOS's image and the compare need every level in rows, and one job writes one target: it would
take a job for each level to bring them back (3 to 6), where this takes one for the chain. A level that loads was never captured so either.

**What it costs** [reckoned, 396 MHz, a busy queue]: a job 58 to 108 us (`plug`), a tile cleared and stored 0.153 us (`sizes`), a pixel 0.4 to 1.5 ns (a guess). 104x32: 60 to 115 us; 512x224: 158 to 376. Both together 0.2 to 0.5 ms of
the GPU, against some 3 ms reckoned for the CPU's way, all of it while Vulkan waits.

**On the Mac:** the finished job of each of the 123 chains, drawn by its own words (target, order, corners, entries, sampler; the two programs are iOS's and are not run), is `place`'s bytes, zeros included; the levels as pictures of the
job, or in landing buffers with rows of 3,120 bytes or their own. Faults that must be seen and are: a level one texel off, a rectangle one pixel off, two levels exchanged, a level or a rectangle missing, the linear filter, bit 22,
the logarithms, the sizes, the address.

**A dropped job.** In a row nobody fills the target, for that would be the CPU again. `Order::witness` names a word that no level covers: the pass always writes zero there, so another word put there first shows a drop.

**What ends the plan:** a byte that is not `place`'s in the package `levelpic` (`pvr/sh/genlevelpic.py`: 8 chains, one of them a control in rows; frozen, not run); or both chains of a Settings row over 3 ms of the GPU.
**Not shown by it:** the job in a row, behind the jobs that drew its levels and before its reader.
