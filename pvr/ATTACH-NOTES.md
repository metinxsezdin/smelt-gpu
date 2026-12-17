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
`runcap.py SP/cap10 --list`: 36 jobs, 0 problems. Run 2026-12-17 05:54-05:56 (after PHONE-STOP was cleared): 36 of
36, no stop; pictures 35 PASS, n03 FAIL by one step only (0.5 -> 0x80 in the second RGBA8 target, round half up, the
prediction used halves down).

## 7. Batch 10 results
### 7.1 Blind score, once, rules frozen at 5ef46ec (`SP/cap10/score_frozen.txt`)
13 blind runs, 64 features: **59/64**; runs fully right 8/13 (n09 l05 w03 w05 i07 i08 i09 i11). Misses: n10 n_store
(other end-of-tile form), n11 reload samples (0, unexplained), l07 clear words (LOAD), l09 (extractor missed a store
list starting at slot 1), i10 tile read (`802089ac`, destination bits). Non-blind with the frozen rules: 100/108.
### 7.2 Rules after cap10 (fit = cap6 all + cap10 non-blind: 288/288 and 111/113; blind runs re-checked, not a new score: 66/67)
- Tile offset of attachment i = sum of words per pixel of attachments 0..i-1, transient included [inf; every B/D fits].
- Store group `0000019c A B C D 80010400 [8000021c] 0000x0aa 21000030 8000000e`:
  A = `80000400 | {slot0 0, slot1 4, slot2 2}` (by slot, l06 and n04); B = (format code | offset bits) << 16 | 0x19c with
  format code RGBA8/BGRA8 0x0080, RGBA16F 0x0400, R32F 0x6420, offset bits 0 at offset 0, 0x40 for a 1-word format at an
  odd offset, 0x10 otherwise; C = `80004428` R32F else `80004420`; D = (k-base | 4 if 1-word format) << 12 | 0x19c,
  k-base 0/2/8 for the 1st/2nd/3rd stored group. [fit 14 configurations; meaning of the bits not known]
- More than 4 words per pixel (n10: three RGBA16F, 5 words) switches to another end-of-tile form (`80000410 6520019c ...
  010014aa`) **not decoded**. iOS with an RGBA16F colour 0 (2+2+1 = 5 words) falls here.
- Clear DMA: CLEAR attachments their words, LOAD 1 word [1 point], DONT_CARE 0 (l02 has none, l08 1). Second DMA dest
  2 x (non-DONT_CARE attachments - 1). Reload program samples every non-DONT_CARE attachment (at least 1); n11 (two R32F)
  has none, unexplained. Memoryless + DONT_CARE (l08, Metal memoryless) removes c1/c2 from clear and reload entirely.
- Tile read word (first read into the usual register): offset 0 RGBA8 `802008ac`, RGBA16F at offset 1 `80204cac`,
  R32F at offset 3 `802088ac`; bits 8 and 12 follow the destination register (`802089ac` i03/i10, `802098ac` i05,
  `80205cac` i06) [lookup, not decoded]. Reads of memoryless attachments use the same word form as stored ones (i02 = i08).
- Two draws, second reading the first through memoryless c1 (i06) or c2 (i10): pictures right, one program for both
  draws, no extra kick; the dependency is tile-local (BY_REGION barrier only).
- Per-pixel/clear write words (`..2a/..aa/..6a`) and the read+ALU+write programs: words captured for every cap10 shape
  (`attach.py mine`), fields still not decoded.

## 6. What still blocks iOS's main pass shape (BGRA8/RGBA16F c0 stored, memoryless RGBA16F c1, R32F c2, in-place reads)
(after cap10)
- iOS with BGRA8 c0 (4 words): end-of-tile, clear/reload DMAs and the RGBA16F/R32F tile reads are buildable from rules
  or measured words. With RGBA16F c0 (5 words) the end-of-tile form is not decoded.
- Tile write and tile read words are not decoded into fields (destination register bits); a compiler can only emit the
  shapes captured. This is what stops a general builder.

## 8. Batch 14 (SP/cap14, `sh/gencap14.py`, 51 runs, 15 blind; run 2026-12-17 06:12-06:14, no stop)
captri4 got `inattk2` (second input attachment, binding 3) and `nocheck` (no copy-back, for passes without a stored 4-byte
attachment). Pictures: 43 PASS, 5 NOCHECK, 3 FAIL by one rounding step (0.5 -> 0x80, my expected value rounded down).
### 8.1 Scores
- **Blind, once, with the rules frozen before the batch (commit 5114edc): 64/66 features** (misses l04 clear words, r12
  first read of two). Fit runs with the same rules 161/166. Kept in `SP/cap14/score_prev_rules.txt`.
- The new rules (8.2) were fitted after I had looked at every cap14 program, the blind ones included, so their results
  are **not a blind score**: cap6 290/290 + 11/11, cap10 117/121 + 72/73, cap14 186/187 + 77/77. Every remaining miss is a
  tile read into another destination register, which the builder refuses.
