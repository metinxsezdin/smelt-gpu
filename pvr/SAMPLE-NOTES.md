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
