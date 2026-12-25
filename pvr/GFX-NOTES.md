# PVR: drawing one triangle, preparation (2026-12-17)

Offline work only: nothing was run on the phone. Sources: TI `ti-img-rogue-driver` 26.1.6967606
(`generated/volcanic/rgxta3d_bridge/common_rgxta3d_bridge.h`, `services/server/devices/volcanic/rgxta3d.c`,
`include/volcanic/rgxheapconfig.h`, `include/volcanic/rgx_fwif_shared.h`) and the existing captures in scratchpad
`pvrcompute/out/*.log` and `pvrsubmit/cap_*.log` (decoded with `tools/bridgedec.py`).

Each point says where it comes from: **[src]** = kernel source/header, **[cap]** = measured in a capture,
**[inf]** = inferred, not checked.

## Files

- `captri.c`: offscreen render through the vendor Vulkan driver. Options (one variable each): `colour=`, `pos=`
  (0 centred, 1 top-left quadrant, 2 whole target, 3 right half), `size=`, `tris=`, `vb=`, `depth=`, `clear=`, `dir=`
  (where the .spv files are). Submit 1 = the render pass alone; submit 2 = copy to a host buffer. Checks every pixel
  that is not on an edge; prints a map for size <= 64 and `RESULT PASS|FAIL`.
- `sh/tri.vert` (positions from `gl_VertexIndex` + push constants), `sh/tri_vb.vert` (vertex buffer), `sh/tri.frag`
  (colour from push constants at offset 32). Built with glslc `--target-env=vulkan1.1`, spirv-val clean.
- `fulllog_gfx.c` = `fulllog.c` + at 130.10: a `SUBMIT_DUMP_TA3D` line, the dump to `$PVRDUMP.ta3d`, and `CMD 130.10
  TA|3D|3DPR size=N <hex>` lines with the whole FW commands (the PTR lines only show 256 bytes).
- `vadump_gfx.c` = `vadump.c` + at 130.10 the dump to `$VADUMP.ta3d`; 512 mappings instead of 128.
- In both, 137.4 and 129.8 behave as before. The `.ta3d` name exists because the copy in submit 2 is probably a
  137.4 (or 129.8) job and would overwrite the dump otherwise **[inf]**.
- Build: `aarch64-linux-android33-clang -Wall -Wextra -Werror` (captri with `-lvulkan -lm`; loggers `-shared -fPIC`).
  Outputs in `pvr/build/tri/` (ignored by git).

## Bridge calls for one render

Group 130 = RGXTA3D **[src]**:

| Call | Name | in/out bytes **[src]** |
|---|---|---|
| 130.13 | RGXCreateRenderContext | 72 / 12 |
| 130.12 | RGXCreateFreeList | 41 / 12 |
| 130.11 | RGXCreateHWRTDataSet | 50 / 12 |
| 130.1 / 130.3 | RGXCreateZSBuffer / RGXPopulateZSBuffer | 24 / 12, 8 / 12 |
| **130.10** | **RGXKickTA3D2** (the render submit) | **256 / 12** |
| 130.0 / 130.5 / 130.6 / 130.2 / 130.4 | destroy HWRT set / free list / render context / ZS buffer, unpopulate | 8 / 4 |
| 130.7, 130.8, 130.9 | ZS store disable, set priority, context stalled | not needed **[inf]** |

Sequence (vendor order at device creation, same in all 7 compute captures and the fill capture **[cap]**):

1. Connect, memory context, 16 heaps: as in `rawcompute.c`.
2. **130.13 RGXCreateRenderContext** **[cap]**: `ui64RobustnessAddress 0`, `hPrivData` = the memory context private
   data (0x4), `i32Priority 1`, `ui32ContextFlags 0`, frag context data 0x78 bytes, geom context data 0xf8 bytes,
   framework command size 0, both max deadlines 0xffffffff, packed CCB size 0 (= defaults **[inf]**).
   Output `hRenderContext` 0x52. Same role as 129.0 in rawcompute (which has one 0x78-byte context data block);
   here two blocks, to be copied as CAPTURE data like the compute one. The geom data starts with
   `0xeb00000000` and contains words like `0x80000ba080` **[cap]**, so it holds GPU addresses (PDS / component
   control heap) that must be valid in va.bin **[inf]**.
3. Global free list **[cap]**: 6.8 PMR 0x41000 bytes, flags 0x4004004103, mapped (6.16) at **0xfa40000000**
   (heap 15 = `RGX_PM_ONLY_HEAP` **[src]**), then **130.12**: reservation, `hMemCtxPrivData` 0x4, no global list,
   grow 0x100 pages, threshold 13, init 0x200 pages, max 0x10000 pages, check 0. Output 0x57.
   0x41000 = 0x10000 pages x 4 bytes + 0x1000 state **[inf]**. The kernel checks: init <= max,
   grow <= max - init, threshold <= denominator, init > ready pages, the reservation large enough for max pages,
   and (dual memctx) the address inside the PM_ONLY heap **[src]**.
4. Local free list **[cap]**: 0x1000 bytes at 0xfa40041000, **130.12** with global = 0x57, grow 0, threshold 0,
   init 0x4a, max 0x60. Output 0x5a.
5. Buffers for the HWRT data set **[cap]**: MLists 0x2000 bytes at **0xfa00000000** (heap 14 =
   `RGX_PMMETA_PROTECT_HEAP` **[src]**), flags 0x4000103; 0x1000 at 0x8000122000 (flags 0x103); 0x1000 at
   0xfa00002000 (0x4000133); PM state 0x1000 at **0xfa00003000** (flags 0x4004103). Then a sync prim block (2.0),
   two 2.7 SyncAllocEvent + 2.2 SyncPrimSet (values 0).
6. **130.11 RGXCreateHWRTDataSet** **[cap]**: `sVHeapTableDevVAddr 0`, `hMListsReservation` (0xfa00000000),
   `hPMStatesReservation` (0xfa00003000), tail pointers array = {0x8000020400} (1 entry), free lists array =
   {local 0x5a, global 0x57}, `ui16MaxRTs 1`. The output is a *pointer* to a user array that the kernel fills with
   2 handles (0x66, 0x67). 1 tail pointer, 2 free lists and 2 RT data = the non-AGP config
   (`RGXMKIF_NUM_GEOMDATAS 1`, `RGXMKIF_NUM_RTDATAS 2`, `RGXMKIF_NUM_RTDATA_FREELISTS 2`) **[src+cap]**.
   The kernel checks 0 < MaxRTs <= RGX_MAX_RTA_INDICES and that both free lists have uniform sizes **[src]**.
7. The vendor then makes a second set (local free list 0x80, HWRT set 0x85/0x86) **[cap]**: probably one per
   frame in flight; one set should be enough for one render **[inf]**.
8. ZS buffer (130.1 + 130.3): **not in any capture**. Only needed for on-demand depth/stencil or partial renders
   (the kernel writes its FW address into the TA/3D command, or null) **[src]**. captri depth=1 will show if the
   vendor uses it.
