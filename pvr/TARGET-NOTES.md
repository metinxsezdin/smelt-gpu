# Colour target: where it is described, and how it depends on the size (M2 preparation)

Offline work, 2026-12-17. No phone, no GPU run, no download. Inputs: the captri captures in scratchpad `tri/`
(copy in idroid-build/pvr-scratchpad-2026-12-17/tri): r02_base (32x32), r04_rep (repeat), r07_s64 (64x64),
r11_pos2 (64x64, other triangle), r10_depth, r05_clear, r03_va (vadump), and rawtri's tri.cmd/tri_va.bin.
Labels: **[meas]** measured in these captures, **[src]** kernel source, **[inf]** inferred, **[unk]** unknown.

Tools (new):
- `tools/capmap.py LOG DUMP`: GPU addresses for the CPU dumps of fulllog_gfx. The renderD128 file offset in the
  MAPS lines after each dump is PMR << 12, and the log gives PMR -> GPU address. Exact; no content matching.
- `tools/pbe_fields.py LOGDIR BASE RUN... [--copy] [--all]`: every changed word between captures in the commands,
  context data, TDM command and the target-related buffers, with the names below.
- `tools/mksize.py IN W H OUT [--linear] [--bgra8] [--nofbc] [--keeplayout] [--fitonly] [--check LOG MAP] [--checkva VA]`:
  tri.cmd/tri_va.bin for any size, linear or optimal, rgba8/bgra8, from the 32x32 baseline (rules: section 6).

## 1. Where the colour target is described

### The address: only in the FBC state table [meas]
- The image VA 0x800036f000 occurs in no CPU-visible data except **0xec00000000**: `800036f1 8a040c00`
  = (VA >> 8) | 1, then a format/layout word. Searched: tri.cmd (contexts, TA, 3D, TDM) and every buffer of
  tri_va.bin, at shifts 0..19 (aligned words). The 3D command does not hold it. Neither do the end-of-tile PDS
  data (0xda0001f080..) nor the end-of-tile USC program (0xe000249300, 10 words, no immediates that fit).
- **[src]** 0xec00000000 is `RGX_FBCDC_HEAP_BASE`, named "FBCDC State Table Heap" (kernel `rgx_heaps.h`,
  `rgxheapconfig.h`). So it is a table, indexed.
- **[meas]** depth=1 adds a second entry 16 bytes on: `80003711 0a000900` = (depth image VA 0x8000371000 >> 8) | 1
  and a different format word (D16). Entry stride 16 bytes, entry 0 = colour, entry 1 = depth.
- **[meas]** The format word 0x8a040c00 is the same for 32x32 and 64x64. Size is not in the table.
- **[inf]** rawtri zeroes every GPU-only buffer and still renders into 0x800036f000 (6 of 6 runs), so the address
  must come from what rawtri supplies; the table entry is the only place it is. Strong, not proven: no run with a
  moved image yet.

### Texture states that read images [meas]
Three texture-state blocks in heap 0xf040...: 0xf040010000 +0x20 and 0xf040011000 +0 (both for the SPM buffer
'RGXExportableSPMBuff', allocated right after the image, w*h*4 bytes), and 0xf040031000 +0 (the 137.4 copy's
source = the colour image).

| Word (64-bit, at +0x20 / +0 / +0) | SPM 0xf040010000 | copy source 0xf040031000 |
|---|---|---|
| low word | `f80c0b61` | `f80c0b61` |
| high word | `00007c00` (32) / `0000fc01` (64) | same |
| next 64-bit word, low | `00371000` = SPM VA low 32 | `00000000`: **no address** |
| next, high | `40000080` (0x80 = VA bits 32-39) | `40002000` |

- **[meas]** size: in the 64-bit word, bits 27-40 = A-1 and bits 42-55 = B-1 (31/63 fit both; A vs B = width vs
  height is not settled with square targets).
- **[inf]** the compressed image is addressed through the FBC table, not by address: the copy source state has
  address 0 and bit 13 of the high word set (0x2000), the uncompressed SPM state has the address and bit 13 clear.
  One example each, so bit 13 = "FBC" is a guess.

### End-of-tile program [meas]
3D +0x1e0/+0x1e8 -> PDS code 0xda0001d780 (DOUTU to USC 0xe000249300) and data 0xda0001f090 = DMA of one word
from constants +0x1d0: **0x04001100**. The word is the same for 32, 64, depth, pos=2 and green. With clear=1 the
same word appears in the VDM stream. **[inf]** it is the per-render "emit" word of the pixel back end (format,
target index or FBC entry 0), not an address and not a size. The other words of the program are code.

