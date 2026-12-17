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

## 8. Batches cap13 (73 runs) and cap15 (15 runs), 2026-12-17 06:0x-06:14 [`valu.py cap13 SP/cap13`, `--blind` once]
Runs: cap13 57 fit + 16 blind, all PASS; cap15 13 PASS, b_mvp/b_full FAIL as predicted (the push matrix is not identity).
One phone.lock hold each, released before analysis, no stop. Rules of cap13 committed (d93e949) before the blind dumps were read.

### 8.1 Destination of a vertex float group (offline, cap3/5/7/8/13: 386 groups)
**Bit 23 = result to a temp register** (read by an output group, T1 bit 41 = temp number): 188 of 233 groups followed by an
output. **Bits 8 + 18 = result forwarded to the next ALU group**, read there with bits 35/36 (C) or 34/35 (B): 119 of 152
groups followed by an ALU group. So bits 8/18/23 are the destination, not context; the "reuse" (word 2 bits 73/76 with
34-36 reads) is the same forwarding path applied to a source. A group whose result goes to an output and that reads no
forwarded value (isolated, cap13 I family) never has 8/18, 73/76 or 34-36: **P1 right, 40 of 40 fit groups**.

### 8.2 Safe forms for a compiler (no forwarding, result to a temp)
- **I1 [fit 6/6 register steps, blind 3/3]**: an isolated group = the template of its (op, operand kinds) with the F1
  register fields rewritten. Templates (from cap13, one run each; regs < 8 in C): `valu.py` `itemplates()`; examples
  `fma R*S+S` `0680462b 80400040` (A = S, B = R, C = S), `mul S*R` `04c006af 80400048`, `fma R*R+S` `04d01e6b 80400040`,
  `fma S*R+S` `0490062b 80400001`, `add R+S` `0680262f 80400800`, `sub R-S` (+47) `0680662f 80408800`.
  Blind: 3 of 3 byte for byte where a template exists; 9 blind keys had none (new table constants, slot ambiguity in
  the fit run, uniform-only S*S / S*S+S which the driver moves out of the vertex program, see below).
- **Uniform-only arithmetic** (S*S, S*S+S, i05/i24) leaves the vertex program: the group reads one shared register
  holding the precomputed value (the shared/once-per-draw program does it). A compiler may do the same or emit the op.
- F1 extended: **A weight 32 = bit 28** (h_s32: S32-S41 read in A); **C weight 16 = bit 37** (a_aff, S20 in C).
- **Affine M*q + b**: row = `fma S(m) * R4 + S(b)` `0604072b 80400060` (C = b's register, F1) followed by M1 c = 1..3.
- Not safe yet: K (table constant) in C for an arbitrary value, R in C of an fma (i16/i19 read R6 with C field 5: not
  understood), every pairing not in the template table, forwarding chains other than the M1 template.

### 8.3 Packed f16 fragment groups (cap13 G, measured; field meaning not decoded)
Per op the vendor's two groups (x,y then z,w) with the varying in B: mul uniform = k25 (`0400868d .. 048086dd ..`), mul 2.0
`0400a60b 00000800 80029500` + `0480a65b 00400818 80028500`, add/mad forms have 3-word groups with word 2 `8002x500`/`8003x500`;
mov uniform / mov constant and v*K use the combined form `1c12286a 8041 0241` (iteration+multiply in the tail word). These
words can be copied for the exact shapes captured; general f16 operand fields remain open.

### 8.4 cap15 (for the linear hang and #4)
- A: linear and optimal targets give identical USC/PDS programs; varying moves use tile write `8012686a`, v*c.x
  `80126c6a` on linear too (vendor ran them, PASS). The difference is in target/3D state (fulllog of the linear smooth
  move in SP/cap15/out/a_sm_linlog.*; no optimal fulllog twin yet).
- B: `u.m * pos` to gl_Position (R0-R3): M1 holds with B = R0..R3 for 10 of 16 groups; the other 6 differ in word-1 bit 31 /
  missing word 2 on c = 2 (rows 0, 3) and bit 5 of word 0 on c = 3 (rows 0-2): the one-hot word 2 is optional and is a
  scheduling field. Partial fragment (x, y move, z, w * c.x): start words `a00450cc 204002cc a1000090`, one f16 group
  `048086dd 00400008 80030500`, tile write `805264ea`; BGRA8 colour 0 gives the same USC; two extra constant outputs
  add `06028e0b 80400800 0602ce1b 80400800 0ca38e0f 80400a88 8009c22a` and tail `801672aa`. 16-bit storage for the
  uniform: not asked (captri enables no device features).

## 9. Batch cap18 (2026-12-17 06:53-06:55, vendor captures, own test shaders only)

cap18a: 2 log runs PASS (optimal twin of a_sm_linlog; constant colour on linear). cap18: 39 fit + 12 blind, no fault,
no hang, iOS off. All checked runs PASS; the 12 u.m*pos runs have no expected picture by design and all draw the same
112 covered pixels. Predictions `SP/cap18/pred.txt` (sha256 4dff26d5...1d9c), generator `pvr/sh/gencap18.py`.

- u.m * pos to gl_Position (R0..R3). p_base = p_base2 = cap15 b_mvp word for word (P1 holds). Row r of gl_Position is
  four groups c = 0..3 reading A = S(4c + r) and B = R(c): column-major storage, gl_Position[r] = sum_c m[c][r] pos[c],
  the same orientation the value-checked cap8 matrix runs (M1, m_uq/m_qu) fixed. `pos * u.m` gives A = S(4r + c), the
  transposed walk, and nothing else changes. `+ u.b` adds one group per row (`2490260b 80400818`, A = S20+r).
  Word 1 bit 9 (bit 41) of the c = 3 group alternates temp 0/1 and the output group reads it (bits 16-17 = t+1).
  Word 2 of the c = 2 group is one of 80000402/80000410/80000420 or absent; the assignment to rows moves with
  neighbours and statement order while the arithmetic is unchanged; every variant ran without fault (scheduling).
  Bit 5 and bit 24 of the c = 3 word 0 are set in rows 0-2 only when attribute q (R4..R7) is also read.
- 16-bit uniform. The device reports storagePushConstant16 = storageBuffer16 = uniform16 = shaderFloat16 = 1.
  Route s (f16vec4 push) and route u (uint + unpackHalf2x16) give byte-identical USC; c.x/c.y/c.z/c.w also give the
  same fragment group `1c12286a 80010242` (k25 form with 80410241 -> 80010242): the half is converted before the
  USC program (shared/uniform load), the USC sees f32 in S. Mixed moved/multiplied channels: partial form 805264ea.
- fma C register. Isolated fma(q.x, S, q.y|q.z|q.w) give the same USC (C field 5): the attribute register of a
  component depends on which components the shader uses (set in the vertex fetch, not in USC). This explains the
  cap13 i16/i19 "R6 read with field 5". fma(q.w, S, q.z) reads B7 C6 and pos.z reads C2 (blind).
- Constant in C (code in the C field): 0.5 -> 2, 0.25 -> 6, 0.0625 -> 5, 0.1 -> 7 (two words); 0.125 -> 17 and
  0.75 -> 21 with word 2 `80008400`; 0.2 -> 17 with word 1 ...e8. Prediction C2 held for 0.5 and 0.25 only.
- Packed f16 fragment: v * 0.25 / 4 / 0.75 / 0.125 are all `1c12286a 80410241` (the constant is in the start/
  coefficient data, not in the group, G1 holds); xy swizzle forms equal the plain form.
- Blind (scored once): 12/12 pictures PASS; constants in C 3/3 (0.5 -> C2, 0.25 -> C6, 0.125 -> C17 three words);
  G1 xg_m125 byte for byte; U xu_mulw s = u byte for byte. The attribute-register rule was found after the blind
  runs were read and is not scored.
- #4: the vertex gl_Position = u.m * pos is encodable from proven forms (b_mvp groups with M1 S fields, b_mvp word 2
  pattern). A 16-bit uniform needs no USC change. Still missing for a full #4: the vertex-fetch rule that maps used
  attribute components to registers (PDS side), and any #4 op outside the forms listed in sections 6-9.

