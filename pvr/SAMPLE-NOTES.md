# Fragment sample group: register fields (batch cap20), 2026-12-17

Tags as in FLT-NOTES. Builds on TEXTURE-NOTES 13.5-13.6 (texture agent). Vendor bytes stay in the scratchpad.

## 1. Offline (cap4, cap6, cap9, flt3 texture runs; `tools/sampdec.py` printout)
28 distinct sample groups over about 110 programs. 48 of them are `3010703e c2400068` (rgba, both coordinates DMA'd to
shared registers). Read from the printed words, before any capture [fit, not tested]:
- Channel count in word 0 bits 13 and 29: .r `1010503e` (both clear), .rg `1010703e` (13), rgba `3010703e`
  (13 + 29). This is a candidate only: three textures give `1450503e`/`0071a93e`/`3014d03e`, so other bits also move with the layout.
- Coordinate straight from an iterator: 1-word `b388303e` (varying) / `b3a8203e` (gl_FragCoord); a swapped .yx
  varying gives `a388b03e` (bit 28 and bit 15 differ). In flt3 the texture-in-branch programs give `338c303e d2400020`
  and `33ac203e d2400020` (coordinate computed, then the sample).
- The offline data cannot separate the open bits (word 0 7, 8-15, 19-21, 26-29; word 1 4-11): each run changed several
  things at once. Hence cap20.

## 2. Batch cap20 (`pvr/tools/sample_gen.py SP/cap20`)
51 runs: 35 fit, 16 blind. `sh/runcap.py --list` reports 0 problems for both. captri9 (SP/cap9/push), vadump_gfx.
One change at a time from `o = texture(s, v0.xy)`, where v0 is a varying that is the same at every vertex:
- coordinate from a varying (xy, zw, yx, location 1), from temps (fmad, add), from a uniform, from a literal, from
  gl_FragCoord;
- channels r, g, a, rg, ba, rgb, wzyx, rg into the middle of the output;
- two samples (add, mix), two textures with separate and with shared samplers, the second texture alone, reversed order;
- result times a varying, times a uniform; saturate alone (on a varying, on a uniform), after a multiply, on a sample;
- bias, lod, offset (2 values), bias+offset.
Each blind run combines two of the fit changes. predictions.json (sampdec.py rules S1-S3 and the channel words) is
hashed before the run. Not possible with captri9: 3 and 4 textures (tex2 is the maximum). This needs a captri change
(captri3 belongs to another agent).
The iOS list of sample forms was not yet in IOS-SHADER-NEEDS.md when this was written. The batch puts the
#1/#4/#9/#15 forms (2D sample of a varying with bias and offset) among the first runs.

Run (when the phone is free): `phonelock.sh take cap20`, `sh/runcap.py SP/cap20/fit --phone /data/local/tmp/pvrcap20_fit`,
then `blind`, then `phonelock.sh release cap20`. The run was held back at 06:55 by a PHONE-STOP from the rawtex agent; it ran at 18:26 (section 3).

## 3. Run and decode (2026-12-17 18:26, 51 of 51 runs, no device stop)
Six pictures differ from the generator's expected word: c_uni, mul_uni, sat_uni, sat_mul, B_tmp_mulu, B_t2s_mulu. These
are all the push-constant (uniform) forms, so the expected model of the push colour is the likely cause. This is data
and does not change the programs. Tool: `pvr/tools/sample.py` (table / decode / freeze / blind). The iOS census
(IOS-SHADER-NEEDS) puts "2D texture sample with bias/lod/offset" at 40.3 % of binds, so bias, lod and offset come first below.