### Size words [meas, from 32 vs 64]
| Place | 32x32 | 64x64 | Formula | Settled by 2 sizes? |
|---|---|---|---|---|
| TA +0x84, 3D +0x68, +0x6c | 001f001f | 003f003f | (W-1) \| (H-1) << 16 | value yes; which half is W: **no** |
| 3D +0x100, +0x104, +0x10c | 1f | 3f | W-1 or H-1 | which is which: **no** |
| 3D +0x74/+0x78, +0x7c/+0x80 | 3c09309c, 3d5db3d9 | 3b89309c, 3cddb3d9 | k / size (exponent only) | pow2 yes; W/H per word: **no**; non-pow2 rounding: **no** |
| 3D +0x84/+0x88 | 43aed9e8 | 442ed9e8 | k * size | same |
| 3D +0xf8 top byte | a5 | c6 | low nibble log2, high nibble 2*log2 — or bits 29-31 = log2 and bits 24-27 = log2 | **no** (both fit); non-pow2: **no** |
| VDM 0xeb00002000 +0x20/+0x24, +0x30/+0x34 | 00200000 | 00400000 | size << 16 (viewport, scissor) | order: **no** |
| constants +0x128 / +0x12c | 80000000 / 0 | 80000001 / 1 | 0x80000000 \| (tiles_x-1), tiles_y-1 with 32x32 tiles **[inf]** | tile size 32 vs size/32: **no** |
| constants +0x130..+0x13c | 41800000 x4 | 42000000 x4 | float size/2 (viewport scale) | order: **no** |
| constants +0x194 | 0 | 00040001 | **[unk]** (1 tile vs 2x2) | **no** |
| USC 0xe000249400 +4, +0xc (0xe000246000 +0x3404/+0x340c) | 80000440 / 80004440 | 80000410 / 80004410 | bits 4-7: 4 (32), 1 (64); depth=1 changes only +0xc to 0x20 | **no** (table) |
| SPM / copy texture states | above | above | A-1, B-1 at bits 27-40, 42-55 | order: **no** |
| TDM stream 0x8000395000 +0x8c, +0x90, +0x98, +0xac, +0xb0 | 1f | 3f | size-1 | order: **no** |
| 6.8 image allocation | 0x2000 | 0x5000 | page(W*H*4) + one page (FBC header?) | depth D16 32x32 is 0x1000: page(data + header) fits all three **[inf]** |
| SPM buffer, readback buffer | 0x1000 | 0x4000 | page(W*H*4) | optimal-tiling padding for non-multiples of 32: **no** |

Not size words: 3D +0x44/+0x48 (0x787000; depth and clear change it), the FBC format word, 0x04001100, the copy
source state's other words, 0xf000010000 (`fe000fff 0124801f` at +0xff0, the same at 64).

### Addresses that follow the allocations [meas]
Everything of heap 0x80 allocated after the image moves when the image grows: SPM buffer (+grow), vertex buffer and
readback buffer (+2 grow), constants 0x8000375000 and the TDM stream 0x8000395000 (+3 grow), with
grow = page(W*H*4) - 0x1000. References to them: PDS data words (low 32 + a word whose low byte is 0x80), the VDM
stream (>> 2 and >> 3 forms), the state record 0x8000020d80/+0xd88, SPM texture state +0x28, TDM command +0x18,
TDM stream +0x9c, TDM PDS data 0xda0003f080.

### The TDM copy writes a linear buffer [meas]
TDM stream 0x8000395000: +0x9c/+0xa0 = destination 0x8000373000 (low 32, then `00168080`: 0x80 = bits 32-39),
size-1 five times. +0xa0's upper bits (0x1680) do not change from 32 to 64, so the linear row stride is not an
explicit field there **[inf]**: derived from the width, or elsewhere. This is the one linear write the vendor
makes in these captures; useful for M2 if the 3D path will not take a linear target.

### Mesa volcanic pbestate.xml: not compared
Not present offline: scratchpad `mesa/tree.json` is a GitHub 404 body, `mesa2/` has only Rogue vdm/cr/ppp/ta xml
and the Rogue FW header, and no pbestate/texstate file exists in either scratchpad copy. Downloads were not allowed.
So the 3D-side PBE words were not matched to Mesa fields. What is clear without it: on this driver the per-target
state is split between the FBC table (address, format word), the 04001100 emit word, and size words in the 3D
command, and the address is not in the 3D command.

## 2. Generator check (tools/mksize.py) [meas]
32 -> 64 from rawtri's tri.cmd/tri_va.bin, compared with r07_s64 (log + dump at the copy, GPU addresses by capmap):
- tri.cmd: **295 / 295** words right (TA +0xa0, the per-run sync address, excluded).
- tri_va.bin: **312320 / 312320** words right in the 23 buffers present in the dump; 8 buffers (11264 words,
  0xda00000000, 0x8000000000, 0xe000000000, 0xf000000000, 0x8000021000, 0x8000022000, 0x8000120000,
  0xfa00002000) are not in the dump and could not be checked. Buffer addresses (6 moved) all right.
- Words that actually differ 32 -> 64: 14 in tri.cmd, 35 in buffers; all 49 reproduced.
- Control: 32 -> 32 against r02_base: 295/295 and 312320/312320.
- Partial held-out: r11_pos2 (64x64, pos=2): all right except the 6 push-constant vertex words (positions; rawtri
  writes those itself).
