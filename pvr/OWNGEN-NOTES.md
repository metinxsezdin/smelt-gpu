# Our own generator for the 32x32 triangle inputs (M1, offline, 2026-12-17)

Nothing was run on the phone. Tool: `pvr/tools/mkown.py`. Inputs and outputs in the scratchpad (vendor data, never in git):
base `gfxown/w3` (the smallest input that drew right, hash 9f7f0d65), outputs `mkown/`. Labels: **[meas]** read from
captures or from a check run here, **[inf]** follows from measured facts with one step of reasoning, **[guess]** a shape
match or one sample.

## 1. mkown.py

`mkown.py BASE OUT [--check] [--linear [--keep22] [--drop]]`, `mkown.py BASE --compare OUT CAPDIR`.
It writes `tri.cmd`, `tri_va.bin` and `labels.txt` (address, value, class, name for every non-zero word). Classes:
**ours** (O) = the field meaning is known and the value is computed; **constant** (K) = the value is emitted by mkown,
the meaning is not known; **copied** (C) = read from BASE at run time (only the address ranges in `COPIED`; the
repository holds no vendor program words). Zero words are not counted.

Reused builders: `vtx.build` (VDM stream, vertex/shared/fragment PDS code, all PDS data of the draw, term block,
draw record, state pointers), `vtx.dout`/`vtx.ctrl` (every other PDS word), `mksize` (file formats, size helpers,
the USC tile/linear tables). The command words follow smelt-cmd `build.rs` field by field (Measured/Fit/Guess/
Partial/Input -> O, `UNKNOWN_*` -> K), except 5 constants words that GFXOWN 3.1 names (+0x110 header [fit], +0x118 ISPA [test], +0x124 = our 0xed index, +0x144 viewport m2 [fit], +0x14c OUTPUT_SEL [fit]): O. Undecoded words that never vary are K and are not explained further (user decision: speed first). The FBC-form eor/tile words are literals in mkown.py (already in mksize and the notes). 15 O words are "partial" (a named field over `UNKNOWN` bits, as in smelt) and 7
O words carry a [fit]/[guess] rule; both are in `labels.txt` by name.

New over the existing builders (all reproduce w3): the geometry context records (pointers ours, 4 constants per
record), the 8 context PDS programs of buffer 8 (code `dout.W q0->w2, dout.W q2->w3, dout.U q3 w8 end`, data:
context buffer address, 3 constants, USC exe), the USC-start descriptors {exe >> 2, hi} with their code
`f4001002` = `dout.U data[0:1], data[2] end` at +0x20, the 0xed entry, the terminate-only stream, the copy PDS.

### Check against w3 [meas]
`mkown.py gfxown/w3 mkown/own --check`: **323880 of 323880 words equal** (tri.cmd and all 31 buffers), files
byte-identical (`cmp`), 0 unlabelled words.

| Part | ours | constant | copied |
|---|---|---|---|
| tri.cmd ctxF / ctxG / TA / 3D / TDM | 2 / 23 / 10 / 27 / 4 | 0 / 28 / 10 / 13 / 5 | 0 / 0 / 1 (TA +0xa0, sync FW address, rawtri replaces it) / 0 / 0 |
| tri.cmd total (123 non-zero) | 66 | 56 | 1 |
| 0 0xda00000000 | 0 | 3 | 0 |
| 2 0xe000000000 | 0 | 0 | 66 |
| 4 0x8000020000 | 4 | 1 | 1 |
| 6 0xe000210000 context USC | 0 | 0 | 404 |
| 8 0xda00010000 context PDS + SP | 48 | 24 | 52 (4 SP programs) |
| 10 0xfa00002000 PM meta | 0 | 0 | 11 |
| 14 0xda0001a000 | 16 | 3 | 0 |
| 15 0xed00000000 | 2 | 1 | 0 |
| 16 0xe000246000 USC | 0 | 4 (tile table) | 103 |
| 20 0xeb00001000 | 1 | 1 | 0 |
| 21 0xec00000000 FBC | 2 | 0 | 0 |
| 22 0xf040010000 | 4 | 1 | 2 |
| 23 0xeb00002000 VDM | 13 | 18 | 0 |
| 24 0xda0001f000 PDS data | 20 | 2 | 0 |
| 25 0x8000375000 constants | 26 | 10 | 0 |
| 26 0xe00024a000 eor | 0 | 3 (FBC table) | 7 |
| 27 / 28 image states | 4 / 4 | 2 / 3 | 0 |
| 29 TDM stream / 30 copy PDS | 10 / 5 | 7 / 2 | 0 |
| **buffers total (890 non-zero)** | **159** | **85** | **646** |
| **all (1013)** | **225** | **141** | **647** |

