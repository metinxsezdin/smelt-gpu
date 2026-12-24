# What iOS's most-bound shaders need from smelt-shaderc

Source: recording `~/idroid-m0/run1` (M0-NOTES.md section 6), UI part (frames from 1245), 135,490 `setRenderPipelineState:` binds,
302 distinct pipeline states once function constants are taken into account. Made by `smelt/tools/shader_needs.py` (2026-12-17).
This file holds only names, counts and feature lists. It has no IR, constants or screen data.

## Method
- Every bound pipeline is traced to its vertex and fragment functions **with the function-constant values recorded** for
  `newFunctionWithName:constantValues:error:`. `[spec]` is a hash of (library, name, constants). Pipelines are ranked by binds.
- Each function is specialised with metal2vulkan-air's `specialize`, which binds the constants, runs SCCP, inlining and pruning
  (a scratch Rust program, `airdump`, kept outside the repo). After that the script folds the constant `any(c != 0)` branches
  that the canonicaliser leaves, keeps only blocks it can reach, removes dead values starting from `ret`, stores and side
  effects, and counts what remains. Shuffles, extracts and GEPs count as free.
- All 30 functions of the top 15 decoded and specialised. No undefined function constants were read, nothing failed, and
  no pipeline is missing. The host's own present pass is #16 (source library, 1.4 %) and is not in the top 15.