- Caveat: the formulas come from these same two sizes. It is a fit, not a prediction. The tool refuses sizes other
  than 32x32 and 64x64 unless --force. rawtri.c also has the 32x32 layout compiled in (VA_CONST, image size, pixel
  check); a 64x64 raw run needs that changed too (not done here: rawtri.c belongs to another agent).

## 3. captri options for the target (captri.c, cross-compiled with -Wall -Wextra -Werror, not run)
`width=`, `height=` (size= sets both), `tiling=linear|optimal`, `format=rgba8|bgra8`, `storage=1`, `mutable=1`,
`host=1` (host-visible memory; needs linear; prints the pixels read directly from image memory vs the copy).
Every run prints `IMAGE i size align memtypes type`; linear runs print `LAYOUT offset size rowPitch`. Format checks
run only for the variants, so the default run makes the same Vulkan calls as before. For bgra8 the expected words
are the R/B-swapped colour and clear words (0xff000040).

## 4. Capture plan (16 runs, phone, fulllog "log" mode unless stated; then `pbe_fields.py tri r02_base RUN --copy`)
| # | Args | Question | Prediction |
|---|---|---|---|
| 1 | width=64 height=32 | which half/word is W, H in every size word | TA +0x84 = 0x001f003f if W is the low half; SPM state bits 27-40 = 63 if A = W |
| 2 | width=32 height=64 | same, mirrored; checks the float pairs | the mirror of run 1 |
| 3 | size=128 | 3rd power of two: +0xf8 nibbles, USC bits, +0x194, tiles | +0xf8 top byte e7 (if 2L/L) or e7 too (bits 29-31 = 7, 24-27 = 7): both give e7 -> watch +0x194 and USC |
| 4 | size=48 | non-pow2: alloc padding (tile 32?), floats, +0xf8 | image 0x3000 if padded to 64x64 then 0x5000; tiles 2x2 |
| 5 | width=100 height=36 | non-pow2, non-square, both | settles ceil vs pad on both axes |
| 6 | size=256 | tiles 8x8; +0x194 | +0x128 = 0x80000007 if 32x32 tiles |
| 7 | format=bgra8 | which words carry the format | FBC format word changes; 0x04001100 may change |
| 8 | tiling=linear | does the vendor drop FBC for linear | no FBC entry; image VA appears raw in a state block (look in 0xf040..., 3D cmd) |
| 9 | tiling=linear host=1 | host-visible linear: rowPitch, direct pixels | LAYOUT rowPitch = W*4 (aligned?); DIRECT 0 differ |
| 10 | storage=1 | storage usage switches compression off? | 6.8 flags without 0x29.. or no FBC entry |
| 11 | mutable=1 | mutable format switches compression off? | as 10 |
| 12 | tiling=linear format=bgra8 | format word of an uncompressed target | the format field found in 8 changes |
| 13 | tiling=linear width=100 height=36 | linear stride for odd widths | rowPitch and the stride field (if any) |
| 14 | tiling=linear, "va" mode | GPU addresses of the linear run (rawtri inputs) | - |
| 15 | size=64, "va" mode | a real 64x64 tri_va.bin: checks mksize on the 8 unchecked buffers | mksize output equal to it |
| 16 | tiling=linear again | repeat: noise floor of the linear capture | 0 changed words except TA +0xa0 |
Stop rule: if run 8 fails in vkCreateImage/format checks (FAIL lines), skip 9, 12-14 and 16 and use 10/11 instead.
captri prints FAIL and exits for unsupported combinations before any submit.

## 5. Open
- Where the 3D job gets the FBC table entry index (0x04001100? fixed entry 0?), and whether an uncompressed target
  is addressed directly (run 8 / 10).
- W vs H in every size word (runs 1-2), non-pow2 forms (4-5), +0x194 and the USC word (3, 6).
- The FBC format word fields (7, 12) and the header size inside the image allocation.
- 3D +0x44/+0x48, +0xf8 low 24 bits, f000010000.

## 6. Results of the 16 runs (2026-12-17, cap2/size s01..s16, all 16 pictures right)
Inputs: scratchpad `cap2/size/sNN.{out,log,map,map.ta3d}` (s14, s15: `.va`, `.va.ta3d`), baseline `tri/r02_base`, `tri/r07_s64`;
rawtri baseline inputs `sz32/` (= r03_va). sNN = run NN of section 4. Labels: **[meas]** seen in these captures,
**[fit]** a rule that reproduces every capture it was fitted on, **[guess]** one point or none, **[inf]** inferred.
Sections 1-5 above are kept as written; where they disagree with this section, this section wins.