## 10. Batches vs54 (SP/c23vs) and cap22 (2026-12-17 18:42-18:45, vendor captures, own GLSL only)

vs54: 25/25 PASS (18 fit + 7 blind), `pvr/sh/genvs54.py`, captri6 (`pvr/captri6.c`: vm, ubo, ubo2off, a3, a2=4), pred
sha256 634ce200...e1d0. cap22: 52/52 PASS (40 fit + 12 blind), `pvr/sh/gencap22.py`, captri5 (a2f, a2sz), pred sha256
0a226cfc...05a9. No fault, no hang, iOS off. Check: `valu.py sec9 SP/cap15 SP/cap18 SP/c23vs SP/cap22`.

- Orientation proven by a picture: vm=1 matrix columns (1,0,0,0) (0,1,0,0) (0,0,0.5,0) (0,0,0.25,1) (the transposed walk
  gives w = 1.125, a smaller triangle). P1 walk A = base + 4c + r: 12/12 cap15+cap18 (rule read off them), **21/21 vs54
  (written before)**; pos * u.m walk A = base + 4r + c 2/2. With UBOs only the S base moves.
- c = 3 bits 5/24 in rows 0-2: set when another attribute's groups are scheduled before the matrix (p_h4, s_full, s_order),
  clear when after (s_mt). Word 2 one-hot as in section 9.
- half4 attribute moved to a noperspective varying: cap8 h_q16 form (`0282ce0f 00400800 80008400`, `0382ce3f 80400a00`,
  ...), unchanged by statement order, + u.b and the 16-bit fragment (H1 holds). unorm8x4 moved: one unpack group
  `402388ca 807b1010` and four output moves.
- uv = q * so.xy + so.zw: one fma group per component (UBO `0ca8062b 80400040`, `0ce8466b 80400240`; push `24a0062b
  80400060`, `24e0466b 80400260`).
- Second UBO = a separate DMA in the shared PDS program: push only `f4001000`; one UBO `f0001000 f4001810`; two UBOs
  `f0001000 f0001810 f4004018`. The offset of so in the second UBO (0/16/32/48) changes neither USC nor PDS code.
- Whole #4 pair (rgb * 16-bit uniform, alpha moved, two constant outputs, BGRA8) and texture at uv * colour: PASS.
- Vertex fetch (cap22, rule V1' written after reading cap22, 18/18; the prediction V1 scored 16/18 before):
  a DMA per run of consecutive used words of the record (ctrl = last << 31 | ao << 13 | words, base + byte offset);
  pos (R0..R3) always; **if q.x is used, q's used components are packed from R4 in component order, otherwise component c
  goes to R(4 + c)**. The shader's order of use does not matter (n_zx = n_xz). Formats: the raw words are fetched (rgba8,
  rg8, rg16, half2 pair: 1 word; rgba16: 2; rg32: 2; rgba32: 4; half4 z/w only: the second word alone).
- Conversion is in USC, one group with low 7 bits 0x4a before the first use; its second word names the format:
  unorm8 `807b1010`, snorm8 `803b0010`, uscaled8 and uint32 byte split `80391010`, bgra8 3 words `00180010 80400010`,
  rg8 `826b1010`, rg16/rgba16 unorm `826b1000` (rgba16: two groups), snorm16 `822b0000`. Integer shifts, masks,
  bitfieldExtract, add and multiply use 2-3 word groups with low byte 0x78 or 0xa0 (not decoded yet); a dynamic index
  into the push matrix adds `33646180 1790a541 840c0eb8` and `6003f10a 80100200` (indexed shared read, not decoded).
- Open for a full encoder: the fields of the 0x4a conversion groups and the 0x78/0xa0 integer groups, and where the
  second UBO's offset sits (DMA data words, not compared yet).

## 11. Batch ci40 (2026-12-17 18:50-18:52, vendor captures, own GLSL only)