9. **130.10 RGXKickTA3D2** (not yet captured). Input fields, packed, offsets **[src]**:
   `+0 ui64Deadline`, `+8 hKMHWRTDataSet` (one of the 2 handles), `+16 hMSAAScratchBuffer`, `+24 hPRFenceUFOSyncPrimBlock`,
   `+32 hRenderContext`, `+40 hZSBuffer`; pointers `+48..+96` client 3D update / TA fence / TA update offsets and values,
   sync PMR flags; `+104 pui83DCmd`, `+112 pui83DPRCmd`, `+120 pui8TACmd`, `+128` TA fence name, `+136` 3D fence
   name, `+144..+168` sync prim block handle arrays and sync PMRs; `+176 hCheckFence`, `+180 hCheckFence3D`,
   `+184 hUpdateTimeline`, `+188 hUpdateTimeline3D`; `+192 3DCmdSize`, `+196 3DPRCmdSize`, `+200..+208` client counts,
   `+212 ExtJobRef`, `+216 NumberOfDrawCalls`, `+220 NumberOfIndices`, `+224 NumberOfMRTs`, `+228 PDumpFlags`,
   `+232/+236` PR fence offset/value, `+240 RenderTargetSize`, `+244 SyncPMRCount`, `+248 TACmdSize`;
   bools `+252 bAbort`, `+253 bKick3D`, `+254 bKickPR`, `+255 bKickTA`. Output: error, TA fence, 3D fence.
   The kernel needs a non-null HWRT data set and TA/3D commands at least `sizeof(CMDTA3D_SHARED)` long; it
   overwrites `CMDTA3D_SHARED` at the start of each command (`CMD_COMMON` frame number u32, then `sHWRTData` FW
   address and 2 PR buffer FW addresses) **[src]**. A timeline >= 0 needs the matching fence output **[src]**.
   The TA/3D command bodies after that header are client/firmware types not in the kernel source: they must come
   from the capture.
10. Poll on the 3D fence; then destroys in reverse: 130.0 (each RT data handle), 130.5 local, 130.5 global, 130.6,
    and the memory calls **[cap]**.

### How it maps to rawcompute.c

| rawcompute | triangle |
|---|---|
| 129.0 compute context (0x78 context data) | 130.13 render context (0x78 frag + 0xf8 geom data) |
| nothing | 2 x 130.12 free lists + PM buffers on heaps 14/15 + 130.11 HWRT set |
| 129.8 KickCDM: one 0x78 FW command | 130.10: TA command + 3D command (+ PR command), two fences, two timelines |
| control stream at 0x8000371000 | TA: VDM control stream (draw, state); 3D: fragment setup **[inf]** |
| PDS + USC programs in va.bin | vertex shader, fragment shader, their PDS programs, plus clear/end-of-tile programs (USC/PDS heaps) **[inf]** |
| storage buffer 0x800036f000 | colour target (tiled/twiddled, maybe compressed: FBCDC heaps 7/8 exist) **[inf]** |

## Capture plan

Each run: `LD_PRELOAD=./fulllog_gfx.so PVRLOG=X.log PVRDUMP=X.map ./captri ...`, then the same with
`vadump_gfx.so VADUMP=X.va` (two runs, as for compute). Keep `RESULT PASS`; a FAIL run is still logged but
compared separately.

| # | Run | Varies | Question |
|---|---|---|---|
| 1 | `captri` | baseline (red, pos 0, 32x32, 1 triangle) | the whole 130.10 call; TA/3D command sizes; which buffers |
| 2 | `captri` again | nothing | which bytes change from run to run (timestamps, frame numbers, job refs) |
| 3 | `captri clear=1` | no draw | what a render with only a clear looks like (smallest valid 130.10; is bKickTA 0?) |
| 4 | `captri colour=0xff00ff00` | colour | where the push-constant colour lives (constants buffer, not commands) |
| 5 | `captri pos=1` | geometry | where vertex data/results land; that the TA command does not change |
| 6 | `captri pos=2` | full cover | all tiles touched; region headers / tile lists |
| 7 | `captri size=64` and `size=256` (2 runs) | target size | width/height/stride and tile count fields in the 3D command, ui32RenderTargetSize, free list use |
| 8 | `captri tris=2` and `tris=7` (2 runs) | primitive count | draw count / index count fields (NumberOfDrawCalls, NumberOfIndices) and the VDM stream |
| 9 | `captri vb=1` | vertex buffer | how vertex fetch is set up (a PDS vertex program reading a buffer) |
| 10 | `captri depth=1` | depth | depth buffer address/format in the 3D command; is a ZS buffer (130.1/130.3) used? |
| 11 | `captri pos=3 size=64` | crosses tiles | which tiles are written; tile size (likely 32x32 or 16x16) |

13 runs in all (11 rows, 2 rows with 2 runs), each with a second vadump run where the map is needed
(1, 3, 4, 5, 9, 10 at least). The copy in submit 2 also logs (probably 137.4 or a 129.8 / 130.10 job): note
which, it is the readback path for a later raw test.

## Main risks of a later raw submit

- **The firmware commands are opaque.** The TA and 3D command bodies are not in the kernel source; only the first
  12 bytes (`CMDTA3D_SHARED`) are known. Everything else is copied, as with compute, but there are two or three
  commands and many more words.
- **Many GPU addresses behind the commands** (VDM control stream, region headers, tile lists, PM
  state, free list pages): a wrong one can make the PM/firmware fault, which is worse than the silent nothing seen
  so far. A free list or HWRT set that is too small makes the firmware ask for a grow (out-of-memory path) **[inf]**.
- **PM heaps 14/15 are new for us** (PM_ONLY and PMMETA_PROTECT); the kernel checks the free list address range
  and the vendor's exact flags (0x4004004103, 0x4000103, 0x4004103: bits 26, 38 not decoded) must be reused.
- **Two fences, two timelines**: TA and 3D complete separately; the 3D one is the one to wait on.
- **The render target format**: the vendor may write the colour image tiled or compressed (FBCDC); the raw test
  should first check memory through the vendor copy path (submit 2) rather than reading the image directly.
- As before, a missing prepared buffer can give a signalled fence and nothing written: check pixels, not fences.
- Before any raw submit: iOS shut down, `libikernel` count 0, ask the user first (HANDOVER rule).

## Results of the capture (2026-12-17, 11 runs of 13 allowed)

iOS was off (libikernel 0 before every run). Every run printed `RESULT PASS` (the triangle pixels and the background
were both right), exit 0, uptime kept rising (124943 to 125006 s), and dmesg showed no GPU reset. The phone
folder was removed afterwards. Logs, the numbered list `runs.txt`, `cmp.py` and the dumps are in scratchpad `tri/`
(vendor code, not in the repository).

| # | Run | Logger |
|---|---|---|
| 1 | baseline | none (image check only) |
| 2, 4 | baseline, twice | fulllog_gfx |
| 3 | baseline | vadump_gfx (`r03_va.va.ta3d` = the buffers at 130.10) |
| 5-11 | clear=1, colour=0xff00ff00, size=64, tris=7, vb=1, depth=1, pos=2 size=64 | fulllog_gfx |