### 6.1 Predictions of section 4, scored
| # | Prediction | Outcome |
|---|---|---|
| 1 | TA +0x84 = 0x001f003f if W is the low half; SPM bits 27-40 = 63 if A = W | **right**: 0x001f003f; SPM high word 0x00007c01 (A-1 = 63) |
| 2 | mirror of 1 | **right**: 0x003f001f; B-1 = 63 (0x0000fc00); the float pairs split as W, H (see 6.2) |
| 3 | +0xf8 top byte e7 | **right** (e7). +0x194 = 0x000c0003, USC words take another form (6.2) |
| 4 | image 0x3000 or, if padded to 64x64, 0x5000; tiles 2x2 | **right** (one of the two named): 0x5000, padded to 64x64; tiles 2x2 |
| 5 | settles ceil vs pad on both axes | **partly**: pads both axes (image 0x9000 = 128x64x4 + header) but powers of two and multiples of 32 give the same for 48, 100 and 36: not settled |
| 6 | +0x128 = 0x80000007 with 32x32 tiles | **right** |
| 7 | FBC format word changes; 0x04001100 may change | **right**: 8a040c00 -> 8a000c00; 0x04001100 unchanged |
| 8 | no FBC entry; image VA raw in a state block (0xf040..., 3D cmd) | **right** for the state block (0xf040011000 +8 and 0xf040031000 +8); **wrong** for the 3D command (not there) |
| 9 | rowPitch = W*4; DIRECT 0 differ | **right**: rowPitch 0x80, "0 of 1024 pixels differ" |
| 10 | 6.8 flags without 0x29.. **or** no FBC entry | first alternative **wrong** (flags still 0x2900000000000003), second **right**: no FBC entry, image 0x1000 |
| 11 | as 10 | as 10: identical to s10 word for word |
| 12 | the format field found in 8 changes | **right**: same bits as optimal bgra8 (3D +0xf8 bits 17/11, state +0 bits 7/13, +0x10) |
| 13 | rowPitch and stride field | found: rowPitch 0x190 = W*4; stride field (W-1) << 14 in state +0xc (0x4018c080) |
| 14 | (va mode) | 30 buffers: the baseline set without 0xec00000000 |
| 15 | mksize output equal to it | **right**: 323584 / 323584 words in all 31 buffers, the 8 never checked before included |
| 16 | 0 changed words except TA +0xa0 | **right**, and better: 0 changed words at all against s08 (TA +0xa0 included) |
Failed: 8 (3D-command half), 10/11 (flags half), 5 only half-settled. Also falsified, from the old mksize/section 1
guesses marked "order not settled": 3D +0x100/+0x104 were taken as W/H (truth H16/W16); constants +0x130..+0x13c as
W,H,W,H (truth W,W,H,H); TDM +0x8c/+0x90 as W/H (truth H/W); and the "+0xf8 high nibble = 2*log2" reading (s01 a6,
s06 08 + carry: it is clog2 H at bit 29). Also wrong from section 1: "the address is only in the
FBC table" holds only for FBC targets; and the section-1 guess "bit 13 of the state high word = FBC" is now **[meas]** (s10).

### 6.2 Size fields, settled [meas unless marked]
W = width, H = height. W8 = W rounded up to 8, W16 = up to 16, Wp = next power of two (optimal targets only; **linear
uses the exact W, H in every field**). Tiles: tx = ceil(W/32), ty = ceil(H/32) on the exact size, also for linear.
| Place | Rule | Runs that settle it |
|---|---|---|
| TA +0x84, 3D +0x68, +0x6c | (W8-1) \| (H8-1) << 16 | s01/s02 (W low), s05 (100x36 -> 0x00270067), s13 (exact) |
| 3D +0x74 / +0x78 | f32(tan15 / W8) / f32(tan15 / H8), from the 32x32 value * 32 / n: bit exact on all runs | s01, s05 |
| 3D +0x7c / +0x80 | sqrt3 / W8, sqrt3 / H8, same way | s01, s05 |
| 3D +0x84 / +0x88 | f32(K * W8) / f32(K * H8), K = 10.92820011 **[fit]**; 32x32 value * n / 32 is 1 ulp off for 100, 104 | s05, s13 |
| 3D +0xf8/+0xfc (64-bit) | bits 24-27 clog2(W), bits 29-32 clog2(H) (256 sets +0xfc bit 0); 0 for linear | s01 a6, s02 c5, s04 c6, s05 c7, s06 08/+0xfc 1 |
| 3D +0x100 / +0x104 | H16-1 / W16-1 (36 -> 47, 100 -> 111) | s01, s02, s05, s13 |
| 3D +0x10c | Wp-1 (optimal: 48 -> 63, 100 -> 127); linear W-1 = rowPitch/4-1 (not separable: pitch = W*4 here) | s04, s05, s13 |
| VDM 0xeb00002000 +0x20/+0x30, +0x24/+0x34 | W << 16, H << 16, exact | s01, s05 |
| constants +0x128 / +0x12c | 0x80000000 \| (tx-1), ty-1: **32x32 tiles** (48 -> 2, 100x36 -> 4x2) | s04, s05 |
| constants +0x130..+0x13c | f32(W/2), f32(W/2), f32(H/2), f32(H/2), exact | s05 |
| constants +0x194 | (ty-1) \| (tx-1) << 18 (2x1 -> 0x40000, 4x2 -> 0xc0001, 8x8 -> 0x1c0007) | s01-s06 |
| USC 0xe000249400 +4 (+c) | low byte 0x40 >> log2(tx*ty): 1 tile 0x40, 2 0x20, 4 0x10, 8 0x08. 16 and 64 tiles: low byte 0 and **+0 and +8 change too** (4000019c/0128019c; 0400019c/6128019c). Table only; 3, 5, 6, 7, 9..15 tiles unmeasured **[guess]** | s01-s06 |
| USC 0xe000249400 +c | = +4 for FBC targets; 0x80004400 without FBC (32x32 linear, storage, mutable); 0x80004460 linear 100x36. Rule **unknown** | s08, s10, s13 |
| texture/image states (SPM +0x20, target +0, copy source +0) | (W-1) bits 27-40, (H-1) bits 42-55, exact (100 -> low word 0x18.., high 0x8c03) | s01, s02, s05 |
| TDM stream +0x8c/+0xb0, +0x90/+0x98/+0xac | H-1, W-1, exact | s01, s02, s05 |
| image allocation (6.8) | optimal FBC: page(Wp*Hp*4) + 0x1000 (header); optimal no FBC: page(Wp*Hp*4); linear: page(rowPitch*H), no header | s03-s06, s08, s10, s13 |
| SPM buffer | page(Wp*Hp*4), padded even for linear (s13: 0x8000) | s05, s13 |
| readback buffer, next allocation | W*H*4 exact; the constants follow at page(W*H*4 + 1) (an extra page when W*H*4 is a multiple of 4 KiB) **[fit]** | all |
| TDM stream address | constants + 0x20000; at 256x256 one more vendor page (flags 0x80000333, unreferenced, not dumped) lies between **[meas, one point]** | s06 |
| FBC entry 0 low nibble | 1 up to 128x128, **4** at 256x256 (0x800036f4). Rule unknown **[guess: >= 256]** | s06 |
Non-power-of-two rule in one line: the render (3D, TA) works on W rounded to 8 (+0x68, floats) and to 16 (+0x100/+0x104);
the twiddled image is laid out at powers of two (or multiples of 32: not separated by 48, 100, 36; a 96- or 160-wide
run would separate them); viewport, scissor, constants, tiles and texture sizes are exact.