29 fit + 10 blind, all pictures PASS, no fault, iOS off. Generator `pvr/sh/genint.py` (captri6), pred sha256 e8c947ce...c55b,
rules frozen after the fit part in `pvr/sh/ci40-rules.txt` (sha256 73720297...67bf, commit 0035442) before the blind part ran.
- S0..S(4n-2) = one 4-word record per uniform buffer in binding order {address lo, address hi, size in bytes, 0}, DMA'd
  from 0x8000020c00 (4n-1 words, dst S0). Then one DMA per buffer over the used byte range (gaps included), src = base +
  first used offset, ctrl = last << 31 | 1 << 28 | dst << 13 | words. The shader's literals come in a separate DMA from
  0x8000376100 / 377100. Blind: xu_soy OK; xu_two48 FAIL only because my prediction forgot that u.m is also read
  (UBO1 range is 17 words from 0, UBO2 src 00372038 2 words, as the rule says).
- Integer groups seen: add immediate (low byte f0/b0, e.g. add1 `18000cf0 81b02020`, add8 `18030cb0 81b02030`), add two
  registers (`000208b0 01b02020 040c0898 ...`), multiply (`18112cb0 83312004`; 5 and 7 take another form), shl k = mul 2^k,
  shift/and/or/xor/bitfieldExtract are 0x78 groups (shr1 `0089a278 2fb42858 9a209640`; amount 1/2/3 in bits 13 and 29),
  uint -> float a 0x4a group. The immediates of add, mul, and, shr >= 4 are not decoded: none is a plain binary field.
- Blind 5/10: OK xi_shl3 (byte for byte), xi_add3, xi_and3, xi_addz, xu_soy; FAIL xi_shr4 (not the shr5 form),
  xi_mul7 (2 words, not the mul5 literal form), xi_xor9 (other bits), xi_bfe2 (the compiler used an and/shift group),
  xu_two48 (see above).

## 12. Batch ir24 (2026-12-17 18:57-18:58, vendor captures): integer register forms

12 fit + 6 blind, all pictures PASS, iOS off. Generator `pvr/sh/genintr.py`, pred sha256 e428c227...c266, rules frozen
after the fit part in `pvr/sh/ir24-rules.txt` (sha256 ad830f40...ccbe, commit c37d1d6) before the blind part.
- add reg reg `000208b0 01b02020 040c0898 8000000x`; **sub = the same with word 2 `041c0898`** (bit 68 negates the second
  source); mul reg reg `001228b0 03302004 040c0898 8000000x`; add of a uniform-derived temp `00824890 01b02000 840c0898`.
  The last word's low byte changes with the operands (02/80/82). These are the register forms a compiler can use with a
  constant loaded into a shared register by the PDS instead of an immediate.
- and/or/xor/shifts on bytes of an rgba8 uint attribute: the compiler works on the raw 32-bit word with 0x78 groups
  (`2093a278 2fb42108 9a009240`, ...), so these runs do not show a clean register-register and/or/xor.
- Blind 4/6: OK xr_sub, xr_mul, xr_oru, xr_shru; FAIL xr_and (no 9a009240 word, a 4-word 1a009244 group instead), xr_xor
  (9a009440 instead of 9a009240). Proven register forms: add, sub, mul. Still needing captures: and/or/xor/shl/shr with
  two full 32-bit registers (r32 uint attributes), not byte fields.

## 13. Batch iw20 (2026-12-17 19:01-19:02, vendor captures): 32-bit bit ops, conversions, 16-bit UBO loads

11 fit + 6 blind, all PASS, iOS off. `pvr/sh/geninti.py` (captri6; f16=1 now also enables 16-bit UBO/SSBO access), rules
frozen after fit in `pvr/sh/iw20-rules.txt` (sha256 b21214da...ed8c, commit e5de051); **blind 6/6**.
- Two full 32-bit attribute registers: and `0089b278 a5861804`, or `5de9b278 a5861805`, xor `5de9b278 20061805 9a008040`,
  add `00824cf0 81b02020`; shl by a register `49819ff8 a5921001`, shr by a register `14e18ff8 a5963840`.
  Caveat: with the fetch rule V1' the used components are packed, so x&y and x&w compile to the same words (xw_and =
  w_and); the operand fields are not separated by this batch.
- float -> uint of a uniform: folded into a float group (`049007ed 80400008`), no integer group. uint -> float `0x4a`.
- 16-bit loads from a UBO: no unpack in USC; the shared DMA delivers the half (u16 loads of two different halves give
  identical USC). f16 load `04909fad 80404008`.
- iOS ranking (a670de09679b09199, counts only): compares, conversions, lane extract/insert, half <-> i16 reinterpret,
  8/16-bit buffer loads, i16 shifts by a literal, masks with a literal, select; multiply and 8/16-bit stores never used.

## 14. Own pair hm (5ad492e8d7 shape) and HM1 (2026-12-17)

Own pair `compiler/tests/vert/vp_hm.ll` + `compiler/tests/vary/p_hm.ll`: matrix uniform * float4 position, uv fma from a
second buffer, half4 colour to a noperspective varying, fragment o = colour. Link rule (vertex.rs `drop_dead_varyings`):
varyings the fragment never reads are dropped with their code, 10 -> 8 outputs; the vendor does the same (HM1, vendor
log capture, linear 32x32 RGBA8, PASS: header 0840005c). After the two rules below our vertex and per-pixel programs are
word-identical to HM1's; the own input (`smelt-cmd/examples/own_hm.rs` over a mkk03 eea68f0 base) differs from the
capture only in our 23 data words (matrix, vertices, colours). Not run yet.
- Buffer placement, **copied from captures, meaning open**: one uniform buffer at S3 = S(4n-1) right after the 3 record
  words (ci40 u_b, u_so, u_soz, u_mso; HM1), but S4 when the program has an fma (cap23 s_same); two buffers at S8
  (cap23). Three or more: never captured, refused.