The 13-run plan was cut to 11: one run per variable. Not run: tris=2, size=256, pos=1, pos=3, and vadump for the variants.

### Call sequence: what was measured, compared with the prediction
- Device creation matches the prediction exactly (same handles, addresses and values as in the compute captures):
  130.13, 2 x 130.12, PM buffers, 130.11, then a second set. **A third set** (local free list 0xa0 at 0xfa40043000,
  MLists 0xfa00007000, PM state 0xfa00009000, 130.11 -> 0xa5) is made just before the kick, and the kick uses it.
- **One ZS buffer is created in every run, even without depth**: 6.8 flags 0x8303, 0x1000 bytes, 6.15
  ReserveRange at 0x8000371000 (reserved, not mapped), 130.1 -> 0x8d. 130.3 (populate) is never called and the
  kick passes `hZSBuffer 0`. With depth=1 the kick input is unchanged (still 0).
- 130.10 (all runs): deadline 0, `hPRFenceUFOSyncPrimBlock` = the sync block 0x63, `hRenderContext` 0x52,
  check fences -1, two timelines (0xa, 0xb), TA update count 1 (offset 0x10, value 1), 3D update count 1,
  PR fence offset 0x10 value 1, ExtJobRef 1, **bKickTA, bKick3D and bKickPR all 1, also for clear=1**.
  NumberOfDrawCalls, NumberOfIndices, NumberOfMRTs and RenderTargetSize are 0 in every run. Output: error 0 and two fences.
- **TA command 176 bytes and 3D command 584 bytes in every run**; there is no PR command (size 0).
- The vendor waits on the fence with poll(timeout 0) and 1.13 EventObjectWaitTimeout.
- The copy (submit 2) is a **137.4 TDM transfer**, as for the fill.

### What changes in the commands (runs 2 and 4 are byte-identical)
- **Colour, triangle count (7), vertex buffer:** none of the 176 + 584 bytes change, except TA +0xa0, a sync FW
  address. Colour and positions are in a buffer: the vertex push constants and the colour (`bf000000 3f000000 ...
  3f800000`) are at **0x8000375000** (0x20000 bytes).
- **Size 32 -> 64:** TA +0x84 and 3D +0x68/+0x6c `0x001f001f -> 0x003f003f` (width-1 | height-1 << 16); 3D +0x100,
  +0x104, +0x10c `0x1f -> 0x3f`; 3D +0x74..+0x88, three pairs of floats, change (0x3c09309c -> 0x3b89309c, i.e.
  each halves: probably 1/width-style scale factors **[inf]**); 3D +0xf8 `0xa55a2108 -> 0xc65a2108`.
- **clear=1:** TA +0x48/+0x50 (0x800011f080, 0x800011f100) and 3D +0x98..+0xac become 0; 3D +0x44/+0x48
  0x787000 -> 0x784000 and some PDS offsets move (+0x54, +0x1d0, +0x1e8). So the TA still runs with no geometry.
- **depth=1:** 3D +0x34 0 -> 0xffff, +0x44/48 0x787000 -> 0x787800, +0x60 -> 0x440000, +0xb8..+0xc4 two
  pairs (0x10000000, 0x8000), +0xe0 -> 0xa5400008, +0xe8/+0xec -> 0x1f (tile/size), +0x220..+0x228 (0x80, 0x800,
  0x800). The depth image is a second flags-0x29...03 image (0x1000 bytes). No ZS buffer is used for it.

### GPU addresses in the commands
- **Measured:** TA +0x10 / 3D +0x88 = 0x8000122100 (in the 0x1000 buffer at 0x8000122000, flags 0x103, not CPU-readable).
  TA +0x18 = 0x8000020d80 (CPU-readable, holds `0006ea34 00002010 003751b0 00010080`, so it points on to
  0x80003751b0, the constants buffer). TA +0x48/+0x50 and 3D +0x98/+0xa0/+0xa8 = 0x800011f080 / 0x800011f100 (inside the
  GPU-only 0x19000 buffer at 0x8000107000). 3D +0x1c8.. = PDS offsets 0x1d680, 0x1d700, 0x1f080, 0x1d780,
  0x1d800, 0x1f090 (in 0xda0001a000 and 0xda0001f000, as for compute).
- **Inferred:** 0xeb00002000 (0x20000 bytes, component-control heap, 31 words like `09000000 00200000 00200000 00000001`)
  is probably the VDM control stream. 0xf040010000 / 0xf040011000 (texture-state heap) are probably the image
  descriptors for the copy. 0x8000123000 (0x240000 bytes with 1 physical chunk and 0x240 virtual chunks, flags
  0x40303) is probably the parameter buffer or on-demand memory.

### Colour target
- Measured: the image is 6.8 flags **0x2900000000000003** (no CPU access), 0x2000 bytes for 32x32 (the data is 0x1000)
  and 0x5000 for 64x64 (0x4000), mapped with 6.31 + 6.33 at 0x800036f000. Before mapping, the vendor calls
  **6.21 DevmemInvalidateFBSCTable**.
- Inferred: one extra page per image (a header) plus the FBSC call point to **FBC compression (FBCDC)**, not a
  linear layout. That is why the copy goes through a TDM job. Its pixel layout is not settled; we can't read it from
  the CPU.

### Still unknown
- What the TA/3D command words mean, except the size and address words above. Most words are fixed in every run.
- The contents of the GPU-only buffers (0x8000107000.., 0x8000122000, 0x8000123000, PM heaps).
- The VDM stream format and where the draw count is (it is not in the commands; probably in 0xeb00002000).
- The compressed target layout. A raw test should switch compression off if a flag allows it, or read back with 137.4.
- Where vertex fetch for vb=1 is set up (not in the commands; vadump was not run for it).

## Decoding the captures (offline, 2026-12-17)

Inputs: `tri/r03_va.va.ta3d` (vadump of the baseline at 130.10; GPU addresses known) and the fulllog `*.map.ta3d`
dumps of all runs (CPU mappings, no GPU addresses; matched to buffers by content). Tool: `pvr/tools/gfx.py`
(list, words, find, scan). Mesa files fetched for this (single raw files, about 0.17 MB in all, in scratchpad
`mesa2/`): `csbgen/rogue/vdm.xml`, `cr.xml`, `ppp.xml`, `vulkan/winsys/pvrsrvkm/pvr_arch_srv_job_render.c`,
`fw-api/pvr_rogue_fwif.h`. **Mesa has no Volcanic VDM, PPP or register XML** (its `csbgen/volcanic/` holds only cdm,
ipf, lls, pbestate, pds, texstate), and no Volcanic firmware header. The Rogue ones were used only for comparison.

Labels: **[meas]** measured, **[mesa]** matches Mesa, **[inf]** inferred, **[unk]** unknown.

### Draw count: settled
- **[meas]** The vertex count is **in memory, not in the commands or the stream**: word 0x8000375170 = 3 in the baseline
  and 0x15 (21) with tris=7; 0x8000375174 = 1 (instance count, **[inf]**). Measured in two fulllog dumps (r02, r08):
  in the 0x20000 constants buffer, +0x170 is the only word that changes apart from the push constant n (+0x18, 1 -> 7).