### 8.2 Rules (attach.py; `Refuse` names every unproven case)
- **Tile layout** (`offsets`): slot order, each attachment at the lowest free offset aligned to its size; 1-word formats
  fill holes. iOS BGRA8 + RGBA16F + R32F: c0 0, **c2 1**, c1 2-3 (4 words). RGBA16F + RGBA16F + R32F: 0-1, 2-3, 4 (5 words).
- **End-of-tile above 4 words**: one constant 32-word program (`OTHER_EOT`), identical in 9 captures whatever the formats,
  order and store mask (memoryless or not). Three RGBA16F (6 words, e09) differs in two words: refused. Up to 4 words:
  the plain store groups of section 7, with B offset bits = (offset bit 0) << 6 | (offset bit 1) << 4 (offset 3 -> 0x50).
- **Tile read** (`tile_read(off, words)`): `802008ac | rev3(off) << 13 | 0x400 if 2 words`, rev3 = the 3 offset bits
  reversed. Fits offsets 0, 1, 2 and 1/2-word formats. Bits 8 and 12 change with the destination register (`802089ac`,
  `802098ac`, `80205cac`): not decoded, refused. A second read in one program uses another form (`8021466c`, `802477ec`): refused.
- **Tile write** (`tile_write(off, nregs)`): only the form that writes the packed output register (`800076aa`):
  `800076aa | rev3(off) << 17 | 0x120000 for 2 registers`; contiguous outputs are one write (c0 + c2 of iOS = 2 registers
  at 0). Writes of ALU or read results (`8012686a`, `80126c6a`, `80006e6a`, `805264ea`, ...), blends, write masks and
  non-contiguous outputs (`8000462a 810572aa`) keep their words but are not decoded: refused. f16 (mediump) and f32
  sources gave the same `800076aa` (the pack group does the conversion).
- **Clear DMA**: CLEAR attachments their words, any LOAD adds 1 word in total (l04: both LOAD = 1), DONT_CARE 0.
- **Reload samples**: R32F colour 0 with 2+ attachments and a tile up to 4 words has none (n11, u01-u03; e08 with a 6-word
  tile has 3).
### 8.3 What iOS's pass shapes need now (M0 section 6 gives the shapes but no per-pass counts, so no share can be given)
| Shape | Tile | Pass words (end-of-tile, clear, reload) | Fragment tile words |
|---|---|---|---|
| BGRA8 + memoryless RGBA16F + memoryless R32F | 4 | rules | direct writes and first read: rules; others refused |
| BGRA8 + memoryless RGBA16F | 4 | rules | as above |
| RGBA16F + memoryless RGBA16F (+ memoryless R32F) | 4 (5) | rules (constant form for 5) | as above |
The blocker for real iOS shaders is the fragment side: writes of computed values, reads into other registers and second
reads are refused. Those words follow the source/destination registers of the ALU groups around them (ISA work).

## 9. In the Rust command builder (`smelt/smelt-cmd/src/passes.rs`)
`build_pass(atts, w, h, wide_eot)` -> tile layout, end-of-tile block, clear setup (clear words, second DMA, reload
samples, clear values); `eot_pds_data`, `tile_read`, `tile_write`, `place` + `set_pointers` + `check_pointers` (3D +0x54,
+0x1c8/+0x1cc/+0x1d0, +0x1e0/+0x1e4/+0x1e8 are written only from the final placement and must each land on the start of a
block of their kind). Refused by name: 4+ attachments, three RGBA16F, tiles above 4 words without the caller's program,
reads into other registers. The wide end-of-tile program is code, so it is the caller's input (and the constant copy in
`attach.py` is a check aid only). `tests/passes.rs` ($SMELT_ATTACH_DATA = folder with cap6/cap10/cap14): cap6 fit 232/232
held 52/52; cap10 fit 91/92 (i06 two-draw PDS miss) held 51/51 + 1 refused; cap14 fit 139/139 + 5 refused, held 56/56 + 4
refused (refusals = wide tiles without the program, e09).

