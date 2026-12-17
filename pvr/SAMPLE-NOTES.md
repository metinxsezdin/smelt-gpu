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

## 2. Batch cap20 (`pvr/tools/sample_gen.py SP/cap20`; prepared, NOT RUN)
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
then `blind`, then `phonelock.sh release cap20`. Stopped at 06:55 by a PHONE-STOP from the rawtex agent before any run.