- **[meas]** The stream points to it: the stream word `0x000dd45c` << 2 = 0x375170 (stored **>> 2**, with the
  bits-32-39 byte 0x80 kept separately). With size=64 the whole constants block moves by 0x2400 (0xdd45c -> 0xdf85c) and the
  stream follows it.
- So the draw is fetched like an indirect draw **[inf]**. To settle instance vs. other: one capture with instanceCount 2.

### Control stream (VDM): 0xeb00002000, component-control heap
**[meas]** 36 words, the same in every fulllog run except where noted. It is not Mesa's Rogue VDM format
(no type-3 INDEX_LIST headers anywhere: `gfx.py scan` finds none). Word by word (baseline):

| Words | Value | Meaning |
|---|---|---|
| 0-4 | 08000000 04800000 00001db0 00010006 0001f040 | **[meas]** +3 = 0x10006 -> 0x10002 and +4 = 0x1f040 -> 0x1f060 with vb=1. 0x1f040 = PDS data offset (0xda0001f040) of the vertex program, **[inf]**: a PDS state block (0x1db0 = PDS code offset **[inf]**) |
| 7-10, 11-14 | 09000000 00200000 00200000 00000001 (x2) | **[meas]** 0x200000 -> 0x400000 with size 64: width and height << 16. **[inf]** viewport and scissor |
| 15-16 | 08000000 00000003 | **[meas]** fixed (also with 7 triangles). **[inf]** primitive topology (3 = triangle list?) |
| 17-19 | 0a000000 000dd444 0105c020 | **[meas]** 0xdd444 << 2 = 0x375110 (constants, moves with size/depth). **[inf]** state block pointer + size |
| 20-26 | 08200000 04027e00 10001da8 00400004 0001f000 0 00200080 | **[meas]** +23 = 0x400004 -> 0x400008 with vb=1; 0x1f000 = PDS data 0xda0001f000, whose DOUTU starts USC 0xe000249480, the **vertex shader** (see "Our own fragment code"; the earlier "fragment/coeff" guess was wrong) |
| 27-28 | 06000000 0006ea30 | **[meas]** 0x6ea30 << 3 = 0x375180 (moves with size/depth). **[inf]** link/state pointer stored >> 3 |
| 29-30 | 00800010 000dd45c | **[meas]** the **draw**: pointer >> 2 to {vertex count, instance count} |
| 31-34 | 00fc0020 000dd464 0100c020 0 | 0xdd464 << 2 = 0x375190 **[meas]**; meaning **[unk]** (terminate?) |

The TA command does **not** hold 0xeb00002000 directly. **[unk]** where the firmware gets the stream base: probably
from the 0x8000122000 or 0x8000107000.. buffers (GPU-only, never seen) or from the geom context data
(which starts with 0xeb00000000 **[meas]**).

### Shaders and PDS programs (PDS data 0xda0001f000, 22 words) [meas]
USC addresses are stored >> 2 relative to 0xe000000000 (as for compute): 0x92520 -> **0xe000249480**, 0x925a0 ->
0xe000249680, 0x92560 -> 0xe000249580, 0x92800 -> 0xe00024a000 (a separate 0x11000 buffer holding USC code). Constant
pointers next to them: 0x8000375000 (vertex push constants), 0x8000375020 (the colour, `3f800000 0 0 3f800000`),
0x8000375100, 0x80003751c0 (the clear word 0xff400000), 0x80003751d0. Words like 0x90002004 and 0x10002007 sit between
them. In PDS-NOTES terms these are DOUT data words **[inf]**. With vb=1 this block is rebuilt: a new entry adds the
vertex buffer 0x8000372000 (`00372000 00000080`) **[meas]**. That is the vertex fetch.
The 3D command's +0x1c8..+0x1ec hold PDS offsets 0x1d680, 0x1d700, 0x1f080, 0x1d780, 0x1d800, 0x1f090
**[meas]**, the same pattern as the compute stream (code, data pairs). **[inf]** the background (clear) and pixel-end PDS programs,
Rogue `pds_bgnd[3]`/`pds_pr_bgnd[3]` **[mesa, Rogue only]**.

### Other buffers [meas]
- 0xec00000000 (FBCDC heap): `800036f1 8a040c00` = (image address 0x800036f000 >> 8) | 1 and a format/size word
  **[inf]**: the FBC header entry for the colour target. That supports compression.
- 0x8000363000: 1.0 x 5 and 1 x 5 (`3f800000`..., `00000001`...) **[unk]**.
- 0xfa00002000 (PMMETA): a table of 0xfa000NN000 addresses, one per 0x100 bytes (0, 0x1000, 0x4000, 0x5000, 0x7000,
  0x8000): the MLists/PM state buffers of the 3 HWRT sets **[inf]**.
- 0x8000020d80: `0006ea34 00002010 003751b0 00010080` (TA +0x18 points here): 0x6ea34 << 3 = 0x3751a0, and
  0x80003751b0 holds the clear word. **[inf]** a per-render state record.

### TA command, 176 bytes = 44 words
| Offset | Baseline | Label |
|---|---|---|
| +0x00..+0x0c | 0 | **[src]** CMDTA3D_SHARED (frame number, HWRT data FW address, 2 PR buffers; the kernel overwrites it) |
| +0x10/+0x14 | 0x8000122100 | **[meas]** address (GPU-only buffer 0x8000122000) |
| +0x18/+0x1c | 0x8000020d80 | **[meas]** address of the state record above |
| +0x20 | 0x3b9ed528 | **[unk]** (~1.0e9: a timeout in ns? **[inf]**) |
| +0x38..+0x44 | 0xd8c00, 0x20, 0x20, 0x20 | **[meas]** same as compute FW command words; **[unk]** meaning |
| +0x48/+0x4c, +0x50/+0x54 | 0x800011f080, 0x800011f100 | **[meas]** addresses in GPU-only 0x8000107000.. buffer; 0 with clear=1 |
| +0x5c | 0x10000 | **[meas]** 0 with clear=1; **[inf]** "has geometry" |
| +0x68, +0x70..+0x78 | 0x88, 1, 0x202, 1 | **[unk]** |
| +0x84 | 0x001f001f | **[meas]** (width-1) \| (height-1) << 16 |
| +0x90 | 3 | **[unk]** |
| +0xa0 | 0x40da6010 | **[meas]** sync prim FW address (= 2.7 SyncAllocEvent address of this run) |
| other 22 words | 0 | **[unk]** (zero in all runs) |

Count: decoded/measured 14 words, inferred 2, unknown 28 (6 non-zero, 22 always zero).