## 10. The wide end-of-tile program (tiles above 4 words), offline reading
Structure (words loaded from a capture, not copied here): wrap start; group 1 = three `19c` pairs + a 4-word group
(`5158c210 ...`, the same group as the vendor's always-present 0x...9400 program) + an emit triple (not last);
group 2 = two `19c` pairs + the 4-word group + `8000061c` + emit triple (last); wrap end.
- Understood: wrap words, emit triples and their last bit (as the store groups), the `19c` pair shape (16-bit immediate
  in the high half of word 0, destination selector in word 1; GFXOWN-NOTES 4).
- Partly: the low byte of the first `19c` pair's word 1 follows the tile count (0x40 >> log2 tiles, TARGET-NOTES 6.2);
  the wide program's `80000410` reads as 4 tiles for a 32x32 target, i.e. smaller tiles once a pixel needs more than
  4 words [inf, not tested: all wide captures are 32x32].
- Not understood: the 4-word group, the immediates 0x6520/0x0400/0x0c00, `8000061c` vs `8000021c`, and e09's two
  different words (`..70`->`..08`, `..68`->`..18`). So our own wide program cannot be generated yet; the caller supplies it.
- To settle: wide passes at 64x64 and 16x16 (tile-count field) and the e09 shape at two sizes.
## 11. Wiring into the full command set: blocked on data
cap6/cap10/cap14 are vadump ("va") captures: buffers only, no kick command. No capture has both a multi-attachment pass
and its 3D command, so the 3D words of such a pass (FBC table entries per attachment, target words, +0x1c8.. pointers)
cannot be checked word for word. `build_pass` therefore stays a separate call, refused outside 32x32. Batch 19 is
prepared in SP/cap19 (`sh/gencap19.py`, fulllog "log" mode, 17 runs: the four M0 shapes by name, B with LOAD,
premultiplied and additive blending, single-target controls, 32/64/128 pixels). (It was first written into SP/cap15 by
mistake, a folder of another finished batch; moved and cap15 restored, its jobs regenerated from gencap15.py = runs.txt.)

## 12. Batch 19 (fulllog, 17 runs, 06:53) and the whole call chain

`passes::build_with_pass` = `build` (single target) + pass: 3D words, the three PDS data blocks, end-of-tile program,
clear values at constants + 0x1d0. Test `smelt-cmd/tests/pass_chain.rs` ($SMELT_PASS19 = SP/cap19/out): 2512/2512
words (3D command, PDS data, end-of-tile program) in 14 runs (single, A, B load/clear/premul/additive, C; 32/64/128).
Not blind: the rules were read from these runs. Inputs from the capture: PDS data offsets, USC word, constants address.
- 3D +0x10 = (tile words - 1) / 2; +0x1f0 = 0x10000001 above 1 word; +0x4c/+0x50 = 0x47540, bit 6 off with a LOAD,
  bits 16-19 = 3 above 4 words (one shape only); a second stored R32F target: +0x110 (clog2 bits of +0xf8 | 0x6da108),
  +0x118/+0x11c/+0x124 = +0x100/+0x104/+0x10c (2 runs).
- PDS data: per-render {0x92800, clear DMA, second DMA}; background {clear DMA, second DMA, USC word};
  end-of-tile {second DMA, USC word}. Second DMA source = clear values + clear size rounded up to 16 bytes.
- End-of-tile programs are the same at 32, 64 and 128 (the chain accepts these square optimal sizes).
- Conflict, not resolved: shape D (RGBA16F + memoryless RGBA16F + memoryless R32F, 5 words) uses the plain one-group
  program in batch 19, not the wide program of cap6/10. `eot_program` still refuses it; a run must tell them apart.
- Picture FAILs in B_add_r32 (2) and B_premul: captri's expected values; data, not stops.

### 12.1 Full screen 1080x2410 (joined with size.rs, c5aa50a; offline)
`build_with_pass` runs `Desc::check` (size.rs rules) first, then its own pass gate (square optimal 32/64/128).
- Optimal 1080x2410: refused by the single-target rules already (USC tile words for 2584 tiles not measured).
- Linear 1080x2410: the single target builds, but size.rs shows the linear USC words at 0xe000249400 are a store group
  (`0800019c 80000400 44e0019c`: word B changes with the padded size). The pass's store groups at 0xe00024a000 have
  the same shape, so on linear targets they will very likely change with size too; no linear pass was captured. Refused.
- The pass words themselves (3D +0x10, +0x1f0, +0x4c/+0x50, +0x110.., PDS data, end-of-tile program) did not change
  between 32, 64 and 128 optimal.
Missing captures for full screen: (1) optimal 1080x2410 single target (USC tile words for 2584 tiles); (2) the four
pass shapes A-D at 1080x2410, optimal and linear (end-of-tile store words, +0x110 second target); (3) one
non-square, non-power-of-two optimal pass (e.g. 100x36) to lift the square gate. About 10 fulllog runs.

## 13. Batch 21 (fulllog, 22 runs, 18:33): linear, 100x36, 1080x2410, shape D with stores

The runs: 16 PASS, 6 NOCHECK (C and D: RGBA16F colour 0, no copy), no stop, battery 37 %. Six were blind (moved unopened
to SP/cap21/blind). Rules frozen in 7a0bb7f; 49868b2 only changed the old test.
- Fit (16 runs): 2418/2418 words. Optimal 1080x2410 runs build only with `force` (2746/2746 then): the single-target
  USC tile words for 2584 tiles are not in desc.rs. Measured at 0xe000249400: `0800019c 80000400 0928019c 80004478`
  (single_opt_1080x2410). For the owner of desc.rs (USC_TILES).
- Blind, scored once with 7a0bb7f: 1107/1116. B_lin_64, A_lin_100x36, C_lin_64, B_opt_100x36 and A_lin_1080x2410
  all right (5/6 runs). D_allst_32 (three stored) was wrong in 9 words: a third target block at +0x128 and bit 11 of
  word B for tile offset 4. Fixed afterwards, so these are fit now, not blind: 1116/1116.
- New rules:
  - Linear targets: the first store group has words 0/1/3 = `2520019c`, A | 0x78, C + 0x60 (A, B, C at 32, 64,
    100x36 and 1080x2410).
  - Linear passes: the 3D size words +0x68..+0x88 use the size rounded up to 8. A single linear target uses the
    exact size.
  - Each further stored target: +0x110 + 0x18*(k-1) = {clog2 bits of +0xf8 | R32F 0x6da108 / RGBA16F 0x5a2108,
    -, H16-1, W16-1, -, row-1}.
  - Above 4 words, log mode shows the plain store groups (cap19 D x3, D_c1st, D_allst). The va-mode wide program at
    the same address (cap6/10/14) is an open conflict; the va-mode test counts those runs as refused.
- Sizes accepted (`PASS_SIZES`): optimal 32, 64, 128, 100x36, 1080x2410 (the last needs desc.rs tile words); linear
  32, 64, 100x36, 1080x2410. Allocator inputs taken from the capture: PDS offsets, USC word, constants address and
  TA control page (+0x90; it moves at 1080x2410).
- Still refused: three RGBA16F, a second 8-bit stored target, tile reads into other registers, other sizes unless
  forced.

## 14. No "wide" end-of-tile program: an extraction error (offline), and the offset-4 bit question

- The end-of-tile program is at 0xe00024a000 in every capture, va and log mode, above 4 words too (cap10 n10,
  cap14 e01-e12 all hold plain store groups there). The "wide program" of sections 7 and 10 was a second store
  program at 0xe000249500. It holds SPM words (`80000410 6520019c`), is called from PDS code at 0xda0001d980, and
  appears in some passes (n08, n10) but not in others (e02). attach.py and the Rust test scanned from 0xe000249000 and
  found it first. Both now read 0xe00024a000. Rescored: cap10 fit 91/92 (the old i06 miss), held 52/52; cap14 fit
  144/144, held 60/60, no refusals (e09, three RGBA16F, now builds). What the 0x249500 program does and when it is
  present is open; it is not part of the compared words.
- Open: word B bit 11 for R32F stored at tile offset 4. cap21 D_allst_32 (log, no copy) has 6c20019c; cap14 e01 (va, copy
  of colour 2) has 6420019c, with the same attachments. Batch 24 (4 runs, gencap24.py) crosses mode and copy.
  Prediction (frozen before the run): bit 11 follows the copy (absent with readatt=2), not the capture mode.
- Batch 24 (18:49, 4 runs, no stop): bit 11 is present in all four runs (va and log, with and without the copy).
  **Correction:** the "cap14 has 6420019c" claim above was my misreading of attach.py's output. In "eot want X got Y",
  want is the rule and got is the capture, and I read them the other way round. The captures themselves: every store
  group at tile offset 4 has bit 11. That is 13 groups in cap14 va (e01, e04, e05, e06, e08, e09, e10, e12 among
  them), 2 in cap24 va, and D_allst/k1/k3 in log mode. There was no conflict, and the frozen prediction (bit follows
  the copy) was tested against a difference that did not exist.
  attach.py with the bit and n_store = stored attachments: cap6 301/301, cap10 189/194, cap14 264/265 (all misses
  are destination-bit tile reads, refused by the builder).
- Word B as an address (the platexec agent's 19c scatter): decoding the high half gives a per-format base
  (BGRA8/RGBA8 0x400000, RGBA16F 0x40000, R32F 0x170000) plus the tile offset x 8 MiB (bits 6/4/11 = address bits
  23/24/25). This fits every group in every capture (cap6/10/14/19/21/24, no exception). No buffer lives at those
  addresses in any dump, so the reading is consistent but **open**: it does not show what the base is.

## 15. Passes with several draws: `passes::pass_draws` (draws.rs layout_ext + pass)

`pass_draws(atts, draws, ext, pipes, programs, usc_word, multi_output)` runs `draws::layout_ext` (draws.rs, not
edited) and swaps the area's three single-target blocks for the pass blocks (render, bg = render + 0x10, end-of-tile =
render + 0x20, USC word block). The clear values go to the term vector's last word, where the single target's emit
word is. Its outputs are the `PassPlaces` for `build_with_pass`.
- Rule checked against the captures: clear values address = term + 4 * (count + 6): 5/5 cap19 runs (A, B load, B clear,
  C, B premul).
- Not yet right: the PDS offsets. layout_ext's fragment PDS block is one colour DMA (0x20 bytes). The vendor's block
  follows the shader's data. A multi-output shader that reads its own literals has a second DMA, 0x30 bytes (cap19 A/B/C/D:
  render 0x1f080, not 0x1f070). A shader with no push colour (B_premul) has only the literal DMA, 0x1f060. So
  `pass_draws` refuses `multi_output = true`, which covers every real shape-B pipeline. Needed from draws.rs (owner
  ad3b887710aae8ba3): a per-pipeline list of fragment DMAs (source, words, destination) instead of the fixed colour DMA.
