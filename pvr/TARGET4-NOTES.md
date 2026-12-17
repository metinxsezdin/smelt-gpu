# Target #4: vertex temps, varying iteration, half varyings (batch cap7, 2026-12-17)

Goal: what iOS pipeline #4 (IOS-SHADER-NEEDS.md "First target") needs: a matrix transform on temporaries, position plus
one half4 varying, and a fragment shader that multiplies a non-perspective half4 varying by one half uniform.
Generator `sh/gentarget4.py` (our own GLSL look-alikes, not Apple's code), 30 captri runs in SP/cap7 (vendor driver only,
iOS off, phone folder /data/local/tmp/smeltcap7 removed after), predictions in `SP/cap7/pred.txt` written before the run.
**30 of 30 pictures PASS** as predicted (expected words from the ISA-FRAG 3.1 f16 model). Analysis tool `tools/valu.py`
(`check` reprints every count below). Vendor dumps stay in the scratchpad (copy in idroid-build/pvr-scratchpad-2026-12-17/cap7).
Other agents' batches: `tools/flt_gen.py` is compute-shader float ops (no varyings, no vertex temps), no overlap; SP/flt and
SP/cap6 did not exist at generation time.

Tags: [fit] rule made from data it explains; [test] rule fixed before scoring on data not used to make it. The cap7 runs
marked held-out (k02, k09, k13, k17, k27, k31) were dumped before the rules were written, so for cap7 the fit/held split
is a consistency check, not blind. The **old captures** (cap3/vert, cap4/out, cap5/out, cap2/frag) were not used to make
the rules and are the real test.

## 1. Vertex: temps (ALU results feeding ALU and outputs)
| Rule | Bits | cap7 fit | cap7 held | old captures |
|---|---|---|---|---|
| T1 destination temp of a float ALU group | **bit 41 = t** (0/1); the output group that reads it has **bits 16-17 = t + 1**, the r field 0 | 36/36 | 17/17 | **20/20 distinct (output, producer) pairs [test]** |
| T2 chained operand | **bit 36 (word 1 bit 4) = the C operand is an earlier ALU result** (C field then 0) | 40/40 | 18/18 | not scored (no labels) |
- T1 matches the integer destination field of ISA-ALU-NOTES (dst weight 2 = bit 41): the vendor ping-pongs the results of
  consecutive chains between temps 0 and 1 (k08 x, y, z, w -> T0, T1, T0, T1). No program in any capture uses a third temp
  [meas], so bits 19/53 (weights 1/4 in the integer form) are not seen set in a temp-writing float group.
- T2 labels come from the GLSL: in dot/mat runs a product that starts a new term in mid-chain (k06 `w * -1.5`) has bit 36 = 0;
  a CSE'd temp read after an output group (k12 `y - t`) has it set.
- Every vertex float ALU group has word 0 bit 3 = 1 [meas, all 30 runs].
- Sources: the ISA-FRAG 3.3 map (A = 6, 12, 20; B = 22, 32, 38; C = 14, 21, 25) holds for the vertex groups too
  (k01 `x + z`: A = R2, C = R0; k04 `z * 3.0`: B = R2, A = 3; k05 `z * 2.0`: A = 0 = the fragment table index of 2.0) [fit].
  **The bank of a source (attribute register R, shared S, constant table, temp) is not decoded.**
- Constants [meas]: 2.0, 1.0, 3.0, 1.5, 0.25, 0.5, 0.75 used in ALU groups are NOT DMA'd (constant table); -1.5 and
  0.375 are (shared words, k04/k08). Table index of 3.0 = 3 [guess, one sample].
- Forms [meas]: k04 `z*3.0 + x - 1.5` = mul + add + add (no contraction in the vertex compiler); `precise` (k10) gives the
  same words. dot3 = dot4 with a 0 entry (k06 = k07 word for word). `M * pos` = `pos * transpose(M)` (k08 = k09). A literal
  mat4 with zeros = 4 chains of 2 groups (fma or mul, then fma). A changed source field can also change the group length
  (k01 -> k02: 2-word group becomes 3 words), so fields alone do not give the bytes: **byte-for-byte held-out k02 from k01:
  wrong (1 of 3 words)**.

## 2. Vertex: varyings and mediump
- k14-k18 (smooth, mediump, noperspective, noperspective mediump, mediump arithmetic): **the vertex program is word for word
  the same in all five** [meas]. The vertex side writes f32 varyings; interpolation mode and precision live elsewhere.