- Bit 20 of the second half output group when a whole half4 is moved next to a matrix (`0382ce3f 80400a00 8156db3a`,
  all 8 captures of that form: p_h4, p_h4b, p_h4o, p_pair, p_pairo, HM1; not in the 3-move s_full): **copied from
  captures, meaning open** (probably a wait count like the fma rule's bits 20-23).
- VDM vertex block header: **10 outputs measured** = `08500050` (vendor capture v10_all, 19:45, PASS, all 10 outputs read;
  `pvr/sh/genv10.py`), as predicted (low field 80 or 81). Known: 4 `08200000`, 5 `08280078`, 6 `0830006c`, 8 `0840005c`,
  10 `08500050`, 12 `08600048` (high = outputs << 19); also seen in held-out captures: 7 `08380064` (cap23 b_v, l_v, B_*),
  9 `08480054` (c23vs s_full, s_fullpush). The floor(A / (n + b)) + c fits predicted 7 -> 99 and 9 -> 85/86: **wrong**
  (100, 84), so the low field has no known rule; 11 and above stay refused.
- VDM vertex block size word (w23): bits 22+ = ceil(R / 2), R = registers of the vertex program's input bank; equals the
  fetched words in 410 va captures, but 14 integer captures (i00_mul_RR, i16, n_zx, w_shl, ...) fetch 6 and have 4:
  the program's R temporaries count too (not checked further). Bits 1+ = block words / 4 with block words
  8 + 8 B + 4 (A - B) (B bindings, A attribute fetches) [all forms: h_pos16, a_*, f09/f21/v12, o14-o16, i10/i20/i23, HM1].
- The hm draw from our own parts (`smelt-cmd/examples/hm_job.rs`, draws::layout_prog_opt 02d11ec + pds.rs + frag_block):
  VDM stream, vertex PDS code and data, shared block, push/colour blocks, records, tail, term and the PDS area are
  word-identical to HM1.

### 14.1 Whole HM1 input from our parts (assemble.rs, hm_assemble; offline)

- Correction: "every word is ours or an allocator input" held only for the blocks compared (hm_job, hm_full), not
  for the whole input. The whole input, built by `smelt-cmd/src/assemble.rs` from zeroed allocator buffers, differs
  from p6 in 12989 words (no TDM command).
- `gfxreach.py` (pointer walk from TA, 3D, geometry/fragment context and the VDM stream; now also the vertex fetch
  bindings and the 0xed entry's DOUTI block, state word 5 masked to 12 bits): every word it reaches outside the page-0
  buffers is equal in our input and p6. All 12989 differing words are unreached: vendor heaps 0xda00019000,
  0xda0001e000, 0xe00023a000, 0xe00023b000, most of 0xe000210000/0xe000246000/0xda0001a000/0xda00010000, the other 626
  0xed entries, 0x8000363000, 0xf000010000, 0xf04000fff0, the record page outside 0x20c00 and 0x20e00, unread data
  beyond our matrix, and the colour block.
- Validation on gfxown g0: the seven buffers the bisect found not needed (b1, b2, b4, h1) are all unreached. Limits of the
  method: page-0 buffers 0xda00000000 and 0xe000000000 are unreached but needed (b3, b5, b6), and t1 failed when the
  driver page-0 buffers were missing (not mapped). So the page-0 buffers stay an external input, whole.
  Not tested by any run: the HM1 unreached set is larger than w3's (the varying pair, 0xf000010000, 0xf04000fff0).

- **[meas] Phone, 2026-12-17 20:30 (user's yes):** hm_asm1 (a2k: unreached words zero, 0xf000010000 and 0xf04000fff0
  kept) and hm_asm2 (a2: those two zero too) both PASS 1024/1024, 5.0 and 3.4 ms, clean-up 0 errors, target hash
  4d4be851 = p6's. So every word gfxreach does not reach is not needed by this job. Limits: one job (HM1 pair, one
  draw, linear 32x32 RGBA8, rawtex), driver page-0 buffers kept whole (external input), fixed::NEEDED code kept.

### 14.2 State at handover 2026-12-17 (vertex placement, assembly, guarded run scripts)

Durable folder for the scratch files named here: `B=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17`.

**Works, and how it was checked**
- [meas] The whole HM1 input built from our parts (14.1): hm_asm1 and hm_asm2 PASS on the phone.
  - Builder: `smelt-cmd/src/pairjob.rs` (`PairJob::from_json`, `pair_job`) on top of `assemble.rs`; example `hm_assemble`.
  - Local test: `SMELT_HM_LOCAL=1 cargo test --offline --test hm_assemble_local`. It needs `$B/hmasm/local`
    (alloc.txt, page0.va, hm.json, expect.json) and checks the per-buffer diff counts against p6 (total 12989).
- [meas offline] `pvr/tools/reachdiff.py REF OURS`, a pointer walk built on gfxreach.py: 0 reached words differ between
  hm a2 and p6. Limit: page-0 buffers 0xda00000000 and 0xe000000000 are needed but not reached, so keep page 0 whole.
- [offline] Test `own_vertex_tex` (compiler/tests/vert/vp_tex.ll): our moves-only vertex program (pos in o0-3, uv in o4-5).
  Not yet run on the phone.

**Phone results 2026-12-17 20:51 (user's yes, rawtex)**
- [meas] fin_rgb_ours, fin_a_ours and fma2own PASS 1024/1024. These are the first phone runs of our compiler's
  per-pixel program (fin_*) and of write form 805360ea (fma2own).
- [meas] sepA and vbtex2 draw NOTHING: 0/1024, target untouched (0xa5a5a5a5), no fault, every fence under 5 ms.
  Logs: `$B/hmown/runs/sepA.txt` and `vb_rawtex_pm.txt`. So neither the vertex buffer address (import window) nor the
  missing PM page is the cause of the vb_32x32 failure. Those two candidates are withdrawn.

**Offline comparison: sep/A against k03full (passes), hm_asm2 and fin_rgb_ours (both pass)**
- Script: `$B/sep/cmp4.py $B`, which compares every page, flag and word. tri.cmd was compared separately.
- tri.cmd:
  - TA +0xa0 is 0 in sep/A, vbtex and vbtex2 (the sync word). Not a cause: rawtex overwrites it with its own sync
    address (sepA log line 51).
  - 3D +0x54/+0x1d0/+0x1e8 differ only by the PDS placement, which also differs between the passing inputs.
  - The target words are equal to the passing inputs (target 0x800036f000 in all of them).
- Words zeroed as unreached:
  - Only 5 words are zero in sep/A and non-zero in all three passing inputs.
  - 0xda0001f080..88: k03full's PDS block, which sep/A has 0x20 further on.
  - 0xe00024954c/50: leftover code after our vertex program, which gfxreach shows is not reached.
  - The fixed::NEEDED code that hm_asm2 keeps is otherwise present in sep/A, and the zeroed heaps match hm_asm2's,
    which passes. Not a cause.
- Programs (gfxreach): the per-pixel program at 0xe000249600..0x61c is the same reached range as in k03full. The
  vertex slot 0xe000249480 holds our 7-word vp_tex; k03full's vertex program there runs to 0x249568.
- Pages: sep/A alone has its texture at 0x8040000000 with flags 0x33. The three passing inputs have it at 0x8000370000
  (flags 0xa900000000000033 in k03full), and sep/A lacks 0x8000370000 and 0x8000374000.

**Ranked causes for "nothing drawn"**
1. The vertex stage of the assembled vb job. The job has never drawn in any form: with vp_tex (sepA, vbtex2), with the
   vendor wt program it has not run at all: vb_32x32 (phone_present) also used vp_tex, and job_32x32 has never run. A target that stays untouched
   with no fault fits primitives that are culled or clipped, or zero vertices. Unique to sep/A among the four inputs:
   vp_tex (6 outputs, uv in slots 4-5, w23 = 3), the vertex fetch layout (stride 0x20, binding size 0x60) and the vb
   VDM words. hm_asm2 also fetches vertices and passes, so fetching as such works.
2. Texture page and image state: address 0x8040000000 and flags 0x33, unlike every passing input. A wrong sample would
   still write pixels, so this ranks below 1.
3. Zeroed words and tri.cmd: ruled out above.

**The one next run:** sep/A with the vertex stage of hm_asm2 (HM's vertex program, its varying state words, its VDM
words), and the texture moved to 0x8000370000 as in the passing inputs. Build it with pairjob.rs, freeze it with
the recipe below, and run it. A PASS (texture visible) puts the cause in vp_tex or the vb vertex layout. A blank
picture puts it in the vb fragment/background state.

- Prepared offline (2026-12-17, **NOT YET RUN** on phone): Test (a) `$B/present_a/present_a.sh` (`present/rt_job_32x32` with vendor vertex program + texture at `0x8040000000` + PM meta page `0xfa00002000` flags `0x4000133`; `tri_va.bin` sha256 `cb72bb32…`, `expect.map` `a2eed7b4…`; `ptrcheck --strict-spm`, `pageclass`, host dry run `CLEANUP done, 0 errors`, and `exitstub` `0 2 1 1 1 1 4` all passed).
- [meas phone 21:47] Test (a) `present_a` ran once under the user's yes: clean run (`ios=0`, fault `0x0`, TA 3149 us, 3D 5 us, 6661 us total, `CLEANUP done, 0 errors`), **WRONG PICTURE** (exit 2, 0/1024, target untouched `HASH 63032dc5`). Rules out `vp_tex` and the vb vertex fetch layout: even `job_32x32` with the vendor vertex program draws nothing. Next single-change candidate: texture address `0x8040000000` (flags `0x33`) vs `0x8000370000` or the present job's remaining state (`present/rt_job_32x32` vs `k03full`/`fin_rgb_ours`).
- [meas offline] Passing `present/runs/p32` (`fill_32x32`) already used texture `0x8040000000`, ruling out `0x8040000000`. Comparing all passing textured runs (`fill_32x32`, `k03full`, `fin_rgb`, `fin_a`) against all four failing present runs (`vb_32x32`, `sepA`, `vbtex2`, `present_a`) shows `0xf000010000 +0x00` = `000c5b6d 00000000 00021000 00000080` in every passing run and zeroed in all four failing runs. Prepared offline (**NOT YET RUN**): Test (b) `$B/present_b/present_b.sh` = `present_a` with only those 3 non-zero words written (`tri_va.bin` sha256 `0359c551…`; `ptrcheck`, `pageclass`, host dry run, `exitstub` `0 2 1 1 1 1 4` all passed).
- [meas phone 21:59] Test (b) `present_b` ran once under the user's yes: clean run (`ios=0`, fault `0x0`, TA 239 us, 3D 1038 us, 5290 us total, `CLEANUP done, 0 errors`), **WRONG PICTURE** (exit 2, 0/1024, target untouched `HASH 63032dc5`). Rules out `0xf000010000 +0x00` as the sole cause; remaining difference vs passing `present/fill_32x32` is only the zeroed unreached/fixed ranges (`present/job_32x32.diff`) + `rt_job_32x32` PDS/USC changes (`0xda0001f090`, `0xe000249680`).
- [meas offline] Diff of passing `present/fill_32x32` vs `present_b` found `0xda0001dc88..94` (4 non-zero words of the varying/UV PDS block referenced by `0xed00000d10` word 3 = `0x1dc80`) zeroed in `present_a`/`present_b` (along with the rest of `job_32x32.diff`), plus `rawtex.c` vs `pvrpresent.rs` mapping differences (`0x800036f000` size `0x2000` vs `0x1000`, `0x8040000000` `flags 0x33` vs wrapped `0x1833`).
- Prepared offline (**NOT YET RUN**): Test (c) `$B/present_c/present_c.sh` (`present/fill_32x32` intact + `0xfa00002000` flags `0x4000133`; `tri_va.bin` sha256 `cd67109c…`, `expect.map` `a2eed7b4…`; `ptrcheck --strict-spm`, `pageclass` 26/26, host dry run `CLEANUP done, 0 errors`, `exitstub` `0 2 1 1 1 1 4`).
- [meas phone 22:13] Test (c) `present_c` **PASS** (exit 0, `ios=0`, TA 718 us, 3D 3 us, 3512 us total, `CLEANUP done, 0 errors`, 1024/1024, `HASH 3291e26c`, `written_outside=0`). Confirms `fill_32x32` + `PM_META` works through `rawtex` and isolates the `present_a`/`present_b` blank target to what `rt_job_32x32` zeroed/changed (`0xda0001dc88..94` and the other `job_32x32.diff` ranges).

**Shape B: stopped with 110 reached words differing**
- Capture: cap19 B_bgra8ld_mh_mr_32. Built with `examples/pass_assemble.rs DIR RUN OUT`, then compared with
  `reachdiff.py OUT/ref OUT/ours`.
- reachdiff.py prints only the first 40 lines; a copy without that limit is `$B/passasm6/reachdiff_all.py`.
- The full list is in `$B/passasm6/reachdiff.txt`.

| Group | Words | Cause |
|---|---|---|
| USC code | 71 (vertex 27, fragment 15, second background 15, background 14) | Programs not written at the capture's addresses. The Pipe's usc_* fields must become inputs taken from the capture. |
| PDS data | 12 (VDM shared 3, fragment 3, vertex 1, 0xed entry 2, backgrounds 1+1) | Program addresses 0x20 off from the capture's (the placement above); fragment DMA count 2 where the capture has 3. |
| PDS code | 4 (fragment 2, second background 2) | Same causes as PDS data. |
| DMA sources | 14 (VDM shared 7, fragment literals 4, background 2+1) | Shared data not put into DrawProg.shared; the fragment DMA lists are missing; background clear words were partly fixed by cd6391b, not re-diffed. |
| Image state at 0xf040011040 | 7 (second background, pr_bgnd) | Not built. Needs these 7 words plus the matching 0xf040011000 words. |
| State | 3 (TA +0x18 record 2, state block +0x14 entry 1) | Follow from the groups above. |

Next step for shape B: make the draw-program addresses and the 3 fragment DMA lists inputs of pass_job, then re-run.
Only the image-state group should remain.

Larger priority (count by another agent, 2026-12-17): 1,819 of the passes that use our two sampling shapes never touch
c1 or c2. So the single next thing to prove is the 3-target layout with a draw that writes only c0. The captures
`$B/capios` and `$B/capff2` (variants ff1 and ff2) are in exactly that layout.

Update (2026-12-17, Step 1):
- [meas offline] Shape B (`B_bgra8ld_mh_mr_32`) `pass_assemble` reached-word diff is now **0** (`$B/passasm7`, `reachdiff_all.py`): `passes.rs` (`build_with_pass`) now emits `P_BG_DESC` (`tile_mask_word`), `P_EOT_CODE` (when `dma2_dest.is_some()`), and `target_state + 0x40` on `LoadOp::Load`, and `pass_assemble.rs` feeds capture inputs (`state_record`, `lits`, `frag`/`shared` DMAs, runtime USC/PDS blocks).
- [meas offline] 3-target iOS c0-only layout (`c0` BGRA8 stored at tile offset 0, `c1` RGBA16F memoryless at 2, `c2` R32F memoryless at 1) verified word-for-word against `$B/capios` (`ff1_unpremul`, `ff2_cmpsel`), `$B/capff2` (`fv1..fv4`), and `$B/cap19` (`B_premul_32`) by `ios_3target_c0_only_against_captures` (`smelt/smelt-cmd/tests/passes.rs`) and `pvr/tools/attach.py check` (`capff2/out` 24/24, `capios/out` `ff1`/`ff2` 12/12).

**Guarded run-script recipe**

Examples: `$B/fma2own/fma2own.sh`, `$B/finown/fin_rgb/fin_rgb_ours.sh`, `$B/finown/fin_a/fin_a_ours.sh`,
`$B/vbtex2/vbtex2.sh`, `$B/sep/sepA.sh` (all five ran at 20:51; results above). Never start one without the user's go.

1. Checks before the phone lock. Each failure exits 5.
   - PHONE-STOP absent (exit 4 if present).
   - `bin/rawtex` sha256 equals the one in the script header.
   - `shasum -a 256 -c -s` of input.sha256 (tri.cmd, tri_va.bin) and of the expected-picture hash (expect.map or
     prediction.txt). Run it from the folder when the hash file holds relative paths.
   - The prediction word is still in prediction.txt.
   - The host dry run log shows `CLEANUP done, 0 errors`.
   - `python3 pvr/tools/pageclass.py NEW $B/hmasm/a2 $B/rawtex/k03full` is ok.
2. What pageclass.py checks:
   - A fixed-place page is one outside 0x8000300000..0x8100000000.
   - Every fixed-place page that both passing inputs have must be in NEW, with the flags of one of them.
   - Copy-path pages (flags 0x331 in the references) are exempt. No other exemption (decision 2026-12-17): fix the
     input instead. fma2own and finown had 0xda0001f000 and 0xf040011000 at 0x331; they were set to 0x333.
3. `phonelock.sh take NAME 90` (exit 3 if not taken), then exactly one run through `hmown/ownrun.sh`. iOS must be off:
   the log must show ios=0.
4. Exit codes after the run:

   | Exit | Meaning |
   |---|---|
   | 0 | ALLOK |
   | 2 | Run clean, only the picture wrong (log has `DONE, WRONG PICTURE`, `exit=1`, `RESULT after-invalidate FAIL`) |
   | 1 | Anything else: no log, iOS not off, a fault/STOP/FAILED line, a clean-up error, a fence over 5 ms, phone uptime went back |

   Exits 1 and 2 both write PHONE-STOP and release the lock.
5. Testing a script:
   - `sh -n`.
   - A copy whose phonelock, PHONE-STOP and `cd` lines point to stubs in `$B/exitstub`. Its stub ownrun.sh takes
     CASE=pass|pic|slow|fault|nolog|reboot.
   - Expected exits for those cases: 0 2 1 1 1 1, and 4 when PHONE-STOP is present.
6. rawtex takes `--expect` as ABGR. On a BGRA8 target (3D +0xf8 = 0x00182900) it swaps R and B before comparing.

Run 20:51: fma2own/fin_rgb/fin_a PASS, vbtex2 drew nothing. sha256 of each input's tri_va.bin (full hashes are in each folder's input.sha256):

| Input | tri_va.bin sha256 (prefix) |
|---|---|
| fma2own | a7125e0d… |
| fin_rgb ours | f7b1e76d… |
| fin_a ours | ec1fb9d5… |
| vbtex2 | fef88db7… |

## 15. Batch fh16 (2026-12-17 19:47-19:48, vendor captures, own GLSL only): 16-bit uniforms in a fragment program
`pvr/sh/genfh16.py` (captri6 from iw20, sha 593a1f7f), 3 fit + 1 blind, all PASS, iOS off. Rules frozen after the fit
in `SP/fh16b/rules.txt` (sha256 e80cd80f...6d28) before the blind run.
- PDS: the whole 32-bit word holding the half is DMA'd (f_ld16h and f_ld16u have the same PDS; f_hmul with two halves
  DMAs 2 words). Blind xf_ld16h (the word at byte 68): the PDS differs only in the DMA source address, +4 bytes
  (word +0x40 of the draw PDS data; the frozen rule had named +0x48/+0x4c: position wrong, change right).