- Values still taken from a capture or from the caller: the constants buffer address, the USC word (program placement:
  compiler / program allocator), the PDS code words and USC entries of each pipeline (as in draws17), and the TA control
  page at 1080x2410. Now rules instead of captured values: render/bg/eot data offsets (from layout_ext, apart from the
  fragment-block size above), clear values address, second DMA source.
- Captures of shape B with several draws and 2-3 pipelines (log mode) do not exist yet; the word-for-word check of
  stream + pass at once needs them after the draws.rs change. About 6 runs.


## 16. The second end-of-tile program (partial render store), and batch 26 predictions

**The second program.** Every pass has it, the single target included. Path: 3D +0x1e4 (`eot_code2`, PDS code
`f0001000 f4001812`) -> PDS data 0xda0001d980 word 0 -> USC program. The USC address depends on the shape:
- single target: 0xe000249400 (the four tile-count words of desc.rs);
- one stored attachment, shapes A/B/C (and D): 0xe000249480;
- two or more stored attachments: 0xe000249500.

What 0xe000249500 holds is therefore just "the next program in the USC heap". In n08/n10 (2+ stored) it is this
store program; in e02 (1 stored) it is something else and the store program sits at 0x249480.

Contents: the same store groups as the end-of-tile program, but with SPM size and address words:
- `0000019c 80000440 6520019c 80004440` single 32x32;
- `80000410` = 4 tile words, A at 32x32;
- 128x128 `0400019c 80000400 2128019c`;
- 1080x2410 linear `80000401 6ae8019c 80004458`;
- plus the `5158c210 ...` group, and emit `010054aa`, not `000050aa`.