- k30 (#4 look-alike) = k08's ALU groups with the literal registers renumbered + 4 output groups for the varying [meas].

## 3. Fragment: varying iteration (per-pixel program start) and the varying source
| Rule | cap7 fit | cap7 held | old (cap2 b24-b29) |
|---|---|---|---|
| I1 start word bit 16 = perspective iteration (smooth 1, noperspective 0), ALU-form bit 7 = f16 iteration | 13/13 | 3/3 | 5/5 |
| D1 move form: noperspective = one DOUTI `030c0202 80000000` (dest 0, persp 0, no W); smooth = W issue + persp issue | 7/7 | 1/1 | (b24 is the smooth fit pattern) |
| I2 fragment ALU source: **B (22, 32, 38) = iterated varying component 0..3, A (6, 12, 20) = the uniform** | 2/2 | 1/1 | b27/b29 fit the same (by eye) |
- Two start forms [meas]: move (`o = v`) `20x1188c a1000090`, DOUTI in PDS; ALU (`o = v * k`) one word `a0xx1a0c`, **no DOUTI
  at all** (as b27): the iteration is done by the USC start word. Bit 20 is set with bit 16 in smooth runs; b31 (W iterated,
  z non-perspective) has bit 20 = 1, bit 16 = 0: bit 20 = W used [guess, one sample].
- mediump: a plain move ignores it (k21 = b24, k22 = k20, k23 = b25 word for word). With arithmetic (k25, k29, k30, k31):
  start word bit 7 set (`a0001a8c`), **two 3-word f16 groups handle two channels each** (k25: A = 0/1 = packed register
  pairs, B = 0 = c.x), DOUTU temps 2 instead of 4, and the per-pixel PDS code gains a second DOUT (`f4001812`) [meas]. No
  conversion group (P10). Fields of the packed f16 group are **not decoded**.
- Uniform component: k27 (`v * c.y`) is word for word k24 (`v * c.x`) in USC; only the DMA source address differs (+4) [meas].
  The driver selects the component in the PDS DMA (as f04/f05 splats).
- Constant 0.375 (k28): one extra group that materialises it, then A = that register [meas].
- Words that never vary across cap7's ALU-form runs, labelled constant: tail `800101dc 80126c6a 8000031c`; move form tail
  `800101dc 0000029c 80040000 8012686a 8000031c`.

## 4. Scores of the predictions in pred.txt (unchanged, scored after the run)
P1 R; P2 void (vague) and byte-for-byte k02 W; P3 W for k04 (no fma: mul + add + add), R for k10; P4 R for k05, W for k04
(3.0 not DMA'd); P5 W (dot is mul/add/mul/add, not the k04 chain); P6 R (k09 = k08); P7 R on the move runs 4/4, partly on
ALU runs (no DOUTI at all); P8 R (mediump varying unchanged); P9 W (the varying is in B, the uniform in A; k27 = k24);
P10 R; P11 R for the fragment (k30 = k25 word for word), P for the vertex (literal registers renumbered).
**8 R, 4 W, 2 P, 1 void.**

## 5. What still blocks #4 in our compiler
1. Vertex float ALU encoding: source bank bits and the 1/2/3-word form choice (k01 -> k02 changed form). Until then a
   compiler can only copy vendor groups per shape and patch A/B/C, bit 41 and bit 36.
2. Constant table contents beyond the fragment's seven values (3.0, 1.5 seen here; index of 3.0 a guess).
3. Packed f16 fragment groups (k25): fields unknown. Lowering half as f32 would use the f32 form (k24, decoded: I1, I2)
   and give the same pixel within the f16 output rounding (k24 and k25 both PASS with the same expected word).
4. A real half4 attribute (R16G16B16A16_SFLOAT fetch): captri has no such vertex format; not captured.
5. The other bits of the iteration start word (component count / destination; b28 two varyings `a091120c`) and the extra
   PDS DOUT of the f16 case.

## 6. Existing captures mined again, batch cap8 prepared (2026-12-17; NOT run: PHONE-STOP present)
Phone: `/Users/ecemnurerdem/idroid-build/PHONE-STOP` was created at 05:42 by another agent (platexec a3_phone_tri, 3D
fence 6.1 ms). The standing approval says start no run while it exists, so no cap8 run was started and the lock was not
taken. Nothing below comes from new captures.

### 6.1 How far cap2-cap5, cap7 and fragcap get [fit, `valu.py abank SP/cap7`]
- Coverage, vertex float groups with known operands (cap7 T/P runs, cap3 v05/v14/v20/v26/v29/v30, cap5 o14): **S
  registers and table constants are only ever seen in slot A; B is always an attribute register (R2/R3) or, in the
  dot/matrix groups, the second factor; C is an attribute register or a temp (bit 36).** No S or constant in B or C, no
  temp in A or B, no R above R5, no S above S6. cap2/cap4/fragcap vertex programs are the vb=0 base program (index
  arithmetic, not float). So the bank of B and C cannot be read from what exists.
- **S1 [fit, 11 of 11 groups, 5 runs]**: when A reads a shared register (a DMA'd literal), the A field (6, 12, 20) is
  the register number. Minimal pair k08 -> k30 G1: -1.5 moves S2 -> S6 and the word changes in bit 20 only.
- **K1 [fit, 7 of 7 groups]**: an A operand from the constant table has index = A field + 8 x **bit 29**; the fragment
  indices hold for 0.75 (13), 0.25 (6), 0.5 (2), 2.0 (0). Single observations: 3.0 -> 11 (k04/k08), -1.0 -> 10 (k05),
  1.5 -> 1 with bit 19 (k08 G3, k13 G3) although the fragment table has 1.0 at 1: one more bit (19, 28 or 46 are the
  candidates that move with the constant) separates the two pages. Not decoded.
- Candidate only [guess, one pair]: bit 11 = A is an attribute register (k03 G1 `04043f6b` A = R3 vs k13 G4 `0404376b`
  A = S3, same op and C). Two groups with identical operand labels (k04 G2 `0480362b`, k13 G1 `0404372b`, both T + S2)
  differ in bits 8, 18, 23: those depend on something other than the sources (destination or scheduling), so the
  1/2/3-word rule cannot be read off the operands yet; every 3-word group has word 2 bits 74, 95 and one of 65/67/68/69,
  and those move between k08 and k30/k31 with no source change (advisor's point: word 2 is not a source field of its group).

### 6.2 Batch cap8 (prepared; run it when PHONE-STOP is cleared)
`sh/gencap8.py SP/cap8` (60 runs: 45 fit in SP/cap8, 15 blind in SP/cap8/blind, own CAPDIR so no glob reads them),
captri from `pvr/captri3.c` = captri2 + `vpush=1` (24-float vertex push block UV, fragment colour at 96), `a2=1|2` (second
vec4 attribute Q2 in f32 or f16), `vhalf=1` (R16G16B16A16_SFLOAT position). Every arithmetic result goes through a smooth
vec4 varying the fragment copies, so the picture checks all four values (inputs are equal at every vertex: pos.z, pos.w,
Q2, UV, literals; all dyadic). Families: B one op per component with operand kinds R/S/K/L/T for mul, add, fma (12 + 12 +
16 combinations); N sub/negated fma; X 3-4 live temps; C constant scan (20 values + 4 negatives); M uniform mat4 * q,
q * mat4, literal mat4 with 16 non-table values; H half4 position, half4 attribute -> noperspective mediump varying (the #4
pipeline) with its f32 pair, half attribute in f32 arithmetic; F k25 variants (c.y, c.z, vec4 c, table and non-table
constant, v*v, swizzle, sub, fma, smooth); W two varyings f16/f32, float2 + half4 (#15 shape), vec2; Z cap7 k30 again
(must equal cap7 word for word). Blind: new combinations of the same factors (mul/add/fma/mix/neg, a scan, affine
`u.m * q + u.b`, temps, f16 c.w / swizzle+table / smooth c.y, half attribute * c.y, two varyings exchanged).
Predictions `SP/cap8/pred.txt` (sha256 cc17f9c0...cf00e) written before any run. `runcap.py --list`: 0 problems both dirs.

### 6.3 Still blocking #4 (unchanged from section 5, except as noted)
1. Bank bits of B and C and the form (1/2/3 words): needs cap8 B/N/X. S in A and table constants in A: S1/K1 above.
2. Constant table: 0.75/0.25/0.5/2.0 in A as in the fragment, 3.0/-1.0/1.5 single samples; the rest needs cap8 C.
3-5. Packed f16 fragment groups, half4 attribute, start-word / extra DOUT: cap8 F/H/W, not run.
A matrix transform therefore still cannot be encoded from rules: S in A is decoded, an attribute in B is the usual case,
but the temp/chain encoding of the accumulate (C = T, bits 8/18/23 and the word-2 one-hot) is not.

## 7. Batch cap8 results (run 2026-12-17 05:50, 60 of 60 PASS; `valu.py cap8 SP/cap8`, blind: `--blind`, scored once)
PHONE-STOP was cleared by the coordinator; one phone.lock hold, 45 fit then 15 blind, iOS off before every run, no stop.
Rules were committed (2ce815d) before any blind dump was opened. **Fit: every rule below exact on its fit runs. Blind:
23 of 23.** The blind B/N/X runs (random operand mixes) were NOT predicted: there is no general bank/length rule yet.

| Rule | Content | fit | blind |
|---|---|---|---|
| P1 | captri3 without new options changes nothing: z_k30 = cap7 k30 (vertex + per-pixel program) | 1/1 | - |
| F1 | register fields: A = bits 6, 12, 20, **19 (8), 29 (16)**; B = 22, 32, 38, **40 (8), 50 (16)**; C = 14, 21, 25 (ext not measured); S0-S17 in A, S0-S9 in B, R4-R7 in B, S4-S7 in C (h_ar32) | in M1 48/48 | in M1 12/12 |
| M1 | **matrix x vec4 attribute q (R4-R7)** (uniform `u.m * q`, `q * u.m`, literal mat4 alike): per row r four groups, c = 0 `mul S(M[c][r]) * R4`, c = 1..3 `fma S * R(4+c) + T`; template words (A and bit 41 cleared) `040407af 80400048`, `0444072b 80400058`, `0404072b 00400059 W2[r]`, `04c0062b 80400059`; A = shared register of the entry (F1); bit 41 of c = 3 = r & 1; W2 = `80000402 80000410 80000420 80000402` (measured, not explained, constant in 4 runs) | 48/48 (m_uq, m_qu, m_lit) | xb_maff (`u.m*q + u.b`): 12/12 c = 1..3 groups |
| K1 | constant table (not DMA'd): 2, 1, 0.5, 0.25, 0.125, 0.75, 3, 1.5, 4, 8, 16, 0.0625, 5, 6, 10, 0.1, 0.2, 1/3, 0.3, 0.6, -1, -2, -0.5. DMA'd to S: 0.375, 0.9, 32, 0.875, 0.625, 1.25, -0.25 and the other literals of cap7/cap8. B-slot code of `S * K` = bits 22 32 38 40 43 50 58 71: 3.0 `10110011`, 4.0 `00010111`, 16.0 `10010111`, 8.0 `11011011`, 5.0 `11011000`, 6.0 `00011001`, 10.0 `00110000`, 0.0625 `00011101` (1.5 = 6.0's code + word 2 bit 80: the code is incomplete; bit 43 is set for every table value, clear for S) | 24/24 membership | 4/4 membership, 2/2 codes |
| H1 | **half4 attribute**: fetched packed, two halves per register (q.x, q.y in R4, q.z, q.w in R5); the conversion is in USC, not in the fetch (P5 of pred.txt wrong). As an f32 operand: B = R(4 + c/2), odd c = high half = word 2 bit 80 (3-word form), word 0 bit 10 clear (set for f32 sources). To a varying: one convert-move per component (`0282ce2f`/`02828e2f`, C = register, high half = word 2 bit 79, as ISA-FRAG 3.5) | 4/4 | xb_hq vertex = h_q16 exactly |
| P | fragment f16 (#4 shape): c.y, c.z, c.w select by the uniform DMA only (f_cy = f_cz = k25 USC); smooth f16 = start word bit 16 + 20 (f_sm `a0111a8c`); two f16 varyings `a080128c` + four DOUTI pairs | measured | xb_fcw, xb_fsm, xb_two, xb_hq fragment 4/4 |

Measured, not decoded:
- Operand reuse: a source read by the previous group is often not re-encoded; the earlier group gets word 2 bit 73 (its B)
  or 76 (its C) and the later one reads it with bits 34/35 (B) or 35/36 (C), like a temp (b_mul0 G0 -> G3, b_add0, n_sub0).
  Together with bits 8/18/23/24 (they differ between groups with identical operand kinds) this is why the 1/2/3-word form
  and the bank bits of an arbitrary group cannot be given as a rule yet. Seen: bit 11 tracks an attribute register in A,
  bit 43 a table constant in B, bit 10 an f32 (vs f16 half) source.
- Packed f16 fragment groups: k25 form unchanged; `v * 0.5` and `v * 0.375` give one identical combined group
  (`1c12286a 80410241`), v * v and per-channel v * c other forms; fields not decoded.
- w_vec2: start word `a00010cc`, three DOUT words; w_v2h4 (#15 shape) start words `a01430cc a051024c`.

**Matrix transform:** yes for the #4 shape. `uniform (or literal) mat4 * vec4 attribute` can be emitted from M1 + F1
(48/48 fit, 12/12 blind), with T1 for the outputs. Not covered: other operand mixes (the general bank and length rule),
the first group of an affine `M*q + b`, a matrix applied to a temp, and S registers of 32 and above.
Still blocking #4: the packed f16 fragment group fields (lowering half as f32 works, section 5), the general B/C bank and
form rule, the start-word bits beyond I1.
