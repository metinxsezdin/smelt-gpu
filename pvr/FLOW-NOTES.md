# Compare, select, branches: batch 5 re-read (2026-12-17). No new captures yet.

Tags as in FLT-NOTES. Bit numbers are gint numbers. Data: scratchpad `flt/` (batch 5), `alu/` (batch 4).

## 1. Why the two fsel held-outs failed (FLT-NOTES 5.2)
| Held-out | Cause [meas] |
|---|---|
| fsel_17540 (m=1) | **Shape and register change, not a select encoding.** Both m=1 rows (17540 held out, 12407 training) compile to 8 op groups: the loads move, and 6 move groups (1-2 words) follow the select before the store. In this form the physical registers are not the GLSL r_k: the compare reads A=1, C=0 for i=7, j=5 (17540) and A=4, C=5 for i=2, j=4 (12407). A rule written on GLSL indices cannot match. `sel_groups` only accepts 2-group programs, so it also threw the training example away. |
| fsel_60175 | Its compare is 3 words (word 2 `10040080`). FLT-NOTES says "no training template": that is wrong, since 12407 has a 3-word compare, but the length filter dropped it. That compare would still not have matched: word 2 is `18140080` there (bits 67 and 76 differ), and word 1 bit 54 is clear in the 8-group form. The select differs in bit 41. |
| select bit 41 | Candidate coupling [fit, 6 rows]: select bit 41 is set exactly when the compare is 2 words (51304, 07356, 30476 set; 60175, 17540, 12407 clear). It is not separated from the register choice. Not decoded. |

## 2. Constants: register vs constant in slot A (batch 4 fmul/fadd against batch 5 fmulk/faddk, same row)
Same-length pairs with an unchanged B/C register: bits **11, 19 and 28 are set in every constant form** and clear in the
register form (fmulk_62_0, 45_2, faddk_23_0, 64_1; fmulk_34_3/23_6 show 11 plus 46). This is a candidate
constant-vs-register marker [fit, 6 pairs], and there is no held-out yet. Forms where the length or word 2 changes
(fmulk_32_1, 01_4, 64_7) differ in more bits, which are not decoded.

## 3. Branches (batch 5, unchanged reading)
br_if L=1..5 is if-converted (a compare, then predicated ALU groups). No jump group is present, so there is no offset
field to read for an if without an else. The only control-flow candidates are 4-word non-memory groups ending in
`04000080` (br_st1 g7, br_st3 g8, br_else4 g6). Body groups carry word 2 bit 90 (`0c84` vs `0c80`) in br_else4, a
then/else predication candidate. None of this is decoded.

## 4. Batch flt2 (run 2026-12-17: 64 compute runs, all numeric checks OK; fragment runs in section 6)
Generator `pvr/tools/flt2_gen.py`, runner `pvr/tools/flt2_capture.sh`, decoder/encoder `pvr/tools/flow.py`.
The predictions.json files in SP/flt2 were written before the run. `flow.py check` uses rules fixed on the 51 fit runs and
scores them on the batch 5 rows, which have other base registers. `flow.py freeze` then wrote
`SP/flt2/frozen.json` (sha256 `f7f2a213...891`), and `flow.py blind` scored the 13 compute blind runs once.

### 4.1 Tables for a compiler (f32 compare + select = 2 groups, compare first)
| Group | Field | Bits | Status |
|---|---|---|---|
| f32 compare | A = first operand, C = second operand | A 6, 12, 20; C 14, 21, 25 | fit 16/16, held-out 8/8, blind 3/4 (the miss was the length) |
| f32 compare | condition (bits 44, 48, 49) | lt 1,1,1; le 1,0,1; gt 0,0,1; ge 0,1,1; eq 0,1,0; ne 0,0,0 | fit 6/6 conditions, held-out 4/4, blind ge 1/1 |
| f32 compare | length 2 or 3 words (3rd word `10040080`, bit 63 moves to 95) | rule "3 words iff C in {1,2}" | fit 16/16, held-out 8/8, **blind wrong once** (i=5, j=4 gave 3 words): **not decoded** |
| select | dst = m, A = false value (r_l), C = true value (r_k) | dst 4, 16, 24 | fit 15/16, blind 2/4 byte for byte. All 4 blind misses are bit 41 or the length |
| select | bit 41 | 1 in the base shape. 0 for m=0 and in some rows whose compare is 3 words | **varying, undecoded** (not guessed) |
| select | 3-word form when the true value is r0 (batch 5 51304 row) | - | no fit template: held-out 2/8 byte for byte |
| m=1 | the vendor renames registers and adds move groups (11-13 op groups) | - | shape only, held-out 2/2, blind 1/1. Field rules do not apply |