It is the program that stores the tiles to the SPM buffer when the parameter memory runs out mid-pass (a partial
render; the name is inferred, no partial render was captured).

**What this means for our own passes.** `build_with_pass` builds only the normal end-of-tile program. The 3D +0x1e4
pointer and the program behind it come from the vendor layout, and desc.rs patches the tile words only at 0x249400
(single target). A pass from our own code without the vendor program has no valid program there. If a partial render
happens, the firmware runs whatever is at that address: a GPU fault, a hang, or a broken picture; tiles stored with a
wrong SPM size/address are lost. Our fixed size words would also be wrong at other sizes.

**Safe limit until this program is built and checked:** own passes stay far from parameter-memory overflow. At most 64
draws and 1,000 triangles per pass, no full-screen-covering draws repeated, targets up to 1080x2410. This is a judgment,
not a measurement: the largest vendor capture without a partial render is cap17 (300 small draws).

**Batch 26 (prepared, 10 runs, 4 blind; captri19, gencap26.py).** Shape B with 2-16 draws and 1-3 pipelines, at 32,
64, 128, 100x36 and 780x1740. Predictions, frozen with this commit:
- The pass words do not depend on the draws or pipelines: 3D +0x10 = 1, +0x1f0 = 0x10000001, +0x4c/+0x50 load bit; the
  end-of-tile program and the second program (above) are the same as one-draw B at the same size.
- The clear values address is the term vector's last word (term + 4 * (count + 6)).
- PDS data: render offset = layout_ext's offset + 0x10 for each multi-output fragment block. Each draw's fragment block
  is 0x30 bytes, not 0x20, since every pipeline's shader reads its literals.
- 780x1740 optimal is refused by desc.rs unless its tile words (1375 tiles) are added; the pass words are predicted
  as above.

pvr/captri4.c was replaced by another agent's program in 4aaf011 (cap18). captri19.c is my 4531c2a version (the one
batches 14-24 used) plus `pipes=` and up to 64 draws.

## 17. Partial-render store program built; blur pass (020335d65f)

- `pr_program(atts, w, h, spm)`, `pr_pds_data(usc)` and `pass_spm`; `build_with_pass` writes them when `PassPlaces.pr` is set.
  - Rules:
    - SPM size = page(Wp*Hp*4*tw) with tw = tile words rounded up to 1/2/4;
    - word 4 = 0x2420/0x4020/0x0400 by tw;
    - above 4 words: two wrapped groups, the second at spm + size with word 4 = 0x0c00;
    - SPM address = 0x800036f000 + every attachment's image + FBC header (memoryless ones as optimal images).
  - Fit: va 159/160 (cap10 l02_dc0, a single DONT_CARE colour 0, holds another program: refused), log 39/43 (the four
    1080x2410 passes refused: size/address bits above 25 not measured).
  - SPM address rule: 109 va + 39 log right; the 50 misses are all runs with sampled textures (their images move it).
  - cap26 (shape B, 2-16 draws, 1-3 pipelines), pass words + PDS pass blocks + both store programs: fit 6 runs
    1194/1194 (780x1740 accepted from its fit run), blind 3 runs 597/597 scored once with cee298d (blind 780x1740 was
    refused by the size gate then).
- `pass_draws` now runs on `draws::layout_frag`. PDS offsets and clear address are right in 5/5 cap19 runs.
- Pass sizes: captured sizes, plus any optimal size the single-target rules accept. This is an extrapolation: the pass
  words were identical at all 7 captured optimal sizes.
