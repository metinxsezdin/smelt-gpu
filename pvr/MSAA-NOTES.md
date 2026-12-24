# MSAA: words that follow sample count, resolve and storeOp (capmsaa1, 2026-12-18)

Inputs: `$PVRSP/capmsaa1/out` (14 captrim2v m2v jobs, `tools/gencapmsaa.py`, README.txt; newest files after the
`--from` rerun). vadump ("va") captures: buffers at the 130.10 render submit only, **no TA/3D kick command** (ATTACH-NOTES),
so no TA/3D command word can be decoded from this batch. Method: word diff of every common buffer across job groups
(samples a1_s1/s2/s4/s8; resolve a1_s2 vs a1_s{2,4,8}_r; storeOp *_dc; attachments a3_*). The field solver
(`tools/solver/`) was not needed: every rule below is one shift of log2(samples) and is checked directly on all 14.
Labels: [rule] >= 3 values explained by all 14 captures; [lookup] measured, not decoded, never built for unseen shapes.

## 1. Decoded [rule, 4 values 1/2/4/8, 14/14]
| Word | Rule | Captured | smelt-cmd |
|---|---|---|---|
| VDM control stream 0xeb00002000 +0x38 (`UNKNOWN_VDM_038`) | sample mask (1 << samples) - 1; resolve, storeOp, att count do not change it | 1, 3, 0xf, 0xff | `msaa::vdm_sample_mask` |
| FBC table entry word +4 (0xec00000004, +0x14, ...) | bits 29-30 = log2(samples of that image); every attachment entry; 1-sample resolve target entry keeps 0 (`8a000c00`) | 8a/aa/ca/ea000c00; a3 `aa041c00`, `aa001200` | `msaa::fbc_word_samples` |
| SPM state 0xf040010000 +0x30 (`UNKNOWN_TEX_SPMA_010`) | bits 6-7 = log2(samples), other bits kept (0x100 at a1, 0 at a3) | 0x100/140/180/1c0; a3 0/0x40 | `msaa::spm_state_10_samples` |
Sample counts other than 1/2/4/8 are refused (`SampleCountNotCaptured`); the builders take no sample count yet
(`MsaaNotWired`). The 1-bit rule does not apply (no 1-bit field isolated).

## 2. Addresses that move (not fields)
The MSAA image grows with samples, so later allocations move: 0x8000020d80/+0x88, 0xda0001f080, 0xda00020008..+0xb0,
0xeb00002048/70/78/80, 0xf000010028, 0xf040010028, 0xf040011008, 0xf040841008. Resolve adds a second 1-sample image
(FBC entry 2 = its VA >> 8 | units, e.g. `80003721`).

## 3. Lookup only (varies, not decoded)
- 0xda0001d784 low half: s1 2, s2 7, s4 0xd, s8 0x19 (3s+1 for s >= 2, not s1: TARGET4 eot_desc_word interaction, open).
  0xda0001d884: no resolve as d784; resolve + store 5/9/0x11 (2s+1 for s >= 2); resolve + dontcare 2; s1/s2 dontcare 0.
- 0xed00000d18: `18400601` s1/s2, `18400602` s4/s8 (2 values, low 2 bits 1 -> 2: not a 1-bit field).
- 0xda000200c8: `90000001` s1, `90000002` s >= 2 (a3 `9000400x`); the whole c0..c8 record is 0 with resolve.
- End-of-tile program 0xe00024a000 (ATTACH-NOTES 2 store group `0000019c A B C D 80010400`):
  storeOp store, no resolve: one group A `80000400` C `80004420` (as 1-sample). storeOp dontcare, no resolve: B `0000019c`,
  C `80004410`, D `0000019c` (s1 and s2 alike). Resolve + store: two groups wrapped in `25c 83800000`/`93800000`:
  first (resolve) A `80000404` C `80004422` D `0000419c`, second (MSAA store) A `80000400` C `80004420` D `0000619c`.
  Resolve + dontcare: one group A `80000404` C `80004422` (a3: A `80000406`). Same for s2/s4/s8 (no per-sample bits).
