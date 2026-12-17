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
| 20-26 | 08200000 04027e00 10001da8 00400004 0001f000 0 00200080 | **[meas]** +23 = 0x400004 -> 0x400008 with vb=1; 0x1f000 = PDS data 0xda0001f000 (fragment/coeff programs **[inf]**) |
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