- Memoryless + DONT_CARE (the blur pass's colour 1): the PDS data drops the USC word (cap6/cap10 l08_dc12).
- `blur_pass(...)`: shape A, BGRA8 cleared and stored, RGBA16F memoryless dontCare, one draw; its sizes (512x224,
  104x32, 256x256, 224x336, 124x128) pass through the extrapolated gate.
- Open: lod13 n4 (ad3b887710aae8ba3) shows the term vector with c0 clear at word 12, c1 clear at 14 and the emit word at
  16, while the clear DMA in cap19 reads from word 16. Not reconciled yet.

## 18. RGBA16F colour 0 as a single target (offline, 2026-12-17)
Known [meas]:
- Pass words: tile 2 words, end-of-tile group B `0400019c`, C `0000019c` (attach.py, passes.rs; w03_h1, cap21 C linear and
  optimal incl. 1080x2410, scored fit 2746/2746 there); partial-render program W4 0x4020, size page(Wp*Hp*8).
- Target words (w03_h1, the only single RGBA16F capture; the 10 multi-attachment RGBA16F-c0 runs agree on the first two,
  but I had seen them before writing the rule, so they are a check, not a blind score):
  FBC word `8a041c00` (RGBA8 8a040c00), image state +0 `f80e0299` (RGBA8 f8060299), image = page(W*H*8) + FBC header,
  SPM state +0x10 `0x200`. `passes::rgba16f_target`, test `rgba16f_target_against_captures`: fit 4/4, other runs 20/20.
- Per-pixel program: half4 output packing (`0482ce1b 80400800`) and tile write `80126a6a` (RGBA8 `8012686a`): the compiler's.
- Clear: two words per pixel in the clear DMA (`90004004` vs `90002004`); the half encoding of a non-zero clear value at
  colour 0 is unseen (lod13 has c1 `3c003404`-style words).
Missing: any checked picture (every RGBA16F run so far was NOCHECK), values outside 0..1, rounding, blending in half,
linear RGBA16F, sizes other than 32x32, the image-state size fields for 8-byte pixels.
Batch 27 (`sh/gencap27.py`, SP/cap27, prepared, NOT run): 4 va runs with `captri19 half=1` (8-byte readback, halves
compared with round-to-nearest-even of the float result): h1 clear 0.1,0.5,2.5,-1; h2 constant 1.5,-0.25,65504,0.333;
h3 linear target; h4 src-over blend with an out-of-range second colour. `runcap.py --list`: 4 jobs, 0 problems.
Batch 27 results (19:45, 3 of 4 ran; h1 refused by captri itself: `clear=1` takes no batch-4 option, so the clear-value
encoding is still not seen):
- Pictures right to the half ULP (MAXDIFF 0): h2 1.5,-0.25,65504,0.333 -> `3e00 b400 7bff 3554` (no clamping, max half
  kept); h3 linear target accepted by the vendor, `3800 3400 3000 3c00`; h4 src-over blend with an out-of-range source,
  992 pixels right (one rounding per draw result fits).
- `rgba16f_target` scored blind on h2 and h4 (rule committed in f851902 before the run): 8/8.
- Linear [fit h3]: no FBC entry, image state +0 `f80e029c`, +8 `0036f000`, +0xc `4007c080` (as RGBA8 linear), image
  page(W*H*8), SPM at 0x8000371000; end-of-tile `2520019c 80000478 0400019c 80004480` (the linear rule). Now accepted at 32x32.
- Still missing: clear value at colour 0 in half (h1 again, fixed option check), sizes other than 32x32.
- h1 (19:51, run alone after the option fix): clear 0.1,0.5,2.5,-1 -> `2e66 3800 4100 bc00` everywhere, PASS. **Clear value
  encoding at colour 0 [meas h1, w03_h1]: two words, R | G << 16 and B | A << 16, each float rounded to nearest-even half,
  no clamping** (h1 `38002e66 bc004100`; w03_h1 default clear 0,0,0x40/255,1 -> `00000000 3c003404` at consts +0x1c0).
- Option rules are now checked on the Mac before a batch is listed: `pvr/sh/optcheck.sh BATCH captri19_mac`
  (captri19 built for the Mac, `CAPTRI_PARSE_ONLY=1` stops before the first Vulkan call).
Batch 28 scored (ran 20:20 by the coordinator's run, 4/4 pictures right; plan.txt predictions frozen in 57003cc):
- Per run, the 4 predicted state words: s1 390x102 3/4, s2 92x20 3/4, s3 832x1792 4/4, s4 4/4 (14/16; an earlier
  report said 13/16, which was a counting error). The two misses are
  image state +0: I predicted the 32x32 word, but bits 27-31 carry (W-1) & 31, the RGBA8 size field (0x28.., 0xd8..);
  the format bits 0x0e0299 were right. The SPM address (so image size incl. the doubled FBC header guess) right 4/4;
  832x1792 confirms the header 0x10000 = padded*8/256. Partial-render words fit size.rs with size page(Wp*Hp*8) 4/4.
- Clear words `38002e66 bc004100` found in s2 and s4 (rule of h1). End-of-tile `0400019c` / `0000019c`, and the
  0xda0001d684/784/884 words `00030002`, are the same at every size.
- FBC entry 0 +0 adds 8 (390x102), 1 (92x20), 0x100 (832x1792) to the image VA >> 8: fits padded bytes >> 16 (min 1),
  not size.rs fbc_units (0x10 at 390x102). Open for desc.rs.
- Load path: only proven that a pass with LOAD set up draws correctly. s1/s3 (and cap27) draw over every pixel, so
  loaded contents were never seen to survive; no earlier RGBA16F capture checked them (all NOCHECK). **Open** (cap29 l1).
- `rgba16f_target` now accepts RGBA16F_SIZES (optimal 32x32, 390x102, 92x20, 832x1792; linear 32x32): 24/24 fit.
Batch 29 scored (ran 20:29, both PASS; plan.txt frozen in f95c324):
- f1 102x222 (held out for the size rule): FBC entry 0 `800036f4` = padded bytes >> 16 (the size.rs fbc_units rule would
  give 80003700), image state +0 `280e0299`, FBC word, SPM address 0x80003b0000 (image size incl. header), SPM +0x10,
  clear words: all right; picture 22644/22644. Test: held 5/5.
- l1 32x32: loaded contents survive outside the triangle (992 ok + 32 edge). **Load proven at 32x32** (other sizes:
  load set-up only, s1/s3).
- `rgba16f_target` is now a rule within limits: optimal, both sides >= 20, padded bytes (Wp*Hp*8) <= 16 MiB; linear
  32x32 only. It also gives `fbc_units` = max(padded >> 16, 1). Covers 3,111 of run1's 3,547 RGBA16F-colour-0 passes;
  outside: 280x12 (219), 74x6 / 76x8 (146), narrow 2..8 x 96..124 (~70).
RGBA16F run blockers (offline, after cap29):
- PDS data +0x88 = the clear DMA's word count (clear_setup: CLEAR RGBA16F 2 -> 90000002 in w03_h1, LOAD 1 -> 90000001
  in cap28 s1/s3): settled by building RGBA16F targets with `pass_job` (tile words 2), not the single-word path.
- Half clear: `passes::half_clear_words` (cap27 h1, w03_h1). Clear values with a LOAD: 04001100 first, then the cleared
  attachments' words in attachment order; the second DMA word 04001104 with a LOAD (cap6/10/14 load runs, cap19 B).
- Clear values address: term + 4 * (term words - 5), right on cap19 5/5 with the shader's real literal block; the
  draw state address is checked too now (pass_draws_placement_cap19).
- `tile_mask_word` (d684/784/884): 157/158; **open: cap14 l04_ld01** (two loads, 000d0004 vs rule 000d0002).
- Readback: the TDM stream for 8-byte pixels is in the va dumps (cap27 h2/h3 0x8000398000: +0x84 002d2100 vs RGBA8
  002da100), the TDM command is not (va mode). Batch 30 (`sh/gencap30.py`, SP/cap30/go.sh, 2 log runs, optimal and
  linear, predictions frozen, optcheck + runcap --list clean): prepared, not run.

## State at handover 2026-12-17

Paths below: D = /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17 (outside git, holds vendor data; never commit it).

What works (and how it was checked):
- Pass builder smelt/smelt-cmd/src/passes.rs (pass_job, clear setup, end-of-tile store groups, partial-render program, tile_mask_word, RGBA16F target rule rgba16f_target, half_clear_words). Checked offline against vendor captures by `cargo test --offline --test pass_chain --test passes -- --include-ignored` with SMELT_SP=D: CAP26 blind 796/796, CAP21 blind 1035/1035 (4 refused at 1080x2410, SPM above bit 25), cap30 t1_opt (RGBA16F optimal 32x32) 173/173 and t2_lin (RGBA16F linear 32x32) 173/173.
- 3D +0x1f0: 08000001 for 1-2 tile words, 10000001 for 3-5 (fitted on cap30; earlier batches agree).
- RGBA16F 32x32 linear is allowed by desc.rs: SPM state +0x20 f8118361, the same as optimal (w03_h1 and cap30 t2_lin).
- Vendor captures cap27..cap30 all gave PASS pictures on the phone (RGBA16F clear, load, draw).

Seen once or fitted only: tile_mask_word (157/158; open miss cap14 l04_ld01, 000d0004 against the rule's 000d0002); the RGBA16F size range (sides >= 20, padded <= 16 MiB) is a rule over 5 sizes.

Refused and why: RGBA16F other than 32x32 (SPM +0x20 not measured); RGBA16F without force (TDM readback command for 8-byte pixels not decoded; not needed for a linear target that rawtex reads directly).

Own RGBA16F 32x32 run through rawtex: NOT built. Work so far in D/h16:
- D/h16/vlin = rawtex input made from cap30 t2_lin (vendor, `pvr/tools/mkk03.py D/cap30/out t2_lin OUT D/hmasm/a2k`); D/h16/v8lin = the same from cap21 single_lin_32 (RGBA8).
- D/h16/rdiff.py A B [C]: reached-word diff (gfxreach). Outputs D/h16/v8_v16.txt, D/h16/a2k_v8_v16.txt.
- Base: D/hmasm/a2k (own HM1 job, passed as hm_asm1/hm_asm2; run script D/hmasm/asmjob2.sh).
- Words that the format forces, to apply to a2k (tri.cmd is the same for RGBA8 and RGBA16F, so the commands stay a2k's):
  ours (passes.rs rules): PDS 0xda0001a000+0x3684 and +0x3784 00010002 -> 00030002 (tile mask); 0xda0001f000+0x88 90000001 -> 90000002
  (two clear words, with half clear words at the DMA source, e.g. a2k clear ff400000 -> 34040000 3c000000); end-of-tile 0xe00024a000+0x8
  0080019c -> 0400019c, +0x10 0000419c -> 0000019c; image state 0xf040011000+0 f806029c -> f80e029c; SPM state 0xf040010000+0x20
  f80c0b61 -> f8118361, +0x30 0x100 -> 0x200; partial-render program 0xe000249400 SPM size 0x1000 -> 0x2000 (words +0x4 80000440 -> 80000420,
  +0x8.. per vlin).
  vendor encodings (half pack and 2-word tile write): background USC 0xe000246000+0x3280..0x3298 (04028e0b 80400800 0482ce1b 80400800 800101dc
  801276aa 8000031c), partial-render background +0x3320 8012686a -> 80126a6a.
- Missing: (1) the per-pixel program must pack halves: either patch the HM1 pixel program's tail (pack 0482ce1b 80400800, tile write
  80126a6a; decode with pvr/tools/dis.py first) or take the vendor's cap30 fragment program (colour from a 4-word DMA, then the picture is
  inside 3e00 b400 3800 3c00); (2) room: the 0x2000 target and the 0x2000 SPM collide with a2k's buffers at 0x8000370000 and 0x8000373000.
  Plan: put both in free space after 0x80003b6000 (target pointers are only 0xf040011000+0x8 and 0xf040031000+0x8, value 0036f000; SPM pointers
  are the SPM state +0x28 and the partial-render program); (3) a rawtex copy with a target VA option, a 0x2000-byte picture (2 words per pixel),
  half compare with a tolerance in half ULPs, a guard page for the written-outside check, a pinned sha256; (4) pvr/tools/pageclass.py NEW
  D/hmasm/a2k, ptrcheck --strict-spm --spm-alloc, a host dry run, a run script copied from D/hmasm/asmjob2.sh, sh -n. No phone run was made.
- Update (2026-12-17, offline): Prepared `$B/h16/own16/` (RGBA16F 32x32 linear from `hmasm/a2k`, target `0x80003b6000` 0x2000 B, SPM `0x80003b8000` 0x2000 B, 17 patched words incl. `half_clear_words` `00000000 3c003404`, tile write `80126a6a`; `expect_h16.map` generated). Checks passed: `ptrcheck --strict-spm --spm-alloc 80003b8000:2000 --alloc 80003b6000:2000` (`ok`), `pageclass` (`26/26 ok`), `rdiff.py` (`17` words), host dry run (`CLEANUP done, 0 errors`).
- Update 2 (2026-12-17, offline, **NOT YET RUN** on phone): Built `$B/h16/rawtex_h16.c`, `$B/h16/bin/rawtex_h16_host`, and Android NDK 29 `$B/h16/bin/rawtex_h16` (`--target-va`, `--map-h16`, half-ULP compare; sha256 `7afa4f56…`), froze `own16` hashes (`tri_va.bin` `31da153f…`, `expect_h16.map` `a6446d4d…`), verified `rawtex_h16_host --dry` (`ok 63 VA ranges disjoint`, `CLEANUP done, 0 errors`) and guarded script `$B/h16/own16/own16.sh` (`sh -n` + `exitstub` `0 2 1 1 1 1 4`). Ready for user approval to run on phone.
- Phone run `own16` (2026-12-17 22:34, exit 2): clean run (`ios=0`, TA 455 us, 3D 1009 us, fault `0x0`, `CLEANUP done, 0 errors`), 0/1024 untouched (`HASH 65433dc5`). Cause found offline: `0xe00024a000 +0x00/+0x04` (hardcoded `2520019c 80000478` in `build.rs` and `passes.rs`) actually encodes linear target VA `0x0036f000` with `size.rs` `SCATTER`/`SCATTER_LO`, so moving the target to `0x80003b6000` left the end-of-tile store writing to the old address. Prepared `$B/h16/own16_b` offline changing ONLY those 2 words to `0x6128019c 0x80000430` (`0x003b6000`), verified offline (`ptrcheck`, `pageclass`, host `--dry`); waiting for user approval.
- Phone run `own16_b` (2026-12-17 22:54, exit 0): **PASS 1024/1024** (`HASH df7381dc`, `inside=208`, `written_outside=0`, tol 2 half-ULPs, TA 621 us, 3D 6 us, 3867 us total, fault `0x0`, `CLEANUP done, 0 errors`). Proves our own RGBA16F 32x32 linear target AND the `size::usc_addr_words(va)` scatter encoding for moved linear end-of-tile target VAs on hardware; encoded in `size.rs`, `build.rs`, and `passes.rs`.
