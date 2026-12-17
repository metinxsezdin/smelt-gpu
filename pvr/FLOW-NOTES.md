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

## 4. Open (the planned batch flt2 was not run)
Planned: a one-bit-per-run register sweep of select on a 2-group row (m=1 kept as a form probe only), u32/i32/f32
conditions, constant operands, fsat/floor/fract/mix, if/else with then and else lengths varied separately, nested if,
early return, and fragment if/else on a push constant and on a varying, with at least 15 blind runs.