### 3D command, 584 bytes = 146 words
| Offset | Baseline | Label |
|---|---|---|
| +0x00..+0x0c | 0 | **[src]** CMDTA3D_SHARED |
| +0x38 | 0x200 | **[unk]** |
| +0x44/+0x48 | 0x787000 (x2) | **[meas]** 0x784000 with clear=1, 0x787800 with depth=1; **[unk]** meaning (offset/flags) |
| +0x4c/+0x50 | 0x47540 (x2) | **[unk]** |
| +0x54 | 0x1f070 | **[meas]** PDS offset (0x1f000 with clear=1) |
| +0x68/+0x6c | 0x001f001f | **[meas]** size |
| +0x74..+0x88 | 3 pairs of floats | **[meas]** change with size; **[inf]** 1/width-style scale factors |
| +0x88..+0xac | 0x8000122100, 0x800011f080, 0x800011f100 (x2) | **[meas]** same addresses as the TA command; 0 with clear=1 |
| +0xf8 | 0xa55a2108 | **[meas]** changes with size (0xc65a2108); **[inf]** packed tile/size config |
| +0x100, +0x104, +0x10c | 0x1f | **[meas]** width-1 / height-1 |
| +0x1b8..+0x1c4 | 0xd8c00, 0x20 x3 | **[meas]** same 4 words as TA +0x38 and the compute command |
| +0x1c8..+0x1ec | PDS offsets + 0x08000001 x2 | **[meas]** offsets; **[inf]** background / end-of-tile PDS programs |
| +0x208 | 0x88 | **[unk]** |
| +0x238 | 0x10 | **[unk]** |
| depth=1 only | +0x34 0xffff, +0x60 0x440000, +0xb8..+0xc4, +0xe0 0xa5400008, +0xe8/+0xec 0x1f, +0x220..+0x228 | **[meas]** depth-only words; **[inf]** ISP depth control, ZLS control/base, depth clear value 0xffff (D16 1.0). Rogue `isp_bgobjdepth`/`isp_zlsctl` **[mesa, Rogue only]** |

Count: decoded/measured 26 words, inferred 22 (floats, depth group, +0xf8, PDS pairs), unknown about 98 (8 non-zero in
the baseline; the rest zero).

### What a raw triangle needs beyond rawfill/rawcompute (in order)
1. Same connect, memory context and heaps; also the PM heaps 14/15 and 0xec (FBCDC), 0xeb (component control), 0xf0
   (texture state) buffers at the vendor's addresses.
2. 130.13 render context with the copied 0x78 + 0xf8 context data (CAPTURE).
3. Global + local free lists (130.12) on heap 15, MLists/PM state on heap 14, a sync prim block, 130.11 HWRT set.
4. ZS buffer: the vendor creates one, but the kick passes 0. Probably not needed (test without it first).
5. Colour target: the vendor's is compressed. Better to use a linear or uncompressed target; that needs a target-state
   change we have not decoded. Otherwise keep the vendor's and read it back through 137.4 (rawfill's path).
6. Buffers from va.bin: USC code (0xe000246000.., 0xe00024a000), PDS (0xda0001a000, 0xda0001f000), constants
   0x8000375000 (with the draw count at +0x170), stream 0xeb00002000, 0x8000020000.
7. 130.10 with the 176/584-byte commands copied, bKickTA/3D/PR = 1, two timelines, TA/3D update sync entries
   (sync block, offset 0x10, value 1). Then poll the 3D fence.
