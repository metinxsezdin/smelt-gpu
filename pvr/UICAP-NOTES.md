# Captures for iOS's own UI passes: package capui1 (2026-12-22, prepared, NOT run)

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
Two more things the package copies [src, `pass.rs`]: a colour Metal does not load is **cleared to zero**, not DONT_CARE; and a memoryless colour is not TRANSIENT, only not stored. By the rule of `passes::bit6_4c`
3D +0x4c / +0x50 bit 6 would then be set in iOS's own passes where Smelt's memoryless form has it clear [concluded, not seen]; the h jobs show it through capshare-read.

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
- **capui2**, the next package: depth and stencil to 3 values each; a partial render (57,172 draws are behind the 1000-triangle limit, a design is in UI-PASSES-PLAN.md); 542 once the runtime's second plane is understood.
