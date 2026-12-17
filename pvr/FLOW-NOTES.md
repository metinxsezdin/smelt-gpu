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

## 4. Batch flt2 (prepared offline 2026-12-17; NOT RUN: PHONE-STOP created 05:53 by another agent)
Planned: a one-bit-per-run register sweep of select on a 2-group row (m=1 kept as a form probe only), u32/i32/f32
conditions, constant operands, fsat/floor/fract/mix, if/else with then and else lengths varied separately, nested if,
early return, and fragment if/else on a push constant and on a varying, with at least 15 blind runs.

Prepared: `pvr/tools/flt2_gen.py SP/flt2` gives 78 shaders, all compiled with spirv-val and opcode checks, 0 failures:
51 compute fit (`SP/flt2/fit`), 13 compute blind (`SP/flt2/blind`), 10 fragment fit (`SP/flt2/frag`) and 4 fragment
blind (`SP/flt2/fblind`), so 17 blind in total. Each directory holds predictions.json plus its sha256, written before
any capture.
- Select: base row m=3 i=0 j=4 k=7 l=6, one register changed per run. m=1 rows are deliberate 8-group probes.
- Conditions: f32 lt/le/gt/ge/eq/ne, u32 lt/le/gt/ge/eq, i32 lt/le/gt/ge.
- Constants: f32 0.5, 3.0 and 7.0, u32 5 and 100000, and a select of a register against 1.0.
- UI ops: sat, floor, fract and mix.
- Branches: every body stores to memory, so the compiler cannot if-convert it. Then/else lengths are (2,0) (6,0)
  (2,2) (6,2) (2,6) (10,2), plus nested if and early return.
- Fragment: select and if/else on a push constant (`p.c.x>0`) and on gl_FragCoord.x. The condition is always true, so
  the picture is exact (tol 1).
Run: `OUT=SP/flt2/fit FRAG=SP/flt2/frag sh pvr/tools/flt2_capture.sh`, then the same with `blind`/`fblind`. The script
is a copy of flt_capture.sh with its own phone folders, a 90-minute lock wait and PHONE-STOP on a reboot, timeout or
adb loss. flow.py is not written yet: it needs the data.