### 3.1 What the sample group encodes, and what it does not [fit, 35 runs]
| Question | Answer |
|---|---|
| varying location / components of the coordinate (v0.xy, v0.zw, v0.yx, v1.xy) | **not in the sample group**: all four give `b388303e`. The PDS iterator (DOUTI) chooses them |
| texture binding (binding 1 alone) | **not in the group** (`b388303e`). The descriptor DMA chooses it |
| coordinate in temps (fmad, add, other components) | one form `a388b03e` for all three. Computed coordinates always land in the same temps |
| coordinate from a uniform / literal | `3010703e c2400068` (both are DMA'd to shared registers) |
| gl_FragCoord | `b3a8203e` |
| bias vs textureLod | word 1 **bit 25**: 0 = bias (`c0400808`), 1 = lod (`c2400808`) |
| textureOffset | 3 words, word 2 `800c8100`. Word 0 `33a8303e`, word 1 `42400008` (bit 31 clear); with bias `3028303e 40400808` |
| second sample in a program | word 1 **bit 15** (S2 confirmed) |
| second sample reads the second texture | word 0 **bits 11 and 14** set (`278ce83e` vs `278ca03e` for the same texture); separate and shared sampler give the same words |
| channels / what the result feeds | word 0 and word 1 bits 0-7 change with the channels used and with the consumer (r `1388103e c2400029`, rg `1388303e c2400009`, rgb `3388103e c2400028`, g `93c9303e`, a/ba `b388303e`, `* varying` `37c8303e c2400021`, `* uniform` / saturate `3388303e c2400020`). **Not separated into fields** |

### 3.2 Blind (frozen in `SP/cap20/frozen.json`, sha256 `bbbf4150...`, scored once)
Rule: "the sample group of the fit form that the blind change touches the most".
- Byte for byte: **8 of 16**.
- Decoded fields (texture index, second sample, bias/lod, offset): **12 of 16**.
- Right: rg from zw, ba in the middle, lod .ba, offset on zw, saturate on yx, saturate of sample times varying, two
  textures times uniform, .a from location 1.
- Wrong, where combinations interact:
  - a temp coordinate with bias or offset;
  - .r from a uniform (`1010503e`, as in TEXTURE-NOTES);
  - the reversed mix (the two samples swap words);
  - .g times varying;
  - .b of texture 2;
  - temp times uniform;
  - gl_FragCoord with rgb.
- Post hoc candidate (seen after scoring, not tested): a temp coordinate clears word 0 bit 28 and sets bit 15
  (`3008303e` -> `2008b03e`, `33a8303e` -> `2389b03e`).

### 3.3 What a compiler can emit today
- Coordinate straight from a varying (any location or components, chosen in the PDS): `b388303e` for rgba / ba / a,
  `1388303e c2400009` for rg.
- textureLod `3008303e c2400808`; bias sets word 1 bit 25 to 0.
- textureOffset `33a8303e 42400008 800c8100` (offset value outside the group, TEXTURE-NOTES).
- Two samples of two textures: `338b303e c2400000` + `278ce83e c2408001`.
- Saturate after a sample: `3388303e c2400020`.
All of these are form copies plus the decoded bits (texture index, second sample, lod/bias, offset). Measured blind:
8/16 byte for byte. Not possible yet: the channel/consumer bits in general, a temp coordinate combined with
bias or offset, 3 and 4 textures (captri9 limit).

## 4. Canonical forms for the compiler (cap23, 2026-12-17 18:39, 33 of 33 runs; 3 times-uniform pictures differ from the generator expect = data)
Generator `pvr/tools/sample2_gen.py`, captri copy `pvr/captri10.c` (= captri9 + `ntex=3|4`), analysis `pvr/tools/sample.py
freeze23/blind23`, encoder `compiler/src/sample.rs` (`sample::encode(&Form) -> Result<Sample, String>`).
- **iOS offset flag** (checked locally on ~/idroid-m0/run1 with a scratch build of the census example): the offset
  argument is a null constant, i.e. (0, 0), in 163 of 163 functions that have one (4 have none). On the GPU,
  `textureOffset(.., ivec2(0))` gives **the plain form byte for byte** (o0 = b_none, o0_b_u = b_u, lo0_k = l_k).
- **PDS side** (sampdec pds_ctx on cap23): the descriptor pair is DMA'd from the descriptor page (0x8000020c00) at
  offset **8 x binding** to **shared 0**, 2 words per texture (4 / 6 / 8 words for 2 / 3 / 4 textures); the constants
  DMA follows at shared 2 x textures (+2 when a uniform is read). Sampling binding 1, 2 or 3 alone gives the group of
  binding 0. The coordinate varying is chosen by the PDS iterator (cap20: any location or components, same group).
- **Sample group rules** [fit cap23 17/17, blind 9/10, scored once (`SP/cap23/frozen.json` sha256 `e5a8fae1...`)]:
  | Field | Bits |
  |---|---|
  | base (bias/LOD from a shared register) | `3008303e c04000xx` |
  | explicit LOD vs bias | word 1 bit 25 (1 = LOD) |
  | shared slot of the bias/LOD value | word 1 bits 8-11 (8 literal alone, 1 uniform alone, 9 literal when uniforms are also loaded) |
  | bias/LOD from a varying | 3 words: word 0 bits 24-25 set, word 1 bit 31 clear, word 2 `800c1100` |
  | computed coordinate | word 0 bit 28 clear, bit 15 set |
  | consumer | word 1 bits 0-7: 0x08 output, 0x20 times a uniform/literal, 0x21 times a varying (+ word 0 bits 22, 26) |
  | plain sample of a varying to the output | 1 word `b388303e` |
  The blind miss: B_t4_mu, a 4-texture form (the LOD slot moved to 9 because a uniform was loaded too). The rule for
  "which slot" depends on the PDS constant layout, so the caller passes the slot.
- **Several textures**: 2, 3 and 4 textures have their own group words (2nd/3rd/4th samples, `..be` low byte from the 3rd);
  separate and shared samplers give identical words. Recorded, not encoded (refused by sample.rs).
- **Output groups after the sample**: times varying / uniform / literal follow as 4 output groups
  (b_u_mv, b_u_mu, b_u_mk). Their words are the fragment output forms of ISA-FRAG-NOTES. sample.rs covers only the
  sample group: it sets the consumer bits, and the output groups come from the fragment backend.
- `compiler/src/sample.rs` tests: fit 17/17 and held out (cap23 blind runs) 8/8 **word for word**, read from the
  captures in the scratchpad at test time (no vendor bytes in the repo). Descriptor DMA per binding and refusals by
  name are also tested. Refused: more than one texture, a non-zero offset, a plain sample with a computed coordinate
  or another consumer, and a LOD slot above 15.

### 4.1 Share of iOS binds (IOS-SHADER-NEEDS census categories)
| iOS form | binds | encodable by sample.rs |
|---|---|---|
| sample offset (0,0), D2, lod bias, coord from a varying | 33.9 % | yes (bias from a uniform, literal or varying) |
| ... lod level, computed coord | 5.0 % | yes (the caller computes into the coordinate temps) |
| ... lod level, coord from a varying | 4.2 % | yes |
| ... lod bias, computed coord | 2.5 % | yes |
| ... lod bias const, coord from a varying / computed | 1.1 % / 0.6 % | yes |
These are "any refusal" shares, so they overlap, and pipelines with 2 or more textures are among them. The sample group
covers these categories when the shader samples one texture; multi-texture pipelines stay refused.

### 4.2 Recheck after the 18:41:38 overwrite of SP/cap23 by another agent
Another agent wrote into SP/cap23 at 18:41:38 (blind/jobs.txt, blind/spec.json, and its own top-level files).
- The blind captures (blind/out, last file 18:40:36) and fit captures (18:40:17) predate it.
- `freeze23` reads only fit/out and the predictions written in sample.py. `blind23` reads frozen.json and blind/out.
  Neither reads jobs.txt or spec.json.
- Regenerating with `sample2_gen.py` into a new folder gives byte-identical fit jobs, spec and predictions. The blind
  predictions keep their sha256. The 10 blind run lines in blind/runs.txt carry exactly the regenerated arguments.
- The frozen t3/t4 words still equal the fit captures. A rescore (without touching blind_score.txt) gives the same
  **9/10. The score still counts as blind.**
- The overwritten blind/jobs.txt and spec.json are kept in SP/cap23/overwritten_1841; ours are restored. The durable
  copy had taken the overwritten versions at 18:43 and was resynced.

### 4.3 Several textures (`sample::encode_multi`)
Proven shape only: n explicit-LOD samples (literal 0.0) of bindings 0..n-1, the same varying coordinate, results summed.
Each sample has its own words. Word 1 bits 8-11 (the LOD slot) are 9 / 0 / 1 for n = 2 / 3 / 4 without a uniform, and 9
for n = 4 with a uniform loaded. That is **not derivable** from the PDS constant offsets seen (6 / 8 / 10 words), so
it is not derived. Tests: fit 5/5 (t2, t3, t4, t4_sh, B_t4_mu: the blind miss, used after scoring as fit), held out
1/1 (B_t3_sh). Other counts, and n = 2 or 3 with a uniform: refused.

## 5. For lowering: how to call `sample::encode` and what to supply around it
1. **Map an AIR texture call to a `Form`.**
   - `coord`: `Varying` when `cx.from_varying(coord)`, else `Computed`.
   - `lod`: `None` for a plain sample (also when the offset argument is the null constant).
   - LOD bias/level from a function constant, literal or uniform: `Bias{slot}` / `Level{slot}`. The slot is 8 for a
     lone literal and 1 for a lone uniform (cap23); it follows the PDS constant layout, so pass the slot your layout
     gives and expect only these values to be proven.
   - LOD from a varying: `BiasVarying` / `LevelVarying`.
   - `use_`: from the single user of the result.
   - `textures`: the number sampled in the function. More than one goes through `encode_multi` or is refused.
   - `offset`: the constant offset ((0,0) for null). `binding`: the texture parameter's binding.
2. **PDS** (`Sample::desc`): DMA 2 words from descriptor page + `src_off` to shared 0. Constants come after them.
3. **Program around the sample group** (cap23 fit programs, in order):
   - the varying-iteration start group (`a011804c` with a varying coordinate; `a011124c` with a computed one; the
     varying module's job);
   - **computed coordinate only**: the ALU groups that write the coordinate temps before the sample (in l_t_u two
     fmad-form groups `16289e0d 80480808`, `16e89e1d 80480808` for `v0.xy*0.5+0.25`, i.e. the ISA-FRAG float form
     with dst = the coordinate temps);
   - the sample group;
   - **use_ = Output**: nothing between the sample and `800101dc`; the result goes out through the tile write;
   - **use_ = MulUniform / MulVarying**: 4 output groups, one per channel (ISA-FRAG convert/slot form), multiplying
     the sample result by the uniform (b_u_mu: `84001685`, `044016c5 00400808 80000500`, ...) or the literal (b_u_mk:
     `94089e85`, ...) or the varying (b_u_mv);
   - then `800101dc`, `0000029c 8004|8010 0000`, the tile-write group (`8012686a` / `805260ea`, TEXTURE-NOTES 13.5)
     and the end group `8000031c`.
   The words around the sample are recorded here; their fields belong to the fragment backend (ISA-FRAG-NOTES).

## 6. Batch lod13: the 020335d65f shape (SP/lod13, tools/lod13_gen.py, captri12; run 2026-12-17 18:58-18:59, no stop)
Our own shader: 1-13 textureLod samples of one 4x4 texture, the first straight from a varying and the rest at computed
coordinates (v0.xy*0.5 + k), unequal weights, o0 BGRA8 + o1 RGBA16F (weights reversed). 14 runs, 3 blind.
- Pictures: fit 11/11, blind 3/3 (expected words hashed before capture, commit of tools/lod13_gen.py).
- [meas] The main program is the third segment (page +0x100 after the 13- and 4-group ones). n1 10 groups, n2 25,
  n4 49, n8 91, n13 94 (n13 with one output: one segment of 95 groups, a different layout, not read yet).
- [meas] Order: the samples come in source order; each computed coordinate (2 groups) sits right before its sample.
  For n <= 8 every sample is issued before the first consumer group (n4: samples at groups 1, 6, 9, 12, first fma at 13),
  so up to 8 results are outstanding. n13: 10 samples back to back (groups 1-30), then 3 more interleaved with the
  sums (40, 46, 61): the vendor keeps at most about 10 outstanding [fit, 1 run + blind B_n13r the same shape].
- [meas] Sample word 1 varies only in bits 0-5, 16-17, 26 and 29 with the sample's position, and in bits 8-11 with the
  LOD source (0x800 literal, 0x100 uniform), as in section 1. Bits 0-5/16-17/26/29 are the result register [guess:
  not yet tied to the reading groups]. No separate wait group appears before the first consumer [meas]; how the
  consumer waits is not decoded.
- [meas] Two outputs end with the two groups `..1c`/`..dc` (marks), as in a single output; the RGBA16F write form is
  not decoded.
- Not proven, so sample.rs is not extended: the result register field and the wait. Next: one-change pairs (same n,
  sample k moved) to tie word 1 bits to the reading group's source field.

### 6.1 Correction and first offline decode (2026-12-17, lod13 dumps only)
- **Outstanding, corrected [meas]:** samples issued before the first consumer group: n4 4 (groups 1-12, first fma
  13), n8 6 (groups 1-18, consumer 19; samples 7-8 at 25 and 31 among the sums), n13 10 (groups 1-30, consumer 34;
  the rest at 40, 46, 61). "Up to 8" in section 6 was wrong. The vendor issued 6 of 8 early but 10 of 13, so the count
  is the scheduler's choice for this program, not a limit seen in the data: no capture shows a cap.
- **Consumers in n4 [meas]:** groups 13-28 are the 16 products (4 samples x 4 channels). With the ISA-FRAG 3.3 slot
  bits, (A, B) runs over exactly {2..5} x {4..7}, and word 1 bits 0 and 4 change with them. So the 3-bit slot fields
  are only part of the register number here; the sample word 1 bits (0-5, 15-17, 26, 29) cannot yet be tied to them
  [open]. Nothing goes into sample.rs.
- **Wait [open]:** no group between the last sample and the first consumer, and the consumers of sample results have
  no bit that the coordinate groups (ALU results) lack in the bits read so far. Not ruled out: (a) hardware interlock
  on the register, (b) a bit in the sample group (word 0 high bits differ: 34../24../30../20..), (c) a bit in the
  consumer word 1 (bit 18 is set in n8/n13 consumers, not in n4). Our compiler must copy a seen whole-program shape
  until this is separated.

### 6.2 Batch pairs (SP/pairs, tools/pair_gen.py, 18 runs incl. 4 blind; run 19:02-19:03, no stop)
- Pictures: 18/18 within tol 2 once the push colour is taken as captri's default (1, 0, 0, 1): the generator had
  assumed K, so the hashed expected words were wrong for every run that reads p.c. That is a generator error, not a
  GPU result; no blind score is claimed.
- [meas] w1, w2, w4, w8: the vendor moved the uniform-only ALU chain into the per-draw program (second segment), so the
  main programs are identical and the distance test did not happen. A future test needs ALU groups that depend on a
  varying.
- [meas] Sample consumer vs ALU control: in w0 the four groups after the sample are bit for bit the groups that read a
  varying in c_var, except the last consumer group's word 1 **bit 9** (0x0a19 vs 0x0819). That bit is set on the last
  ALU group of every program with a sample here and in lod13 (n4 group 44), and clear in c_var. [fit, guess: "sample
  results in use / end" flag; not separated from interlock]. No other wait bit was seen: the result is read like an
  input register, so the hardware interlock or a sample-side mechanism is the remaining explanation.
- [meas] r_sum and r_sum_sw compile to identical programs (the vendor reorders), so swapping in source says nothing.
- Seen-to-work encoding to copy (simple order): prologue group, sample group(s) back to back, then the same consumer
  groups as for a varying, with word 1 bit 9 on the last ALU group, then the end groups. Copy whole programs of this
  shape; do not schedule across samples.

### 6.3 Batch regs (SP/regs, tools/regs_gen.py, 8 runs agreed with a180a67ee73be1ea0; 19:07, no stop)
Pictures 8/8 as predicted (hash committed before the run). Main program = third segment. [meas, offline reading]
- Sample word 1 bits 0-5 differ per run and per sample and look like the destination: a1/a2/a4 (results only
  written) 0x08, a3/a8 (one sample, then ALU) 0x20, a6 s0/s1/s2 = 0x06/0x07/0x1f, L4 = 0x05/0x15/0x07/0x06 [guess:
  destination register; the unit (1 or 4 registers) not tied yet].
- The c0 write when a sample goes straight out: group `0000029c 80xx0000` after the `..dc` mark, with word 1 byte 2 =
  0x04 (a1, a2), 0x10 (a4), 0x20 (a6) [meas]; a2 (c1 = s0) has the same write group with one ALU group before it.
- Decode of the source fields is shared with a180a67ee73be1ea0 (output writes) and a8f0e907a6d33f129 (temps); no
  rule in sample.rs until one field is tied on both sides.
- **Correction (a180a67ee73be1ea0, offline):** word 1 bits 0-5 are NOT the destination (a4: both samples 0x08, read
  as B 0-3 and B 4-7; lod13 n2 both 0x00). ALU source B (bits 22, 32, 38 + 8 x bit 50) indexes the sample results in
  blocks of 4, block order = sample issue order (n1, n1c, n2, n2sw; n8 up to B15). Write source: c0 from s0 `8012486a`,
  from s1 `8012c02a` (bits 11/15 candidate block field, one pair only) [guess].
- Running-sum shortcut (one fixed sample register): not buildable now. The late samples in n8/n13 carry different word 1
  codes, and the weights sit in registers loaded outside the program (n4 B 4..7), whose upload is not decoded.

### 6.4 Batch chain (SP/chain, tools/chain_gen.py, 4 runs, 19:10, no stop): pictures 4/4 as predicted
- last3 / last4: the vendor drops the unused samples; one sample (word 1 `c2400908`) written straight to c0 with
  the same write group as a1 (`805240ea` family). Does not separate the write-source field (a180a67ee73be1ea0's ask).
- chain3 / chain6 [meas]: the dependent chain gives the simple order: 2 coordinate groups (reading the previous
  result as B 0-1 or 4-5), the sample, then 4 fma groups that add it to the running sum (A = weight register 0-7,
  B = the result's block, C = the sum). Each later sample's result is read as B 0-3 or B 4-7, alternating, and the
  block alternates with the sample's word 0 (bit 26 set -> read as B 0-3 in chain6 groups 7, 25; clear -> B 4-7 in 18,
  32; the first sample is the exception, bit 26 clear and read as B 0-1) [fit, 1 program; needs one more bit].
- So the shortcut shape exists in a capture (chain6: 6 samples, 2 result blocks reused, running sum in 4
  registers). Generator in sample.rs: not written yet; it needs the per-step words of chain6 as the template and the
  weight registers from draws::layout_prog.

### 6.5 Batch chain2 and the chain generator (SP/chain2, 2 runs, 19:12, no stop; pictures 2/2 as predicted)
- chainu6 / chainu13: dependent chains of 6 and 13 samples, one BGRA8 output, dependency factor read from the push
  constant y (= 0 in captri's default push), so each sample is effectively independent: coordinate = offset + 0 * prev,
  and 0 * a finite texel adds nothing. 44 and 93 groups.
- The literals: one block holding, in first-use order, the offsets and weights that are not hardware constants (0.125
  comes from the constant table).
- compiler/src/sample.rs `chain_from` / `chain_lits`: the captured program (read from the capture at run time, never
  stored) plus a new literal block for any weights and any offsets that sit in literal slots. Refused: an offset that the
  template holds as a hardware constant, or two roles sharing one slot with new different values. Test
  `chain_template_literals`: the same values give the captured block word for word (N = 6, 13); new weights change only
  their N slots.
- a180a67ee73be1ea0 (INTR-NOTES 8), later withdrawn by it (chain6 sample 2 contradicts): bit 26 = block 4 vs 0 (no first-sample
  exception); weight field A = bits 6, 12, 20, 19, 29, 28 [fit on counts].
- Open: offsets that the template takes from the constant table (choose template values off the table to free them);
  a different N needs its own captured template.

### 6.6 chainu13 as role + fields (offline; A = bits 6,12,20,19,29,28, B = 22,32,38,50, C = 14,21,25,37, D = 4,16,24)
[meas, one program] Groups 0 prologue; then per step k >= 1 (7 groups):
- 2 coordinate fmas: A = 2 (the push-y register), B = 0 / 1 (previous result x, y), C = the offset: 7 (literal
  register), 2 / 6 (with word 0 bit 27 set), 9 (3-word form, word 2 `80008400/8600/8608`: hardware constant 0.125);
  D = 4 / 5.
- the sample group: word 1 cycles through three forms `c2400920`, `c2408900`, `c26009xx` (three result blocks in
  rotation, not two); word 0 varies with the coordinate temps.
- 4 sum fmas into the running sum: A = the weight register (8, 9, 11, 12, 13, 15, 16, ..., 22: one per weight, rising),
  B = 0..3 (channel), C/D = (0,0) (1,1) (7,7) (6,6): the 4 sum registers; two fixed word templates
  (`04040729 80400818`, `04000609 80400808`), last one with word 1 bit 9 on every other step.
- Not following the pattern (open): step 1 (groups 7-14: 8 sum groups, both s0 and s1 summed), the last step (81-89:
  different templates, A = 0/1), the three-way sample rotation's word 0 bits, and the offset-kind bits (27 and the
  3-word form). Tail: `800101dc 8013686a 8000031c`.
- Next: emit this description in a loop and compare all 44 + 93 groups word for word; offsets then always from literal
  registers (template choice C = literal), which needs one capture with 13 distinct non-table offsets.

### 6.7 Field-built 13-sample program (tools/chain_emit.py) and batch chain3 (19:16, 1 run, no stop, picture PASS)
chaind13: 13 distinct literal offsets and weights, none in the hardware constant table.
- Register rule [fit on chaind13]: literals sit from shared register 7 up, in the order u1 v1 u2 v2 w1 w0, then
  u_k v_k w_(k-1) for k = 3..12, then w12. Weight field A = bits 6, 12, 20, 19, 29, 28; offset field C = bits 14, 21,
  25, 27, 37, 39 (6 bits, 0-63); B = 22, 32, 38, 50; D = 4, 16, 24.
- Roles: prologue; sample 0; coord 1x/1y; sample 1; coord 2x/2y (3-word form); 8 sums of s1 and s0; sample 2; then per
  k = 3..12: coord kx/ky, 4 sums of s_(k-1) (word 1 bit 9 on the 4th when k-1 is even), sample k; special sums for
  s11 and s12; end. Sample groups are fixed per position (period 6 from k = 3; the three result blocks).
- Score, field-built emit vs capture, word for word:
  - chaind13 (rules made from it): 92/93; miss: group 86 (1-word sum of s12, its A bits differ from the 2-word layout).
  - chainu13 (not used for the rules): 21/93 word for word; with A/C masked 85/93. The 72 A/C misses come from the
    vendor's literal layout, which drops duplicate values and uses the hardware constant 0.125 (3-word constant form) in
    7 coordinate groups; plus group 86. Our generator always places every offset as a literal, so this is expected.
  - chainu6: a different schedule for N = 6 (the vendor interleaves s0/s1 sums later); the N = 13 description does
    not cover it (3/44). N = 6 needs its own description, or N <= 13 is emitted as 13 with zero weights [guess].
- Still copied rather than computed: the group templates per role (single groups with fields cleared, in the tool),
  the per-position sample words, the special sums for the first and last two samples, group 86.

### 6.8 sample.rs `chain_program(13)` / `chain13_literals` (field-built, no capture read)
- Group 86 solved: the 1-word group uses the same A bits (6, 12, 20, 19, 29, 28) on template `8c004601`; it gives
  chaind13's `9c085641` (A = 43) and chainu13's `ac105601` (A = 22).
- Fit: chaind13 93/93 word for word (test `chain13_word_for_word`). Held out: chainu13 85/93 with A and C masked
  before the group 86 fix, 86/93 after it; the 7 misses are its hardware-constant offsets, which our layout never
  uses. Any N other than 13 is refused by name.
- Sources: the generator takes offsets and weights as literals only (push.y must be 0 for the chain's dependency).
  The real blur 020335d65f computes coordinates from the varying (uv * scale + offset, as in blur2 n13ubo, where the
  vendor computes all coordinates up front from the varying and a uniform). That does NOT fit the chain form, whose
  coordinate groups read the previous result, not the varying: the blur needs coordinate groups with B = the varying
  (lod13 form) inside this schedule [open].
- Downsample pair a1009610b5 / 1b92785ec7: INTEGRATION-NOTES 3b says "downsample 8 / 4" (8 and 4 samples) [not checked].
- Own program for testing: SP/own13/own13.json (new offsets and weights, literals, 185 program words, expected
  0xff5e654f).
- **Status of `chain_program(13)` (read before going public):** it is a fixed template taken from one vendor capture
  (chaind13: schedule, sample words, register numbers, group templates), re-expressed as per-role groups with register
  fields; only the literal values change. It is not general code generation. A licence review would need: the list of
  group templates and per-position sample words in compiler/src/sample.rs (CHAIN_SMP and the cgrp templates), the
  fact that they were measured from the vendor compiler's output on our own shader (pvr/tools/chain_gen.py CHAIN3),
  and that no vendor binary or whole dump is stored (the test reads the capture from the scratchpad only).
- Mac check: emitted words = chaind13 in all 93 groups (test); literal block for new values (own13) by
  chain13_literals; predicted picture by plain arithmetic (sum of w_k x texel_k, then the f16/unorm model).

### 6.9 Batch blur3: the blur 020335d65f shape (own shader, tools/blur_gen.py, captri12v; 19:24, 2 runs, no stop)
Shape from our IR (a48954cef083cbd35): 13 textureLod of one texture, LOD = UBO word 2, coordinate = (U.x, U.y) * k_i
+ uv with U = UBO words 4 and 8 (our UBO is at binding 3, the real one at 1), s6 = centre from uv,
o = (((gA*wA) + (s6*wc)) + (gB*wB)) + (gC*wC), gA = ((s5+s2)+s7)+s10, gB = ((s3+s1)+s9)+s11, gC = ((s4+s0)+s8)+s12.
Texture: one mip level (captri has no mip upload), so LOD = 0 and the LOD source is not tested by the picture.
- Pictures: A 0xff3e4351, B 0xeb373e49 read in memory order (BGRA), both PASS against the predicted RGBA words.
- [meas] The vendor splits the work: the main fragment program (page 0x9600, 93 groups) is **identical word for word in
  A and B**. The products U * k go into a separate per-draw program (page 0x9900: mul groups + one-word stores into
  shared registers), whose words depend on the literal layout: A 35 groups, B 36.
- [meas] Literal block (consts, from file offset 0xeb3b8): the offsets k in sample order without the centre (x, y per
  sample), then wc, wA, wB, wC. The vendor keeps one literal per |value|: A has k = 0.025 and -0.025, stored once (23
  offset literals), B has 24 distinct values. That is the only reason A's and B's per-draw programs differ (groups
  10-20 shift by one).
- Held-out result: main program 93/93 on B with the template from A; per-draw program 29 of 36 groups equal, the rest
  shifted by A's duplicate literal. With distinct |k| (the B case) the per-draw program is the generic form.
- 2026-12-17: `chain_program(13)` removed from sample.rs and `tools/chain_emit.py` from the repo (both held 93 copied
  vendor groups); kept locally (scratchpad local_only/, durable copy). Listed in HANDOVER "Vendor bytes in history".
  The blur does not use the chain form. Its template words for the test run are in local files only (SP/blur3/template).

### 6.10 blur3 fragment entry (0x9900, 36 groups in B), first field reading [meas, offline]
- Pairs of (mul, 1-word `..b8` group): mul A = 33 or 37 alternating (= shared 0x21 U.x, 0x25 U.y, the uniform DMA
  targets), B = 0, 1, 2, ... 15, then 8..15 again (the literal slot, low 4 bits; the extension bits that reach the
  24 slots are not yet separated), D = 0. Later pairs use 2-word `14e0..b8 a5b6..` groups with A = 32/40.
- Each offset slot is read by its own mul, so a symmetric blur (equal or opposite k) computes per slot from its own
  literal: repeated values need no merging [structure argument; arithmetic simulation not done].
- Real blur (a48954cef083cbd35): 8 of 24 axes add a literal 0 instead of U * k; with k = 0 the template gives
  U * 0 + uv = uv exactly for finite U. 16 scaled axes use 2 magnitudes in +- pairs; the 4 weights are distinct.
- Open: which groups write shared 0x1f/0x21/0x25 (the ALU D field is 3 bits, 0-7, everywhere; the `..b8` groups'
  destinations are not decoded), the B extension, the main program's description.
- **Why A and B differ (corrected):** not abs-value merging. Each variant has exactly one k the vendor does not put in
  the literal block: A's +0.025 (A also has -0.025, kept), B's +0.1 (B has no -0.1). So +0.025 and +0.1 are read from
  the hardware constant table [inference: the only dropped value, positive, in both]; their mul group has another form
  (B group 10 `14d007ef 85400949` vs the literal form `14d007ed 85400148`). Neither A nor B is an all-literal template:
  each has one group with a table read, at a different slot. Literal 0 for an axis: U * 0 + uv = uv for finite U,
  except uv = -0 becomes +0 (harmless for sampling).

## 7. State at handover 2026-12-17
- Works, checked on held-out runs: `compiler/src/sample.rs` `encode` for ONE texture, the canonical forms of section 4
  (cap23 blind 8/8). `encode_multi`: only the captured n. `chain_from`/`chain_lits` are TESTING ONLY (they read a
  captured program at run time) and must not ship.
- Blur 020335d65f and the final output groups: see ISA-FRAG-NOTES section 8 (scores, evidence, next steps).
- Corrections to 6.10 and later readings: the literal-slot field B is bits 22, 32, 38, 40, 50 in that order
  (bit 40 = +8, bit 50 = +16); A/B literal j sits at shared 0x28 + j and is read as slot j + 8; C's literals at
  shared 0x10 are read as slots 0/1 with word 1 bit 11 set. The "hardware constant table" reading of A/B's dropped
  offsets is doubtful (under that slot rule they would read shared 0x1f/0x20). The A/B blur shaders (blur3) are not
  the real blur's layout; blurC (real offset pattern, own values) is the template to use.
- Refused: more than one result block except in seen positions; f16 arithmetic; offsets/patterns other than the
  real blur's; any whole captured program in git.
- Files outside git: /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/{blur3,blurC,blurD,taps,chain3,cap20,cap23}
  (captures), .../local_only (vendor-derived test scripts: blur_emit.py, entry_emit.py, fin.py; never into git).

## 8. Census of the refused samples, 2026-12-18 (offline; run1, census.py, binds where sampling is a fragment refusal)
Attribution keyed on each pipeline's own fragment variant (any 27,538 / first 27,351, as census.py). Forms and counts
only. "alone" = binds whose only refusal is sampling.
| group (one texture unless said) | binds | alone | sample part | what is unmeasured |
|---|---|---|---|---|
| bias uniform, varying coord, result feeds a long ALU tail (about 90 ops, selects, half uniforms) | 16,295 | 16,251 | measured (4, fin) | the result as an ALU source with other values live (6: result registers); f16 loads |
| 4-16 samples of one texture, computed coords, bias or explicit LOD, weighted sum | 7,240 | 6,057 | not (6.x blur readings only) | destination/result registers of several samples |
| bias uniform, coordinate computed from uniforms | 2,476 | 2,431 | group yes (4: computed coord) | the coordinate ALU from buffer loads in this layout |
| (h*s.abg, s.r) | 745 | 745 | yes (fin_rgb) | B = 3/2/1 in the channel 0-2 mul forms, alpha move C = 0 |
| s.aaaa | 388 | 329 | yes | moves into even halves; alpha move C = 3 only seen (ISA-FRAG 8) |
| (h*s.rrr, s.r) | 142 | 142 | yes (fin_a) | fin_a fan-out with B = 0, alpha move C = 0 |
| (h*s.rgb, other) | 112 | 112 | yes | the other alpha term |
| s.rgba to output, bias | 112 | 97 | cap23 b_u (other layout, slot 1) | the fin-layout program (slot 13) with consumer 0x08: not in one capture |
| bias not a uniform word / other swizzles | 31 | 10 | | |
Nothing implemented: every refused form needs a field value or group form not seen in a capture (C = 0 in the move
collides with the temporary-read form of ISA-FRAG-NOTES 147; stitching cap23 b_u's tail onto the fin layout would join
two harnesses). Batch captex2 prepared, not run (5 runs, fin layout, `fin_gen.py SP/captex2 x`, predictions sha256
`7b53a7b6...`, README there): x_bgra, x_aaaa, x_rrr, x_id, x_vc (result x varying x uniform, for the 16,295 group).
x_aaaa's picture cannot tell the channel (grad alpha = 1); its words can.

## 9. captex2 read, 2026-12-18 (vendor runs 01:04, 5/5 PASS; offline decode, groups in $PVRSP/intrdec/captex2)
**Frozen predictions (picture words, sha256 7b53a7b6... verified): 5/5 exact, MAXDIFF 0.** The field expectations
of section 8 were not frozen; scored here anyway: x_bgra B = 3/2/1, C = 0 right, but the outputs went to D = 4/5, not
0/1 (write word 8213686a); x_rrr expected B = C = 0, got 2/2 with another sample group (1048103e); x_aaaa expected C = 3,
got C = 1/0 with consumer byte 0x28. 2 of 3 field predictions wrong.

Fields (all fin + captex2 runs, FA/FB/FC/FD of ISA-FRAG 8):
- B (multiply 2nd source) = source register: 0,1,2 fin_rgb; 3 fin_a, x_bgra; 2 x_rrr; 0,1,5,6,7 x_vc.
- C (move source) = source register: 3 fin_rgb/fin_a; 0 x_bgra; 2 x_rrr; 8 x_vc; 7,8,9,13 fin_wk.
- D = destination register (pairs of f16 halves): 0/1 fin_rgb/fin_a/fin_wk, 2/3 fin_vc, 4/5 x_bgra. The write word's
  source follows it: bit 15 for 2 (fin_vc 8013e86a), bit 25 for 4 (x_bgra 8213686a).
- Which register holds which channel is a property of the sample group: full rgba group (consumer 0x20/0x08) = identity;
  the r-only group (x_rrr, 1048103e c0400d20) puts r in register 2; the 0x28 group (x_aaaa): its C = 1/0 does not
  fit the identity reading, UNKNOWN. The channel set does reach the group (r-only differs; a-only (fin_a) does not).
- DOUTU high word = temporaries: 4 fin_a/fin_rgb/x_rrr, 6 x_bgra, 2 x_id/x_aaaa, 10 x_vc.
- Multiply group length (1/2/3 words) is not a function of the output channel (fin_rgb 1,3,2 vs x_bgra 2,3,1).

Compiler (isel single_sample): added x_rrr (fin_a's program, r-only sample group, B = C = 2), x_id (encode Output +
MOVE_TAIL, exact words), x_aaaa (whole captured program for this shape only); doutu per program; tests word for word
against captex2. Refused: (h*s.abg, s.r) (write form 8202006a in one vendor program, no own run: needs an own phone
run first); (h*s.rgb, other alpha) (no capture). Census run1: compiles 25,329 -> 25,971; drawable 24,386 -> 24,954
binds (6 -> 11 states); sampling first refusal 27,351 -> 26,709. Next: own phone runs of x_rrr / x_id / x_aaaa, and
of x_bgra to admit write form 8202006a.

2026-12-18: s.aaaa removed from isel (single-capture templates), refused until decoded from a sweep.