### 4.2 Other groups (one register changed per pair, fit; blind where marked)
| Op | Form | Fields | Score |
|---|---|---|---|
| floor(x) | 2-word convert form | dst 4/16/24, source in C | blind 1/1 |
| fract(x) | 3-word group | dst, source in A | blind 1/1 |
| clamp(x,0,1) (saturate) | 3-word group | dst, source in C. Bit 41 and 3rd-word bit 92 differ between the two fit rows | blind 1/1 (same form as the template) |
| mix(a,b,fract(c)) | 3 groups (fract, sub, fma-like) | c in A of the fract group | fit only |
| compare with constant (f(i) < 0.5 / 3.0 / 7.0) | 3-word compare, constant in C, bits 37/39 differ per constant | 0.5 -> C 2, 3.0 -> C 3 + bit 51 | [fit], marker not separated |
| u32/i32 compare + select | 2-word or 3-word integer compare + 3-word fused select group `..ea22..` | ge = lt with bits 15/50 changed; le/gt = swapped operands (3-word); signed adds bits 10, 11, 88; eq clears bit 58 | blind 0/2: register fields not decoded. Post hoc: in ic_gt j sits in select bit 6 (slot A); in uc_le i is in compare bit 13 |

### 4.3 Control flow (compute)
- If/else bodies up to 6 stores are **predicated, with no jump** [meas]. Then-body groups carry word 2 bit 90 = 1 and
  else-body groups bit 90 = 0. Stores are predicated stores (`ce..`/`8e..` 4-word memory groups).
- Then bodies of 8 or 10 stores, and nested ifs: **real control groups** (1-word, low byte 0x1c/0x1e/0x5e/0x9c/0x9e):
  `8001135e` then `8003d81c`/`8004181c`/`8004781c` after the compare, `8000069c 8000141e 8000b41c` at the
  join/else, `8000069c 8000109e` before the end. The second group's bits 13-23 vary (32, 30, 35 across 3 programs)
  but do not fit a linear byte/word/group distance: **offset not decoded**. Blind: "jumps iff then >= 8 stores" 3/3.
- The end groups `1c03/1c07/1c0b/1c0f..` also vary with the program; this is not decoded.

## 5. Blind score (compute, once): 9/13
Right: fc_ge, sel_j2l5, sel_m1c (shape), floor, fract, sat, 3 branch structures. Wrong: sel_i5k1 (3-word compare and select
bit 41), sel_m0k5 (bit 41), uc_le_i2 and ic_gt_j5 (integer fields; predicted to fail).

## 6. Fragment (captri, 10 fit runs + 4 blind runs, all pictures PASS)
- **The vendor compiler folded the `x+0.5; x-0.5` bodies** [meas]. Every if/else, for any body length, compiles to the
  same program as `o = cond ? p.c : p.c.yxzw`. So these runs show no jumps and no offsets. Bodies that keep their
  length need ops that cannot be folded (texture reads, or values the compiler cannot know).
- Uniform condition (`p.c.x > 0`): program at the fragment slot, 7 groups: compare `040217af 80422808` (reads the push
  constant), 4 move/convert groups, the output group and the end group. Without an else: 6 groups.
- Varying condition (`gl_FragCoord.x > -1`): program at a different slot (0x..9600), 9 groups: a 2-word fragcoord
  group, a compare, 4 groups, then `800101dc 801370aa 8000031c`.
- Blind, frozen before the blind dumps were read (`frozen_frag.json` sha256 `a768075d...`): "same program as the
  select of the same condition kind" scored **4/4**.
- Fragment compare/select **fields are not decoded** (only the condition kind varied). A simple if/else fragment
  shader that the vendor turns into a select can be produced by copying these programs, but not yet built from
  field rules. A fragment shader with real jumps has not been seen.

## 7. Open
- Compare length (2 vs 3 words) and select bit 41: they vary and are not decoded (the length rule failed blind).
- Jump offset field (bits 13-23 of the `..1c` control group): not linear in byte, word or group distance across 3 programs.
- Integer compare register fields, the constant marker in compares, mix.
- Fragment branch bodies that do not fold; fragment compare fields.
- Old checks re-run, unchanged: decode5 as in FLT-NOTES 5.2, integer self-test 9/10, float rules 9/12.