- 0xe000246000 PDS/USC blocks: 138-733 words change (rebuilt programs), not analysed here.
## 4. The commands (2026-12-24, offline: capui2 `s2_*`, `s4_*`, capempty `e_s2`, `e_s4`, `g_s4`; beside them one sample: capempty `e_64x64`, `g_780x1740`, capshare1 `t_srgb_*`)
Nine jobs with commands, all resolved into an optimal picture of one sample, the picture with samples not kept. 2 samples: 64x64, 390x870, 780x1740 (BGRA8 sRGB, D16 cleared to 1), 396x396 (BGRA8, no depth, no draw). 4 samples: the same sizes, BGRA8, no depth.

| Word | Rule | Seen |
|---|---|---|
| 3D +0x3c, +0x40 | log2(samples) | 0, 1, 2 [rule] |
| TA +0x68, 3D +0x210 | the samples' places, a byte each, sample 0 lowest: y in sixteenths << 4, x in sixteenths. They are Vulkan's standard places | 00000088, 000044cc, eaa26e26 [rule: 7 places] |
| TA +0x8c | 0, 1, 5 | [lookup]: one bit for each doubling perhaps, 8 samples not seen with a command |
| stream, first rectangle | (1 << samples) - 1, as in 1. | 1, 3, 0xf |
| end-of-tile program, words 0 and 1 | **the resolved picture's address, by the rule for a target in rows** (`size::usc_addr_words`) | right for 8 of 8 addresses [rule] |
| end-of-tile program, word 3 (C), bit 1 | 1: resolve | 0 and 1; capmsaa1 has it alone (`4420`, `4422`), here `4482` against `4480` [rule for a bit] |
| end-of-tile program, word 4 (D), bit 14 | 0: BGRA8 sRGB, 1: BGRA8, with one sample as with two | [t_srgb_* against e_64x64 with one sample; s2_* against e_s2 with two] |
| the picture with samples | nothing of the commands or of that program names it. Only its entry in the FBC table does (section 1); D16 has one beside it, `2a000900` | 9 of 9 |
| background | as with one sample: one packed colour for BGRA8 (`e_s2`: ff996633), two words of halves for sRGB | |
| spill object | padded width * padded height * 8 bytes * samples (one colour behind nothing) | 0x8000, 0x10000, 0x20000, 0x400000, 0x800000, 0x1000000, 0x2000000, 0x4000000 [rule] |
| spill picture's state, +0x10 | 0x200 or log2(samples) << 6 | 0x200, 0x240, 0x280 [rule] |
| store program of a partial render | its descriptor's second word 00010007, 0001000d (3 * samples + 1, as section 3 has it); the program is another than with one sample and was not taken apart | |
| free lists, data sets (130.11), kick (130.10) | no number in the calls differs with the samples | 1, 2, 4 at 780x1740 |

**The resolved picture** is optimal without compression: whole tiles of 32x32 (0x4000, 0xa9000, 0x16c000, 0x55f000 bytes). 3D +0xf8, +0xfc, +0x100, +0x104, +0x10c are those of such a target with one sample: padded sides as powers of two, exact sides less one.
**D16** (three sizes, always cleared to 1): 3D +0x34 0000ffff, +0x60 00440000, +0xb8 and +0xc0 10000000, +0xbc and +0xc4 00008000, +0xe0 as D32S8's with bit 3, +0x220 with bit 7, +0x224 and +0x228 padded width * padded height * 4 (2 samples of 2 bytes, supposed).

## 5. Open
- **A resolve into a picture in rows:** never captured. Its words should be those of a target in rows (the end-of-tile program has them already) with bit 1 of C: each part is known, the whole is a guess until one capture says so.
- **3D +0x44 and +0x48, bit 11:** 1 with 2 samples, D16 and a draw; 0 with 4 samples without depth, with D32S8 and one sample, with sRGB and one sample. So it is D16's or that of 2 samples: a pass with 2 samples and a draw, without depth, tells.
- D16 cleared to another value than 1, and draws that test or write it. The store program at 2 and 4 samples.