- USC f_ld16h `float(u.s0.y) * 0.25`: `02068f27 00400808 80008500` (C = 4, word 2 bit 15 = bit 79), then
  `04949ba5 00404048 80010400` (A = 6 = table 0.25, B = 4 with bit 80 = high half, as cap8 H1), output, end.
  **Blind: xf_ld16h's USC equals f_ld16h's word for word** (as predicted: the DMA selects the word, bit 79/80 the half).
- u16 (f_ld16u): `4023e84a 00200820 80400010` (0x4a family) first, the first group with word 2 `80008502`, then
  `24949de7 8040000c` (A = 7, a literal 1/65536 in data).
- half * half (f_hmul): `021000c5 00000048 80039400` then `248489e5 00400808 80020400`.
- Open: what the first 3-word group writes (the multiply reads S4 itself with the high-half bit), the low half (never
  captured), and every form other than "uniform times a table constant". The compiler still refuses half uniforms
  and 16-bit integer loads in fragment programs: one shape is not enough for the general back end.

## 16. Batch vid4 (2026-12-17 20:21-20:22, vendor captures, own GLSL only): vertex id in integer and/compare/select
`pvr/sh/genvid.py` (captri6 593a1f7f, no vertex buffer, the centred triangle drawn from gl_VertexIndex alone). Fit
vid_sel, vid_u2f, vid_iid; blind xvid_sel; all pictures PASS. Rules frozen in `SP/vid4/rules.txt` (sha256 0bf9d591...).
- Fit: id & 1 = `0091b278 25960c80 9a008258`, id & 2 = `2095b378 25960984 9a008258`; selects `14acffab c0c00a00`,
  `1488beaf c0c00a08`; then `11102ef0 81846088`, `04802e2b 80400a18`, `0ca036ef c0c00a88`. u2f `4017c9ca 800b1800`
  (after `3463a378 a5962848`, the shift), i2f `4013c9ca 80010810`, instance id conversion `4007caca 80090810`.
