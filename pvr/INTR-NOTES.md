# Fragment intrinsics that iOS needs (2026-12-17)

## 1. Census [meas, counts only]
Source: ~/idroid-m0/run1 (iOS recording), census example with constants filled in (so "lit" includes folded uniform
values), first refusal per fragment function, weighted by binds (total 135490). Any intrinsic refusal: 67074 binds
(49.5 %). Operand sources: var = varying, uni = buffer load, lit = constant, calc = computed, position = gl_FragCoord.

| binds | share | intrinsic | operands |
|---|---|---|---|
| 50978 | 37.6 % | any.v4i1 | lit (all constant after folding: a compiler fold, no GPU form) |
| 12378 | 9.1 % | fast_saturate.f32 | calc of position + var + lit |
| 6202 | 4.6 % | fast_saturate.f32 | calc of position + var |
| 3660 | 2.7 % | fast_clamp.v2f32 | var, lit/uni lo, lit/uni hi |
| 2861 | 2.1 % | fast_saturate.f32 | calc + lit |
| 1605 | 1.2 % | fast_sqrt.f32 | lit (folds) |
| 1399 | 1.0 % | fwidth.f16 | lit (folds) |
| 1399 | 1.0 % | fmax.f16 | lit, lit (folds) |
| 1293 | 1.0 % | fwidth.f32 | calc + lit |
| 1289 | 1.0 % | fast_saturate.f32 | calc + var |
| 1280+1270+258+197+138 | 2.3 % | dot.v2f32 | calc/var pairs |
| 1270+129+129+10+9 | 1.1 % | mix.f32 | mixed |
| 609+599+84 | 0.9 % | fma.v4f16 | lit / uni |
| below 0.3 % each | | rsqrt.f16, fast_rsqrt.f32, dot.v2f16/v3f16, mix.v2f16/v3f16/v4f16, saturate.f16/v4f16, floor.f32/v2f32, fmin.f16, fabs.v3f16, fract.f16, clamp.f16, fma.f16 | |

So: about 40 % of binds need only constant folding in the compiler (any of constants, sqrt/fwidth/fmax of constants);
saturate/clamp of computed f32 values is the largest GPU form (~18 %). Colour-attachment input (29.4 %) is a separate
refusal (ATTACH-NOTES 6: tile read words are captured shapes, not decoded fields).

## 2. What notes already prove
- fmin/fmax f32: fragment rule (FLT-NOTES, fadd + 17,44,53; fmax + 48), held out in compute 8/8. clamp = max + min.
- saturate, floor, fract, mix f32: compute forms blind 1/1 each (FLOW-NOTES 4); fragment saturate is hidden by the
  unorm output (ISA-FRAG-NOTES 3.4), so no fragment proof.
- fma f32 fragment: ISA-FRAG-NOTES 3.3 [fit 52/52]. dot: words seen, meaning [guess] (ISA-FRAG-NOTES 3.4).
- Missing: sqrt, rsqrt, fwidth/dFdx/dFdy (no capture at all), dot fields, any 16-bit ALU op, fragment saturate.

## 3. Batch intr1 (SP/intr1, tools/intr_gen.py): 33 runs, 10 blind
One colour per program; saturate is made visible by scaling after the clamp; H = fract(gl_FragCoord.x) = 0.5 is a
varying-derived operand; each channel uses a different operand order. Predictions (group kind + expected word) are
written with sha256 before any capture.

## 4. Order by opened passes (INTEGRATION-NOTES 3b), not binds
1. Pipeline 020335d65f (30 % of passes): explicit-LOD sample of one texture = SAMPLE-NOTES / compiler/src/sample.rs
   `Lod::Level{slot}` [fit 17/17, held 8/8]; a shader pair from a48954cef083cbd35 can be added to intr1 as fit runs.
2. Tile reads (ATTACH-NOTES 6, 13). 3. fma (f32 proven; f16 in intr1). 4. constant LOD bias (sample.rs `Bias`).
5. clamp/saturate, 6. fwidth, 7. dot + mix: all in intr1. 8. any/all (constant fold) and integer/conversion ops.
intr1 runs only after ccown6 has finished and the phone lock is free.