## 8. Fragment fields mapped onto the compute rules (offline, flt2 fragment runs) and batch flt3 (prepared, NOT RUN)
| Field | Compute | Fragment (flt2 fr_sel_uni / fr_sel_var) | Same? |
|---|---|---|---|
| compare word 1, condition gt | bytes `08284280` (bits 35, 43, 45, 49, 54, 63) | uniform compare word 1 = `08284280`, byte for byte | **yes** [meas, 1 condition] |
| condition bits 44/48/49 | lt 111 ... ne 000 | gt = 001 in both fragment compares | yes for gt; the other 5 conditions are untested in fragment |
| bit 45 (always set in fcmp) | set | set | yes |
| constant marker | word 0 bit 2 set when C is a literal (selk runs `af..` vs `ab..`) | uniform-vs-0.0 compare word 0 `af..`, bit 2 set | candidate, same bit [fit] |
| A / C slots | 6, 12, 20 / 14, 21, 25 = registers | uniform compare A = 2 (push colour component), C = 0 (with the literal marker) | layout plausibly the same; the shared-register numbering is not decoded |
| varying compare | - | 2 groups: a fragcoord group, then a compare whose word 1 byte 0 is `a8` (bits 37/39, as in the compute constant compares) | not decoded |
| select groups | dst 4/16/24, A = false, C = true | 4 convert-form groups (one per channel), not mapped | open |

Batch flt3 (`pvr/tools/flt3_gen.py SP/flt3`): 51 fragment runs (37 fit, 14 blind). `sh/runcap.py --list` reports 0
problems for both. Each directory has predictions.json and its sha256.
- Compares: six conditions x four operand pairs (uniform-constant, varying-constant, uniform-uniform, temp-constant).
- Constant marker / index: literals 2.0, 0.3, 7.0, 0.0 and -1.0.
- Selects of 1, 3 and 4 channels, with one source component changed at a time.
- u32/i32 compares on the uniform (ult, slt, ueq, sge).
- A texture read in one branch, so the body cannot fold (real jumps).
Every condition has the same truth at every pixel, so the picture check is exact (expect=). Run when the coordinator
says so: `python3 pvr/sh/runcap.py SP/flt3/fit --phone /data/local/tmp/pvrflt3` (and `blind`), under phone.lock.

## 9. flt3 run (2026-12-17 06:51-06:52, 51 of 51, all pictures PASS) and decode
The run overlapped another vendor batch for its first runs (a lock had been removed by mistake). Checked: all 51 PASS,
and every family has one stable program shape, so nothing looks odd and nothing was repeated. Tools: `flow.py f3check`
(fit), `f3freeze` (`SP/flt3/frozen.json`, sha256 `6e25e075...`), `f3blind` (scored once, `SP/flt3/blind_score.txt`).
Program location: a uniform condition puts the program at 0x..9680 (0x..9600 then holds a 4-group stub); a varying
condition puts it at 0x..9600.

| Fragment field | Rule | Score |
|---|---|---|
| compare word 1, condition bits 44/48/49 | **same as compute**: lt 111, le 101, gt 001, ge 011, eq 010, ne 000 | fit 15/16, blind 7/9 byte for byte (the whole compare group) |
| compare forms | uniform vs literal `0c2217af ..2888`; uniform vs uniform `04267723 ..0800` (bit 45 clear, bit 53 set); temp vs literal `4c220faf`; varying vs literal: fragcoord group + `4802c7af ..2828` | [meas] per form |
| literal in a compare | slot C = fragment table index (0.5 -> 2, 2.0 -> 0); word 0 bits 2 + 27 and word 1 bit 39 set for a literal; 0.0 has no bit 27/39 (zero source); 0.3 and -1.0 add word 1 bit 37 | [fit]; 7.0 blind WRONG (its index was not known) |
| the vendor rewrites conditions that are known false | ge(varying, 100) compiles as lt and le as gt, with the select arms swapped | fit 1 miss, blind 1 miss: **a compiler must emit the compare it wants, not expect a 1:1 copy** |
| select | **no separate select op**: each output channel is a pair of convert-form output groups, the first with word 1 bit 62 (predicated). The sources are shared-register indices, which move with allocation (p.c.x is A=2 or A=4 depending on what else is read) | group count blind 3/4 (miss: a 1-channel select with both arms changed gave 9 groups, not 7). Byte-level select fields not decoded |
| u32/i32 compare on a uniform | a 2-group integer compare (`06206350 8590..`), then the same output pairs | shape blind 1/1; fields not decoded |
| texture read in one branch | **no jump**: the sample is issued unconditionally, then the output is predicated | shape blind 1/1. Real fragment jumps are still not seen |

**Can compare + select be emitted in a fragment shader from field rules?** Partly. The compare group can be built
from rules for the condition (all six) and for a table literal in C, given the form template of its operand kinds
(blind 7/9 byte for byte). The select half cannot yet: it is a predicated pair of output groups per channel whose
source fields are shared-register indices, and the allocation that numbers them is not decoded. A compiler can copy a
captured program of the same shape and change the condition bits.