- **Blind FAILED: P1 (xvid_sel = vid_sel word for word) and P1' (the two and groups unchanged) both failed.** The vendor keeps the source order
  (id & 2 first) and the words move: `2091b378 25960984 9a008258`, `0095b278 25960c80 9a008258`, selects `148cbfaf
  c0c00a08`, `1688feab c0c00a00`, last `0cb026ef c0c00a88`.
- Read afterwards (fit + blind, NOT proven, 4/4 after the fact): and word 1 = `25960c80` for K = 1, `25960984` for K = 2;
  word 0 bit 29 = K is 2; bit 18 = the second and group of the program (probably its destination register). The
  select words are not explained. Nothing of this is in the compiler; vertex_id stays refused.
- Group by group, matched by function (fitted on vid_sel + xvid_sel, no held-out test): and K=1 fit/blind differ only
  in bit 18, and K=2 likewise: bit 18 = the and is the program's second (its destination, probably). K = 1 vs 2: bit 42
  vs bits 8, 29, 34, 40 (K field and form bits not separated). Selects: bits 8 and 18 follow which and result they read,
  bits 21/25 (C field) and the last group's bit 12/20 (A field) follow source registers. No bit follows the compare
  sense: the vendor turns != with swapped arms into the same select. The exact vid_sel form does NOT serve the census
  shaders: their arms are uniforms, not vid_sel's literals, so the select source fields would differ.
