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
