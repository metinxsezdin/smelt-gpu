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
## 4. Open
TA/3D/ISP/PBE kick-command words with samples need a fulllog_gfx capture (vadump has no command); one s1/s2/s4 trio is enough.