What stays copied: **program code (580 USC + 52 PDS SP words), plus 14 data words + TA +0xa0.** 632 program words: buffer 2 (66), the 8 context
store/resume programs (404), the 4 context SP programs (52, PDS SP words not decoded), the 7 render programs of buffer
16 (bg, prbg, 0x249400 tail, vertex, shared, per-pixel, per-draw fragment: 103; mkfpatch sets the fragment S fields but
the words are still the vendor's), the eor (7). Data: PM meta table (11, kernel/firmware data), buffer 22 +0/+4 (2),
the second word of buffer 20's term block (1).

## 2. Linear target without the copy job (TARGET-NOTES 6.5)

`mkown.py gfxown/w3 mkown/lin --linear` (and `lin22` with `--keep22`): the 9 words of 6.5 (3D +0xf8 `001a2100`;
target state +0/+8/+0xc/+0x1c; USC 0x249400 +0xc `80004400`; eor +0/+4/+0xc), the TDM command zeroed, buffers 7, 21,
28, 29, 30 zeroed (only the copy or FBC use them), and in `lin` also buffer 22 (copy path by [guess] only; `lin22`
keeps it). rawtri needs 31 records, so they are zeroed, not removed; `--drop` removes them (rawtri refuses: "must hold
31 buffers, has 25", checked). **Run only with `--nocopy`.** Counts (`lin`): 964 non-zero words, ours 196, constant
123, copied 645 (`lin22`: 971, 200 / 124 / 647).

Comparison with the captured linear forms (`mkown/cmplin.py`) [meas]:
- tri.cmd vs vendor s08 and s16 (logs; TDM not compared, TA +0xa0 skipped): 113 / 113 non-zero words equal; the one
  changed word (3D +0xf8) right.
- Buffers vs `lin32` (mksize `--linear --keeplayout`): 851 / 851 equal.
- Buffers vs vendor s08 (log dump) and s14 (va dump): the 8 words changed from the compressed form are all right; 11
  words differ, all pointers to the constants (state record, VDM stream, PDS data): the vendor's linear run puts the
  constants one page lower (0x8000374000, image one page smaller), we keep rawtri's layout. Expected, not an error.
- Constants block (0x1d8 bytes) vs s14's at 0x8000374000: 118 / 118 words equal (it holds no pointers).
- Predicted `--nocopy` result [inf]: primary criterion **TGT 000-3ff equal to rawtri's `covered()` picture** (c3965a21 on
  ff400000), N >= 1024. Secondary: **hash fff157c5** (FNV-1a over the 1024 pixels of rawtri's `covered()` picture, c3965a21 on
  ff400000, then 1024 zero words; the window is 0x2000, the linear target 0x1000). A right first page with another hash
  means something wrote the second page, not a wrong render. Assumes the second half of the 0x2000 image window stays zero and the CPU sees the
  GPU's writes (TARGET 6.5 (b)); a stale mapping shows as N = 0 with a clean fence.

## 3. Buffers 0 and 2

**[meas]**
- Both are needed: b5 (0 zeroed) and b6 (2 zeroed) gave N = 0 with fast fences (GFXOWN-NOTES).
- Same contents in all 73 captures that dumped them (sz32, lin32, s14, s15, fragcap f*, cap2/frag b*, cap3/vert v*;
  `gfxown/cmpall.py`): independent of size, target layout, shaders. The 23 log captures do not dump them.
- Buffer 0: `f4001002` at +0x20 and +0x80, `d2800000` at +0x100. `f4001002` = `dout.U data[0:1], data[2] end`, the word
  that sits 0x20 after each USC descriptor in buffer 14 (w14/w16 showed those are needed). `d2800000` = halt?
  (PDS-NOTES, inferred there).
- Buffer 2: programs at +0 (`2-word group + end`, 3 words), +0x100 (15 words, ends `80000f1c`), +0x400 (lone end),
  +0x800 (47 words). No address we supply names any of them in the encodings searched (GFXOWN section 1).

**[guess]** (analogy only: nothing we know points at 0xda00000000) A descriptor in buffer 14 is the data segment of its own PDS program: {exe >> 2, hi, 0} at D, code at D + 0x20.
Read the same way, the stub at 0xda00000020 has data 0xda00000000 = {0, 0, 0} and starts **USC exe 0 = 0xe000000000**,
buffer 2's +0 program; the stub at +0x80 (data +0x60, zero) starts the same program. That would make one "null
pixel/task program" spread over both pages, and explains why zeroing either page alone fails.
Older reading (GFXOWN, [guess]): the stub is the fixed pixel-event PDS code and takes its data from 3D +0x54 = {0x92800, 0},
starting the eor; `f4001002` decodes the same under both. Predictions: s0_*/s02_* pass under both if the right stub is kept;
**r_both separates them** (pass = data at -0x20; N = 0 = the older reading, or something else also starts exe 0, e.g. a zero
descriptor elsewhere). Confound: if a zero PDS word acts as a no-op, a zeroed +0x20 entry runs into the live +0x80 stub, so
s0_80 / s02_min80 pass whichever stub is the real entry; **s0_20 is the discriminating run**.

**[guess]** Who starts the stubs: the words 0x20 at TA +0x3c/+0x40/+0x44, 3D +0x1bc/+0x1c0/+0x1c4 and TDM +0x10/+0x14
(all `UNKNOWN`). The 3D triple sits right before the bg triple +0x1c8/+0x1cc/+0x1d0 (USC-start PDS, DMA code, DMA
data), so it could be another program triple whose offsets all point at 0x20. 3D +0x238 = 0x10 could be 0x100 >> 4
(the halt stub). TA +0x38 = 3D +0x1b8 = 0xd8c00 = (0x8000363000 - 0x8000000000) >> 2 = buffer 18 (zeroed in w3 without
effect). Buffer 2 +0x800 has groups that are near copies of the context store programs of buffer 6 (`0113a2f0
41c56078 840c0898`, `0001641c 80008400`): a firmware-side store program? No candidate pointer for +0x100, +0x400, +0x800.

Split inputs (`mkown/mksplit.py`, from mkown's w3 reproduction; all other words as w3):

| Input | Buffer 0 kept | Buffer 2 kept | Tests |
|---|---|---|---|
| ctl_own | all | all | control (byte-identical to w3) |
| s0_20, s0_80, s0_100 | only +0x20 / +0x80 / +0x100 | all | which stub matters |
| s0_2080 | +0x20, +0x80 | all | is the halt needed |
| s2_000, s2_100, s2_400, s2_800 | all | only that program | which USC program matters |
| s02_min, s02_min80 | +0x20 / +0x80 | +0 | the inferred pair is all that is needed |
| r_both, r_0, r_60 | all, + data word +0 and/or +0x60 = 0x300 | +0 program moved to +0xc00 | the stubs read data 0x20 before the code and start that exe |

Every input in `mkown/` (the 14 above, `own`, `lin`, `lin22`) loaded with `gfxown/bin/new_host --dry --kick c3965a21 0
--nocopy` [meas]: "31 prepared buffers", DONE, 327 packets each. The packets differ from the control only in 84 lines,
and two runs of the *same* input also differ in 84 lines (host pointers, ASLR; counts compared, not line by line), so the packets are equal apart from
pointers. `lin_drop` is refused (25 buffers), as intended.

## 4. Phone run plan (not run; needs approval). iOS off, `libikernel` count 0, one run each, all `rawtri --kick c3965a21 0 --nocopy` in the input's folder

Stop at the first surprise, and on any fence slower than 5 ms (probable hang, GFXOWN fourth batch).
Zeroing buffer 0 or 2 completely gave N = 0 with fast fences (b5, b6), but zeroing a `f4001002` stub in buffer 14 hung the
GPU for 57.7 ms (u14), and partial zeroing creates states no run has seen: runs 2-7 are low-medium. After any fence > 5 ms,
run the control (1) again before continuing.

| Run | Input | Expected | Other outcome means | Risk |
|---|---|---|---|---|
| 1 | ctl_own | hash 9f7f0d65, N 184 | setup changed: stop | as w3 (6 good runs) |
| 2 | s0_2080 | 9f7f0d65 [guess] | the halt stub at +0x100 is used | low-medium |
| 3 | s0_20 | 9f7f0d65 if one stub serves this render | N = 0: +0x80 is the one (or both); then run s0_80 | low-medium |
| 4 | s2_000 | 9f7f0d65 [inf] | N = 0: another buffer-2 program is needed (then s2_100 / s2_800) | low-medium |
| 5 | s02_min (s02_min80 if 3 failed) | 9f7f0d65 [inf] | the pair is not all: bisect s2_* | low-medium |
| 6 | r_both | 9f7f0d65 [inf] | N = 0: the stubs do not read data at -0x20 (inference of section 3 wrong) | low-medium |
| 7 | r_0 or r_60 (the stub found in 3) | 9f7f0d65 | names which data word the used stub reads | low-medium |
| 8 | lin22 | **TGT 000-3ff = `covered()` picture, N >= 1024; hash fff157c5** [inf] | N 184-ish: the target is still compressed/twiddled (state ignored); N 0 + fast fence: stale CPU view or target state wrong; sheared picture: stride | low-medium |
| 9 | lin | fff157c5 | differs from 8: buffer 22 is used by the render | low-medium |
| 10 | spare: s0_80 / s2_100 / s2_800, whichever 3-5 leave open | 9f7f0d65 or N = 0 | | low |

Separate higher-risk group (own approval each, after 1-9, not in the 10): the 8 context store/resume programs -> end
(`gfxown/p_ctx.patch`), buffer 20 zeroed (terminate-only stream), USC 0xe000249400 -> end (`p_spm.patch`) and its
descriptor 0x1d980, the eor -> end (`p_eor.patch`, can hang the 3D stage), buffer 10 (PM meta, a wrong table faults).

## 5. Open
- The 141 constants: meaning unknown; any target other than 32x32 RGBA8 still relies on mksize/smelt's measured tables.
- USC code: 632 words copied. The undecoded tails (`dc`/`aa`, eor `19c` groups) and the context programs need an ISA
  batch or a decision to keep them as templates.
- Buffer 0/2: who starts the stubs (section 3 guess) is not tested by the split inputs; a tri.cmd variant (the 0x20
  words moved to 0x80) would, but changes command words, so it is not in the plan.

## 6. Phone results (2026-12-17, standing approval, `rawtri --kick c3965a21 0 --nocopy`, logs `SP/mkown/runs`)

iOS off (libikernel 0) before each run; uptime never went back; fence status 1, fault address 0x0, device status 1 in all 4.

| Run | Input | TA / 3D fence | N | Hash | Result |
|---|---|---|---|---|---|
| 1 | ctl_own | 16 us / 9 us | 184 | 9f7f0d65 | PASS (as w3) |
| 2 | s0_2080 | 368 us / 15 us | 184 | 9f7f0d65 | PASS |
| 3 | s0_20 | 21 us / 22 us | 0 | bcc31dc5 | render wrote nothing, fast |
| 3b | s0_80 (plan: after N = 0 at 3) | **67336 us** / 18 us | 0 | bcc31dc5 | **TA fence > 5 ms: STOP** |

Runs 4-9 (s2_000, s02_min80, r_both, r_0/r_60, lin22, lin) were not run: the 5 ms stop rule ended the session.
The control was not re-run after the slow fence (stop rule takes precedence). The linear target without the copy is untested.

**[meas]** The halt stub at buffer 0 +0x100 is not needed (s0_2080 passes). Each stub alone is not enough: both +0x20 and
+0x80 are needed. Zeroing +0x20 (s0_80) stalls the **TA** stage ~67 ms, like the zeroed buffer-14 stub (u14, 57.7 ms);
zeroing +0x80 (s0_20) costs only the pixels, with fast fences.
**[inf]** +0x20 is used on the geometry (TA) side, +0x80 on the 3D/pixel side; this contradicts the "one stub serves this
render" reading of section 3. Buffer 2: no run reached it (open). Next, if approved: control first, then s2_000 and
s02_min with +0x20 and +0x80 kept (s0_2080 as the buffer-0 base), then lin22/lin.

### 6b. Second session (2026-12-17, after the 67 ms stop; user approved control, lin22, lin)

iOS off before each run, own phone folder, `rawtri` = `gfxown/bin/rawtri --kick c3965a21 0 --nocopy`, logs `SP/mkown/runs`
(`run2.sh`, `chk.py`). Fence status 1, fault 0x0, device status 1, uptime never back in all 3.

| Run | Input | TA / 3D fence | N | Hash | Result |
|---|---|---|---|---|---|
| ctl_own2 | ctl_own | 2373 us / 18 us | 184 | 9f7f0d65 | PASS (control; PHONE-STOP removed after it) |
| lin22 | lin22 | 22 us / 15 us | 1024 | fff157c5 | **PASS**: TGT 000-3ff = `covered()` picture (0 bad), nothing above 3ff |
| lin | lin | 28 us / 20 us | 1024 | fff157c5 | **PASS**, same picture |

**[meas]** M2 base: the render writes a linear, uncompressed 32x32 RGBA8 target that the CPU reads directly, no copy job.
Buffer 22 is not needed by the render (lin = lin22). The hash prediction of section 2 held exactly.