- Prepared, not run: `pvr/sh/genvid2.py` (2 held-out runs: K = 4/8, arms from a push constant).
- Check of the vid4 field reading on the other integer captures (ir24, iw20, c23vs, cap13, cap22; 0x78 groups):
  "bit 18 = the and is not the first 0x78 group" holds in **33 of 67** groups (34 misses: r_and, r_or, r_shl, r_shr x2,
  r_xor, xr_and x2, xr_shru, xr_xor, w_shl, w_shr, xw_shr, i_idx2 x2, i_rg16, i_s16 x4, i_s32 x2, i_u16 x3, i_u16m x3,
  i_u32bf x3, i_u8m x3): **rejected**; bit 18 belongs to a register field that position alone does not give. The K
  bits, the select bits 8/18 and the A/C register bits cannot be checked there: no other capture has the and-literal
  form (word 2 `9a008258`) or these selects. genvid2 now makes vid_uarm the census shape with a computed picture.
- vid2 (20:30, both held out, pictures PASS). Q1 vid_k48 FAILED: the vendor folds (id*4) & 4 to id & 1, the program
  equals vid_sel word for word, no shift group; the K field stays unseparated. Q2 vid_uarm (census shape, uniform
  arms) RIGHT: both and groups equal vid_sel's (2/2). Its selects differ from vid_sel only in the arm source (A field
  42 -> 4 = S4 and bits 11, 12, 14, 15, 19, 21, 28 / 20); the last group A 3 -> 11. Still open: how the second arm and
  its negation are encoded, the uniform register mapping, the K field. The compiler takes the mask route instead
  (BACKEND-NOTES), so these fields are not needed now.

## 15. Present blank-drawing root cause (2026-12-17, fixed in `present_job_local.rs` + `gfxreach.py`)

