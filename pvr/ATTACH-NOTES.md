# Several colour attachments and in-place reads (batch 10 prep, 2026-12-17)

Inputs: cap6 `out/` (a01-a07, i01-i06 and the 60 single-target runs). Tool: `tools/attach.py` (builders, `mine`, `check`).
Labels: [meas] measured, [fit] rule fitted on cap6, [const] never varies in any capture, [lookup] measured words
copied per configuration, NOT decoded. Varying undecoded words are listed as such and never built for unseen configurations.

## 1. Where the programs are (do not key on addresses)
- Per-pixel program: 0xe000000000 + 4 x word 0 of the DOUTU data at 0xda0001db80 [meas]. It moves with the
  configuration (0x...9600 one target, 0x...9700 three targets, 0x...9680 transient); `cap6/progs.txt` "pp" lines for
  a01-a05/i04 were the wrong block.
- End-of-tile program: 0xe00024a000 in every cap6 run (PDS data word 0x00092800 before its DMAs) [meas].
- Reload program (background that samples the attachments): the block with `0000029c 80040000` and the sample groups
  `..3e 424000xx 8x0d0100` [meas]; the clear background is the 0x...9280 block.

## 2. End-of-tile program [fit 288/288 features on cap6 incl. every single-target run; held a07, i05 10/10]
Builder: `attach.py eot 0:bgra8 1:rgba16f 2:r32f`.
- One store group per STORED attachment, in slot order. Transient (memoryless) attachments get no group (a06, a07).
- 2+ groups: wrapped in `0000025c 83800000` ... `0000025c 93800000` [const]. Program ends `8000031c` [const].
- Group: `0000019c A  B 80004C  D 80010400` [+ `8000021c` for every group but the first] `0000x0aa 21000030 8000000e`;
  x = 5 for the last group, 1 otherwise (bit 14 = last store) [fit].
- A, B, C, D [lookup, not decoded]: slot0 RGBA8/BGRA8 `80000400 0080019c 20 0000419c`; slot1 RGBA16F
  `80000404 0410019c 20 0000219c`; slot2 R32F `80000402 6460019c 28 0000c19c`. BGRA8 = RGBA8. Whether they follow the
  slot, the format or the tile offset is open (cap10 n02, n04, n05, n09-n11 separate these).
## 3. PDS data around the end-of-tile DOUTU [fit]
- First DMA after the 0x00092800 word = clear colours: count = sum of words per pixel over ALL attachments, transient
  included (RGBA8/BGRA8/R32F 1, RGBA16F 2): k00 1, a01 3, a07 2, a02/a06 4.
- Second DMA (1 word) dest = 2 x (natt - 1) (a01, a07 2; a02 4) [fit 4 points, meaning unknown]; absent with 1 attachment.
- Reload program has one sample group per attachment, transient included (sample word 3 `820d0100`, `828d0100`,
  `860d0100` for slots 0/1/2 [lookup]).

## 4. Per-pixel words [meas, lookup only]
| Config | tile write words (end of per-pixel program) | clear-background write |
|---|---|---|
| 1 target RGBA8/BGRA8 | `800076aa` | `8012686a` (reload) |
| a01 RGBA8 + RGBA16F | `8000c62a 801672aa` | `8000c62a 801772aa` |
| a02 BGRA8 + RGBA16F + R32F | `8012c62a 801672aa` | `8012462a 8017f2aa` |
| a04 c2 only | `800876aa` | as a02 |
| a07 RGBA8 + R32F (transient) | `801276aa` (one word for two outputs) | `801276aa` |
| i04 R32F in-place | read `802088ac`, write `80086e6a` | |
| i01 / i02 / i03 RGBA8 in-place | read `802008ac`, write `8013686a` / `805264ea` / `8113686a` | |
Low 6 bits 0x2a in every write. The last write of a program has bit 7 set except `..6a` ends. Bit 19 set with the R32F
slot-2 write (a04, i04); bit 15 set in the R32F read. Fields NOT decoded; no builder for unseen shapes.

## 5. Batch 10 (SP/cap10, `sh/gencap10.py`, captri4)
captri4 = captri2 + `fmt0` (RGBA16F/R32F colour 0), `trmask`, `ldmask`, `dcmask`, `stmask` per attachment; a transient
attachment may be the input attachment. 36 runs (N formats/order 11, L load/store 9, W written/components 5, I in-place
11), 13 blind (HELD). Predictions (text + attach.py features) frozen in `plan.txt` at commit 5ef46ec.
`runcap.py SP/cap10 --list`: 36 jobs, 0 problems. **Not run**: PHONE-STOP (05:53, cap9 runcap stop by another agent)
present when ready. Blind score: none yet.

## 6. What still blocks iOS's main pass shape (BGRA8/RGBA16F c0 stored, memoryless RGBA16F c1, R32F c2, in-place reads)
- Store words for RGBA16F colour 0 and any (slot, format) pair other than the three measured.
- Tile write/read word fields (register, tile offset, format, last bit): only looked up; reads of RGBA16F (slot 1) never seen.
- Load/DONT_CARE backgrounds, per-attachment write words, two-draw dependency: all need cap10.