### 6.3 The colour target, uncompressed and linear [meas]
- **The target is described by an image state, 0xf040011000** (heap 0xf040000000, 16-byte units: the end-of-tile word
  **0x04001100** = 0x04000000 | index 0x1100 -> 0xf040011000 **[inf]**; the word is the same in all 16 runs). In the FBC
  case this state has address 0 and the FBC table entry carries the address; without FBC the state carries it.
  Section 1's "texture state 2 of the SPM buffer" was this state.
- Words of 0xf040011000 (the copy source 0xf040031000 changes the same way, except format):

| Word | optimal + FBC (base) | linear (s08) | optimal, no FBC (s10 storage, s11 mutable) |
|---|---|---|---|
| +0 | f8060299: bits 0-2 = 1 (twiddled) | f806029c: bits 0-2 = **4** (linear) | f8060299 |
| +4 | 00007c00 (size, 6.2) | same | same |
| +8 | 0 | **0036f000** = image VA low 32 | 0036f000 |
| +0xc | 40002000: 0x2000 = FBC | **4007c080**: 0x80 = VA bits 32-39, (rowPitch/4-1) << 14 | 40000080 |
| +0x1c | 00020000 (FBC) | 0 | 0 |
- Stride: (rowPitch/4 - 1) << 14 (31 at 32, 99 at 100; rowPitch = W*4 exactly, 0x190 for 100: no row alignment seen).
  Pitch vs W is not separable in these runs (pitch = W*4 in both). **FBC is off** for linear: no 0xec00000000 buffer
  at all, image allocation without header, 3D +0xf8 bit 3 clear.
- 3D command, linear vs optimal: only +0xf8 changes: a55a2108 -> 001a2100 (log2 fields 0, bit 22 "twiddled" clear,
  bit 3 "FBC" clear). storage=1/mutable=1: a55a2100 (only bit 3): **they keep the twiddled layout and drop FBC**.
  The address is **not** in the 3D command, TA command, contexts or any other buffer (searched at shifts 0..19 and
  at every bit position for shifts 4..15; the only other hits, 12 in USC code 0xe00023b000 at shift 15, are present
  in the FBC baseline r02 too: code coincidences).
- End-of-tile state: PDS data and 0x04001100 unchanged. Changes: USC 0xe000249400 +c (above) and **USC 0xe00024a000**
  (program of 3D +0x54): +0 0000019c -> 2520019c, +4 80000400 -> 80000478, +c 80004420 -> 80004480 whenever FBC is off
  (s08 s10 s11 s12 s13; size-independent in 32x32 and 100x36).
- host=1 (s09): image flags 0x2900000000000033 instead of ...03 and otherwise **0 changed words**; the pixels read
  straight from image memory equal the copy (0 of 1024 differ). s16 = s08 repeated: 0 changed words.