- Root cause of the 0/1024 blank target across `vb_32x32`, `sepA`, `vb_rawtex_pm`, `present_a`, and `present_b`: `present_job_local.rs` copied only 1 word (`0xda0001dc80`) instead of the full 6-word per-pixel DOUTI block (`0xda0001dc80..0xda0001dc94`: 4 iterator descriptor words for W + UV padded to 4 words, followed by 2 `DOUT.I` PDS code words ending with `end` bit 26). Because the W iterator issue is non-last (`dest=0, last=0`), word 1 at `0xda0001dc84` is `0`, so `gfxreach.py`'s `pds_prog` stopped early on `x == 0` and marked only 1 word, causing `reachdiff.py` to report `0 reached words differ`.
- Phone proof (`PHONE-RUNS.md` 22:23):
  - `bisect_1` (`present_b` + the 4 tail words `0xda0001dc88..94` restored): **PASS 1024/1024** (`HASH 3291e26c`, TA 18 us, 3D 9 us, fault 0x0).
  - `bisect_2` (`present_c` with ONLY `0xda0001dc88..94` zeroed): **0/1024** untouched (`HASH 63032dc5`) + 58952 us 3D fence (`STOP` rule > 5 ms HWR; `PHONE-STOP` left in place, clean recovery).
- `sepA` failed for the exact same reason (word `+8..+0x14` zeroed at `0xda0001dc80`). Note: `bisect_1` kept `0xf000010000 +0x00` from `present_b`; because `PHONE-STOP` triggered on `bisect_2`, `present_a + dc88..94` was not separately tested, so whether `0xf000010000 +0x00` is optional on hardware remains untested.
- Fixes: `pvr/tools/gfxreach.py` now parses `0xed` word 3 via `douti_block` (marking `(e[2] >> 22) & 0x1f` x 4 data words plus PDS code through `DOUT.I` `end`), catching all 4 zeroed words between `present_c` and `present_b`; `smelt/smelt-cmd/tests/present_job_local.rs` now copies all 6 words of `0xda0001dc80` and passes `reachdiff.py` (`0 reached words differ`) at both `32x32` and `780x1740`.

## pm4: the iOS 3-target pass words from our rules (2026-12-18, offline)
`smelt-cmd` passes.rs gains `eot_desc_word` (0xda0001d784: tile-mask high half, low half max(tile-mask low, 2 x live
attachments) [fit 198/200 over cap6/10/14/19/21/capios/capff2; refused: no live attachment (l02), R32F-first 3 targets
(u03)]), `prbg_code` (0xda0001d800 `f0001000 f4001812` from the PDS encoder, with 2+ live attachments), `ed_word2`
(0xed entry bit 27 with 2+ attachments [fit cap19/cap21 log 31/31, capios/capff2 8/8; some va one-target runs set it
too]) and `second_dma_word` (bit 2 only with a LOAD). Test `tests/pass_words_caps.rs` checks them against capios, capff2,
pm2 and pm3 (read from $PVRSP). build_with_pass now writes the prbg descriptor 0xda0001d780 with `eot_desc_word`.
- `$B/ios3pm/pm4` (mk_pm4.py, pm4.sh): pm3's words now from our code, apart from the three USC programs at 0xe000249280
  (12), 0xe000249300 (18), 0xe000249380 (7), still from captures ff1_unpremul / B_lin_32: the group fields of the clear
  program (bits 4/14/16/21/23/24/25) did not give one rule over the A/B/D shapes, and the tile-write pair 8012462a 8017f2aa
  is outside `tile_write`.
- pm4 differs from pm3 in 8 words, all from the LOAD rule pm3 copied from B_lin_32 (c0 LOAD) into this CLEAR pass:
  0x80003971e0 04003104 -> 04003100 and the c0 image-state copy at 0xf040031040 (7 words) removed. The CLEAR captures
  (cap19 B_clear_32, capios ff1) have 04001100 and hold c1's RGBA16F state (and c2's R32F state at +0x80) there instead;
  pm4 leaves those zero (c1/c2 memoryless; open whether the hardware reads them). tri_va.bin is not pm3's: a phone run
  is needed. Checks: host dry run CLEANUP done, 0 errors; ptrcheck --strict-spm --spm-alloc 0x80003b8000:0x4000 ok;
  pageclass 26 pages ok; sh -n pm4.sh. NOT run.

## 2026-12-18: `passes::ios_pass` (iOS integration step b)

`smelt_cmd::passes::ios_pass(w, h, linear, spm, clear_bgra8, draws, &IosPlaces, &IosInputs) -> Vec<IosBlock>` builds
the pass proven by pm2/pm4 (c0 BGRA8 clear+store, c1 RGBA16F, c2 R32F memoryless; draw ISPA bit 25 blend). Each block
is tagged `Ours` (tile mask, prbg descriptor + code, clear values, both bg DMAs + USC word, second DMA word,
partial-render program, 0xed bit 27, ISPA), `Compiler` (program words handed in, e.g. `isel::premul_over`'s write word)
or `Input` (`IosInputs`: clear program 12, second-background 18, DOUT U 7 words, still from captures, never in git).
`IosPlaces::rawtex_pm4()` holds the rawtex job's places. tests/ios_pass_pm4.rs: 14 blocks, all 31 of our words equal
$PVRSP/ios3pm/pm4/tri_va.bin. Not built: vertex buffer, constants, texture state (the job's own). 32x32 only.

## 2026-12-18: ios_pass at any measured size

`passes::ios_pass` no longer refuses sizes other than 32x32. Only the partial-render store program depends on the
size; the other words we build were already identical at 32/64/128/100x36 (cap19, cap21 pass chains, 0 wrong).
New SPM word bits (`spm_words`), fit: address bit 26 -> high word bit 9 (cap21 B_lin, C_lin, A_lin 1080x2410);
bit 27 -> low word bit 0 for the size (cap21 B_lin, C_lin, B_opt, A_lin 1080x2410) and the address (B_opt_1080x2410).
Size bit 26 (padded area x tile words = 2^26, e.g. iOS layout at 2048x2048 padded) and bits above 27 stay refused.
Test `ios_pass_sizes_against_captures`: shape B (iOS formats) at 32, 64, 128, 100x36, 780x1740, 1080x2410 optimal and
32, 100x36, 1080x2410 linear, word for word. cap21 B/C 1080x2410 pass chains, refused before, now 3110/3110.