- Status: **C** = smelt-shaderc supports it. **H** = hardware encoding decoded (pvr/*NOTES.md) but missing from the compiler.
  **P** = hardware encoding partly known. **U** = hardware encoding unknown. Statuses are taken from VERTEX-, TEXTURE-, ISA-FRAG-,
  ISA-ALU-, PDS- and TARGET-NOTES. The "GPU operation table" in compiler/README.md is older than VERTEX-NOTES section 10 and
  still lists vertex attribute read and position write as unknown.
- Op counts are live AIR operations after specialisation (not GPU instructions). The vertex side of #1-#4, #9 and #11-#15 is
  the same `fixed_vert_lph_spc` in three specialisations: a matrix transform with 7-11 f32 ops.

## Top 15 specialised pipelines
| # | binds | % | vertex [spec] | fragment [spec] | colours | V ops | F ops | varyings (type, interp) | F textures | colour outs | colour in |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 18225 | 13.5 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[9752b2] | c0:BGRA8Unorm+blend c1:RGBA16Float c2:R32Float | 9 | 2 | float2 smooth nopersp | 1 | c0:half4 | 0 |
| 2 | 12338 | 9.1 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[8b732e] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 9 | 34 | float2 smooth nopersp | 1 | c0:half4 | 1 |
| 3 | 10738 | 7.9 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[b27d93] | c0:BGRA8Unorm+blend c1:RGBA16Float c2:R32Float | 9 | 23 | float2 smooth nopersp | 2 | c0:half4 | 0 |
| 4 | 9066 | 6.7 | fixed_vert_lph_spc[f5a357] | fixed_frag_lph_cph[78ae5b] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 7 | 1 | half4 smooth nopersp | 0 | c0:half4 | 0 |
| 5 | 6182 | 4.6 | path_blit_vert_lph[67b43e] | path_clear_frag_lph[a9b991] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 16 | 0 | - | 0 | c2:float | 0 |
| 6 | 6182 | 4.6 | path_cubic_vert_1_lph[08c1fb] | path_cubic_frag_lph[a1bdb9] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float+blend | 80 | 37 | float2 smooth, float2 smooth, float smooth, float smooth | 0 | c2:float | 0 |
| 7 | 6182 | 4.6 | path_blit_vert_lph[67b43e] | path_blit_frag_lph[71be98] | c0:BGRA8Unorm+blend c1:RGBA16Float c2:R32Float | 16 | 6 | half4 Flat | 0 | c0:half4 c1:half4 c2:float | 1 |
| 8 | 6166 | 4.6 | path_rect_vert_lph[412c73] | path_rect_frag_lph[b24039] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float+blend | 41 | 8 | float smooth, float smooth, float smooth | 0 | c2:float | 0 |
| 9 | 5763 | 4.3 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[bfe42f] | c0:BGRA8Unorm+blend c1:RGBA16Float c2:R32Float | 9 | 2 | float2 smooth nopersp | 1 | c0:half4 | 0 |
| 10 | 5675 | 4.2 | downsample_blur_vert_lph[a39d62] | variable_blur_downsample_frag_lph[a01e80] | c0:BGRA8Unorm c1:RGBA16Float | 9 | 49 | float2 smooth | 1 | c0:half4 | 0 |
| 11 | 3626 | 2.7 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[c693f0] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 9 | 30 | - | 0 | c1:half4 | 1 |
| 12 | 2322 | 1.7 | fixed_vert_lph_spc[3841e2] | fixed_frag_lph_cph[6967a7] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 11 | 82 | float2 smooth nopersp | 0 | c0:half4 | 2 |
| 13 | 1986 | 1.5 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[4ff3f4] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 9 | 281 | float2 smooth nopersp | 0 | c0:half4 | 1 |
| 14 | 1979 | 1.5 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[f137de] | c0:BGRA8Unorm c1:RGBA16Float c2:R32Float | 9 | 214 | float2 smooth nopersp | 0 | c0:half4 | 1 |
| 15 | 1901 | 1.4 | fixed_vert_lph_spc[9a08ab] | fixed_frag_lph_cph[526254] | c0:BGRA8Unorm+blend c1:RGBA16Float c2:R32Float | 9 | 3 | float2 smooth nopersp, half4 smooth nopersp | 1 | c0:half4 | 0 |

The top 15 cover 98,331 binds (72.6 %). Eleven of them are `fixed_vert_lph_spc` + `fixed_frag_lph_cph`, in 10 fragment
specialisations: from 1 op up to 281 ops (branches, fwidth, sqrt, in-place reads). One shader name is therefore not one
compiler target.


### Need list (binds of the top 15 that need each feature)

| feature | binds needing it | % of all binds | status |
|---|---|---|---|
| position write | 98331 | 72.6 | H |
| uniform (constant buffer) loads | 98331 | 72.6 | C |
| f32 arithmetic on computed values (temporaries) | 98331 | 72.6 | U |
| varying write (vertex) | 98331 | 72.6 | P |
| f16<->f32 conversion | 85967 | 63.4 | U |
| f16 arithmetic | 79801 | 58.9 | U |
| colour output unorm8 (BGRA8) | 76175 | 56.2 | C |
| vertex attribute read | 73619 | 54.3 | H |
| varying read, no-perspective | 64318 | 47.5 | P |
| compare + select | 57701 | 42.6 | U |
| fixed-function blending | 55157 | 40.7 | P |
| texture sample with bias/lod/offset | 54640 | 40.3 | U |
| 2D texture sample | 54640 | 40.3 | P |
| sampler state | 54640 | 40.3 | U |
| saturate/clamp | 47893 | 35.3 | P |
| int<->float / int width conversion | 45363 | 33.5 | U |
| dot / mix / fabs | 35555 | 26.2 | P |
| fdiv / reciprocal | 35545 | 26.2 | U |
| in-place attachment read [[color(n)]] | 28433 | 21.0 | U |
| colour output R32Float | 24712 | 18.2 | U |
| branches (non-uniform control flow) | 22251 | 16.4 | U |
| device buffer loads | 18296 | 13.5 | P |
| varying read, perspective | 18023 | 13.3 | P |
| integer arithmetic (i8/i16) | 12130 | 9.0 | U |
| colour output RGBA16Float / half | 9808 | 7.2 | U |
| derivatives (fwidth) | 6287 | 4.6 | U |
| sqrt/rsqrt/log2 | 6287 | 4.6 | U |
| several render targets written | 6182 | 4.6 | U |
| varying read, flat | 6182 | 4.6 | P |

### Cumulative: features added in order, and the share of all 135490 UI binds that could then run

| step | features added | pipelines now complete | cumulative binds | % |
|---|---|---|---|---|
| 0 | (what the compiler has: colour output unorm8 (BGRA8), f32 add/mul/fma/min/max, uniform sources, uniform (constant buffer) loads) | none | 0 | 0.0 |
| 1 | 2D texture sample (P); f16 arithmetic (U); f16<->f32 conversion (U); f32 arithmetic on computed values (temporaries) (U); fixed-function blending (P); position write (H); sampler state (U); texture sample with bias/lod/offset (U); varying read, no-perspective (P); varying write (vertex) (P); vertex attribute read (H) | #1 #4 #9 #15 | 34955 | 25.8 |
| 2 | varying read, perspective (P) | #10 | 40630 | 30.0 |
| 3 | branches (non-uniform control flow) (U); compare + select (U); fdiv / reciprocal (U); in-place attachment read [[color(n)]] (U); saturate/clamp (P) | #2 | 52968 | 39.1 |
| 4 | dot / mix / fabs (P); int<->float / int width conversion (U) | #3 | 63706 | 47.0 |
| 5 | colour output R32Float (U) | #5 | 69888 | 51.6 |
| 6 | device buffer loads (P) | #8 | 76054 | 56.1 |
| 7 | integer arithmetic (i8/i16) (U) | #6 | 82236 | 60.7 |
| 8 | colour output RGBA16Float / half (U) | #11 | 85862 | 63.4 |
| 9 | several render targets written (U); varying read, flat (P) | #7 | 92044 | 67.9 |
| 10 | derivatives (fwidth) (U); sqrt/rsqrt/log2 (U) | #12 #13 #14 | 98331 | 72.6 |

Order: start from what the compiler can do now (step 0). At each step, add the pipeline that unlocks the most binds per
new feature. Every step lists the features it adds.

Common points:
- **f16 is everywhere.** 63 % of all binds need f16<->f32 conversion, and 59 % need f16 arithmetic (Apple's `half4` colour
  path, half texture results, half colour outputs). Its hardware encoding is unknown, so this is the largest gap after
  temporaries.
- **Computed-value (temporary) f32 arithmetic** is needed by every pipeline, because every vertex shader does a matrix
  transform. Today the compiler only selects ops on uniform sources.
- **In-place attachment reads** (`[[color(n)]]` inputs) appear in 7 of the top 15 (21 % of binds), mostly
  `fixed_frag_lph_cph` specialisations that read colour 1 or 2.
- **Colour 1/2:** the top fixed_* pipelines write only colour 0. The memoryless RGBA16Float / R32Float attachments are written by
  path_* (R32Float coverage, #5 #6 #8), by path_blit (all three, #7) and by #11 (colour 1 only).
- Not needed by any of the top 15: loops, discard, integer division, device-buffer stores, argument buffers.

## First target
**#4: `fixed_vert_lph_spc[f5a357]` + `fixed_frag_lph_cph[78ae5b]`, 9,066 binds (6.7 %), BGRA8 colour 0 without blending.**
The vertex function has 7 live ops (attribute read float4/half4, matrix transform from a constant buffer, position plus one
half4 varying). The fragment function has **1 op**: the non-perspective half4 colour varying times one half uniform, written as half4 to
colour 0. Of its 9 needs, it already has: uniform loads (C) and the unorm8 BGRA8 output (C). It also needs:
1. vertex attribute read and position write (H: decoded, add them to the compiler);
2. varying write in the vertex shader and non-perspective varying read in the fragment shader (P: PDS DOUTI fields fit; the USC
   per-pixel start words and the varying source of an ALU group are not decoded);
3. f32 arithmetic on temporaries for the transform (U: bits 3, 35/36 open);
4. f16 multiply and f16<->f32 conversion (U). Lowering half as f32 would most likely give the same pixel for this shader,
   because ISA-FRAG-NOTES 3.1 already finds one f16 rounding at the output. That is a guess, not checked.

Next after #4: #1, #9 and #15 (25.8 % together with #4). They add one 2D texture sample with LOD bias and offset (sampler
words U, sample group P) and blending (P). #5 (`path_clear_frag`, 0 fragment ops) would be smaller in the fragment, but it
writes only the R32Float colour 2 (U) and its vertex shader has 16 ops with compare/select and integer conversions.

## Gaps in this analysis
- The pipeline key includes the colour formats and whether blending is on, but not the blend factors.
- Features are counted from metal2vulkan-air's printed IR with regexes. Free moves are not counted, and an AIR op is not the
  same as a GPU instruction.
- Only the top 15 were specialised (72.6 % of binds). The other 287 pipeline states (27.4 %) were not analysed.
- The "status" column comes from the notes, not from new measurements.

Rerun: `python3 smelt/tools/shader_needs.py ~/idroid-m0/run1 --airdump <airdump> --work <scratch dir> --top 15`
(airdump = a ~40-line metal2vulkan-air program: decode, `specialize` with the constants, print the IR and the entry-point ABI).

## Census: what smelt-shaderc accepts today (2026-12-17, compiler at 68dbce0+)
Made by `compiler/tools/census.py ~/idroid-m0/run1` (driver: compiler/examples/census.rs; pipelines and function constants via
smelt/tools/shader_needs.py walk). Every one of the 302 specialised pipeline states of the UI part, weighted by `setRenderPipelineState:`
binds (draw counts are not in walk(); not weighted by draws yet). Vertex attributes are taken as float4 (formats are not in the
function). Each function reports only its **first** refusal (the compiler stops there), so "any refusal" counts one reason per
function and the cumulative column below is an upper bound: refusals hidden behind the first one (e.g. behind control flow) are not seen.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 0 binds = 0.0 %, 0 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| vertex: matrix from R0-R3 (position input) | 104827 | 77.4 | 104827 | 77.4 |
| fragment: control flow (branches) | 0 | 0.0 | 84632 | 62.5 |
| vertex: 16/8-bit integers | 25957 | 19.2 | 25957 | 19.2 |
| fragment: texture sampling | 0 | 0.0 | 22887 | 16.9 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 12378 | 9.1 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 6561 | 4.8 |
| fragment: other | 0 | 0.0 | 6450 | 4.8 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| vertex: other | 1876 | 1.4 | 1876 | 1.4 |
| vertex: control flow (branches) | 504 | 0.4 | 504 | 0.4 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: point coordinate input | 0 | 0.0 | 444 | 0.3 |
| fragment: extra colour outputs | 0 | 0.0 | 177 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| vertex: matrix from R0-R3 (position input) | 0 | 0.0 | 0 | 0.0 |
| fragment: control flow (branches) | 0 | 0.0 | 84068 | 62.0 |
| vertex: 16/8-bit integers | 0 | 0.0 | 84437 | 62.3 |
| fragment: texture sampling | 0 | 0.0 | 105246 | 77.7 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 117624 | 86.8 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 124185 | 91.7 |
| fragment: other | 0 | 0.0 | 130621 | 96.4 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 130621 | 96.4 |
| vertex: no library blob (source or unknown library) | 0 | 0.0 | 132498 | 97.8 |
| vertex: other | 0 | 0.0 | 134374 | 99.2 |

### Census after control-flow folding (lower.rs walks the branches taken; compiler after 5ee784b)
Constant-condition branches, unreachable blocks and phis are resolved while lowering (the path walk). Every function
that was refused for control flow before (210 fragment and 11 vertex functions, 88-102 blocks) now lowers as one
path except those that branch on a computed value (1.4 %% of binds, refused by name). Lowering now collects every
instruction-level refusal of a function (census mode), so "any refusal" counts all lowering refusals; a selection
refusal is counted only when lowering had none. Still bind-weighted, attributes still taken as float4.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 0 binds = 0.0 %, 0 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| vertex: matrix from R0-R3 (position input) | 104827 | 77.4 | 104827 | 77.4 |
| fragment: texture sampling | 0 | 0.0 | 92333 | 68.1 |
| vertex: 16/8-bit integers | 26461 | 19.5 | 26461 | 19.5 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 19783 | 14.6 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 12392 | 9.1 |
| fragment: other | 0 | 0.0 | 6450 | 4.8 |
| fragment: control flow (branches) | 0 | 0.0 | 1959 | 1.4 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| vertex: other | 1876 | 1.4 | 1876 | 1.4 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: extra colour outputs | 0 | 0.0 | 177 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| vertex: matrix from R0-R3 (position input) | 0 | 0.0 | 0 | 0.0 |
| fragment: texture sampling | 0 | 0.0 | 89855 | 66.3 |
| vertex: 16/8-bit integers | 0 | 0.0 | 90457 | 66.8 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 110240 | 81.4 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 122618 | 90.5 |
| fragment: other | 0 | 0.0 | 129068 | 95.3 |
| fragment: control flow (branches) | 0 | 0.0 | 131027 | 96.7 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 131027 | 96.7 |
| vertex: no library blob (source or unknown library) | 0 | 0.0 | 132904 | 98.1 |
| vertex: other | 0 | 0.0 | 134780 | 99.5 |

### Census after P1 (matrix to position) and texture forms (compiler 2f4b4db)
Texture uses are now reached and named by form (op, dimension, lod mode, coordinate source). Still bind-weighted, attributes float4.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 0 binds = 0.0 %, 0 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| vertex: vertex uniform/buffer load (non-M1) | 91098 | 67.2 | 91098 | 67.2 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 67074 | 49.5 |
| fragment: other | 0 | 0.0 | 64770 | 47.8 |
| fragment: control flow (branches) | 0 | 0.0 | 55160 | 40.7 |
| fragment: 16/8-bit integers | 0 | 0.0 | 51330 | 37.9 |
| fragment: texture sample offset, D2, lod bias, coord from a varying | 0 | 0.0 | 45886 | 33.9 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 39862 | 29.4 |
| vertex: 16/8-bit integers | 26461 | 19.5 | 26461 | 19.5 |
| vertex: matrix form not captured | 13729 | 10.1 | 13729 | 10.1 |
| fragment: 16-bit memory | 0 | 0.0 | 10043 | 7.4 |
| fragment: texture sample offset, D2, lod level, computed coord | 0 | 0.0 | 6808 | 5.0 |
| fragment: texture sample offset, D2, lod level, coord from a varying | 0 | 0.0 | 5684 | 4.2 |
| fragment: integer / conversion ops | 0 | 0.0 | 4652 | 3.4 |
| fragment: texture sample offset, D2, lod bias, computed coord | 0 | 0.0 | 3363 | 2.5 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| vertex: other | 1876 | 1.4 | 1876 | 1.4 |
| fragment: texture sample offset, D2, lod bias const, coord from a varying | 0 | 0.0 | 1543 | 1.1 |
| fragment: texture sample offset, D2, lod bias const, computed coord | 0 | 0.0 | 850 | 0.6 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: extra colour outputs | 0 | 0.0 | 405 | 0.3 |
| fragment: buffer store | 0 | 0.0 | 224 | 0.2 |
| fragment: texture query, D2, lod -, no coord | 0 | 0.0 | 84 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| vertex: vertex uniform/buffer load (non-M1) | 0 | 0.0 | 0 | 0.0 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 0 | 0.0 |
| fragment: other | 0 | 0.0 | 0 | 0.0 |
| fragment: control flow (branches) | 0 | 0.0 | 1243 | 0.9 |
| fragment: 16/8-bit integers | 0 | 0.0 | 2972 | 2.2 |
| fragment: texture sample offset, D2, lod bias, coord from a varying | 0 | 0.0 | 44462 | 32.8 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 74701 | 55.1 |
| vertex: 16/8-bit integers | 0 | 0.0 | 100477 | 74.2 |
| vertex: matrix form not captured | 1338 | 1.0 | 103926 | 76.7 |
| fragment: 16-bit memory | 0 | 0.0 | 113969 | 84.1 |

## Census after locals and the named scale/offset refusal (115818d and next)

Locals and nested aggregates did not change any count. The 67.2 % non-M1 vertex load is now named `attr * scale + offset (cap22 pending)`. Accepted share: 0.0 %. If-solved in order: 0.9 % after control flow, 2.2 % after 16/8-bit, 32.8 % after the lod-bias texture form.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 0 binds = 0.0 %, 0 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| vertex: attr * scale + offset (cap22 pending) | 91098 | 67.2 | 91098 | 67.2 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 67074 | 49.5 |
| fragment: other | 0 | 0.0 | 64770 | 47.8 |
| fragment: control flow (branches) | 0 | 0.0 | 55160 | 40.7 |
| fragment: 16/8-bit integers | 0 | 0.0 | 51330 | 37.9 |
| fragment: texture sample offset, D2, lod bias, coord from a varying | 0 | 0.0 | 45886 | 33.9 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 39862 | 29.4 |
| vertex: 16/8-bit integers | 26461 | 19.5 | 26461 | 19.5 |
| vertex: matrix form not captured | 13729 | 10.1 | 13729 | 10.1 |
| fragment: 16-bit memory | 0 | 0.0 | 10043 | 7.4 |
| fragment: texture sample offset, D2, lod level, computed coord | 0 | 0.0 | 6808 | 5.0 |
| fragment: texture sample offset, D2, lod level, coord from a varying | 0 | 0.0 | 5684 | 4.2 |
| fragment: integer / conversion ops | 0 | 0.0 | 4652 | 3.4 |
| fragment: texture sample offset, D2, lod bias, computed coord | 0 | 0.0 | 3363 | 2.5 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: other | 1876 | 1.4 | 1876 | 1.4 |
| fragment: texture sample offset, D2, lod bias const, coord from a varying | 0 | 0.0 | 1543 | 1.1 |
| fragment: texture sample offset, D2, lod bias const, computed coord | 0 | 0.0 | 850 | 0.6 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: extra colour outputs | 0 | 0.0 | 405 | 0.3 |
| fragment: texture query, D2, lod -, no coord | 0 | 0.0 | 84 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |


## Census after the main vertex shape (80e7549) and the texture result struct

Vertex: P1 + uv fma from a second buffer is selected (cap23 7/7 identical). Texture calls now return {colour, residency}; the struct-member refusal is gone (residency use is refused by name; none in run1). Accepted share: 0.0 %. The first vertex refusal (60.0 %) is the same uv fma next to a moved colour (s_full shape, captured in c23vs, not yet selected). Fragment intrinsics are named one by one.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 0 binds = 0.0 %, 0 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| vertex: attr * scale + offset beside other outputs (not captured) | 81347 | 60.0 | 81347 | 60.0 |
| fragment: control flow (branches) | 808 | 0.6 | 55160 | 40.7 |
| fragment: 16/8-bit integers | 0 | 0.0 | 51330 | 37.9 |
| fragment: intrinsic air.any | 0 | 0.0 | 50987 | 37.6 |
| fragment: texture sample offset, D2, lod bias | 0 | 0.0 | 49249 | 36.3 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 39862 | 29.4 |
| vertex: 16/8-bit integers | 26461 | 19.5 | 26461 | 19.5 |
| fragment: intrinsic air.fast_saturate | 0 | 0.0 | 15461 | 11.4 |
| vertex: matrix form not captured | 13729 | 10.1 | 13729 | 10.1 |
| fragment: 16-bit memory | 0 | 0.0 | 10043 | 7.4 |
| fragment: texture sample offset, D2, lod level | 6808 | 5.0 | 6808 | 5.0 |
| fragment: null struct constant | 0 | 0.0 | 6436 | 4.8 |
| fragment: integer / conversion ops | 0 | 0.0 | 4652 | 3.4 |
| fragment: intrinsic air.fast_clamp | 0 | 0.0 | 4038 | 3.0 |
| fragment: intrinsic air.fwidth | 0 | 0.0 | 2875 | 2.1 |
| fragment: texture sample offset, D2, lod bias const | 301 | 0.2 | 2263 | 1.7 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| vertex: output undef / not plain | 1876 | 1.4 | 1876 | 1.4 |
| fragment: intrinsic air.dot | 0 | 0.0 | 1874 | 1.4 |
| vertex: other | 1834 | 1.4 | 1834 | 1.4 |
| fragment: intrinsic air.mix | 0 | 0.0 | 1709 | 1.3 |
| fragment: intrinsic air.fmax | 0 | 0.0 | 1657 | 1.2 |
| fragment: intrinsic air.fast_sqrt | 0 | 0.0 | 1614 | 1.2 |
| fragment: intrinsic air.fma | 0 | 0.0 | 1217 | 0.9 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 719 | 0.5 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| fragment: extra colour outputs | 0 | 0.0 | 405 | 0.3 |
| fragment: intrinsic air.saturate | 0 | 0.0 | 276 | 0.2 |
| fragment: intrinsic air.rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: intrinsic air.fast_rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: 64-bit integer | 0 | 0.0 | 256 | 0.2 |
| fragment: GEP index not 32-bit | 0 | 0.0 | 256 | 0.2 |
| fragment: local pointer (alloca/threadgroup) | 0 | 0.0 | 256 | 0.2 |
| fragment: intrinsic air.fast_floor | 0 | 0.0 | 229 | 0.2 |
| fragment: intrinsic air.fmin | 0 | 0.0 | 146 | 0.1 |
| fragment: texture query, D2, lod - | 0 | 0.0 | 84 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |
| fragment: intrinsic air.fabs | 0 | 0.0 | 41 | 0.0 |
| fragment: intrinsic air.fract | 0 | 0.0 | 32 | 0.0 |
| fragment: intrinsic air.clamp | 0 | 0.0 | 15 | 0.0 |
| fragment: insertvalue | 0 | 0.0 | 14 | 0.0 |
| fragment: struct member of a call result | 0 | 0.0 | 14 | 0.0 |
| fragment: array type | 0 | 0.0 | 14 | 0.0 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| vertex: attr * scale + offset beside other outputs (not captured) | 0 | 0.0 | 0 | 0.0 |
| fragment: control flow (branches) | 808 | 0.6 | 808 | 0.6 |
| fragment: 16/8-bit integers | 0 | 0.0 | 808 | 0.6 |
| fragment: intrinsic air.any | 0 | 0.0 | 808 | 0.6 |
| fragment: texture sample offset, D2, lod bias | 0 | 0.0 | 42298 | 31.2 |
| fragment: colour attachment input (in-place read) | 0 | 0.0 | 72537 | 53.5 |
| vertex: 16/8-bit integers | 0 | 0.0 | 79150 | 58.4 |
| fragment: intrinsic air.fast_saturate | 0 | 0.0 | 91528 | 67.6 |
| vertex: matrix form not captured | 1338 | 1.0 | 94977 | 70.1 |
| fragment: 16-bit memory | 0 | 0.0 | 105020 | 77.5 |

## Census after H1 + uv fma (bbbaef5), recorded vertex formats, the back end hook-up (a1f3b63) and Op::Sample (cd332a8)

Accepted: 1.0 % of binds (7 of 302 pipeline states), the first non-zero share. The vertex side of the main shape is selected; the 60 % vertex refusal is gone. Texture samples now lower to Op::Sample and are refused at selection by name until their registers are decoded.

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 1338 binds = 1.0 %, 7 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| fragment: control flow (branches) | 1261 | 0.9 | 55160 | 40.7 |
| fragment: 16/8-bit integers | 0 | 0.0 | 51330 | 37.9 |
| fragment: intrinsic air.any | 47453 | 35.0 | 50987 | 37.6 |
| fragment: colour attachment input (in-place read) | 27236 | 20.1 | 39862 | 29.4 |
| vertex: 16/8-bit integers | 26461 | 19.5 | 26461 | 19.5 |
| fragment: intrinsic air.fast_saturate | 0 | 0.0 | 15461 | 11.4 |
| fragment: 16-bit memory | 10043 | 7.4 | 10043 | 7.4 |
| fragment: null struct constant | 0 | 0.0 | 6436 | 4.8 |
| vertex: other | 6111 | 4.5 | 6111 | 4.5 |
| fragment: texture sampling | 5684 | 4.2 | 5698 | 4.2 |
| fragment: integer / conversion ops | 0 | 0.0 | 4652 | 3.4 |
| fragment: intrinsic air.fast_clamp | 297 | 0.2 | 4038 | 3.0 |
| fragment: intrinsic air.fwidth | 1399 | 1.0 | 2875 | 2.1 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| vertex: output undef / not plain | 1876 | 1.4 | 1876 | 1.4 |
| fragment: intrinsic air.dot | 0 | 0.0 | 1874 | 1.4 |
| fragment: intrinsic air.mix | 1537 | 1.1 | 1709 | 1.3 |
| fragment: intrinsic air.fmax | 0 | 0.0 | 1657 | 1.2 |
| fragment: intrinsic air.fast_sqrt | 0 | 0.0 | 1614 | 1.2 |
| fragment: intrinsic air.fma | 1124 | 0.8 | 1217 | 0.9 |
| vertex: matrix form not captured | 977 | 0.7 | 977 | 0.7 |
| fragment: unsupported intrinsic call | 0 | 0.0 | 719 | 0.5 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| fragment: extra colour outputs | 228 | 0.2 | 405 | 0.3 |
| fragment: intrinsic air.saturate | 130 | 0.1 | 276 | 0.2 |
| fragment: intrinsic air.fast_rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: intrinsic air.rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: GEP index not 32-bit | 0 | 0.0 | 256 | 0.2 |
| fragment: 64-bit integer | 0 | 0.0 | 256 | 0.2 |
| fragment: local pointer (alloca/threadgroup) | 0 | 0.0 | 256 | 0.2 |
| fragment: intrinsic air.fast_floor | 0 | 0.0 | 229 | 0.2 |
| fragment: intrinsic air.fmin | 0 | 0.0 | 146 | 0.1 |
| fragment: texture query, D2, lod - | 0 | 0.0 | 84 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |
| fragment: intrinsic air.fabs | 9 | 0.0 | 41 | 0.0 |
| fragment: intrinsic air.fract | 0 | 0.0 | 32 | 0.0 |
| fragment: intrinsic air.clamp | 0 | 0.0 | 15 | 0.0 |
| fragment: insertvalue | 0 | 0.0 | 14 | 0.0 |
| fragment: array type | 0 | 0.0 | 14 | 0.0 |
| fragment: struct member of a call result | 0 | 0.0 | 14 | 0.0 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| fragment: control flow (branches) | 2585 | 1.9 | 2585 | 1.9 |
| fragment: 16/8-bit integers | 1338 | 1.0 | 2585 | 1.9 |
| fragment: intrinsic air.any | 1338 | 1.0 | 42410 | 31.3 |
| fragment: colour attachment input (in-place read) | 28574 | 21.1 | 69646 | 51.4 |
| vertex: 16/8-bit integers | 1338 | 1.0 | 76259 | 56.3 |
| fragment: intrinsic air.fast_saturate | 1338 | 1.0 | 88637 | 65.4 |
| fragment: 16-bit memory | 11381 | 8.4 | 98680 | 72.8 |
| fragment: null struct constant | 1338 | 1.0 | 105116 | 77.6 |
| vertex: other | 1338 | 1.0 | 110918 | 81.9 |
| fragment: texture sampling | 7022 | 5.2 | 116616 | 86.1 |

## Census after constant folding of intrinsics and 8/16-bit integers in the IR

`any`/`all` lowered exactly (or/and of lanes) and folded with the function constants, so the branches on them fold too; sqrt/fwidth of constants folded (fwidth of a constant = 0), half fmax/fmin exact; i8/i16 kept zero-extended in I32 with masks and sign extension (memory, inputs refused). Accepted share unchanged at 1.0 %; control flow fell from 40.7 % to 4.4 % of binds (any refusal).

binds counted: 135490 over 302 specialised pipeline states (0 binds with an unresolved pipeline not counted)
accepted (both functions): 1338 binds = 1.0 %, 7 of 302 pipeline states

| refusal category | binds (first refusal) | % | binds (any refusal) | % |
|---|---|---|---|---|
| fragment: colour attachment input (in-place read) | 27236 | 20.1 | 39862 | 29.4 |
| fragment: texture sampling | 33938 | 25.0 | 33952 | 25.1 |
| vertex: 16-bit memory | 26461 | 19.5 | 26461 | 19.5 |
| fragment: intrinsic air.fast_saturate | 2821 | 2.1 | 15461 | 11.4 |
| fragment: 16-bit memory | 14689 | 10.8 | 14976 | 11.1 |
| fragment: unsupported intrinsic call | 11505 | 8.5 | 14329 | 10.6 |
| fragment: intrinsic air.saturate | 0 | 0.0 | 14101 | 10.4 |
| fragment: intrinsic air.fabs | 0 | 0.0 | 13875 | 10.2 |
| fragment: null struct constant | 0 | 0.0 | 6436 | 4.8 |
| vertex: other | 6111 | 4.5 | 6111 | 4.5 |
| fragment: control flow (branches) | 1332 | 1.0 | 5965 | 4.4 |
| fragment: intrinsic air.fwidth | 0 | 0.0 | 4540 | 3.4 |
| fragment: intrinsic air.fast_clamp | 3528 | 2.6 | 3814 | 2.8 |
| vertex: no library blob (source or unknown library) | 1877 | 1.4 | 1877 | 1.4 |
| fragment: no library blob (source or unknown library) | 0 | 0.0 | 1877 | 1.4 |
| vertex: output undef / not plain | 1876 | 1.4 | 1876 | 1.4 |
| fragment: intrinsic air.dot | 0 | 0.0 | 1874 | 1.4 |
| fragment: intrinsic air.mix | 0 | 0.0 | 1709 | 1.3 |
| fragment: intrinsic air.fast_sqrt | 0 | 0.0 | 1614 | 1.2 |
| fragment: intrinsic air.fma | 1124 | 0.8 | 1217 | 0.9 |
| vertex: matrix form not captured | 977 | 0.7 | 977 | 0.7 |
| vertex: depth / point-size output | 449 | 0.3 | 449 | 0.3 |
| fragment: point coordinate input | 0 | 0.0 | 449 | 0.3 |
| fragment: extra colour outputs | 228 | 0.2 | 405 | 0.3 |
| fragment: intrinsic air.rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: intrinsic air.fast_rsqrt | 0 | 0.0 | 258 | 0.2 |
| fragment: intrinsic air.fast_floor | 0 | 0.0 | 229 | 0.2 |
| fragment: texture query, D2, lod - | 0 | 0.0 | 84 | 0.1 |
| fragment: depth / point-size output | 0 | 0.0 | 84 | 0.1 |
| fragment: intrinsic air.clamp | 0 | 0.0 | 48 | 0.0 |
| fragment: intrinsic air.fract | 0 | 0.0 | 32 | 0.0 |
| fragment: struct member of a call result | 0 | 0.0 | 14 | 0.0 |
| fragment: array type | 0 | 0.0 | 14 | 0.0 |
| fragment: insertvalue | 0 | 0.0 | 14 | 0.0 |

If solved (a pipeline counts once none of its refusals is left):

| category solved | alone: binds accepted | % | cumulative (this and all above) | % |
|---|---|---|---|---|
| fragment: colour attachment input (in-place read) | 28574 | 21.1 | 28574 | 21.1 |
| fragment: texture sampling | 35276 | 26.0 | 62512 | 46.1 |
| vertex: 16-bit memory | 1338 | 1.0 | 69139 | 51.0 |
| fragment: intrinsic air.fast_saturate | 1338 | 1.0 | 81517 | 60.2 |
| fragment: 16-bit memory | 14200 | 10.5 | 94379 | 69.7 |
| fragment: unsupported intrinsic call | 1338 | 1.0 | 94379 | 69.7 |
| fragment: intrinsic air.saturate | 1338 | 1.0 | 94379 | 69.7 |
| fragment: intrinsic air.fabs | 1338 | 1.0 | 105721 | 78.0 |
| fragment: null struct constant | 1338 | 1.0 | 112157 | 82.8 |
| vertex: other | 1338 | 1.0 | 116294 | 85.8 |

## State at handover 2026-12-17: final census (main at 6863489)

Command (offline; run1 trace and blobs live outside git in `~/idroid-m0/run1`):
```
cd compiler && cargo build --offline --release --example census
python3 compiler/tools/census.py ~/idroid-m0/run1
```
The working tree also had an uncommitted edit to `compiler/src/tileread_f32.rs`, by another work stream. That file is not on the census path.

**Definitions**
- **compiles**: both functions of a pipeline lower, optimise and are selected by smelt-shaderc. For a fragment shader that means `varying::select_pixel` or the back-end selection.
- **drawable**: it compiles, and smelt-cmd has measured its target formats (BGRA8Unorm/RGBA8Unorm), its blending and its vertex output count.
- Binds are `setRenderPipelineState` calls from frame 1245 on; there are 135,490 of them over 302 pipeline states.

**Result**
- compiles: **25,329 binds = 18.7 %**
- drawable: **300 binds = 0.2 %** (2 pipeline states)

**What made the jump from 1.0 % to 18.7 %: single-sample programs**
- The shape is one texture sample, coordinate from a varying, bias from a float uniform, multiplied by a half uniform h:
  - fin_a shape: out = (h·s.a, h·s.a, h·s.a, s.a), 18,228 binds;
  - fin_rgb shape: out = (h·s.rgb, s.a), 5,763 binds.
- The code is `isel::single_sample_program`, which uses `isel::fin_a_program` and `isel::fin_rgb_program`, built from instruction forms with named fields.
- Each program is checked word for word against a vendor capture of the same shape (fin_a, fin_rgb) in tests that read the capture locally.
- The write word is compared by form: ours is 80126c6a, the vendor's 8013686a, both form 8002006a.
- In the iOS shaders h is a half in buffer 1 at byte 148 and the bias a float in buffer 2. The command side therefore builds one constant block at commit, bias (f32) then h (half widened exactly to f32). That block is the `PixelProgram.block` field, read through `smelt-cmd draws::ConstSrc`.
- Copying at commit is safe for run1, checked offline:
  - all these draws bind real MTLBuffers, never setBytes;
  - those buffers are never a compute, blit or render-target destination;
  - no shader binds them writable (`CENSUS_BUFW`).

**Not yet done for these programs**
- **Own phone runs passed (2026-12-17 20:51):** fin_rgb_ours and fin_a_ours, our programs with the constant block built by the command side, PASS 1024/1024 (expected colours ff7a4c77, 5c424242, ABGR). The run1 iOS layout itself (two buffers) has not been drawn by us.
- `doutu_hi` = 4 is a guess.
- They are not drawable in run1, because c1 RGBA16F and c2 R32F stay live in their passes (next section).

**Liveness of extra colour targets** (the census reads in-place reads from the AIR metadata via `CENSUS_RTIN`; on the 75 fragments that lower it matches the lowered reads)
- R32F is never stored in run1.
- In passes with an RGBA16F c0, c1 is dead in 3,538 of 3,547; 3 read it in place and 6 are unknown.
- Correction of an earlier statement in this file: the 1,301 premultiplied binds do not "keep a stored R32F c2". c2 is memoryless and kept live only by in-place reads from other pipelines of the pass.

**Ranked blockers (sets that unlock whole pipelines)**

| features to solve | binds | % |
|---|---|---|
| premultiplied over + R32F + RGBA16F target | 24,992 | 18.4 |
| R32F + RGBA16F + branch on a value refused earlier | 14,489 | 10.7 |
| R32F + RGBA16F + fragment 16-bit memory | 12,192 | 9.0 |
| premultiplied over + RGBA16F + texture sampling | 11,159 | 8.2 |
| RGBA16F + fmt554 + texture sampling | 10,557 | 7.8 |
| blending + RGBA16F + texture sampling | 10,554 | 7.8 |
| RGBA16F + texture sampling | 10,552 | 7.8 |
| premultiplied over + texture sampling + vertex other | 8,080 | 6.0 |
| premultiplied over + fmt554 + texture sampling | 7,951 | 5.9 |
| premultiplied over + texture sampling | 7,950 | 5.9 |

The first row is not overstated, but it is a format block.
- Its pipelines are the two single-sample programs. They write only c0.
- In 1,819 of their passes c1 and c2 are attached memoryless and untouched. In about 1,281 passes other pipelines (`fixed_frag_lph_cph` on c1, `path_blit_frag_lph` on c2) read them in place.
- census.py checks the premultiplied write (`isel::premul_over`: f4b22c6a for an ALU colour) only when c0 is the single live target, so it is not reached here.
- **What would unlock the row:** pass and target words for c0 8-bit + c1 RGBA16F + c2 R32F with a draw writing only c0; c0's tile offset in that layout; the per-draw output state. None is captured. A vendor capture of exactly that pass is the next step.
- The premultiplied write f402006a is allowed on vendor evidence only (capbl2 pc1/pc3 for f4b22c6a, bl3/pc2 for f4b2286a); no own run has used it.

**Files needed outside git**
- `~/idroid-m0/run1`: the iOS trace and shader blobs.
- `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/fin/run/out/{fin_a,fin_rgb}.va.ta3d`: the captures for the word-for-word tests (compiler/src/isel.rs reads them there).

**Update 2026-12-18: premultiplied over measured (phone run pm2, PASS 1024/1024)**
- census.py no longer refuses premultiplied-over pipelines; "draw: blending not measured" remains for other blend modes.
- compiles: 25,329 binds = 18.7 % (unchanged); drawable: 300 binds = 0.2 %, 2 of 302 pipeline states (unchanged; the pipelines with premultiplied over are still held by other refusals, so the table below is the next lever).
- "If solved", top 5 (alone / cumulative binds):
  1. target format RGBA16Float: 1,206 (0.9 %) / 1,206 (0.9 %)
  2. target format R32Float: 300 (0.2 %) / 25,292 (18.7 %)
  3. branch on a value refused earlier: 307 (0.2 %) / 38,813 (28.6 %)
  4. 16-bit memory: 312 (0.2 %) / 58,292 (43.0 %)
  5. unsupported intrinsic call: 390 (0.3 %) / 70,428 (52.0 %)

### 2026-12-18 00:25: after pm3
`census.py` counts c1 RGBA16Float and c2 R32Float as measured (`IOS3_EXTRA`, phone run pm3). Compiles 25,329 = 18.7 %; **drawable 24,386 binds
= 18.0 %, 6 of 302 pipeline states** (was 300 = 0.2 %). 44 words of the pass in pm3 still come from captures (PHONE-RUNS.md pm3).

## 2026-12-18: census of the iOS system metallibs (libcensus)
`compiler/examples/libcensus.rs` over the loose `*.metallib` files of the iOS root on the phone (copied read-only, kept outside git): 316 files, 588 MB, 281 parse as metallibs (35 do not), 41,873 functions. Each function runs through `census` unspecialised (no function constants), so a function that needs constants counts as refused.

| stage | compile |
|---|---|
| vertex | 6 / 1,414 = 0.4 % |
| fragment | 20 / 2,579 = 0.8 % |
| kernel | 0 / 24,472 = 0 % (census has no compute path: every kernel ends at "not a vertex or fragment function" at best) |
| other (visible/extern/exported, not stages) | 0 / 13,408 |

Top refusals (functions): other: air specialize, entry not found 12,892; kernel: builtin ThreadgroupPositionInGrid 4,954; kernel: builtin ThreadsPerGrid 4,624; kernel: 8/16-bit integer input 3,816; kernel: builtin ThreadPositionInThreadgroup 1,532; kernel: control flow 1,464; kernel: builtin ThreadIndexInSimdgroup 1,450; kernel: type Int 1,415; kernel: threadgroup parameter 1,042; kernel: 8/16-bit integer loads 862; kernel: texture form 524; other: air decode 513; vertex: patch (tessellation) stage 449; kernel: imageblock parameter 428; kernel: air specialize 339. Vertex/fragment only: vertex patch 449, fragment colour output form 265, fragment control flow 257, fast_rsqrt 256, conversion 234, FrontFacing 182.

Frameworks by functions (compile %): GESS 12,836 (0); MetalPerformanceShaders 7,928 (0); CoreImage 3,911 (0); ShaderGraph 3,282 (0); Espresso 1,988 (0); AvatarKit 971 (0.6); CoreRE 954 (0); VFX 651 (0.2); GPUToolsReplay 603 (0.2); ComputeGraph 561 (0); CorePhotogrammetry 556 (0); QuartzCore 498 (0.8); NRFV3 437 (0); Morpheus 364 (0); VectorKit 353 (0.8).

Compared with run1 (18.7 % of the binds compile): the system libraries are mostly compute (58 % kernels) and not weighted by use. The bind census counts what the boot actually draws; this one counts everything shipped. Not in loose files: the dyld shared cache files are 6.25 GB in all, and the metallibs embedded in it (`__TEXT,__metallib`) were not extracted or measured.

## 2026-12-18: what the Home Screen needs (census restricted to the render server)

**How the Home Screen is identified.** The stream (`m0/10198.*`) is the host's, one device, no iOS process names (M0-NOTES gap 1).
The one per-client handle is the Metal command queue: `commandBuffer` has the queue as receiver (`m2v.split`/`m2v.part`
continuations are followed up to it). `census.py RUN --list-queues` gives six queues with binds; one is the render server
(backboardd, the process that draws SpringBoard's UI and the only big GPU client in `census.txt`):

| queue | binds (all frames) | frames |
|---|---|---|
| 33 (render server) | 151,651 | 0-3120 |
| 19 (host's own present pass) | 3,121 | 1-3121 |
| 18783 | 1,597 | 107-2963 |
| 9467 | 701 | 98-173 |
| 23032 | 311 | 2955-2961 |
| 19970 | 5 | 134-255 |

Queue 33 is the Home Screen; the others are one-off clients or the host. What the trace cannot do: separate idle Home Screen
from page drags / folder / Control Center / Settings inside frames 1245+ (no timeline marks), or SpringBoard from backboardd
inside queue 33. Added to census.py (default output unchanged): `--queue N` (repeatable), `--until-frame`, `--list-queues`, `--pipelines`.

**Numbers** (`census.py RUN --queue 33`, frames from 1245): 131,857 binds (97.3 % of the 135,490) over 262 pipeline states.
- compiles (both functions): 25,517 binds = **19.4 %**
- drawable today: 24,559 binds = **18.6 %**, 9 of 262 pipeline states (the whole-trace figure above is 18.7 % / 0.2 %, measured earlier)

Refusals, binds with the refusal first / any (top 10 by any):
fragment texture sampling 27,067 / 27,198 (20.6 %); fragment 16-bit memory 19,477 / 25,613 (19.4 %); vertex ALU general rule 24,896 / 24,896 (18.9 %);
fragment unsupported intrinsic call 17,582 / 20,191 (15.3 %); fragment branch on a refused value 0 / 16,903 (12.8 %);
air.fwidth 3,067 / 14,436 (10.9 %); draw blending not measured 0 / 12,320 (9.3 %); fragment position input 0 / 12,318 (9.3 %);
air.dot 2,886 / 8,413 (6.4 %); air.fast_sqrt 123 / 8,014 (6.1 %). Next: null struct constant 6,406; vertex other 6,096; RGBA16Float target not measured 5,643.

**Pipelines (binds, blocker).** The largest by binds, all one colour layout c0 BGRA8 + c1 RGBA16Float (+ c2 R32Float):
- 18,189 + 5,733 `fixed_vert_lph_spc`+`fixed_frag_lph_cph`, c0 blend: drawable.
- 12,338 same pair, no blend: fragment texture sampling.
- 10,738 same pair, blend: fragment unsupported intrinsic call.
- 9,033 same pair: fragment 16-bit memory.  3,626 same pair: 16-bit memory + branch on a refused value.
- 6,152 `path_blit_vert_lph`+`path_clear_frag_lph`: vertex ALU; fragment null struct constant.
- 6,152 `path_cubic_vert_1_lph`+`path_cubic_frag_lph`: vertex ALU; fragment position input; blending not measured.
- 6,152 `path_blit_vert_lph`+`path_blit_frag_lph`: vertex ALU; fragment other.
- 6,136 `path_rect_vert_lph`+`path_rect_frag_lph`: vertex ALU; fragment position input; blending not measured.
- 5,669 `downsample_blur_vert_lph`+`variable_blur_downsample_frag_lph`: fragment texture sampling.
- 2,322 / 1,986 / 1,979 further `fixed` specialisations: intrinsics (fwidth, sqrt, rsqrt, dot), 16-bit memory, branch on a refused value.
Full list: `census.py RUN --queue 33 --pipelines` (PIPE lines, 262 states).

## Census by what was drawn equal on the phone (own7, 2026-12-23)
Fragment programs only, 135,490 binds of run1. The censuses above say what the compiler accepts; this one says what is ours in iOS's passes. A program with data
is used only where the vendor's live program for the pipeline was read and rounds where ours does (`platform/src/uiown-seen.txt`, 14 programs; how: pvr/SOLVER-NOTES.md).

| | binds | share |
|---|---|---|
| drawn in own7, every picture EQUAL: s.a x factor, colour x factor, colour x s.a x factor | 29,192 | 21.5 % |
| on the list, not shown to be drawn there (two of them, 97 binds, were EQUAL in earlier runs) | 1,350 | 1.0 % |
| the moved colour, word for word the vendor's program | 395 | 0.3 % |
| taken off the list: they read a constant of the draw and were never drawn by us (571d28, 9f531a, 5841a3) | 1,427 | 1.1 % |

The largest ones missing: the colour matrix 89802d (12,338, 9.1 %), the dither fa28a3 (10,738, 7.9 %), four path shaders (24,712, 18.2 %; three of them do not write colour 0), the blur's
downsample 8b2161 (5,675, 4.2 %).