- bgra8 [meas s07, s12]: 3D +0xf8 bit 17 -> bit 11 (5a2108 -> 582908; linear 1a2100 -> 182900); target state +0
  bit 7 -> bit 13 (0299 -> 2219, linear 029c -> 221c) and +0x10 0 -> 0x100; FBC format word bit 18 cleared
  (8a040c00 -> 8a000c00). The copy source state does not change. Nothing else.

### 6.4 Generator check, fit and held-out (tools/mksize.py, `--check LOG MAP` / `--checkva VA [--only ..]`)
Honesty first: all 16 diffs were read before the rules were written. `--fitonly` removes the table entries and the
constant taken from held-out runs (USC words of 16/64 tiles, linear USC +c of 100x36, FBC nibble 4, K without s13),
not the insight. s13 is **not** a clean held-out for linear: at 32x32 (s08) exact-vs-rounded size, +0x10c = W-1, the
stride (W-1 vs pitch/4-1 vs Wp-1), and the unpadded linear image with padded SPM all give the same words; only s13
separates them, and those rules were taken from s13. s14 and s15 repeat fit arguments (s08, r07) in va mode.
Score = **words that differ from the 32x32 baseline** (whole-buffer totals are ~99.98 % copied words; printed too).
| Set | tri.cmd changed words | buffer changed words | wrong |
|---|---|---|---|
| fit: r02 r07 s01 s02 s04 s05 s07 s08 s10 s11 | 68 / 68 | 243 / 243 | 0 |
| held out s03 128x128 | 14 / 14 | 33 / 37 | USC 0xe000249400 +0..+c (16 tiles: other form) |
| held out s06 256x256 | 14 / 15 | 26 / 38 (6 of them in the TDM stream, placed one page low and so not found: counted wrong) | TDM +0x18, PDS 0xda0003f000 +0x80, TDM stream (extra vendor page), 4 USC words, FBC nibble 4 |
| held out s12 linear bgra8 (combination of s07 and s08) | 2 / 2 | 27 / 27 | 0 |
| **held out s03 + s06 + s12** | **30 / 31** | **86 / 102** | all in the [guess]/table items of 6.2 |
| s13 linear 100x36 (partly fitted, see above) | 13 / 14 | 46 / 47 | 3D +0x84 1 ulp (K), USC +c 0x60 |
| s15 64x64 va: the 8 buffers never checked before | - | 11264 / 11264 words; 0 of them change with size | 0 |
| s15 all 31 buffers / s14 linear all 30 buffers | - | 35 / 35 and 26 / 26 changed words | 0 |
After adding the held-out table entries every run is 100 % (s09, s16 too). Untested: tile counts not in
{1, 2, 4, 8, 16, 64}; widths that separate pow2 from 32-padding (96, 160); linear USC +c except 32x32 and 100x36;
sizes past 256; linear pitch != W*4.

### 6.5 What a first uncompressed linear render of ours needs (rawtri / smelt `draw`)
Smallest step: **32x32 linear rgba8 in rawtri's present layout** (`mksize.py sz32 32 32 OUT --linear --keeplayout`).
The GPU needs consistent addresses, not the vendor's, so nothing moves; relative to the 32x32 baseline it is exactly:
1. 3D +0xf8: a55a2108 -> **001a2100**.
2. Drop the FBC table buffer 0xec00000000 from tri_va.bin (or leave it: with +0xf8 bit 3 and state +0x1c clear it
   should be unused **[inf]**; the vendor does not allocate it).
3. Image state 0xf040011000: +0 f8060299 -> **f806029c**, +8 -> **0036f000**, +0xc -> **4007c080**, +0x1c -> **0**.
4. USC 0xe000249400 +c: 80004440 -> **80004400**; USC 0xe00024a000 +0/+4/+c -> **2520019c / 80000478 / 80004480**.
5. Only for the vendor-style cross-check copy: 0xf040031000 the same as 3 (+0 f80c0b61 -> f80c0b64).
6. rawtri.c (another agent's file, not changed here): after the 130.10 fence, read `image->cpu` (VA 0x800036f000,
   already mapped CPU-visible, flags Z|0x333) as 32 rows of 0x80 bytes and run the same pixel check as `do_copy`;
   keep the TDM copy as a second opinion (it must then agree), then drop it. Nothing else in rawtri depends on FBC.
   rawtri's baseline guard (ta[33]/d3[26] == 0x001f001f) still passes, so no other rawtri change is needed.
   For other sizes: generate without `--keeplayout` and make rawtri take the image/readback/constants/vertex
   addresses and SIZE from the inputs instead of the #defines (VA_IMAGE, VA_READBACK, VA_CONST, 0x8000372000, SIZE).