8. Read the target back with a 137.4 copy (the vendor's own path), or decode the FBC layout.

### Blockers (unknown)
- **GPU-only buffers** the commands point to: 0x8000122000 (0x103), 0x8000107000.. (0x19000 x n), 0x8000123000
  (0x240000, sparse). We have never seen their contents. If they need content (not just zeroed memory), a raw submit can't
  supply it. Capture plan: a variant of vadump_gfx that maps them is impossible (no CPU flag); we could only try zeroed memory.
- **How the firmware finds the VDM stream** (0xeb00002000 is in no command word).
- The **compressed target** and the FBC header at 0xec00000000.
- The geom/frag context data (0xf8/0x78 bytes) and HWRT internals: copied, not understood.
- The PM / free list behaviour if our free list memory is wrong (a fault, not just a silent nothing).

### Captures that would settle one thing each (not run)
- instanceCount 2: confirms 0x8000375174 = instance count.
- vadump_gfx on size=64 and vb=1: GPU addresses for the vertex-buffer PDS block and the moved constants.
- A non-compressed target (e.g. a `VK_IMAGE_USAGE_STORAGE_BIT` colour image, or a linear-tiled one): shows the
  flags/state words that switch compression off.

## rawtri.c: our own submit of the render (2026-12-17, WORKS)

`rawtri.c` replays the baseline render (32x32, clear + one triangle) without the vendor libraries; `tools/mktri.py` makes its two
inputs (`tri.cmd`, `tri_va.bin`: vendor data, kept out of the repository) from `tri/r02_base.log` and `tri/r03_va.va`.

- **Packets compared offline [meas]** (`rawtri --dry --kick` against r02, handles and pointers masked): CONNECT, ALIGNMENTCHECK, context, 16
  heaps, 6.18, 6.21, 130.13, 4 x 130.12, 3 x 130.11, 130.10, 137.0 and 137.4 have the same sizes and the same scalar fields. Intended
  differences: ZERO_ON_ALLOC on the GPU-only buffers; plain 6.8 + 6.16 instead of 6.31 + 6.33 for the image, vertex and readback buffers; a CPU-visible
  image; no ZS buffer (the kick passes 0). This does not show that the render works.
- **The GPU-only buffers [meas]**: the vendor allocates them without ZERO_ON_ALLOC, maps none of them on the CPU and submits no job before
  130.10 (130.10 is the first submit in the log). **[inf]** So their start contents cannot matter: they are scratch. This removes the
  first blocker listed above, unless the kernel or firmware fills them.
- The spill buffer is sparse: 1 page at creation, then 6.18 adds pages 1-0x17f **[meas]**.
- `0xf000010000` ('image_state', cached) was never captured; ours is zeroed. If the copy or the render reads it, this is a suspect.
- Still open: how the firmware finds the stream at 0xeb00002000. The address is in no captured buffer or command in a form we searched for
  (64-bit, low 32 bits, or >> 2, 3, 4, 6, 8, 12), apart from ambiguous 0x2000 words. Replaying everything at the same addresses avoids the question.

Stages and what can go wrong:

| Stage | GPU job | Possible failure |
|---|---|---|
| `--connect`, `--alloc` | none | a clean error from the kernel (flags, heap layout) |
| `--context` | none | 130.11-130.13 refuse our values; firmware clean-up of the HWRT sets (RETRY, handled) |
| `--kick` | 130.10, then 137.4 | page fault, firmware hang with GPU reset, phone reboot; or a signalled fence with nothing drawn |

The colour target is CPU-visible, so "the render wrote nothing" and "the copy failed" can be told apart.

### Runs of rawtri on the phone (2026-12-17, iOS off) [meas]
Preparation, no GPU job: `--connect` and `--alloc` passed; `--context` first stopped at 2.0 (input size must be 0, fixed), then passed, including
all destroy calls. Render runs (130.10 + 137.4 copy), **6 of 6 right, 1024 of 1024 pixels each**:

| Run | Colour (ABGR) | Shift | Result |
|---|---|---|---|
| k01, k02, k03 | ff0000ff (baseline) | 0 | PASS |
| k04 | ff00ff00 | 0 | PASS |
| k05 | ff00ffff | +8 px | PASS |
| k06 | ffff00ff | -5 px | PASS |

- Nothing was written past the 32x32 picture, no fault address recorded, no reboot. TA and 3D done about 0.56 ms after the submit in k01, the copy 0.5 ms.
- **Zeroed GPU-only buffers are enough** (0x8000122000 was not zeroed by a flag of ours), and so are a zeroed 0xf000010000, no ZS buffer and an
  image mapped with 6.16. The first blocker in "Blockers" is gone.
- The colour and the positions are ours; the **shaders, PDS programs, control stream, commands and context data are still the vendor's captured bytes**.
- The render changed only 90-101 of the 2048 words of the colour target: it is stored compressed. Only the 137.4 copy gives the linear picture.
- Not tried: other sizes, more triangles, depth, our own shader code, fewer buffers.

## Our own fragment code: preparation (offline, 2026-12-17, nothing run)

Inputs: `tri_va.bin` (= r03_va), the fulllog dumps r02, r05 (clear only), r06 (green), r09 (vb=1). Labels as above.

### Which USC program is which
| USC start | Bytes | Started by (PDS data, DOUTU word) | Role | How sure |
|---|---|---|---|---|
| 0xe000249480 | 0xcc, 24 groups | 0xda0001f000 [2] 0x92520; VDM words 20-26 | **vertex shader** | **[meas]** it is the only program that changes with the vertex GLSL: with vb=1 (r09) it is gone and a 0x14-byte program of 4 `3a`/`ba` groups takes its place (the base program ends with a similar `ba` group). **[inf]** its PDS code (0xda0001da80) starts with `dout.W ptemp64[0]` (a hardware value, the vertex index) like the compute kernel |
| 0xe000249580 | 0x14 | 0xda0001f040 [6] 0x92560; VDM words 0-4 (code 0xda0001db00) | vertex-stage program run after the PDS DMA of the push constants (0x8000375000, 7 words) and of `55555556 3f000000 3f800000 6` (/3 magic, 0.5, 1.0) from 0x8000375100 | **[meas]** the DMA words and the reference; it disappears with vb=1. **[inf]** a per-draw "shared data" program as in compute |
| 0xe000249680 | 0x3c, 6 groups | 0xda0001f020 [4] 0x925a0, after `dout.D` of 4 words from **0x8000375020** (the colour) | **fragment shader** | **[meas]** chain: VDM words 17-19 -> state block 0x8000375110, which holds `0001f020` at 0x8000375120 (the only reference to 0x1f020); 0x1f020 is the only PDS block that reads the colour; with clear=1 (r05) 0x92520, 0x92560, 0x925a0, 0x90002004 and the `0001f020` word all disappear. The PDS data fits code `f0001000 f4001812` (0xda0001dc00 / 0xda0001ef00) index for index. **[inf]** that it runs per pixel and not once per draw: shape alone does not prove it (see the caveat below) |
| 0xe000249280 (= 0xe000249600) | 0x14 | 3D +0x1c8 -> 0xda0001d680 (0x924a0); with 3D +0x1cc code 0x1d700 = `dout.D ... end` and +0x1d0 data 0x1f080 = 1 word from 0x80003751c0 (the clear word 0xff400000) | **background (clear)** | **[meas]** references; role **[inf]** (Rogue `pds_bgnd` pattern). 0x249600 is a byte-identical copy reached from 0xda0001db80, which nothing we know points to |
| 0xe000249300 (= 0xe000249380) | 0x28 | 3D +0x1e0 -> 0xda0001d780 (0x924c0); data 0x1f090 = 1 word from 0x80003751d0 (`04001100`) | **end of tile** | references **[meas]**; role **[inf]** |
| 0xe00024a000 | 0x28 | 3D +0x54 -> 0xda0001f070 (0x92800), no DMA | per render, not per draw | **[meas]** still present with clear=1. Role **[unk]**; same shape as 0xe000249400 (`9c` groups, `aa ... 0e`), which 0xda0001d980 starts and nothing known references |

- **Length / end word [meas]:** the fragment program is 15 words, 0xe000249680..0xe0002496bb; the last word is at 0xe0002496b8.
  `0x925ae` (last word >> 2) and its neighbours are **absent** from every buffer of tri_va.bin. Unlike compute, no PDS data
  word holds the fragment length. The PDS data is {colour address, `90002004` (DOUTD: last, common store, ao 1, 4 words), 0, 0x925a0, 2}.
- **[meas]** The fragment program ends with a lone `1c0b0080`. Until now `1c0b0080` was only seen directly before `1c030080`.
  So an end-group cutter must accept `1c0b0080` as the last group.
- **[meas]** r06 (green) has byte-identical vertex and fragment programs: the colour is only data.
- **[unk]** The vertex PDS code at 0xda0001da80 (`f0002301 fc00281a`) reads data[4], data[5], data[6:7], but the DOUTU words are
  at data[2:3] of 0xda0001f000. The 4-word offset is not explained; the other three PDS pairs line up exactly.
- **Caveat [inf]:** 0x1f020 has the same shape as compute's shared-data block (DMA, then a USC program). For "per pixel":
  the background program (per pixel by role) uses the same group family (below), and the fragment program has no memory group.

### The fragment program, group by group
Groups (bytes as stored): G0 `23cf0604 00084080`, G1 `238f2604 00084000 00050080`, G2 `03ce2204 00084080`,
G3 `038e8206 00084000 00050080`, G4 `80001431 00208001 90080804 00002080`, end `1c0b0080`. Background program for
comparison: BG `0b8e8204 00084080`, `dc010180`, `aa760080`, `1c030080`. dis.py decodes none of them.

- **[meas]** Word 1 of G0-G3 and BG is the same (`00084080`, end bit cleared in the 3-word groups); G1 and G3 add the same
  third word `00050080`. In word 0 the five groups differ only in bits 3, 5, 8, 14, 18, 21, 23, 25:

  | | 3 | 5 | 8 | 14 | 18 | 21 | 23 | 25 | S = b14 + 2 b21 + 4 b25 |
  |---|---|---|---|---|---|---|---|---|---|
  | G0 | | 1 | 1 | 1 | 1 | | | | 1 |
  | G1 | | 1 | 1 | | 1 | 1 | | | 2 |
  | G2 | | | | 1 | | 1 | | | 3 |
  | G3 | | | | | | | 1 | 1 | 4 |
  | BG | 1 | | | | | | 1 | | 0 |

- **[inf] S = source shared register:** S is 1..4 in G0..G3, which is where the DMA puts the 4 colour floats (ao 1, 4 words),
  and 0 in BG, whose one word is DMA'd to ao 0. Found after the fact from 5 groups (several 3-bit choices were possible),
  so it is a hypothesis, not a field. G0.w0 and G1.w0 differ only in S, so whatever chooses the output byte of G0 vs G1
  is not in word 0 (word 1 end bit or word 2).
- **[unk]** bits 5/8/18 (G0, G1 set), 23 (G3, BG), 3 (BG only), the third word, all of G4 and `dc`/`aa` of BG. Not known:
  whether G0-G3 convert to unorm8 themselves or move floats that G4 or the end of tile packs; where the result goes
  (output register, temp); whether G4 is the pixel write. Nothing here is put in dis.py/asm.py.
- **Not possible with this shader:** arithmetic with our decoded groups. Those (shl/and/mul/sub, ISA-NOTES) read and write
  R1-R8/t/D; we do not know which register holds the colour or the output here, so there is nothing to feed them.

### Patches (tools/mkfpatch.py makes them from tri_va.bin into the scratchpad; all keep the length; none touches G4)
Colour for all runs: `--kick c3965a21 0` (R 0x21, G 0x5a, B 0x96, A 0xc3; no byte equal to the clear word's 0x00/0x40/0xff;
x/255 as float times 255 gives exactly x for all four, so rounding mode does not matter). Order: stop at the first surprise.

| Patch | Change (word 0 only) | Prediction under S | Other outcome means | Status | Fault risk |
|---|---|---|---|---|---|
| p0 | no patch, then the same with an identity patch (old = new) | c3965a21 | a wrong byte: the conversion is not x/255 rounding; the patch path itself breaks something | understood | none beyond the 6 good runs |
| p1 | G0: S 1 -> 2 (= G1's word 0) | **c3965a5a** (R byte = G) | R byte undefined, rest right: G0's word 0 selects the output byte, not the source. All unchanged: stale code or S is not a register | guess | low: the word is an existing vendor word |
| p2 | swap S of G0 and G1 | **c396215a** | unchanged: S chooses source and byte together, or the GPU ran cached old code (check with p1 first) | guess | low: both words exist |
| p3 | S = 3 in G0-G3 | **96969696** | (only S model predicts this) | guess | low: G3 gets a word not seen before (bit 23 kept) |
| p4 | exchange bits 5, 8, 18 between G0 and G2, S kept | **c3965a21** if the byte is chosen elsewhere; **c3215a96** (R<->B) if 5/8/18 choose the byte pair | anything else: 5/8/18 are something else | guess | medium: new bit combinations of unknown meaning; a bad encoding could raise a USC exception or hang the 3D job (rawtri then stops after 2 s and frees nothing) |

What could fault, all patches: none adds memory access or address registers; S = 0..4 only (registers the DMA or the
background fills). A wrong result is a wrong picture, not a page fault, unless the changed bits are not what we think (p4 most).
If p1 gives "unchanged", stop: either the firmware does not invalidate the USC code cache or S is wrong; repeat once with
a different colour before any other patch.

### Captures that would settle the ISA first (recommended before p3/p4)
`sh/genfrag.py OUTDIR --spv` writes 12 variants of tri.frag (only the fragment shader changes; push constant offset 32,
location 0, vec4) and prints the expected word: f00 base with the new colour, f01 `.yxzw`, f02 `.zyxw`, f03 `.wyzx`, f04 `.xxxx`,
f05 `.wwww`, f06 `vec4(c.xyz, 1)`, f07 immediates only, f08 `vec4(c.x, 0, 0, 1)`, f09 `c*0.5`, f10 `c*c`, f11 `c+0.125`.
**12 captri runs in "va" mode** (one each, dir = the variant folder, colour=c3965a21; captri's own check reports FAIL for every
variant whose output differs from the input word, which is expected; read the pixel word from its BAD lines). Per run compare
the fragment program and its PDS DMA block: f01-f05 test S directly (and show whether the driver swizzles by the DMA instead);
f06-f08 show the immediate form; f09-f11 the float ALU forms next to the output. The vendor compiler runs on the phone, so
these are phone runs; none was made.

`rawtri --kick COLOUR SHIFT --patch FILE --expect WORD` (new, host-tested only): records `ADDR N OLD.. NEW..` (hex); all old words
are checked before anything is written (a mismatch stops before any GPU job), each record must lie inside one prepared buffer
in 0xe000000000..0xe900000000, overlaps are refused, the words are read back. `--expect` replaces COLOUR only in the pixel check.
Checked on the host with `--dry`: without a patch the packets are the same as before (cmp.py against r02: same result as the
old binary); p0-p4 apply; a wrong old word, an address in the constants, an unbacked USC address, an unaligned address,
overlapping records and a bad hex word all stop the run. `--dry` now also accepts `--kick COLOUR SHIFT`.

### Fragment variant captures (2026-12-17, 12 captri runs with vadump_gfx, colour=c3965a21) [meas]
All 12 ran, exit 0 (f00 PASS) or 1 (expected FAIL: captri checks the input word), no fault lines in dmesg, uptime continuous, iOS 0.
Data: scratchpad `fragcap/` (copy in idroid-build/pvr-scratchpad-2026-12-17/fragcap). The fragment program stays at 0xe000249680
(except f07) and the vertex programs are unchanged in all.

| Variant | Pixel word | Expected | Fragment program vs base | PDS colour DMA |
|---|---|---|---|---|
| f00 `c` | c3965a21 | same | identical | 4 words, ao 1 |
| f01 `.yxzw` | c396215a | same | word 0 of G0/G1 exchanged (= patch p2, byte for byte) | same |
| f02 `.zyxw` | c3215a96 | same | G0 S=3, G2 S=1 | same |
| f03 `.wyzx` | 21965ac3 | same | G0 S=4, G3 S=1 (bit 23 kept) | same |
| f04 `.xxxx`, f05 `.wwww` | 21212121, c3c3c3c3 | same | 16 words, new forms (one source register, splat) | 1 word (f05 from +0xc) |
| f06 `vec4(c.xyz,1)` | ff965a21 | same | 13 words | 3 words |
| f07 immediates | ffbf8040 | same | no program at 0x925a0; PDS layout changed (1-word DMA of 0x8000375100) | - |
| f08 `vec4(c.x,0,0,1)` | ff000021 | same | 10 words, G4 changed | 1 word |
| f09 `c*0.5` | **614b2d10** | 624b2d11 (wrong: two .5 cases rounded down) | G0-G3 replaced by `e7..`/`a7..`/`c7..`/`87..` groups, same sizes; G4 and end identical | same |
| f10 `c*c` | 95582004 | same | same sizes, `e5..` family | same |
| f11 `c+0.125` | e3b67a41 | same | four 3-word groups, 17 words | same |

- **Source field S = word 0 bits 14, 21, 25 [meas, held-out]:** derived from the base program alone, it predicted the whole programs of
  f01, f02 and f03 (15 words each, 6 changed words): **3 of 3 programs, 6 of 6 words**. The output byte stays with the group position
  (G0 R, G1 G, G2 B, G3 A); the bits 5/8/18/23 and words 1-2 do not change when only the source does. So G0-G3 each convert one
  float source to one output byte, and G4 + end are the same for every unorm output of this shape (f00-f03, f09, f10, f11).
- **Rounding [meas]:** f09 gives 0x10 for 16.5 and 0x61 for 97.5: not round-half-up and not half-even (98). f00/f10/f11 values fit
  round to nearest. Inferred: the multiply-and-convert rounds the product once, slightly below .5 here. Not settled.
- **Not decoded:** the splat/immediate forms (f04-f08), the float multiply/add groups (f09-f11), G4. Only S goes into the notes as a field.

### Patched renders: not run
The planned step B (p0 identity, p1 G0 S=2 -> c3965a5a, p2 = f01 code -> c396215a, p3 S=3 -> 96969696, p5 S=4 -> c3c3c3c3,
p6 G0/G1 words 0-4 from f09 -> c3962d10) was refused by the permission check before the first run; nothing was pushed for it and
the phone folder /data/local/tmp/pvrfrag was deleted. Patch files: scratchpad `fpatch/`.

### Patched fragment code on the GPU (2026-12-17, iOS off) [meas]

`rawtri --kick c3965a21 0 --patch pN.patch --expect ...`, one run each, all 1024 pixels checked. **6 of 6 as predicted**, no fault, no reboot.

| Run | Change in the fragment shader | Predicted and measured triangle pixel |
|---|---|---|
| p0 | identity patch | c3965a21 |
| p1 | G0 reads G instead of R | c3965a5a |
| p2 | R and G sources exchanged | c396215a |
| p3 | all four groups read B | 96969696 |
| p5 | all four groups read A | c3c3c3c3 |
| p6 | G0, G1 replaced by the `* 0.5` groups of vendor variant f09 | c3962d10 |

- Measured: the program at 0xe000249680 makes the triangle's pixels, and word 0 bits 14, 21, 25 choose the source of each channel, as chosen by us.
- Measured: 0x21 * 0.5 gives 0x10, as in f09 (rounding of halves still not settled).
- Ours: the choice and mix of instructions in G0-G3. Still the vendor's: the pixel write (G4), the end group, and the words of the `* 0.5` groups (copied, not decoded).
- This replaces the earlier note that no patched render had been run.

## The fences a kick is told to check: never used in any capture (2026-12-23, offline)
Every IOCTL line of the logs under `$PVRSP` (307 files with a kick; `out/`-like folders, no build trees): 294 x 130.10, 320 x 137.4, 7 x 129.8, inputs whole.
- **Seen used since** (vkrows, 2026-12-24, 23 kicks): a submit that waits at the pixel stages alone sets `hCheckFence3D` and leaves `hCheckFence` at -1 (12 of 12); one that waits at every stage sets both (11 of 11). GPU-TIME-NOTES, section 4.
- `hCheckFence` and `hCheckFence3D` of 130.10 (+176, +180), the check fence of 137.4 and 129.8 (+72) and the export fence of both (+76): **-1 in all 621.**
- That says nothing about whether they work. All 314 times two kicks follow each other in a log (274 a copy after a render, 40 a render after a copy), a `poll` between them had already seen the first
  one's fence signalled: our capture programs wait on the CPU, so the driver never had a kick to make wait. The two were on different timelines each time.
- Beside them: no sync PMRs in any kick; sync prim updates 1 (3D), 0 (TA fence), 1 (TA) in every 130.10, none in 137.4 and 129.8. After each 130.10 the driver merges its two
  fences into one sync file (0xc0303e03, SYNC_IOC_MERGE, on the 3D fence with the TA fence, 294 of 294): what a kick gives back is an ordinary sync file.
- iOS's own kicks were never logged: the grabs keep the memory calls and the kick's buffers, not 130.10's input.
What would show it: a capture with two submits in flight, the second waiting for the first by a semaphore (vendor driver, iOS off); or one log line with the two words in `vendorgrab`'s interposer
while iOS runs, where passes do depend on each other.

## Making a kick wait for another's fence: what the kernel's source says, and the phone (2026-12-23)
**It waits** (fence1, fence2: iOS off, `examples/ui_fence.rs`, times by the kernel's clock). In a chain of six full-screen passes, each sampling the one before and all sent within 563 us, each job's TA ended
2 to 50 us after the 3D before it; without a fence 596 to 2,270 us before that. The pictures are those of the same chain with the CPU waiting. A job behind another takes the GPU 456 to 749 us.

Source: TI `ti-img-rogue-driver` 26.1.6967606, `rgxta3d.c` = `services/server/devices/volcanic/rgxta3d.c`, `bridge.h` = `generated/volcanic/rgxta3d_bridge/common_rgxta3d_bridge.h`. This is a kernel
interface, not a hardware encoding.
- **The field.** `hCheckFence` of 130.10 (`bridge.h`:265, byte +176 of the input), a file descriptor of a sync file, reaches the kick as `iCheckTAFence` (`rgxta3d.c`:3612). `hCheckFence3D` (:266, +180) is `iCheck3DFence`.
- **What it does.** Not -1: `SyncCheckpointResolveFence` turns the descriptor into sync checkpoints (:3970-3984), which are added to what the TA command waits for (:4048-4053, :4676-4680) and go into
  its firmware command (:5035). A kick with a TA has the 3D behind it, so the whole job waits. The 3D's own fence goes into a fence command in the 3D's queue, in front of the partial render and so of the 3D too (:5081-5096, :5165-5172; read again 2026-12-24, an earlier note here said less): the 3D waits, the TA does not. **Only with `bKickPR` 1:** without it a kick with a TA would drop that fence. Checkpoints of another process are put before the TA as well (:4830-4880). Not shown on the phone (GPU-TIME-NOTES 7).
- **When the descriptor cannot be resolved** the kick returns that error (:3985-3990, :5633-5659) before anything is scheduled: nothing was sent.
- **Not in the source we have:** `SyncCheckpointResolveFence` itself. So what it answers for a wrong number, for a closed one, and for a fence already signalled is not known from here. A closed number is the
  dangerous one: by then it can be another open file, even another fence. So no number is taken at all: `Fence::after` takes open `Fence`s of ours, asks the kernel for the state of each (SYNC_IOC_FILE_INFO), leaves out those
  that are done, and refuses one that ended in an error or is no sync file.
- **Several fences** are merged into one sync file first (SYNC_IOC_MERGE); the vendor's driver merges the two of each kick, 294 of 294.

**When the first job goes wrong**, the second is in the kernel's hands already and cannot be taken back:
| The first job | The waiting one |
|---|---|
| is dropped: its fence comes in time, nothing is drawn (all3) | runs, on a picture that is not there. No fence tells; waiting on the CPU has the same hole. Only looking at the picture does (`uilive`: DROPPED) |
| hangs, and the firmware resets the GPU | runs after that. Seen: `bisect_2`'s 3D fence came 59 ms after its kick. Whether such a fence ends with an error here is not known |
| never ends | never starts, and never ends |

So our side holds: jobs are waited for in the order they were given, each at most 300 ms (iOS on) or 1 s (iOS off); the first one late, or with an error in its fence, ends the session, and every job given after it counts as broken,
whatever its own fence says. Nothing is freed, and nothing more is sent. No job waits for one that did not come before it, so none can wait in a circle. In replace mode the pictures of all of them must be drawn again by Vulkan.
