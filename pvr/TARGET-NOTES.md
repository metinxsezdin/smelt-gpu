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
- `tools/mksize.py IN W H OUT [--check LOG MAP]`: tri.cmd/tri_va.bin for another size from the 32x32 baseline.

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