The Rust `draw` needs the same 9 words (3D +0xf8, 4 image-state, 4 USC; 4 more copy-source words only for the cross-check copy) as parameters of the target (layout bit, FBC bit, state +0/+8/+0xc/+0x1c,
two USC patches), the size rules of 6.2, and no FBC table.
Risk: **low-medium**. Every word is measured on a vendor linear render that drew correctly (s08, s14, s16 agree,
and s09 shows the image memory itself holds the final linear pixels). Open: (a) the two USC patches are copied, not
understood: right for 32x32 and 100x36, unknown elsewhere; (b) CPU cache attributes of our image mapping (0x333 vs the
vendor's 0x...33 host-visible flags): a stale read would show 0 or old pixels, not a wrong render; the TDM copy
distinguishes the two; (c) 0xf000010000 (vendor 0x1833, never captured, ours zero) worked for FBC but is untested
for linear; (d) a wrong state +0xc stride would show as sheared rows, easy to see at 32x32.

## 7. Linear targets of other sizes (cap12, 2026-12-17, 9 vendor captures, all pictures right)
captri `tiling=linear` log mode, SP/cap12 (jobs.txt, pred.txt written first, out/). Sizes 64x64, 128x128, 256x32,
32x256, 96x48, 64x32, 1080x2410, and 200x120, 48x80 (meant as held out; read together with the rest, so not blind).
- **Prediction P1 (+0xc = (tx-1) << 5) was wrong.** USC 0xe000249400 +0xc low byte, all 11 linear sizes (with s08,
  s13): **0x80004400 | rev4(k & 15) << 3, k = image pages - 1** = the SPM buffer's page offset from 0x8000370000
  [fit, 11/11]. 64x64 0x60, 64x32 0x40, 128 0x78, 256x32 and 32x256 0x70, 96x48 0x10, 1080x2410 0x58. Meaning unknown.
- Everything else of mksize.py --linear is right for 64x64 and 64x32 (311296/311296 words). Still wrong elsewhere:
  +4 for 6 tiles is 0x80000408 (tiles rounded up to 8?); +0/+8 for 16+ tiles differ from the FBC table (128: +8
  6520019c; 28 tiles: +0 2000019c; 2584 tiles: 0800019c/44e0019c); sides of 256: TDM stream one page higher (TDM +0x18,
  PDS da0003f000 +0x80); 1080x2410: TA +0x10 / 3D +0x90 = 0376c000 and the TDM stream move.
- smelt-cmd now accepts linear targets of 1, 2, 4 or 8 tiles with sides below 256.
- **[meas] 64x64 linear ran** with our own words (platform API phone_tri, 06:14): PASS 4032/4032 inside pixels, nothing outside.

## 8. Large linear targets (cap16, 2026-12-17)

Rules from 12 cap16 fit captures (160x32 to 2048x2048, 720x1280), frozen in pvr/tools/mksize.py before the blind
batch; with cap12 all 18 linear captures are rebuilt word for word (mksize --check and
smelt-cmd/tests/targets.rs `linear_sizes_against_cap12_and_cap16`). Code: smelt/smelt-cmd/src/size.rs, the one
place for size rules (pass end-of-tile words by tile count, cap19, belong there too).

- After the constants (consts + 0x20000), in order: the ta buffer, the extra buffer, the TDM stream.
- ta buffer: flags 0x0500000000000103, page(8 * n), present when 8 * n > 0xf00; n = tiles, each axis rounded up to 4
  (the rounding added after the blind runs).
  TA +0x10 and 3D +0x90 then point to its start instead of 0x8000122100.
- Extra buffer: flags 0x80000333, unreferenced, page(m * m / 64) for m = max(Wp, Hp) >= 256 (s06 has it too).
- Linear USC 0xe000249400 +0/+8: a table (no rule; by padded size before the blind runs, by exact size now). +4 = 0x80000400 | 0x40 >> L for
  L = log2(Wp * Hp / 1024) <= 3, else 0x80000400 (this is the "+4 at 6 tiles" case: 96x48 pads to 128x64, L = 3).
- Blind batch (18:28, 6 sizes 1080x1920 640x480 300x300 1024x768 2400x1080 1440x3120, all pictures PASS), scored
  once with the frozen rules (sha256 c6d7c48c): 0 of 6 fully right.
  - USC +8 wrong in 6 of 6: it is NOT a function of the padded size (1080x2410 0x44e0019c, 1440x3120 0x4098019c,
    both 2048x4096). +0, +4 and +0xc right in every blind run where the size was in the table. 2400x1080 (padded
    4096x2048) was not in the table: +0 wrong.
  - TDM stream (TDM +0x18, PDS da0003f000 +0x80) one page short at 1080x1920, 2400x1080, 1440x3120: the ta buffer
    uses tiles with each axis rounded up to a multiple of 4 (34x60 -> 36x60 = 0x5000). Read from the blind runs,
    so post-hoc; it fits all 24 runs.
  - Consequence: smelt_cmd::size keys USC +0/+8 by EXACT size; only the 29 captured linear sizes are accepted
    (1080x2410 and the 6 blind ones included). All 24 cap12/cap16 runs rebuilt word for word after the change.
- iOS layer sizes: none in M0-NOTES.
- Vendor fence timing (first poll after the 130.10 kick already signalled in all 21 cap12/cap16 runs): upper bound
  on GPU time after the kick call returned 1.7-2.5 ms for every size, 2048x2048 and 1080x2410 included
  (1080x2410: kick call 3.25 ms, signalled by 5.75 ms).
- USC +0/+8 rule (found offline after the blind runs, 29/29 linear sizes; leave-one-out 29/29 for +8): the words
  are the USC store to the SPM buffer. High half = address bits 16..25 scattered (16->14, 17->13, 18->10, 19->3,
  20->5, 21->8, 22->7, 23->6, 24->4, 25->11); +0 = scatter(SPM size page(Wp*Hp*4)), +8 = scatter(SPM address,
  0x800036f000 + image size). The same map gives the optimal table USC_TILES (16 tiles: SPM 0x380000 -> +8 0x0128;
  64 tiles: SPM 0x3b0000 -> 0x6128). Not yet tested blind; acceptance stays with the captured sizes.
- iOS render targets (M0 run1 recording, m0_census.py in full; counts only): 519 distinct stored render-target
  sizes (4466 private + 64 shared creations; 4582 memoryless attachments), largest side 1792; the drawable is
  780x1740 RGBA8 (10 creations). None is a linear texture (550 linear textures, none with renderTarget usage): iOS
  renders into optimal targets. Only 64x64, 128x128 and 256x256 are among our 29 captured linear sizes; 516 are
  missing, the drawable included. Most created: 104x32 (435), 512x224 (411), 164x164, 280x12, 74x6, 76x8,
  200x440, 202x442, 174x174. With the SPM scatter rule the USC words are predicted for any size; a few blind
  captures (780x1740, 512x224, 104x32) would test it before acceptance is widened.
- One rule for all four USC words 0xe000249400 (frozen d2f4854, mksize usc_spm_words, smelt_cmd::size::usc_spm_words):
  +0 = hi(size), +4 = 0x80000400 | lo(size), +8 = hi(spm), +c = 0x80004400 | lo(spm), size = page(Wp*Hp*4), lo =
  address bits 12..15 (12->6, 13->5, 14->4, 15->3). The +4 "0x40 >> L" and the linear +c "rev4(k)" rules and the
  nofbc +c low byte 0 are all this. FBC header = page(padded / 256); FBC entry 0 = (VA >> 8) + max(1, padded >> 16).
  Fit (not blind): 46 captures right except cap21's colour inputs. cap21 single_opt_1080x2410: the rule as of
  ad4f1ed (before I saw it) predicted +0 and +4 right and +8 wrong (6d20019c for 0928019c: one-page FBC header
  assumed); the header and FBC entry rules were read from it. Optimal 1080x2410 is now accepted as a captured size
  (312615/312615 words). Blind batch SP/capsz (15 iOS sizes, predictions in SP/capsz/pred.txt) waits for the phone.
- capsz blind batch (18:48, 15 vendor captures of iOS sizes, all pictures PASS), scored once against d2f4854:
  6 of 15 fully right: optimal 780x1740, 832x1792, 104x32; linear 780x1740, 512x224, 104x32 (now accepted, tests in
  targets.rs). USC words right in all 15. Wrong, by class (refused):
  - FBC entry 0 at padded 256..512 (164x164, 174x174, 512x224, 200x440, 202x442): want (VA>>8) + 0x10, rule gave
    +4 / +8; s06 (256x256) has +4, so the entry follows the exact size, not the padded one. Unknown.
  - Heights 12 and below (280x12, 74x6, 76x8, linear 74x6): the TDM stream and the readback/VDM words move by pages
    or 0xc000 lines and the TA +0x84 / 3D +0x68.. size words differ: a minimum render size not modelled.
  - 174x174: 3D +0x84/+0x88 one ulp off (the K84 constant). 
- Rules after capsz [fit: cap2, cap12, cap16, cap21, capsz 13/15], frozen in 27936a7: FBC entry 0 = (image>>8) +
  units (1 when padded <= 64 KiB; padded>>16 when both sides are powers of two; else page(padded/256)>>8);
  3D +0x84/+0x88 = f32(n / C), C = f32 bits 0x3dbb67b2 (17/17 values incl. 174x174); SPM buffer height max(Hp, 32).
  Still unexplained: optimal 74x6 and 76x8 (exact W-1/H-1 size words, no FBC header at 74x6).
- capsz2 blind batch 2 (19:02, 18 optimal iOS sizes by draw count, all pictures PASS), scored once against 27936a7:
  15 of 18 fully right (312320/312320 words each): 390x102, 352x352, 190x298, 704x352, 224x336, 354x786, 198x438,
  194x194, 224x112, 192x224, 416x160, 192x192, 478x243, 524x28, 512x512 (pow2 FBC branch); accepted
  (size::OPTIMAL_CAPTURED, ade6ff9). Refused: 92x20, 72x44, 74x44, one word each: FBC entry 0 wants +0x10, the rule
  gave +1 for padded <= 64 KiB (164x164-class sizes also want +0x10: the small-size branch is wrong).
