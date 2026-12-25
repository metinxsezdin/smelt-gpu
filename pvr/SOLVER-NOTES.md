# Field solver: automatic decoding of encodings from existing captures (offline, 2026-12-18)

`pvr/tools/solver/` takes many (input variables -> vendor words) records and finds bit fields by search. It has no LLM
in the loop and it does not guess. Python 3 stdlib only. Run: `python3 pvr/tools/solver/crosscheck.py`. This runs the solver on
every record set, prints the field table and compares it with the hand-decoded fields. The full table, with offsets and
table values, goes to `$PVRSP/solver/fields.json`. Record caches are `$PVRSP/solver/{alu,tex}.json` (about 200 KB). The run
takes about 1.5 s; building the caches from the dumps the first time takes a few seconds.

## iOS's arithmetic from our own shaders: live1, twins2b, twins3, twins4 (2026-12-24)

**Shown by EQUAL passes: 30,466 of 135,490 fragment binds = 22.5 %** (own7 to own9; since own7 new: a5df0b 977, 4859fa 297).

**Question:** which GLSL makes the vendor's compiler round where its live programs do? **live1** ran 19 live programs in our harness (fixed_frag_lph_cph alone): 19 of 19 word for word, 18 of
18 pictures equal to the models (8ff2dc: the product rounded before its factor; the dither: noise - 0.5 rounded; the others: once). Each package below has its bar frozen before its run and is
scored once: all pictures of a form equal the live model in all 4,096 pixels, and the program has the live one's roundings.

| Package | Form | Result |
|---|---|---|
| twins2b | NoContraction, on some or on all operations | not met: folded, one rounding |
| twins2b | OpQuantizeToF16 | pictures exact in 7 of 7, but 192 to 237 words that judge.py cannot read: not met |
| twins3 | 16-bit types, texel and factor in several forms | not met in 8 of 8 groups. Seen afterwards, not part of the bar: the colour pictures are "every step rounded, the texel too" |
| twins4 `one`, `zero` | one more f32 step (x 1, + 0) between sampler and rounding | not met |
| **twins4 `xr`** | the decoding of XR formats behind a flag, as metal2vulkan writes it into iOS's shaders | **met, 8 of 8** (colour x texel x factor 4, dither 4) |

The `xr` programs are 62 to 72 words for colour x texel x factor (live: 122) and 158 to 170 for the dither (live: 300 to 314).

**In the compiler:** `varying::rounded_product` takes factor x half(half(colour) x half(texel)), alpha without the factor, on BGRA8 at tile word 2, with the program of twins4 whole
(`isel::rounded_product_program`). Register 11 is the factor, 18 the bias, 17 the XR flag: 0, because `uiown` lets our programs sample BGRA8 and A8 alone. Every rounding less or elsewhere
stays refused. The colour is a half in iOS's program too.

**judge.py** has a second way for such a program (`exact`): the vendor's tree against the tree of our words, halves of the inputs included, and our words against our form. It does not see which
channel of texel or colour a register holds: swapping red and blue of the texel in the form still passes. The compiler answers for ours (it takes the order r, g, b, a alone), the picture of the
drawn function for the vendor's.

**sums.py** reads the dithers' tails as graphs of values with their predicates. iOS's alpha: sat(a + (0 < a < 1 ? half(noise - 0.5) q : 0)); a colour: factor x min(limit, half(noise - 0.5) q a + c),
the limit infinite where a colour lies above its alpha. twins4's `xr` has the live graph (blended: fa28a3 and 09f436; not blended: bcb279). Blind test: see the file; it shows no wrong yes, and had no
case for a right one. 50ca5c is refused (an operation not decoded: bits 7 and 49). Not compared by it: what stands before the tail, and the numbers behind shared registers.

**The list has 22 programs** (own21): 8ff2dc and the dithers fa28a3 and 09f436 came last. Not on it, each by a switch of its own and three hashes, in shadow runs without turns alone:
path_cubic and path_blit (`SMELT_UI_OWN_PATHS`), the colour matrix 89802d (`SMELT_UI_OWN_MATRIX`).

**What counts as shown for the matrix is told by path:** limit 0 first. Its two ways of limiting colours are calculated, not drawn, until a pass has a limit above 0; every recorded pass has limit 0 and one
matrix (7c0241b1).

**wordcheck.py** holds every word a job of ours writes that depends on the fragment program against captures: start, iterators, entry, program, transfer code and lengths, state. 33 programs, 2,232
captures: no wrong word (own21, own22: WORDS-OK in their folders). 16 are in no capture whole; what differs there are decoded fields.

**Mistakes on the way:** own19 refused every pass with an RGBA8 texture, own20 every pass with 8ff2dc (15 constants, a limit of 7 in another module). Both times uiown's tests were green, because no
recorded pass in them had the case. A program goes to the phone only when a recorded pass with it is in the test, or its absence is said.

**The list had 19 programs** at f531d5e. New: 86b6e6 (5,763 binds), 4502df (742), f7c71e (142), c9b758 (112), dceb0e (0): 6,759 binds, 5.0 %. **None of the five has been seen drawn EQUAL yet** (own8 to own10: `uiown` refused every pass with an RGBA8 texture, and 86b6e6, 4502df and f7c71e sample nothing else; allowed since), and no
recorded pass has 86b6e6, 4502df or c9b758 in a job of ours. Bit 13 of a sample's first word: a fourth channel is written (clear in 36 of 215 captures, none of which uses channel 3; set in all 177 that
do; seven pairs of captures differ in it alone).

## Where the vendor's live programs round, and learn9's fragments (2026-12-23)

**The reference is the live program.** The UI cache on the phone keeps the vendor's compile of every pipeline iOS used (`uicache.rs`; $PVRSP/uicache, never in
git): 433 files, 250 pipelines, 243 different fragment programs. No translation of iOS's modules gave them: capfac3 had both forms metal2vulkan knows for
a device with 16-bit arithmetic, and neither was the live program in any of nine shaders. Read off the live programs:
- factor x s.a, factor x colour, colour x s.a, factor x colour x s.a: one rounding, at the output. As ours.
- factor x colour x s.rgb: half(factor x half(half(colour) x texel)). Not ours. The live pass both4 bad-1: this fits 663 or 664 of 692 differing pixels, one
  rounding none; the other 28 or 29 are not explained, and the pass's second draw covers all of them.
- the dither: half(noise - 0.5), all else in f32.

**Share in use: 29,192 of 135,490 fragment binds = 21.5 %** (own7: 199 of 199 submits EQUAL, 660 of 2,296 fragment draws ours, 638 with a factor other than 0 and 1). It
counts only what was seen drawn there: 75c2cb s.a x factor (18,225), f97c01 colour x factor (9,066), 0148e7 colour x s.a x factor (1,901). 9baacf and 26ab8d (97 binds) had
equal pictures in earlier runs and are not counted. On the list but not shown to be drawn: a5df0b (977; placed in own7, no draw can be tied to it), ceeeb0, 58a1c3, 40ff82, 6c95c2,
47cdd4, 9eb3a8, d44aee (276 together). An id is `learn4work/pipes.py`'s: the first 6 digits of sha256 of function, constants and colour 0's state.

**judge.py** says so for a program: trees of products and roundings, compared with our compiler's form, then the same function (resources, samples, channels,
input registers, the write). Blind on capfac3's 40 programs of known pictures: 18 called equal, none wrongly. Its result is `platform/src/uiown-seen.txt`,
14 lines of hashes. What it does not see: which byte of a buffer the vendor reads (such a function must have been drawn with an equal picture), a clamp,
and bits 55 and 56, which are not explained.

**Decoded since round 8**, each from learn3 to 6, 8 and the seen half of learn9:
- a sample's register: bit 32 + 2 x bit 22 + 4 x bit 26 of its words (162 programs; registers 0, 2, 5, 6, 7; no other bit fits).
- bit 57, floor: of operand C behind its sign, not of the result. A move cannot tell the two apart; add, select and fma can (r9f_077, r9f_149, r9s_039).
- a paired operation: operand A has a sign for each half, bit 47 the low one, bit 78 the high one.

**twins1 (2026-12-23 20:06): the bar is not met.** Shaders of our own that round where the live programs do, by converting to 16 bits and back: the vendor's compiler
folds every inner pair away, in the products and in the dither, and only the output's rounding is left (both controls were word for word learn8's). capfac3's
converted form was folded too although metal2vulkan decorates it NoContraction, so that decoration does not keep a rounding. capfac3's 16-bit form keeps all
of them, the texel's too, and works on pairs; the live program does neither. That form was made for a device with every float control, and its programs
have a guard for missing textures that the live ones lack: the phone's description differs from mine in more than the halves. The live modules
themselves can be had: `M2V_DUMP_SPIRV=folder` in the running iDroid writes each module handed to the driver (metal2vulkan-runtime render.rs, stage_module).

**The live modules (own7, 2026-12-23 20:40, 513 files, never in git)** hold halves by converting to 16 bits and back, NoContraction, with products in 32 bits and next to no
float controls: the form of capfac3's `n`, not 16-bit arithmetic. What capfac2 and capfac3 lacked was the device's `nullDescriptor`: with shaderFloat16 and it,
our copy of metal2vulkan writes 24 of 24 vertex and 20 of 24 fragment modules byte for byte as in the dump; the other four were not in that run. Why the
driver keeps the inner rounding of colour x texel in such a module and not in ours is open: live1 (`genfac.py --live`) asks it.

**learn9, blind, once, frozen at 01893c7: 325 equal, 484 open, 124 misread of 933.** The bar (no misread) is missed, so nothing general is emitted. Of the 66 in
the seen half, 56 were the scorer's: it took a copied varying for four used channels, and counted inputs of values nobody reads. The last ten gave the two
corrections above, and folded comparisons and negated uniforms in the scorer. After them the seen half has no misread, which proves nothing: it was fitted
to it. The held half had 58 misread then.

**The held half again, blind, with the corrected version (freeze11, 21:32): 220 equal, 235 open, 4 misread of 459.** The bar is missed once more; the general path stays closed.
Read afterwards, none of the four has a misread group: two (r9f_050, r9x_019) use constants which the program of the draw calculates and the scorer has no candidate for, two (r9h_106,
r9x_030) are equal at a tolerance of 0.004 and 0.016 in place of 0.0011: roundings in chains of halves. learn9 is used up as a blind test. The next one needs new shaders, and before it:
calculated constants, the order of roundings in halves, and more of what is open (half of the programs: square roots and reciprocals, reads in place, `min`/`max` of comparisons).

## Method (core.py)
1. Constant bits. Noise bits are bits that differ between records whose variables are all equal (operands,
   allocations); they are excluded.
2. One-variable diff: for each pair of records that differs in exactly one variable X, the bits that flip are
   candidates for X (evidence `pair`). If there are 16 or more records, a bit that matches X on every record is also
   admitted (evidence `fit`). With about 560 hypotheses per bit, a chance match has p < 1%.
3. Bit slices. A bit is matched to bit s of t(X) when it equals that bit on every record. t is one of X, X+-1, X+-2,
   X>>1 or log2 X. This also finds fields whose bits are not next to each other.
4. The remaining bits that are a function of X are split into runs inside a 32-bit word. Each run is fitted as
   a*X + c (a = +-2^k). If that fails it is kept as a table.
5. A field is **decoded** only if:
   - it has 3 or more distinct field values,
   - the fit holds on every record,
   - no bit is also claimed by another variable,
   - for a table, at least 3 records repeat a value.
   1-bit rule (user decision 2026-12-18): a 1-bit field counts as decoded when both values were captured, changing the
   setting flips exactly that bit and no other, and this holds on every record. Applies to 1-bit fields only.
   Anything else is `partial` or unknown.
   In the ALU pools only, a leave-one-out pass runs: if dropping one record decodes 2 or more extra fields, that record
   is named in the output (`left out`). It is never dropped silently.

Inputs:
- `alu.py`: ALU batch 4 (`alu/out`, 150 programs). The op group is the last non-memory group whose (length, low byte)
  shape is not in `base`. The register variables come from `alu_ana.samples()`, that is, through the hand-decoded store
  data field (bits 25-27). The ALU results therefore depend on that field.
  - Integer forms (iadd, isub, iadd16) are pooled and cut to 64 bits: the 8-byte add is the first 8 bytes of the
    12-byte form (ISA-ALU-NOTES).
- `tex.py`: image entry (8 words) and sampler entry (4 words) through the descriptor pair at 0x8000020c00, using
  texstate.py loaders. The variables are the numeric CONFIG keys. The records are 102 captures from cap6, cap9,
  capst, captw, capmix3, capfbc, k03base and capsamp1 (122 records).
  - lodbias is a float knob: one signed key `lodbias*256` for every record (ints too).
  - Variables missing from some batches are skipped.

## Cross-check against hand-decoded fields: 6 of 10 reproduced at the same positions
| set | field | hand | solver |
|---|---|---|---|
| ALU int (22 records) | dst | 19, 41, 53, 59 | decoded, same (fit) |
| ALU int | add a (lower register) | 15, 38, 37, 40 | decoded, same |
| ALU int | add b | 6, 16, 17, 36 | decoded, same |
| image | W-1 | 27-31 + 32-33 | decoded, same (pair) |
| image | H-1 | 42-47 | decoded, same (fit) |
| sampler | border/2 | 64, 65 | decoded, same (pair) |
| sampler | min / mip | 42 / 44 | partial: a 1-bit field has only 2 values (cannot meet the >= 3 rule; correct) |
| sampler | U / V address mode | 45-47 / 48-50 | partial: addru = addrv in all but 2 captures, so the solver keeps them apart and does not decode |

## New fields (decoded by the solver, not decoded by hand before)
| set | field | bits (value bit 0, 1, ...) | evidence |
|---|---|---|---|
| ALU conversions, 8-byte form (u2f, i2f, f2u, f2i; 12 records) | dst | 9, 10, 23 | pair, 7 values |
| same | source | 18, 22, 21 | pair, 7 values |
| ALU fmulk 4-byte form (7 records; fmulk_64_5 left out and named) | dst | 4, 16, 24 | pair, 6 values |
| ALU fmul 4-byte form (20 records) | dst | 4, 16, 24, bit 3 never seen | partial, fit: agrees with fmulk |
| ALU fadd 4-byte form (18 records) | dst bits 1, 2 | 16, 24 | fit; bit 4 is noise in that pool (fnadd/faadd differ) |
| image | texfmt code | 16-21 table (5 values) | fit; agrees with texstate SFMT codes at 16 |
These are not tested on held-out captures. A field counts only once a new batch predicts it.

## capsamp1 (2026-12-18, 20 records added; 0 noise, 0 unknown sampler bits)
Dumps good: all 20 exit=1 only from the picture check (want untextured 0xff0000ff, got texture 0xff4e5030, 112 words).
| field | bits (sampler 128-bit) | values | status |
|---|---|---|---|
| U address | 45-46 table {0,1,2,0} + 47 set only for 3 (pair) = 3-bit code {0:0,1:1,2:2,3:4}; W copy at 51-53 | 4 | decoded (U/V now separated) |
| V address | 48-49 + 50, same code | 4 | decoded |
| aniso | log2 at 37-39 (1,2,4,8,16) | 5 | decoded |
| maxLod | maxLod x2 at 32-36 (0,1,2,4 seen; bit 32 always 0) | 4 | decoded, only seen values allowed |
| lodBias | bits 7-12 = 31 + 2 x bias (-2.5,-1,0,0.5,1,2); w0 = 0xfff + bias x 256 | 6 | decoded |
| mag / min / mip / unnorm | 40 / 42 / 44 / 56, each flips exactly its bit | 2 | decoded (1-bit rule) |
smelt-cmd `texstate::sampler` reproduces all 20 words (SMELT_TEXFIX with capsamp1/out, 90 samplers equal); unseen
maxLod / aniso / bias, W != U and address > 3 are refused by name. Filters, mip and unnorm are decoded under the 1-bit rule (capsamp1).
Home screen: nearest + clampToEdge (addr 2) and clampToZero (addr 3 + border tb) are covered.

## Still unknown or ambiguous
- Float sources (fmul/fadd hi/lo are partial), fma, imad, iaddk, imul, ineg, fneg, the 12-byte conversions: too few
  records per form, or no one-variable pairs.

## Next capture (written, not run)
`nextjobs.py` writes `$PVRSP/solver/jobs.txt`: 10 cap6-syntax texture jobs. Each changes one variable from the cap6
base: addru 2/3, addrv 1/3, aniso 2/8, maxlod 1/2, lodbias -1/0.5. It also writes `$PVRSP/solver/alu_rows.json`: 24
alu_gen-shaped rows that move one operand at a time (fmul/fadd dst and sources, fma c, f2u dst).

## Which sampler settings iOS uses (counts only; sources: idroid-m0 run1 census.txt / census_ui.txt)
newSamplerStateWithDescriptor: 13 created in run1 (census_ui home slice: 1), but 29541 setFragmentSamplerStates calls
in the home slice. shadow1 20261218-050127 logs and platform tests/ios_rings.rs fixtures carry no descriptor values;
no count2 data found. Shader-embedded (constexpr) samplers are not in these counts.
| setting | values seen (count of states, run1) | home slice | decoded? |
|---|---|---|---|
| min/magFilter (always equal) | 0 nearest: 7, 1 linear: 4, 2 (not a public Metal value, unknown): 2 | 0 | min partial (1 bit), mag not |
| mipFilter | 0 (notMipmapped): 13 | 0 | partial (1 bit); only the base value used |
| s/tAddressMode (always equal) | 0 clampToEdge: 11, 4 clampToZero: 2 | 4 | partial (U/V not separated) |
| maxAnisotropy | 1: 13 | 1 | not decoded; not used |
| compareFunction | 0: 13 | 0 | not in capsamp1 (unused) |
| normalizedCoordinates | True: 13 | True | unnorm not decoded |
| lod clamps / lodBias | not recorded by the census | - | maxlod/lodbias not decoded |
Textures (top-40 rows, run1): RGBA16Float 3333, R16Float 1478, BGRA8Unorm 1169, R32Float 495, R8Unorm 359,
RG16Float 225, RG8Unorm 180, R8Uint 135, RGBA8Unorm 90; storage shared 3772 / private 1952 / memoryless 1740.
So capsamp1 matters most for: min/mag linear vs nearest, address 0 (Vulkan clamp-to-edge = addr 2) and clampToZero
(nearest Vulkan: addr 3 + border tb), U/V kept equal. aniso, mip, lodbias are nice-to-have (iOS home: unused).
`pvr/tools/gencapsamp.py` writes `$PVRSP/capsamp1` (20 jobs, one setting each from cap6 base; NOT run).

## Learn loop, round 11 (2026-12-23): what 31.1 % means; the half factor; iterators corrected; learn9 and capfac2

**The share is run1's display state.** Function constant 42 of `fixed_frag_lph_cph` multiplies by a half for the whole display (fragment buffer 1, byte 148). It is on in 132,625 of run1's 141,761
draws with that function; it was off in every live pass until both4 (2026-12-23, 05:32), where it is on. Each of the eight large run1 pipelines compared has a live twin that differs in this constant alone. The value, read from run1's
recorded buffers, is 0.9214 in 84,581 draws (about a quarter of the values read are implausible: pages rewritten before the draw). What switches it on is not known.

| before half-rounding went out | binds | share |
|---|---|---|
| counted as drawable | 42,127 | 31.1 % |
| of these with the factor on | 39,930 | 29.5 % |
| of these with constant 42 off | 2,197 | 1.6 % |

own1 to own6 were EQUAL with programs of ours for shaders with the factor off, own6 in 379 of 1,027 draws. That is the figure for iOS as it runs today; it is not a share of run1.
(Round 10's "h = 1.067" was wrong: the test had switched constant 42 on there.)

**half-rounding: our programs for the factor and for colour x sample were wrong by one step; they are out (2026-12-23).** iOS's shaders compute in half: every operation rounds. Ours computed in f32
and rounded once, at the output, and the lowering left no trace of it. Now every rounding of a fragment function is an operation (`Soft::RoundHalf`), `passes::rounding` drops the one in front of the
output, and any other refuses the shader by the name **half-rounding**. `SMELT_UI_OWN=5` alone still takes such programs, for measuring, and says so.

(Superseded: 21.5 %, see the newest section.) Honest share: **2,173 of 135,490 binds = 1.6 %** (before 31.1 %): samples as they are, clamped or in another order, and moved colours. Out went 39,930 binds with the factor and 24 of colour x sample.
What is left computes nothing in half; the moved colour is used only where it is the vendor's program word for word (`uiown`, own-differs).

Evidence: capfac2 (236 of 236 PASS, `genfac.py --score`), predictions frozen before the run. iOS's modules through the vendor's driver give the picture of "every step rounded" in 0 of 4,096
pixels otherwise, in every job with a prediction; our GLSL twin gives ours. At the factor 0.9214 texels 108, 146 and 172 of h * s.aaa differ; colour x sample without a factor in 77 and 120 pixels.
Live: both4 (own-vert's run), 112 passes EQUAL, 3 DIFFERENT, each 692 pixels by one step, in a pass whose draw of ours is colour x alpha x factor. The factor was on there (constant 42).

**A control of capfac2 failed, so its modules are not the running iOS's.** The vendor's programs for the controls (constant 42 off) should have been the ones the live passes hold. They are not: the live moved
colour is five groups, word for word ours; capfac2's is a long one that rounds explicitly. The modules were made with metal2vulkan's runtime-floor profile, which has no 16-bit arithmetic; [guess, not
measured] the running iOS translates for a device that has it. So capfac2 proves that the roundings matter and how large the error is. Which roundings the vendor keeps in a LIVE program must come from live programs and pictures.
capfac2's rows 16-31 (colour gradients) are the same matter: iOS's module there against a twin that is our program; nothing in them speaks against the live moved colour.

**Iterators of colour x sample were mislabelled** (found by the vertex agent): the row is `u v r g | b a`, coordinate in slots 4-5, colour in 6-9. Our own list was wrong for a vertex program of ours; passes
that copy the vendor's block were right.

**read2 opens nothing by itself:** learn's `t8` is not iOS's colour matrix (iOS blends with d.rgb * q.x and has a flag that skips the limit). learn9 holds the right shape (`e9_matrix`).

**Operand banks are two bits** (A 11, 15; B 1, 43; C 2, 35): 00 shared, 01 register, 10 attribute, 11 constant table. The vertex pool's 58 isolated groups are read right with it; found on these same 58.

**learn9** (run, not scored here): 933 fragments (`gen9f.py`, most of them random), 124 vertex programs (`gen9v.py`), half of the names held back by their hash.

## Learn loop, round 10 (2026-12-23): learn8 scored; displayPresent and premultiply by a flag; a decoder of fragment float groups, blind 261 of 476

**learn8** (pred.txt unchanged): exact.premul2 4 of 4, exact.read2 10 of 10, exact.dither2 8 of 8, state 12 of 12; no miss. Everything else in it was captured to be read.

**displayPresentFragment** (a sampler and a bias the shader states itself; 1,877 binds, not in the census, whose recording lacks the library): ours at level 2.
Pixel coordinates, bicubic, comparing or run-time samplers in the shader are refused by name.

**Premultiply by a flag** (`b2c9ea5ca6d2`, 1,338 binds = 1.0 %): exact.premul2 with x = flag, y = 1 - flag. f32 where the shader rounds twice in half:
`SMELT_UI_OWN=5` only, "OURS IN F32, OFF BY AT MOST ONE" in the log, **not counted**. The share stays 31.1 %.

**The shapes already counted, half against f32** [arithmetic model: IEEE half after every operation; the vendor was not measured]: h * sample differs by one step in about 1.0 % of
values, varying * sample 1.0 %, varying * sample * h 0.7 %; with h = 0 or 1 h * sample does not differ. These are 27,242 + 2,669 of the 42,127 binds counted. Our programs
there are the vendor's own for GLSL with a float result, and EQUAL in own1 to own4; that says little about h other than 0 and 1, so the log now counts such draws.

**Decoder** (`fdec.py` fields, `spvrun.py` the shader's SPIR-V, `femu.py` the comparison on 24 random pixels). No whole group is matched: each bit belongs to a field or the group
is open. Read from learn3 and learn4, tested by running: operand banks (A 11/15/30, B 1/34/43, C 2/35/36: register, shared, constant, handed on), two places for a value handed on (D of a
5/8/18 group), bit 54 clear = an operand or the result is handed on (73, 76 say which, 67 the place), 59 = only if the predicate holds, select takes C if it holds, derivatives.
Bits 23, 41, 64-66, 68, 69 cannot be seen by running and are not claimed. What a program leaves open (what a sample or start word put where, per-draw results, the first
register of the write word) is searched and counts only if one answer fits.

| | programs | equal | misread | open by name |
|---|---|---|---|---|
| fit: learn3, learn4 | 267 | 177 | 2 | 88 |
| blind: learn5 | 104 | 99 | 0 | 5 |
| blind: learn6 | 134 | 87 | 9 | 38 |
| blind: learn8 | 238 | 75 | 26 | 137 |

Of the 476 blind programs 334 have a sequence of float groups the fit had not: 172 equal, 35 misread, 127 open. **A misread is a wrong reading, so nothing may be emitted from this
decoder.** Limits of "blind": round 9's bit counts had been taken over learn3 to learn6, and 23 of learn8's 47 half programs had been printed before the freeze (`split8.txt`).
Known cause of some of the half misreads: start words `a000..8c` give packed halves (tried on the fit half of the split only: 7 misreads become 3 and 4 searches too large). Not put into the frozen decoder: it needs a new blind test.
Open: tile reads, reciprocal and roots, integer groups, bits 55, 56, 61, predicates combined (5, 8 clear), writes that compute.

## Learn loop, round 9 (2026-12-23): what holds back the other binds; pieces without captures; learn8 written (not run)

own4 (`SMELT_UI_OWN=4`): 38 of 38 submits EQUAL, 81 of 133 draws with programs of round 8.

### Which capability unlocks how much (fragment program only, the vertex program stays the vendor's; 135,490 binds)
Counted per pipeline, by everything it needs at each pixel. What depends on uniforms alone is no need: the CPU can compute it for the draw's constant block. So the `u8 -> f32` that own4 names five times is gone: it is the
dither's noise size. Scripts (local): `$PVRSP/learn4work/need.py`, `pp.py`, `unlock.py`, `greedy.py`.
| capability | blocks | alone |
|---|---|---|
| general arithmetic | 54.1 % | 1.1 % |
| colour 0 read in place | 20.5 | 0 |
| pixel position | 20.1 | 0 |
| colour 2 written (paths) | 18.3 | 4.6 |
| two or more textures | 9.7 | 0 |
| integer-float conversions | 9.6 | 0 |
| integer work per pixel; table lookup in a buffer | 9.6; 8.3 | 0 |
| derivatives; sqrt, rsqrt | 5.7; 4.6 | 0 |
| many samples of a texture (blurs) | 5.4 | 0 |
| colour 2 read in place, flat varying (path blit) | 4.6 | 0 |
| discard | 4.0 | 0 |
| RGBA16F as colour 0 | 3.4 | 0.7 |
Almost nothing helps alone. In the best order: **31.1 % now**; 43.8 with general arithmetic and colour 0 in place; 57.5 with position and colour 2 written; 67.1 with conversions and a second texture; 71.6 with many samples; 76.2 with
the path blit. (7.5 % have a rest behind a branch that is not seen; none of these steps counts them.)

### Without captures, done
- Lowering no longer stops at byte loads, sqrt, rsqrt, derivatives, half dot and half bits: they are `Op::Soft`, which every selector refuses by name and which goes when nothing needs it. Zero structs, narrow conversions, and loads in a
  branch, but only in a fragment function at a constant offset (the CPU reads those; a kernel's bounds check stays a branch).
- `h * s.rgb, 1.0` with a flag that changes nothing: 1,338 binds. 30.1 -> 31.1 %.
- The library of `displayPresentFragment` (1,877 binds, 1.4 %) is iDroid's own `metallibs/shaders.metallib`, sha256 6bb937f7. The function is s.rgba through a sampler the shader states. Our program is there (a bias of 0 becomes a constant of
  the block); missing is the sampler's element from the push block. Not in the share above: the recording has no library for it.

### Half or f32
iOS computes these shaders in half, our lowering in f32. Both ways on 4,000 random pixels: the colour matrix differs in 221 (5.5 %), the dither in 119 (3.0 %), always by one step of 255, never more. So f32 programs of these shaders cannot always be
EQUAL to Vulkan's picture. learn8 has the half forms too.

### How far the fragment groups are explained
The float groups of the 438 distinct per-pixel programs of the learn captures, against the forms decoded for compute: 147 of 2,642 are such a form exactly; 1,925 (73 %) with the fields that have names here already set aside (forwarding 8, 18, 34 to 36; shared operand 15;
output half 3, 30, 72; saturate and signs). The rest differs in about 25 small patterns, first bit 5 (135 groups), {11, 26, 78, 81} (62), {2, 13, 62} (51), 54 (46), 17 (35), {54, 67, 73}. This says where fields are missing, **not** what the bits mean: a decoder has to
compute what the shader computes, with no unexplained bit, before anything is emitted from it.

### learn8 (written, NOT run): compile only, 238 fragment shaders and 2 kernels, 21 jobs, about three minutes
`$PVRSP/learn8`, `pred.txt` sha256 9a28c2ed. New in `captri_stop.c`: `dyn=2` (a colour read in place under dynamic rendering, `VK_KHR_dynamic_rendering_local_read`, as iOS's runtime), `tgt=N` (the masks and blending of iOS's three targets), `f016=1` (colour 0 is RGBA16F).
Predicted, every bit: `exact.premul2` 4, `exact.read2` 10, `exact.dither2` 8, and `state` for 12. The bar is in its README. The rest is captured to be read: the other form of the read word (11), paths (29), the blit (9), RGBA16F and colour 1 (12), arithmetic
(120 and 14 with many live values), logic (12), conversions (6).

## Learn loop, round 8 (2026-12-22): the tile word is in the compiler; programs of ours that sample, in iOS's passes (`SMELT_UI_OWN=2` to `4`)

### learn7 read: the tile word is decoded
Blind, no bit masked: `tile2` 52 of 52, `tile0` 6 of 6, both `state` groups complete. 60 outputs have `DYN`: the 60 `f_t` shaders. So `ColourState::tile_word` (0 or 2): bit 18 of the one write word, for the
12 write words of the package (`isel::TILE_WORD_2`), on BGRA8; tile words 1, 3 and more, RGBA8 at 2 and per-draw programs at 2 are refused by name.
One correction on the way: h * s.rgb, h * s.a and h * s.r without blending got the write word `80126c6a` from us, which ran on the GPU at word 0, while every capture of them (82 dumps) has `8013686a`. At word 2 the compiler
gives the captured one; all 42 captures that the shape test covers are now ours to the last bit.

### Honest share with iOS's own tile words: 40,789 of 135,490 binds = 30.1 %, unchanged
Every bind we compile has colour 0 at word 2, so before learn7 none of the share was proven for iOS's own passes; asked with a tile word nobody has, the census says 0 %. It is the same number with the fragment function alone, which is
what `uiown` needs (the vertex program stays the vendor's): all of it is `fixed_frag_lph_cph`.

### What a sampling program is given (`uiown.rs`)
Two DMAs, no per-draw program: the constant block to register 7 (2 words) or 11 (5 or 6 words), then the pair and zeros to registers 0 up to it. Captured so: `x_rrr` (7: `1000e002`, `90000007`), `f_t2_p0ra_same` and its like
(11: `10016001`, `9000000b`), entry word 2 with bit 9 and two DMAs' data, PDS code `f0001000 f4001810`.
The pair: each word is an entry's address less 0xf0'0000'0000, >> 4. Seen: `00001002`, `1004`, `1006`, `1008` and `04000ffb` to `04000ffe` in the captures, and iOS's own programs are given `04001000` and `04081000`, the bases of the images' and the plain samplers' arrays.
Both lie in the push block behind the bytes metal2vulkan describes (44 of 64 words are used then at most).
The vendor's program also reads the texture's and the sampler's word. Ours does not, so only BGRA8 and A8 textures, and samplers with word 0 or 6 (normalized, clamped to the edge) are taken: all that the recorded passes bind to these pipelines.

### What each level can show, from the recorded passes
| level | pipeline | pass | what is seen there |
|---|---|---|---|
| 2 | s.rgba | one draw, 126x126, 174x174, 212x212 (`dontcare atts=2`) | the pair, coordinates and channels: red is not blue in 84 to 100 % of the pixels, the pixel to the right is another in 30 to 82 %. **Not the constants**: the bias is 0 and the texture has one level |
| 3 | s.rgba, clamped | 68x72 (`clear atts=2`) | also the four bounds: the coordinates run from -12 to 56 on a texture 42 wide; red is not blue in 95 % |
| 4 | colour * s.rgba, blended | 780x1740, ui7 | also the multiply: the vertex colour is 0.4 in all four channels, so it shows a missing factor and not an exchange of the colour's own channels |
| 4 | s.a on all four, blended | home screen, ui9 | text: coverage and the constant 1.0; no channel order |
| 4 | s.rgba, blended | the boot logo | next to nothing: grey |
A pass that does not load has no mark; there "1 of 1 draws with OUR program" and EQUAL with many colours is the evidence.

### ui9's home screen (81 draws)
Ours at level 4: 19 draws, 114,306 pixels touched, the last to touch 99,643 of the 933,118 drawn (10.7 %; geometry, transparent texels counted). Next in size there: the dither (29 draws, 365,180 pixels) and a colour matrix over colour 0
read in place (22 draws, 910,178 pixels: a sample's alpha, 20 half constants, divide, compare and select).

### Write mask 0 (own1's log): not worth building now
The vendor's program for it is the moved colour written to colour 1, RGBA16F at tile word 0 (write word `80126a6a`, six words). One live compile, no capture of ours has that write word. 168 binds (0.1 %), and `attachment_clear_frag_lph` beside it
256. The large group with that mask (3,948 binds) has byte loads and branches. The picture that is compared is colour 0, so EQUAL could not judge it.

## Learn loop, round 7 (2026-12-22): colour 0's tile word; our program in iOS's passes (`platform/src/uiown.rs`); learn7 written (not run)

### Where colour 0's tile word stands
The write word's bits 18 and 19 are the tile word's bits 1 and 0 (`passes::tile_write`; bit 17, its bit 2, is also set by every write of two registers, so by all of ours). Our programs write word 0; iOS's pipelines keep colour 0 at word 2.
What the captures that exist say, all read as whole programs:
- **capui1 does not settle it.** `r_dyn1` to `r_dyn6` and `z_32x32_all` have a shader that no word-0 capture has (three outputs; it writes twice), and the `g_*` and
  `z_*` jobs have the flat shader of 554 older captures, but linked from pipeline libraries: 16 words at word 2 against 5 at word 0. No pair there is the same program but for the write.
- The seven pairs of the live dumps (same program, colour 0 at 0 and at 2): bit 18 flips in all that change the word; in two nothing else does, in three **bit 9** flips
  too; and in two pairs bit 9 flips alone, at one and the same tile word. So bit 9 is no part of the tile word there, but what sets it is not known. Among all captured programs of one write,
  bit 9 is 0 or 1 at word 0 (1,489 and 699 programs).
- The moved colour of ui5's boot logo pass is our program with bit 18 set and nothing else.
By AGENTS.md's rule for one bit (both values, exactly that bit, on every capture) this is **not decoded**. The compiler has no tile word; `uiown` takes a program at word 2 only where the vendor's
compile of the same pipeline is that program word for word.

### learn7 (written, NOT run): compile only, 62 fragment shaders, 7 jobs, under a minute
`$PVRSP/learn7`, `pred.txt` sha256 90574ef6. All 12 write words the compiler gives out for these shapes, 26 programs: with RGBA16F behind colour 0 (`f_t2`), with RGBA16F and R32F (`f_t3`), and six with colour 0 alone (`f_t1`).
The pass is made with `vkCmdBeginRendering`, which alone moves colour 0 to word 2 (capui1 `r_dyn1`): `captri_stop.c`, option `dyn=1`.
Frozen: the captured program of learn3 to learn6 with bit 18 set, **no bit masked**; and that temporaries, entry word 2 and iterators do not change (`STATE` lines: the answer to "does anything else depend on RGBA16F behind colour 0").
Bar, fixed in the package's README: all of `tile2` and all of `tile0`. One miss, also in bit 9 alone, and word 2 stays refused.
Tried on the Mac (KosmicKrisp): 62 of 62 reach the end. The scorer, given the word-0 captures as results, says 52 of 52 wrong; with bit 18 set in them, 52 of 52 right.

### Our program in iOS's passes, step 1 (`SMELT_UI_OWN=1`)
Taken: a pipeline whose program from our compiler equals the vendor's word for word at the pass's tile word, that is given no data. In the recorded passes that is the moved colour (boot logo,
first draw; 104 of the 21,569 recorded passes have it, 99 of them the logo's). What a run of it can show: the logo pass first paints all of it opaque black, (0, 0, 0, 1) at every corner, then blends the logo, then
`luma_boost` rewrites every pixel. So EQUAL, with the target filled with a mark before, shows that our entry, start, iterators, program and tile word are right in iOS's own pass. It does not test channel order,
interpolation or our compiler's arithmetic, and the words are the vendor's: a test of the way in, with ui5's submit 3 (the same pass, the vendor's program, EQUAL) as its control. s.rgba, clamped and blended are step 2: the vendor's compiles of them are other programs (92 to 132 words, four DMAs, the texture's handle read in
the shader), so there is nothing to be equal to: they need learn7 and the constant block and descriptor pair in the push block. These go **behind the block's described bytes** (100 of 256 at most), not into the vendor's
range: `uipass::check` follows every described field, and those must stay true.

### Route B, if a run must not need the folder of libraries (iDroid; not edited, not compiled)
In `crates/reims-vgpu-vulkan/src/offload.rs`, after `library_hash`:
```rust
/// The bytes of the libraries made while SMELT_UI_OWN=1, by `library_hash`.
static KEPT: Mutex<BTreeMap<[u8; 32], Arc<[u8]>>> = Mutex::new(BTreeMap::new());
pub fn keep_library(hash: [u8; 32], bytes: &[u8]) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("SMELT_UI_OWN").is_ok_and(|v| v == "1")) {
        KEPT.lock().unwrap_or_else(|p| p.into_inner()).entry(hash).or_insert_with(|| bytes.into());
    }
}
pub fn library_bytes(hash: &[u8; 32]) -> Option<Arc<[u8]>> {
    KEPT.lock().unwrap_or_else(|p| p.into_inner()).get(hash).cloned()
}
```
In `src/rt_platform/library.rs`, `new_library`: `let hash = crate::offload::recording().then(|| { let h = crate::offload::library_hash(bytes); crate::offload::keep_library(h, bytes); h });`
Cost: 121 libraries, 54 MB in run1. `uiown::Own::library` would ask `library_bytes` first.

### The dither (largest blended program not covered): the evidence it needs. Not started
10,738 binds, about 11,900 with its two variants. The captures `n4` and `n4c` have nearly its arithmetic, blended and not. Missing, each to be seen with three values or both settings:
1. the noise texture's size: a u8 loaded and made f32;
2. the pixel's position made uint and then float;
3. a second texture, with a sampler the shader states itself, read at that position;
4. the infinity constant in its operand slot;
5. the command side: descriptors and DMAs of two textures for one program of ours (one texture is proven).
A blind round for 1 to 4 first (compile only), then 5 with a drawn capture.

## Learn loop, round 6 (2026-12-22): learn6 read, h * s.r blended; what our programs need to run in iOS's passes

### learn6
Compute 105 of 105. Alone and all right: two_targets 11 / 11, rrr 2 / 2 (refined.ios 9 / 9). The refined saturate rule missed its bar (refined.wide 22 / 24, every limit
group with misses): **no general saturate rule**, blended programs stay explicit shapes.
- Wired: h * s.r x3, s.r and s.rrrr with premultiplied over (BGRA8, both interpolations). Two targets are captured now for the shapes that were in the group.
- refined.ios adds no shape: its programs are steps towards iOS's (n4 / n4c dither, pm_uint8 premultiply by a flag, r* rounded shapes), and no iOS pipeline reaches them
  before 8-bit loads, the pixel position and a second texture are lowered.
**Honest drawable share: 40,789 of 135,490 binds = 30.1 %** (28,811 blended; 26 states). Correction: of the 239 binds named in round 5, 150 are this
shape; the other 89 are per-draw programs (a uniform colour, blended), which stay refused.

### Our fragment program in iOS's own passes: what is known (offline, nothing run)
- **AIR.** The hook's record names a function by library hash, name and constants; the bytes are not kept (`RtLibrary` holds the translator's library and the hash). The
  recording's blobs are files named by the same SHA-256. Every pipeline of the 31 recorded UI jobs is from one library (`255d0ba5…`, 2.7 MB), which is there.
- **Our compiler on those pipelines:** four variants of `fixed_frag_lph_cph` are accepted (s.rgba, clamped s.rgba, moved colour, blended s.rgba).
- **Colour 0's tile word.** iOS's compiles keep colour 0 at tile word 2 when RGBA16F lies behind it; captri's, and so every program of ours, at word 0. In the write word
  that is bit 18 and nothing else: iOS's moved-colour pipeline in ui5 is our program word for word, iterator block and temps word included, but for `8016686a` against
  `8012686a`; five pairs of whole live programs differ in this bit (and open bits) only; word 3 sets bits 18 and 19. The compiler has no input for it yet.
- **Varyings.** With the vendor's vertex program the offsets are the vendor's: read them from the pipeline's own iterator block. For colour and coordinate it iterates
  4 components at 2 and 2 at 10 (48 live dumps), as in our captures: that is `u v r g`, then `b a`, the coordinate in slots 4-5 and the colour in 6-9 (corrected in round 11);
  offsets that run against the register order occur in live programs, so the two fields are independent.
- **Constants and texture.** The per-draw push block has 64 words and the vendor's fragment range of it is free once its program is replaced: the constant block and
  the descriptor pair can live there (`multi::Src::Push`), so no new memory. A pair names image and sampler by address >> 4 (`uipass::check` reads the target's the same way).

## Learn loop, round 5 (2026-12-22): learn5 read, blended shapes in the compiler, honest share 30.0 %, learn6 written (not run)

### Blind score of learn5 (bar fixed before the run: a group counts only if all of it is right)
Compute model 109 of 109. Whole fragment programs: three_targets 13 / 13, three_targets.blended 12 / 12, rgba8 6 / 6, moved_sample 3 / 3, repeat 5 / 5;
**saturate 34 / 35 and saturate.general 19 / 22: the rule failed.**
The groups that passed do not rest on that rule: their predictions were captured programs (learn3, learn4), repeated under another condition. 19 of
those 39 are blended, most of them with saturated groups, so these *shapes* are proven; the rule that would give other shapes is not.

### In the compiler now (each program explicit, only under the conditions that were tested; test `proven_shapes_match_every_capture`)
| shape | not blended | premultiplied over | binds today |
|---|---|---|---|
| h * s.a x3, s.a; also s.aaaa with h = 1 | yes | no perspective; BGRA8, RGBA8 | 18,228 + 246 blended |
| h * s.rgb, s.a | yes | same | 5,763 blended |
| h * s.abg, s.r (new) | BGRA8 | no perspective, BGRA8 | 745 blended |
| s.rgba | yes | BGRA8; RGBA8 without perspective (four saturating moves) | 67 + 30 blended |
| colour x four factors (3f09654) | yes | no perspective; BGRA8, RGBA8 | 9,066 + 977 blended |
| colour x sample (rgba or a) x factors (new) | BGRA8 | no perspective, BGRA8 | 2,669 blended |
| clamped s.rgba | BGRA8, RGBA8 | BGRA8 | 1,427 |
| h * s.rgb, 1.0 and the same clamped (new) | BGRA8 | refused | 112 + 914 |
| moved varying | yes | BGRA8 | 392 + 3 blended |
(Corrected in round 11: the vendor puts the coordinate first and iterates the row in fours, `u v r g`, then `b a`. What stood here had them the other way round.)
Bias register: word 1 bits 10, 8, 11, 6, 12, 13 (weights 1 to 32): all 181 captures with one biased sample read the register their DMA fills: decoded.
The blended programs match captures; none of them has run on the GPU yet (pm2 to pm4 ran without the saturate bits).

### Honest drawable share: 40,639 of 135,490 binds = 30.0 % (28,661 blended, 11,978 not; 23 states)
Round 4 had 10,955. three_targets.blended (with rgba8) brings 28,628, moved_sample with it 30, repeat 1,026; three_targets confirms the 10,955 themselves.
1,974 of the binds are pipelines with two targets; captured are one and three. (Then. learn7 captured two and three later: `f_t2_*`, `f_t3_*`.)
Still refused for the missing rule: 239 binds (h * s.r x3, s.r and s.rrrr). So for the shapes known today it is worth 0.2 %. Its use is later: 25,700 other
binds blend and still lack their unblended program (dither, rounded shapes, paths).

### The four misses, and the refined rule (CANDIDATE, not in the compiler)
- `p0aaf_k`, `m_dot4u`, `w_x`: one value on all four outputs. It is saturated once already; the second packed copy `0080ae1b` becomes another group.
- `l_xyz`: alpha is a moved varying. The rule had set bit 75 on that move; the capture has the group unchanged, as in bl_col.
Refined (`learn.py refined()`): groups that compute an f16 result saturate; a moved texture channel too; a moved varying, a constant and a copy of a saturated
value do not; four equal outputs take the other copy; alpha constant 1.0 leaves the write word unblended. It fits the 69 blended pairs of learn4 and learn5
that keep their structure, after the fact. It is not for a sample moved whole (s.rgba, s.aaaa): those six pairs are other programs. Not known: values that arithmetic keeps in 0..1, moved uniforms, a varying moved beside a texture, other constants.

### learn6 (written, NOT run): compile only
142 compute and 134 graphics shaders, 18 jobs, about 2:40 min. 52 whole programs predicted; 37 new shaders come with their unblended twin, and the rule, frozen
by its hash in pred.txt, is applied to the captured twin. **Bar, fixed now:** `refined.ios` (9) and `refined.wide` (24) must all be right or the rule stays out. If they are, it goes in for exactly those
kinds of output whose limit group is all right: `range` 13 (values in 0..1), `moved` 5 + 8, `const` 3 + 6, `splat` 8. `rrr` (2) and `two_targets` (11) stand
alone: they prove one shape and one condition each. s.rrrr and the clamped s.aaaa are captured to be read, without a prediction. (A first version had them in the
groups that must be right although bl_aaaa already shows that they are not; changed before any run.)

### sh0 and sh11: what would prove the constant block there
- The place is written in one word only, the DMA control word (register at bits 13 and up, count below). Whole dumps of `cl_id` and `cl_v`, which use shared registers
  up to 15 and 19, differ outside the shader code in the temps word and the two control words, nothing else.
- **sh0, four words** (10,043 binds): captured. b27's block `address, 90000004` is what `draws::frag_block` writes for one DMA of 4 words to 0, and
  `pixel_programs_vs_captures` compares it. One word at sh0 (`90000001`) also ran on the GPU as our own job (CC6 v3, v5, v6). Missing is code: a job
  without a texture descriptor.
- **sh11** (5,010 binds): captured in cl_id, cl_f1 and pc_aa32 as two DMAs, 4 words to 11 (`10016004`) and the rest to 15 (`1001e001`, `1001e002` for cl_f1), then the
  descriptor to 0 (`9000000b`). A job that writes these words from one block (block, block + 16) is proven by them. One DMA of 5 or 6 words to 11 is not captured.
- Going from two to three DMAs changes two more places, both captured: the PDS code at 0xda0001dc00 gets a third DOUT (`f0001000 f0001810 f4004018`), and
  the fragment entry's word 2 has the DMA data blocks in bits 27 and up (`10400601` -> `18400601`). `varying::indirect_entry` writes the second; for the code there is no
  builder, fin's comes with its job as an input. `passes::ed_word2` ties the same bit to the number of targets: learn5's three-target dumps with
  two DMAs have `10400601`, so that rule does not hold there and should be looked at.
- sh7 (25,191 binds) is what `fin_frag_job` accepts; 395 binds need no block, which it refuses as an empty block.
Neither place has run on the GPU with these programs.

## Learn loop, round 4 (2026-12-22): learn4 read, the program depends on blending, honest share 8.1 %, learn5 written (not run)

### Honest drawable share at that point: 10,955 of 135,490 binds = 8.1 % (run1, counted per colour state)
The census had called blended pipelines drawable with our unblended program: it asked for the blended one only when colour 0 was the single live
target, and iOS has three. It also merged pipelines whose factors or masks differ. Counted again:
| rules | reported | of it unblended | of it blended | honest |
|---|---|---|---|---|
| before round 2 | 24,625 | 459 (67 of them with the wrong start word) | 24,166 | 395 = 0.3 % |
| round 3 without 3f09654 | 24,962 | 459 | 24,503 | 462 = 0.3 % |
| round 3 with 3f09654 | 35,005 | 9,525 | 25,480 | 9,528 = 7.0 % |
| now (+ clamped s.rgba, 1,427) | | 10,952 | 3 | **10,955 = 8.1 %** |
Colour 0 over all pipelines: not blended 55,139, premultiplied over 54,600, not written 23,776, two other blend states 98 binds. Write mask 15 wherever
colour 0 is written. Every share given in the rounds below (18.2, 18.4, 25.6, 25.8 %) is superseded by this table.

### Blind score of learn4
Compute model 111 of 111; hypothesis 26 of 26 scorable. Whole fragment programs: colour x block 9 of 10, a register per channel 7 of 9, clamped 1 of 1,
blended twins 1 of 13. All 15 misses have blending on. Without blending 17 of 17 were right.
- **Proven now:** colour x block (3f09654) without blending; a register per channel in colour x sample without blending (not wired: both iOS pipelines
  of that shape blend); a moved varying with premultiplied over (predicted, right; also capbl, capbl2).
- `texture(clamp(uv, lo, hi), bias)` to the output, not blended: emitted equal to the whole programs cl_id, cl_16 and cl_id_sm.
  Its captures were read after the run; `x3_cl_id` in learn5 is its first blind test. Without this shape the share is 7.0 %.
- The compiler takes format, blending and write mask (`varying::select_pixel_for`, `isel::select_fragment_for`) and refuses everything else by name.
  Colour 0's load action is not an input: Vulkan's render pass compatibility ignores load and store actions, so a pipeline cannot depend on them.
- All 7 drawable states have more targets than colour 0 (9,210 binds have three), one sample and write mask 0 on the others. That these targets leave the
  program alone is shown by the own runs pm3 and pm4 only, for one shape.

### What blending adds (CANDIDATE, read from the 23 blended twins after the run)
No tile read, no multiply, no add: the blend itself is in the write word (80126c6a -> f4b22c6a, the same bits in every form) and in the draw state (pm2).
In the shader each float group that writes an output half also gets **bit 75, saturate** (decoded in compute). The programs get longer because the last word
is then no default any more. This gives 18 of 18 twins of the same structure word for word (`learn.py saturated()`). The other five:
- a sample moved to the output (`bl_id`, `cl_id_bl`): four saturating moves instead of the direct tail; `bl_aaaa`: another splat;
- an alpha that was clamped before is not saturated again (`n4_bl`); an alpha of constant 1.0 turns the blending off (`a1_f_bl`).
The temps word (DOUTU) is the same blended and unblended in 21 of the 23 twins; `bl_id` and `cl_id_bl` go from 2 to 4. A moved varying is not saturated. pm1 / pm2 on the phone changed the write word only and passed, with colours inside 0..1, where saturating does nothing.

### learn5 (as written before its run; score in round 5): compile only
145 compute and 104 graphics shaders, 16 jobs, about 2:20 min; 96 whole programs predicted. `captri_stop.c` has a new option c0only=1 (targets 1 and 2 not
blended, write mask 0, with the device feature independentBlend). Decided before the run: a rule goes into the compiler only for a group in which every prediction is right; a miss in the uniforms'
registers counts as wrong and is looked at by hand.
| group | programs | if right |
|---|---|---|
| `saturate` | 35 | premultiplied over for the shapes of the compiler: up to 36,349 binds = 26.8 %; with colour x sample x h another 2,642 |
| `saturate.general` | 22 | the same rule on arithmetic it was not read from |
| `three_targets`, `.blended` | 13, 12 | iOS's targets do not change the program (so far shown by the own runs pm3 and pm4 only) |
| `moved_sample`, `rgba8`, `repeat` | 3, 6, 5 | the other shapes; RGBA8; alpha 1.0 and h * s.abg, s.r captured more than once |
52 of the 57 `saturate` predictions differ from what the rule that failed in learn4 would give.

## Learn loop, round 3 (2026-12-22): learn3 read, a start-word defect fixed, learn4 written (not run); its shares are superseded above

### Blind score of learn3 (frozen `pred.txt`)
| claim | right | wrong | not scorable |
|---|---|---|---|
| compute, model | 104 | 0 | 0 |
| compute, hypothesis | 21 | 0 | 4 |
| fragment program, model | 1 | 1 (`f_p1f_k`) | 0 |
| fragment program, hypothesis | 0 | 2 (`f_p1v_k`, `f_p1f_same`) | 0 |

**What the three misses are** (test `half_uniform_program_is_captured_without_perspective`):
- `f_p1f_k`, `f_p1v_k`: 13 words each, only slot A of the four multiplies differs. The DMA control word of the same dump puts the uniform at
  sh3 (sh0 in k24 and b27), and A = that register (+ channel for a vec4). The prediction had assumed sh0; that assumption was never a
  captured rule for this harness. The compiler's own uniform DMA goes to sh0 (`dma_ctrl`), so its program and its register agree.
- `f_p1f_same`: the vendor compiles a moved alpha to a longer program with another start word. The alpha move "as after a texture sample" was a
  guess of `learn.py frame()` and is wrong. The compiler never emitted it (it multiplies by 1.0 instead).

**Rule 3f09654 (colour x half, moved alpha): its blind test failed, the rule is unchanged and kept.** The words it emits, the temps word and the iterator
block are captured whole in `f_u_h4` and `f_u_h4s` (colour x half4). That was found after the run, so it is not a blind confirmation: `cb_*` in
learn4 is. Without this rule the drawable share is 18.4 %, with it 25.8 %.

### Defect fixed: the start word of every single-sample program
The compiler wrote the perspective start word for no_perspective coordinates too, next to an iterator state without W. iOS's coordinates are
no_perspective: 24,130 of the 24,625 binds counted as drawable before round 2 were affected. No capture with a no_perspective sample existed until
learn3. Bits 16 and 20 now follow the varying: 4 pairs of whole programs (b_none, b_k, ios_rgb, ios_a against learn3) differ in exactly these bits, and
three no_perspective programs are reproduced word for word. Both facts come from learn3, read after its run. No live draw path in platform/ calls
the compiler for such a program yet, only tests; main has the defect until this branch is merged.

Candidate field, not decoded: the bias register of a biased sample = word 1 bits 10, 8, 11, 6 (weights 1, 2, 4, 8): 52 of 54 programs. One of the other
two has register 16 and bit 12 set, for the last one the DMA list was not read. Used in tests and in learn4's predictions only; the compiler emits the
one captured value.

### Drawable share (census run1, 135,490 binds, 302 pipeline states)
18.2 % (start word wrong) -> 18.4 % (start word right, `s.aaaa` as h * s.a with h = 1.0: +337 binds) -> 25.8 % with 3f09654.

What blocks the rest. "alone" = binds gained if only this went away; an upper bound, refusals in selection hide behind those in lowering.
| reason | binds blocked | alone | % alone |
|---|---|---|---|
| one sample + colour 0 read in place + a long ALU tail (90 operations, one shader) | 13,644 | 13,600 | 10.0 |
| u8 -> f32 (behind it: a second texture at the pixel position, compares, limits) | 12,835 | 12,136 | 9.0 |
| several samples (blurs; whole-program templates were rejected earlier) | 7,240 | 6,057 | 4.5 |
| 8/16-bit integer loads (flags) | 12,094 | 2,688 | 2.0 |
| colour x sample x h: captured, but the blended write word is not | 2,642 | 2,642 | 1.9 |
| clamped coordinate | 2,476 | 2,431 | 1.8 |
| half dot product (behind it: in-place read, lookup texture) | 8,481 | 1,876 | 1.4 |
| target RGBA16Float (command side) | 5,658 | 906 | 0.7 |
| h * s.abg, s.r: blended write word | 745 | 745 | 0.5 |
| fwidth 14,479; branch on a refused value 17,254; vertex ALU 13,174 and 12,638; gl_FragCoord 12,378; sqrt 11,464; blending 12,751 | | 0 | 0 |
Together: the first two 44.8 %, the first three 49.3 %, with the path vertex and coverage shaders 67.7 %.
In 1,338 binds of the flag loads the flag has no effect: both arms are the same value (x * 1.0 and x); left are h * s.rgb and alpha 1.0.

### learn4 (as written before its run; score in round 4): compile only
146 compute (mostly held-out rows) and 142 graphics shaders, 20 jobs, about 2:50 min. What each group decides:
- `cb_*`: 3f09654 again, blind, at other offsets, smooth, blended (10 whole programs predicted).
- `pc_*`, `cl_v`: may a program captured with one factor for all channels take one register per channel (10 predicted)? Then colour x sample x h needs no
  new encoding. The clamped s.rgba (1,381 binds) would need one factor only, 1.0, but its min / max groups in this form were captured once
  (`f_s_cl_mul`): refused until `cl_id*` and `cl_16` agree.
- `bl*`, `sw_*`: blended twins of the captured shapes; predicted: only the write word changes, as in capbl and capbl2 (13 predicted).
- The `t*`, `n*` and `l*` shaders are own GLSL that follow the order of operations of iOS shapes, with own names and constants.
- `cl_*`, `a1_*`, `pm_*`: clamped coordinates, alpha 1.0, premultiply by a flag. `t*`, `n*`, `l*`, `r*`, `k*`: the long tail, dither, luma, rounded shapes and path
  coverage, one step more per shader. `w_*`: start word against the number of components read. `w4_*`: vertex programs of the path shapes.
A miss that differs only in the registers the vendor's DMA fills is counted as wrong and named.

## Learn loop, round 2 (2026-12-22): learn2 run, first rule wired into the compiler, learn3 written (not run)

### Blind score of learn2 (frozen `pred.txt`)
| claim | right | wrong |
|---|---|---|
| model (inside the captured domain) | 68 | 0 |
| hypothesis | 67 | 11 |

The domain rule of round 1 held. The 11 wrong hypotheses are two readings, corrected in `records.py`:
- half x constant and half + constant (packed): the constant sits in slot B (mul) or C (add), the register pair in A; and an f16
  operation uses the half entry of the constant table: 0.5 = index 3 low half, 2 = index 6 low half, 0.25 = index 4 high half.
  Label `K:0.5h`, separate from the f32 entry. Three values seen, too few captures of each: not model.
- a packed subtract puts the subtrahend in slot A, and its sign sets two bits: 47 (as in f32) and 78 (the high lane). Only seen together,
  3 captures: 78 is `partial`.
Left as wrong labels, the new captures had made 20 float bits look unknown and register fields "partial" for every form: a wrong label
poisons the whole pool. After the correction: 533 float groups, 0 unknown bits.

Compile-only graphics: 4 of 4 vertex programs equal their drawn captures, so no draws are needed for vertex programs. For fragment
programs this is not shown yet; learn3 starts with 3 controls.

### Status after learn2 (compute)
| class | captures | decoded | open |
|---|---|---|---|
| float (mul add fma min max mov) | 533, 58 forms with 3+ captures | reg D A B C, abs A B C, neg A C, sat, compare condition 44/48, f16 halves, constants | round (57), op, condition bit 49, dst class: "partial" (bit 45 fits several labels) |
| int (add mad) | 35 | reg D B C, neg B C, op | reg A, constants |
| cvt (u2f i2f f2u f2i) | 72 | reg D 9,10,23; reg A 18,22,21; op | see below |
| sfu (rcp rsqrt) | 19 | reg D 7,8,16; reg A 9,13,19 | op 17 (no one-difference pair) |
| vertex float | 58 | reg A B C, neg A C, constant and uniform sources | anyR (8) |
| 24 registers | 16 | nothing | weights 16 fit (D 42, A 29, B 50, C 37) but a chance fit is possible |

u8 byte 1, byte 2 and unorm8 y, z, w compile to the IDENTICAL conversion group in the same shell (locked rows of learn2): the byte is
selected outside the group. These forms must stay refused; byte 0, unorm8 x and the low u16 are told apart inside the group.

Held out at random (5 folds, 3 seeds): model 1079 right 0 wrong (float), 84/0 (int), 142/0 (cvt), 54/0 (sfu). Not blind.

### Compiler: colour x half uniform with a moved alpha (3f09654)
`o = vec4(v.rgb * h, v.a)` is the largest shape blocked by one thing only (9,066 + 977 binds). It needs no new encoding: the program is
the captured `v * u` (b27: A = channel, B = channel), its four factors come from the constant block, where the command side widens the
half exactly to f32 and supplies 1.0 for the moved channel. Equal to b27 word for word (test); the no_perspective start word a0001a0c is
captured (k24, k27) with one uniform for all channels, so the emitted no_perspective program is a COMPOSITION, not a capture. Why it is
kept: perspective against no_perspective changes exactly bits 16 and 20 of the start word and nothing else in every pair of captures with
otherwise equal programs, in three families: move 2011188c / 2000188c, f32 multiply a0111a0c / a0001a0c, f16 multiply a0111a8c / a0001a8c
(no counterexample); and the smooth start word is the same with one uniform (k26) and four (b27). `f_p1v_k` in learn3 is its blind test; it is
listed there as a hypothesis. If it is wrong, the refusal must come back and the census falls to 18.2 %. (It was wrong; see round 3 for what differed.)
`PixelProgram.block_reg` names the register the block lands in: 7 for the single-sample programs, 0 here.

Census on run1: compiles 18.9 % -> 26.3 %, drawable 18.2 % -> 25.6 % of 135,490 binds (9 -> 11 of 302 states).
"Drawable" is the census definition (functions compile; formats, blending, output count measured). Not included in it:
- never run on the GPU as our program;
- nothing in platform/ calls `select_pixel` for real draws yet;
- the command side has no DMA yet for a block at sh0 (`fin_frag_job` refuses block_reg 0 by name; b27 and k24 are captured with it).

Refused by name still: another component order in the multiply form, a computed or unaligned offset.
Not wired, because no pipeline is unlocked by them: conversions, half arithmetic, select, sfu, constants. Every pipeline that needs one
also needs a texture sample next to arithmetic, control flow, or a derivative, whose programs are not decoded.
Next largest: 12,338 (sample, colour 0 read in place, colour matrix), 12,005 (I8 -> F32, but also two samples and position), 4 x 6,166+ (path
vertex programs), 1,901 + 741 (sample x colour x half: learn3 has the grid).

### learn3 (as written before its run; score in round 3): compile only, nothing submitted
147 compute and 159 graphics shaders in 21 jobs, about 5 min (the 1.3 s per graphics program is from only 4 programs of learn2). Tools: `captri_stop.c` now also builds from captri12x.c
(textures: the upload submit is skipped, the program ends at the render submit), `vastop.c` leaves out runs of zero pages (checked
on old dumps of learn1, learn2, c23vs, cap20 and capios: the readers give the same programs).
- products: varying colour x one biased sample (rgba, aaaa, rrrr) x uniform (none, float, half), alpha same / multiplied / 1; the vec4 uniform form;
- samplers and coordinates (12 forms), filter, 2 and 3 textures, fwidth and derivatives, maths, compare/select, 8/16-bit and half uniforms at
  several offsets, half vectors and matrices, colour 0 read in place, position input, extra targets;
- 20 vertex programs (matrix next to one or two scaled coordinates and a colour); the fragment reads every output;
- compute: the held-out rows, half constants (24 values), half subtract.
Predictions: 100 model and 33 hypothesis groups, 64 refused, 46 without a label; whole fragment programs 2 model, 2 hypothesis (one of them is the program the compiler
emits for colour x half). Most fragment shaders have NO prediction: they are there to learn from.

## Learn loop, round 1 (2026-12-22): learn1 run, solver corrected, learn2 written (not run)

### Blind score of learn1 (frozen `pred.txt`, as first scored; not changed afterwards)
| predictions | right | wrong | not scorable |
|---|---|---|---|
| "model" (said to be decoded) | **72 of 90** | **18** | 0 |
| hypothesis | 54 of 92 | 28 | 10 |
Refused 101, shaders without a prediction 100. **So round 0 (next section) called too much "decoded"; its "0 wrong" was not a blind score.**
Where the 46 misses come from (found afterwards):
- 20 group order: I had labelled the two half-result groups low, high; the vendor also emits high, low.
- 14 slot order: for f16 operands the vendor does not always put the higher register in slot A.
- 12 shared operands: in shaders with 8 fma the vendor keeps an operand of a neighbouring group in an internal register (bits 34, 38, 54, 67, 73, 76).
With those labels read back from the groups and the shared-operand shaders set apart, the rules known before learn1 give 174 of 174 predicted groups
(after the fact, not blind). So no field position turned out wrong; what was wrong is that the claims had no domain.

### What changed in the solver (`fit.basis`)
A model prediction needs a domain that was captured, otherwise it is a hypothesis and counts as such:
1. the program shape (operation, kind and type of every operand and result, modifiers, of all op groups) seen in at least 3 captures;
2. every constant seen at least 3 times in that slot, and every register weight of 8 or more seen set in that slot of that form; weights never seen at all are refused;
3. enough captures in the pool (chance fit of any rule below 1 %) and a neighbourhood (loads, stores) that was seen;
4. two operations that give the same group up to registers and unexplained bits: neither is predicted.
Vendor choices (group order, slot order of commutative sources) are read back, not claimed. Programs with shared operands or more than 16 registers are pools
of their own. `learn.py backtest` predicts every capture set from the earlier ones and fails on any wrong model prediction:
flt 3/3, flt2 22/22 and 7/7, alu_sv 18/18, learn1 7/7, vertex blind 1/1, **0 wrong**. learn1's own predictions, written again from the captures before
it: 7 model, all right; 175 hypotheses right, 12 wrong (shared operands). The four rules were made after seeing learn1, and 7 is few: learn2
(68 model predictions) is the real test.

### Status after learn1 (compute, 389 float groups; 35 forms with 3 or more captures; 597 held-out model predictions, 0 wrong)
Status as `learn.py report` gives it. "By eye" = read from the words, not claimed by the solver.
| | Status | Bits |
|---|---|---|
| registers 0-15 | decoded | dst 4, 16, 24, 33; A 6, 12, 20, 19; B 22, 32, 38, 40; **C 14, 21, 25, 27** |
| registers 16-23 | open (5 groups) | they fit A 29, B 50, C 37; dst weight 16 is bit 42 or 55 |
| f16 operand | decoded | per slot (f32 flag, high flag) = A (9, 81), B (10, 80), C (26, 79): f32 (1,0), low half (0,0), high half (0,1), both halves (1,1) |
| f16 result | decoded | (bit 3, bit 72): f32 (1,0), low (0,0), high (0,1), both (1,1). add and mul do both halves in one group, fma / min / max in two |
| negate A / C, abs A / C, saturate | decoded | 47, 52, 60, 70, 75 |
| abs B, floor | partial: no one-difference pair | 77, 57. ceil = -floor(-x), 2 groups |
| constants | decoded in slot A | 23 table values, same code in slot C but mostly one capture there (`report`); 0.375, 0.9, 32, 1234.5 are loaded into a register instead |
| compare | partial, for bit 45 only (set in every compare: condition, result kind and operation explain it equally) | condition 44, 48, 49, all six; constants 0, 0.5, 1, 2 in slot C |
| select | decoded | A = false value, C = true value, bit 62; f16 compare low < high: 3 captures |
| operation | partial, same bit 45 | 7, 13, 17, 53, 62 |
| temporary (chains, dot2, dot3, ceil) | partial, same bit 45 | written with 5, 8, 18; read in A with bit 30, in C with bit 36 |
| u2f, i2f, f2u, f2i | decoded, registers 0-7, 8-9 captures each | dst 9, 10, 23; source 18, 22, 21 |
| u8 byte 0, low u16 -> f32 | 2 captures each: open | |
| u8 byte 1, byte 2, unorm8 | open: the same group up to one unexplained bit (54) | |
| rcp, rsqrt | open: 5 captures each, a chance fit is possible | dst 7, 8, 16; source 9, 13, 19 fit |
| sqrt (2 groups), divide (rcp + mul), integer compare / select, and, or, shift | open | |
| 16-bit buffer loads (compute) | open | the element offset is not in the load group |
| half uniform (fragment) | by eye, high half 4 of 4 | a plain move, C = 4 + word index, f16 high flags: the operand code learned in compute |
| fwidth, dFdx, dFdy (fragment) | by eye | fwidth = abs(dFdy) + abs(dFdx), one derivative group each |
| real jumps | open | bits 13 and up fit a word distance in some programs and not in others |

Compute fields in fragment code: two spot checks agree (the half uniform above, and `fixedfrag.rs`, below). No systematic score yet.

**Correction to ISA-FRAG-NOTES 3.3 and `intr.py`:** "8 x bit 37" (C) and "8 x bit 50" (B) are weight **16**; weight 8 is bit 27 (C) and 40 (B). In the constant
table the two readings give the same words, so nothing emitted was wrong.

### Compiler check (no change needed)
No emitted encoding is contradicted, so no refusal was added.
| Place | Compared with the codes above |
|---|---|
| `backend.rs:371` KTAB, `backend/catalogue.rs:157` FRAG_K | 11 of 11 constant / slot pairs equal. Registers above sh7 are refused (`freg`, `backend.rs:400`; `SH17`), so the wrong weight names never reach a register |
| `isel.rs:1503-1505`, `vertex.rs:166` | right weights (C 27 = 8, 37 = 16) |
| `fixedfrag.rs` f16_max_const | agrees: 0.0625 = index 13 low half, 0.125 = index 17 high half, exactly its bits 19, 20, 29, 81; compare and 1 - x arms agree too. The module is not called from selection and its `encode` always refuses |
| `tileread_f32.rs` sat_abs_group, mul_s_group | agree (saturate 75, abs 70, high result 72). Not called from selection; `encode` always refuses |
Shared operands and f16 results wider than those templates are not emitted anywhere.

### learn2 (as written before its run; score above)
206 compute + 35 texture compute shaders (compile only), 4 vertex shaders as a test of compile-only graphics (`captri_stop.c`, `vastop.c`, compared with
cap13), 14 vendor draws (vertex forms seen once, min/max). Covers: new rows for known shapes as a test of the model, a third capture for shapes seen once or twice, f16 with constants / saturate / subtract, registers 16-23, byte and half selects on
common rows, sqrt / rsqrt / rcp / divide, integer compare and logic, one texture sample with one change at a time (destination, coordinates, level, offset, binding,
channels; explicit level only). Sampling with bias, the form iOS uses, and its consumers need fragment shaders: next, if the compile-only graphics test works.
Predictions: 68 model, 93 hypothesis, 11 refused; none for the texture and vertex shaders. In held-out and backtest scores the order of the
half groups and of commutative sources is read from the captured group, so those two are not tested.

## Learn loop, round 0 (2026-12-22, offline, before learn1; scores and "decoded" claims here are superseded above)

`pvr/tools/learn/learn.py next | take DIR | report [-v] | selftest | defaults`. The phone's vendor compiler is the teacher: `next` writes a
batch from what the solver cannot decide yet (never a shader already captured; it names families that need a new template), the coordinator runs it with runcap.py, `take` scores the words frozen in `pred.txt` and adds the
captures. State, packages, dumps and predictions stay in `$PVRSP` (`learn/state.json`, `learnN/`).
Files: `norm.py` (one 96-bit form per group), `fit.py` (strict solver, held-out), `records.py` (labels), `gen.py` (generator, row choice),
`learncap.c` (phone side). Reused: alu_gen.py (shell, opcode check), flt_lib/alu_lib (finder, store map), valu.py/intr.py (graphics dumps),
solver/core.py (value transforms), runcap.py.

**How a capture works.** `comp.c` creates the pipeline, records one dispatch, calls `pvr_dump()` and only then `vkQueueSubmit`. So the old
batches did submit one vendor dispatch per shader, but the dump never needed it. `learncap.c` includes comp.c and ends the process at
that point: compile only, `vkQueueSubmit` is not even in the binary's symbols. Fragment shaders still go through captri (a small vendor draw);
a `FAIL ... -4` (device lost), a hang or a signal in one of them ends the job with exit 124, so runcap.py stops. Host-tested with a stub.

**Findings on the captures on disk**
- **The group length is not a field** [2145 distinct float/integer groups in compute, vertex and fragment dumps, 0 exceptions]: a trailing word
  equal to a default is dropped. Float: word 1 = `00400808`, word 2 = `00000400`; integer add: word 2 = `040c0a98` (without the end bit). So 1-, 2-
  and 3-word groups are one form. This explains the open "compare is 2 or 3 words" and "select bit 41" of FLOW-NOTES 4.1.
- **Two bits are scheduling, not operands** [fit, compute]: bit 41 (integer: 18) follows bit 15 of the next store; bit 68 (integer: 87) is on the
  group just before the first user of the second load, when that load has word 0 bit 11 set.
- Compute float (158 groups): dst 4, 16, 24, 33; A 6, 12, 20, 19; B 22, 32, 38, 40; C 14, 21, 25; negate A 47 / C 52; abs A 60 / C 70; condition
  44, 48, 49; operation 7, 13, 17, 53, 62. No unknown bit. New against the notes: the weight-8 bits dst 33 and B 40 (separated), abs A/C.
- Vertex float, isolated groups (45): no unknown bit. Operand kinds: A register = 11, A constant = 15; B, C kinds and bit 8 (set when no operand
  is an attribute register) are partial (no one-difference pairs).
- **Constants: one operand code** = 7-bit index + f32 flag + high-half flag, per slot: A 6 12 20 19 29 28 46, 9, 81; B 22 32 38 40 50 58 71, 10, 80;
  C 14 21 25 27 37 39 51, 26, 79. 0.125, 0.25, 0.5, 0.75, 2.0 and 3.0 read the same code in every slot and stage they were captured in
  (0.5: 10 captures); the other values were captured once and are open.

**Held-out scores** (whole group byte for byte, length included; "refused" = a value never seen in training)
| pool | random 5 folds x 3 seeds | split fixed when captured | whole operand form hidden |
|---|---|---|---|
| compute float | 421/474, 0 wrong, 53 refused | 29/32, 0 wrong | - |
| compute integer | 99/105, 0 wrong, 6 refused | 10/10 | - |
| vertex float | 118/135, 0 wrong, 17 refused | 8/9, 0 wrong | 41/45, 0 wrong |
| conversions | 0/39, 0 wrong (3 unknown bits: 11, 41, 45) | 0/4 | - |

Negative control (`selftest`): with shuffled labels nothing decodes and 0 of 158 groups are predicted.
**Caveats.** The default words, the two scheduling rules and the slot order were found while looking at all these captures, so the scores are not
blind; the frozen `learn1/pred.txt` (182 predicted groups) is the blind test. Compute registers come through the hand-decoded store
data field. Vertex operands are put in the slot order that reads back (one bit of freedom per group). Six compute programs with extra moves are left out and
counted. Rule for tables: at least 3 values with 2 captures each; values seen once are listed as open.

**learn1**: 236 compute shaders (compile only) + 40 fragment draws. Covers f32 with sat/abs/rounding/registers 8-23, chains, dot, real f16 arithmetic and
conversions, compare/select, u8/u16/u32 <-> float, sqrt/rsqrt/reciprocal/divide, integer logic, 24 constants in 2 slots, real jumps, 16-bit loads; fragment:
half/ushort uniforms per slot, fwidth/dFdx/dFdy, sqrt/rsqrt/reciprocal with four live lanes. Not covered: texture sampling, vertex programs.
**Share of iOS binds** (census 2026-12-22: drawable 24,625 = 18.2 %). Extra binds if the targets are decoded AND wired into the compiler. Upper
bounds: refusals hidden behind these are not visible, and compute fields must also hold in fragment code (not scored yet).
| solved | + % of binds |
|---|---|
| conversions (u8/u32 -> f32, f32 -> uint) | 9.0 |
| half uniforms | 7.4 |
| both | 16.4 |
| + fwidth, dot, sqrt, rsqrt | 24.5 |
| + 8/16-bit integer loads (learn1 has 16-bit loads only; the census does not say how many need 8-bit) | 29.8 |
Texture sampling is not in learn1: alone it is +19.1 %, the largest single blocker.

## 2026-12-24: roundings to half between operations: sometimes dropped, sometimes kept. The live program decides, nothing else

A shader that rounds a value to half and goes on in f32 (`OpFConvert` to half and back; metal2vulkan writes iOS's shaders so). Whether the vendor's program rounds there:

| | Dropped | Kept |
|---|---|---|
| Our shaders | cappath: 15 of 15 are, word for word, their twins without the roundings (inputs, sums, products, clamps, a tile read, a constant; **no texture in any of them**). twins1 and twins2: colour x texel with only the live program's roundings written down | twins3: colour x texel with every step rounded, the texel too: 8 of 8 pictures show them, one too many for the live program. twins4: the same with the decoding of the XR formats in it, `xr` 8 of 8 as the live program; its `one` and `zero` steps not |
| iOS's live programs | `path_rect`, `path_blit` (VERTEX-NOTES); 0148e7 | 8ff2dc (colour x texel), the dithers (noise - 0.5): live1's pictures |
| **both in one program** | the colour matrix 89802d: tile colour x scale, over alpha, times alpha and texel, the limit, over the target | the same program: the matrix's products, and their sums, are halves |

- **It is not "dropped except with the XR step":** twins3 has no such step and keeps them. 8ff2dc and 0148e7 differ in one shuffle, and one keeps what the other drops: it is the compiler's own rewriting.
  Both texels go through the XR decoding, so that alone does not keep it either (8ff2dc: colour x texel; 0148e7: colour x the texel's alpha x a factor).
- `NoContraction` on the conversions does not keep them (twins2b). `OpQuantizeToF16` does, by a long program with branches.
- What the two columns have in common is not known. That every kept one has a texel or a noise in it, and no dropped one of cappath has, is an observation on few shapes, not a rule.
- **So:** a program of ours follows the live program of that very pipeline, read or run on numbers; neither column may be carried over to another function. Where only our own shader was captured, whether
  iOS's rounds there is open.

### The colour matrix 89802d (9.11 % of run1's binds), read whole (`pvr/tools/learn/matrun.py`)
Its 282 live words run on numbers stay within one rounding of iOS's function on all three paths of the limit (none, scaled, cut), and so do those of 2a7a41 and ab60de. Rounded strictly as iOS's module
says, 8 % of the pixels would be one step off the live program; without any half (as `e9_matrix`) it is off as well. Fields it needed beyond `fdec.py`:
- **bit 42: the 16 of the result register's number.** Ours: every register from 16 to 31, 103 such values, 99 of them read later.
- **Reciprocal** (low byte `1a`/`9a`): result register in bits 7, 8, 16, 20, source in 9, 13, 19, 22; captures of ours have both the same and two different ones. A second word `80000220`: only if the
  last compare held [reading: live programs, and `e9_matrix`].
- **A register pair in A and a half in C, result one half:** adds all three. Whether it rounds in between is not known: 2 to 3 % of the pixels depend on it, so only a program with the same groups is safe.
- Two more, in live programs alone so far [readings]: bank bits 1 0 with the third set (A 30, B 34, C 36) is the value a testing move hands on; operation bits 17 and 49 is that move, asking > 0.

**capmat, read (28 shaders, 2026-12-24, predictions d21e0e32.. unchanged).** The frozen bar was not met, because the first reader read nothing; a second reader, changed after the captures were seen,
gives 180 of 180 for all, arith and live (one program, 182 words), and says no to f32 and to a matrix stored as floats, and to the changed bits. That is enough to put the program into the compiler, not
to count it as shown: the shadow run is its proof.
- *First reading, with the reader the predictions were frozen with:* 28 of 28 "not read". **By that reading no form met the bar**, and none was compared. The reader took the packed constants for what
  the program reads; the vendor makes f32 of them in a program per draw (scale, the four rows' 16 numbers, limit, last scale), and only the last row stays packed. `gencapmat.py read --first` repeats it.
- *Second reading, with the reader changed after the captures were seen:* `all`, `arith` and `live` give the live program's bits in 180 of 180 cases on the three paths. They are one program, 182 words.
  Their parts too (none, scale, cut: 60 of 60), and `_red` (ab60de's channel, 180 of 180). `f32`: 69 of 180. `_c`, the matrix as 20 floats: 83 of 180. Not read still: every `_x`, `_col`, `all_none`.
- *That the changed reader does not say yes to everything:* one bit of an operand or a result changed in each of the 67 float groups: 27 do not run, 39 are told apart, one passes, rightly (it names the
  other copy of the same word). No other constant may stand in any register it takes.
- **So what makes the vendor add halves here is that the matrix is stored in halves**, not how the roundings are written: with floats in the buffer it adds in f32, whatever the shader says.
**The bar of its shadow run, written before any run (2026-12-24).** Our program in place of 89802d's, shadow mode, no other new program in the same run:
- at least 100 draws with it, in at least 20 passes; every one of those passes EQUAL; no hang, no lost work;
- at least one of those passes changes pixels where such a draw lies, and at least two different matrices occur (else only that one matrix is shown, and it is written so).
- Of the three paths of the limit only those that occur count as shown: the halves at 136 and 138 of buffer 1 are to be written down for each draw. A path that does not occur stays "not shown".
One pass that differs: the program goes back to refused, whatever the others say. Fewer draws or passes: not decided, neither way.

**In the compiler (`compiler/src/matrixfrag.rs`, not called, not drawn).** The captured program from named fields, its constants in a parameter. With the vendor's places every bit is the captured one;
with our draws' (the texture's pair in registers 0 and 1, one block of 25 words from register 2 on) 33 of the 83 groups name another register for a constant and the texel its pair and its bias, and
nothing else differs: a test compares group by group, and any other difference fails it by the group's number. Run on the 180 cases with the block made from the buffer's bytes: the live program's bits
in 180 of 180. The function is held to 89802d's by the mark of its operations, and the 25 places it reads are the block's, by test.
Two fields this needed, both in the sample group: the bias's shared register (word 1, bits 10, 8, 11, 6, 12, 13: 345 captures, 18 registers), and the pair's (word 0: image 20, 11, 7, 9, sampler 19, 14, 8,
10, and 27 with 30 for 16 of both: 404 captures, seven places).

## 2026-12-24: the blur family: what each function reads, and its package (`pvr/sh/gencapblur.py`, capblur, prepared)
From run1 (all frames), iOS's functions, and the samplers they make themselves:
| Function | Draws | Level read | Mip filter | Source |
|---|---|---|---|---|
| `variable_blur_downsample` (4.19 % of the binds) | 5,708 | stated, buffer 1 byte 0, f32; the target's level less 1 in 5,708 of 5,708, read at the commit | nearest | the texture it draws into, the level drawn just before (5,366 draws) |
| `variable_blur_clamp_downsample` | 305 | by the derivatives, bias 0; the source has one level | nearest | another texture |
| `downsample_4`, `downsample_8` | 720, 560 | stated: 0 | none | another, one level |
| `narrow_blur_7` to `_27` | 808 | the source has one level | none | another |
| `variable_blur` | 435 | **computed for each pixel**, max(0, log2 ..), 5 reads | **linear** | another, 6 levels |

Over 90 % of these passes read what was drawn earlier in the same command buffer. The two `variable_blur_*downsample` read zero outside the texture (clamp to zero). A buffer's contents stand in the
recording at the commit, not at the draw: read at the draw, a third of the levels were nonsense.
*Of these functions `variable_blur` alone asks its texture for its size and its number of levels*; the others ask nothing (their modules' calls, read 2026-12-24).
The formulas (13, 4 and 16 texels, a rounding at every step) are in the package's shaders. It has no reader yet; pred.txt states the bar and four tests a reader must pass first.


**capblur, read (36 shaders, 2026-12-24, predictions cd95ae17.. unchanged).** There is no reader that passed the four tests, so nothing is called good. What was read by hand:
- *variable_blur_downsample: no style meets the bar.* iOS's live program takes the texels as f32, rounds each sum of a ring to half, and ends with h(r2 w2 + r3 w3 + h(t7 w1 + h(r0 w0))), the two outer
  rings in one group. `vd_all_x` has the same rings, but h(r3 w3 + h(r0 w0 + r2 w2 + h(t7 w1))): on 20,000 random cases 25 % of the halves and 2.3 % of the pixels differ. Without the XR step (`vd_all`,
  `vd_arith`) the sampler hands over halves, so the rings differ already. `vd_arith_x` has the order of `vd_all_x`; `vd_f32_x` rounds nothing before the end (23 % of the halves differ).
  What is missing is the order of the last three steps, nothing else: a second package can ask for it.
- *vc, d4, d8:* captured, not compared. `d4_all` = `d4_f32` and `d8_all` = `d8_f32`: without the XR step the roundings are dropped there; with it `d4_all_x` = `d4_f32_x`.
- *Probes:* none of the 16 has the testing move or the value it hands on. Both stay refused.
- **Bit 45 is the 32 of the result register's number**, as bit 42 is its 16 (a compare uses bit 45 for its condition). Ours: 202 groups in 15 captures, every register from 32 to 57, 168 of 184 such
  values read later by a group that is read. It explains fdec's refusals "operation (17, 45)", "(7, 45)", "(13, 45)", "(45,)" and "(13, 17, 44, 45, 53)".

## 2026-12-24: 4d2ac5 and 3f294e, which read the picture in place (capcopy, capkeep: `pvr/sh/gencapcopy.py`)
- *What they are.* 4d2ac5 (2.68 % of the binds) copies colour 0 into colour 1: h(t h(s d)), s = 1.0859375 and t = 0.92138671875 in every recorded draw. 3f294e (1.71 %) puts colour 0 over colour 1 by
  the coverage g of a rounded rectangle: h(t (y + (x - y) g)), y = h(s1 c1) rounded, x = s0 c0 not. Their 93 and 139 blocks are empty but for the gamma tables, which byte 153 of buffer 1 turns on: 0 in
  all 3,948 and 2,322 draws of run1. A program made for that byte clear must have it checked for every draw.
- *capcopy (14 shaders).* Control: the older tool's program word for word. No form is iOS's: without a table, which needs a half, the vendor leaves out the rounding of h(s d) and of y.
- *capkeep (11 shaders), predictions 87930a16.. unchanged.* Asked for through packHalf2x16 and back (`cp_k1`, `rr_k1`) the rounding stays; through half arithmetic or the half's bits it does not.
  `rr_k1`: coverage and all four channels are the live program's expressions, with one map of places (`pvr/tools/learn/symrun.py`). `cp_k1`: the colours are the live program's expression; its alpha goes
  through a group no reader of ours knows.
- *Open.* In the live 3f294e the coverage lies in a hand-over place that is written again before it is used, as far as it can be read. That it survives is an assumption.

## 2026-12-24: the GPU's arithmetic, measured on a picture (matpic, path 0: 37,700 cases of the colour matrix)
The first model was wrong in 282 of 37,700 cases; with these three it is wrong in none. They were fitted on this picture: until paths 1 and 2 are predicted with them, they are a good guess.
1. A mask of 8 bits comes out of the *linear* filter as (t << 4 | t >> 4) / 4095: 8 bits widened to 12 by repeating the upper ones. Measured for each of the 256 values: t/255 lies outside what is allowed
   for 107 of them. (Nearest was not measured.)
2. A half that one operation makes is rounded to f32 first and to half then: four cases, all ties.
3. A half made of a pair and a third is rounded once: with two roundings 119 cases are wrong. (In matrun.py: `twice` is false.)
And the texel is used as f32, though iOS's module rounds it to half: the vendor leaves that out.

## 2026-12-24: matpic2: our program of iOS's colour matrix draws the vendor's picture, on all three ways (`pvr/sh/genmatpic2.py`, d3a1d1cc..)
- *(a)* near0, near1, near2 are references by the bar: cells of one colour, the compiled program is capmat's `all` word for word.
- *(b)* our jobs, path 0, 1, 2: EQUAL and byte for byte the reference, 1,357,200 pixels each. With `pvr/sh/symmatrix.py` (our program, the captured form and iOS's live program are the same expressions)
  that is iOS's arithmetic. Not shown by it: other draws in the pass, a linear filter, several levels. In shadow a limit other than 0 may count from now on, by EQUAL in iOS (the coordinator's word).
- *The model's blind try.* lin1 and lin2: right in 37,700 of 37,700 cells each, as written down before. So the three changes hold: the linear filter's 12 bits, a half by way of f32, one rounding for a
  pair and a third. Nearest: t / 255 (`plain`) is right in 37,699, 37,700 and 37,700 cells. **Predicted were all: missed by one cell of 113,100.**
- *That cell*, looked at afterwards: alpha 14, and 1 / (14/255). With the correctly rounded reciprocal the result's alpha is 151.53, with the next larger f32 it is 151.41, which is what was drawn. Over
  762 looks at cells of alpha 14 in all six pictures the larger one is never wrong. So the GPU's reciprocal is not always the correctly rounded one: known for this one number. For 251 of the 255
  alphas the pictures bear the exact one, one step more and one step less; none but 14 contradicts the exact one.

## 2026-12-24: the copy and the shape (4d2ac5, 3f294e): programs, capfull, and what counts as shown
- *Programs.* `compiler/src/inplacefrag.rs`: 25 and 142 words from named fields, word for word capkeep's `cp_k1` and `rr_k1`; `lower::lower_when` gives the functions with their conditions (byte 153 of
  buffer 1: bit 0; bits 0 and 1).
- *The shape* is the live program's expression, coverage and four channels, with 29 places held against what lies there (`pvr/sh/symshape.py`). The reservation above is gone: a value handed on *without
  bit 18* (operation bits 5 and 8 alone) goes to another place than the next calculation's, an operand of texture and memory groups. Five captures of ours show it, each in the
  next group (capfac2 `i_rgb1c_0921`; capfac3 `k_ditherc`, `k_rgb1c`, `n_ditherc`, `n_rgb1c`): the bias is moved, and what is read is the clamped coordinate. So the coverage is not written over. The comparison's test: 1,515 programs with one bit changed, 374 no program any more, 1,140 told apart, one the same (the absolute value of a ratio that is
  never negative).
  (First written here as eight. In capcopy `cp_arith_g`, caphome2 `m2v_h_pblit` undecoded groups lie in between, and they show nothing. In caphome1 `m2v_h_luma` a *product* goes there and the next group
  reads X0, the place of a testing move's value: perhaps the same place [open]. symrun and matrun let nothing older be read from X behind such a write.)
- *The copy*: its two products are the live program's; not shown by a reader: the guard against infinities in the live program (whole numbers; it cannot act on a BGRA8 colour with factors near 1), and
  how alpha is made.
- *capfull (5 shaders, f34e4b8f.. unchanged): NOT GOOD, by its bar.* Written whole, with the gamma tables behind their flags, both functions still lose the one rounding (h(s d) of the copy, y of the
  shape) on the way without the tables: the vendor rounds where the table is read and nowhere else. The rest is the live program's. So a reference of iOS's function cannot be drawn from our GLSL without
  asking for that rounding. Better: iOS's own live programs in our own pass, as aac35f24977905329 proposes.
- *What counts.* (1) iOS does not keep colour 1 after the pass (store action DontCare; a846dece5ad5ac379), so a copy that nothing reads later in the pass has no right picture: 804 of run1's 1,273 passes
  with either. They count neither for nor against. 4d2ac5's 2.68 % stay out of the proven number until passes with the shape behind the copy have shown it. (2) Such a copy must still do no harm: EQUAL
  of colour 0 says that much. (3) The shape never scales alpha, so the copy's alpha is shown to 8 bits only.

## 2026-12-24: iOS's variable_blur_downsample (8b2161) read whole; texel groups and the choice by a draw's flag
- *What the live program computes* for a texture that is not XR (4 channels alike up to the order of a sum): 13 texels, taken as f32; N the inner four, M the middle, B the four corners, D the outer four,
  the sum of each four rounded to half after every step; C = h(M w0 + h(N w1)); out = h(D w3 + B w2 + C). iOS's module rounds after every step at the end too; the vendor has made one step of the last two
  sums and dropped the rounding of three products. Within 0.000977 of the module's formula in 200 random cases. Reader: `pvr/tools/learn/symrun.py`, `pvr/sh/gencapblur2.py`.
- *The choice* (three words, low bits 0 to 3 and 7 of the first clear): result = the draw's flag ? the decoded texel, handed on in I0 or I1 (bit 89) : the raw texel in a register. The module has 13 x 4
  such choices, the program 52 such groups, and each has one decoded value ready and one raw one in a register, channel for channel. Raw register, 1 to 32: bits 42, 61, 57, 74, 69, 22, each the only bit
  that fits all 52. Result: bits 19, 41, 53, 59, 70, 46 [reading: of all choices of six bits the only one with which no value is lost or written over unread]; bits 4, 9 and 43 together: handed on.
  The flag stands in one of two places (bits 29, 39): not decoded, symrun is told its value.
- *Texel groups* (low byte 3e; of two words, and of four with the last two `0d8c0100 8004003c`). First result register, 1 to 32: bits 32, 22, 26 (judge.py's), 36, 49, 58 [the 52 choices find every channel there]. First of the coordinate's two registers:
  bits 34, 16, 18, 33, 48, 61 [with them every register that was written for a coordinate is read, in the live program; `vd_all`, `vd_arith` fit]. Bit 35: the texel comes in halves, two a register: 838 of
  841 texels of ours; the other three move a pair whole. Not decoded: the coordinate's perspective, texture, sampler, level and waits stay in the other bits, which symrun hands out and does not judge.
- *capblur's forms failed for the last steps alone*; without the XR choice the sampler hands over halves, which the live program does not have.

## 2026-12-24: capblur2 read, and why our roundings were lost
- *capblur2 (25 shaders, fac2a58f.. unchanged): control word for word, NO FORM GOOD.* The frozen reader read 9 of the 24 forms, all another expression; not read: the twelve `_x`, and `v`, `p`, `a`
  with end 2. A second reader, written after the captures were seen (the flag as a compare with 0), reads 18 of 24: all another expression as well; the 6 left (`v`, `p`, `a` with end 2) have a product
  of pairs that is not read. Nearest: `b_k_1`: every ring and C are the live program's, but D w3 + (B w2 + C) is made with a rounding to f32 in between, where the live program has one group.
- *A lead that was wrong:* iOS's module (variable_blur_downsample) marks 58 of its 58 OpFConvert NoContraction and none of the rings' sums; our `precise` marks the sums and no conversion. It looked like
  the cause of our lost roundings. capblur3 and capmark (below) say it is not.

## 2026-12-24: capblur3 and capmark read: the mark on a conversion keeps no rounding
- *Controls word for word in both; capblur3 843de0f7.., capmark 91a2668e.. unchanged.* capmark: the copy and the shape, two forms each: with every conversion marked 0 of 3 roundings, without 0 of 3: NOT
  SHOWN. capblur3: 1. false, 2. false (`m_r_3_c_x` and its counter-test `m_r_3_0_x` keep the same three), 3. `m_r_3_c_x` is not good. No form good.
- *What does change something:* `m_r_3_a_x`, marks on conversions AND on sums and products, each texel rounded first: nine of nine, and 0.000000 from the module's formula: every rounding iOS wrote. It is not
  the live program, which leaves the texels as they are. The same marks without rounded texels (`m_n_3_a`, `_x`): three of nine. So a rounded sum seems to stay where it is marked and both its terms are
  halves already [reading, one pair of forms].
- *Where the blur stands:* `b_k_1` has all ten rounded sums of the live program; its end is D w3 + (B w2 + C) in two steps by f32 where the live program has one group of a pair, a pair and a half; that group
  stands in captures of ours (b_v_3, b_a_3 and others). By the reader's arithmetic no half differs in 20,000 random cases; that is no proof. And the live program makes a texel's place in one step, K L + uv;
  ours adds a product made before the draw: one rounding more.

## 2026-12-24: the picture of the copy and the shape (inplace, 62e2e6db.. unchanged): three times PASSED
- (1) The vendor's driver with our captured short forms: a REFERENCE; the model's pixel in all 1,349,736 without an edge; on an edge 7,397 of 7,464, the others 1 off (the model's coverage is not the GPU's
  to the last bit). (2) iOS's live programs in our pass: byte for byte the same picture. (3) Ours: byte for byte the same.
- So the GPU itself says that the short forms are iOS's functions for these inputs, the copy's alpha included, to 8 bits. Not shown: a draw with a flag of the gamma tables set (ours are never used there).

## 2026-12-24: capblur4 read, and a program of ours for variable_blur_downsample (8b2161)
- *capblur4 (19 shaders, 49aa57fa.. unchanged): control word for word, NO FORM GOOD by its bar.* `fma()` in GLSL does not keep a texel's place in one step (0 of 8 in every form; the live program 8 of 8).
- *But the calculation is there:* `e_p_w_s` (the same words as `e_p_w_d`, `e_f_w_s`, `e_f_w_d`) is the live program's expression in each of the four channels, with one map of places for all. The frozen reader
  called it another one because the live program has the inner weight in two places (S55, both halves) and ours in one, and the reader allows one place for one place. In the live program's block both
  halves are the same number, 0.0902. Told beside the frozen result, not instead of it.
- *The program (`blurfrag.rs`): e_p_w_s with its eight groups `uv + step` made `K * size + uv`,* two moves in front that put the sizes into registers 10 and 11, and eight moves of the pixel's own place that
  read its registers and not the places it was handed on in. `fma S, R, R` stands 198 times in captures of ours, 34 values in each operand, and is what the live program has there. By the reader it is the live
  expression, every rounding, with the places in one step and each step's sign and size.
- **It is a program that nobody's compiler made: a capture with groups of ours in it.** A capture of the whole does not exist to compare it with, so paper is all there is until the picture beside iOS's live
  program says the same byte for byte. Until then it is not proven, and must not count.
- *Its texel groups:* image S8, sampler S9, level S15 (explicit), as the captured shader `textureLod` has them; bit 57 (a level, not a
  bias: SAMPLE-NOTES) is set in both, as in all 1,021 groups of ours with `textureLod` (and in 82 of 655 without it: not explained). The live
  program's have two words more, for a texture out of a table; what their bits say of waits is not decoded.
- *Built (2026-12-24):* the words Rust makes are the prototype's in all 91 groups and the live expression by the reader, one map of places for the four channels, each place filled as the map asks (the size at
  byte 4 for x, at byte 8 for y). Each new group has a form that captures of ours have, numbers of registers left out: `fma S, R, R` 149 times, the moves 194 and 533. The picture beside iOS's program
  (`genblurpic.py`) is still to come; it cannot show whether a place is made in one step or the last step is one group: by the model no pixel changes for either.

## 2026-12-24: the next fragment programs by share: what they compute (iOS's modules read; textures from the dumped passes)
| Program | Share | What it does | New for us |
|---|---|---|---|
| `luma_boost_lph` (4848f9, 95 words) | 1.38 % | the picture in place; its luma as a half times a half (byte 2) looks up a curve, R8 128x1, in all 66 dumped draws; that times two halves (4, 0) is added to r, g, b | a sum of three products of halves in a half; format R8 in uiown's list |
| `edr_scale_lph` (e450fc, 337 words) | 1.38 % | the picture without its alpha, scaled, through two tables of 32,768 halves (buffer 7, always), scaled in between; noise from a 32x32 BGRA8 texture, half off, times a half of buffer 5, but not on black; times alpha | loads from memory for each pixel (capfull has them captured) |
| `fixed_frag` b20a27 (585 words) and 80d4bb (726) | 1.46, 1.47 % | one function, one constant apart (47: 0x14, 0x15): the distance to a rounded box and its normal; four rims, each by distance, its own light's angle and a soft edge; two colours; over the picture through the colour matrix; discard where nothing is seen. 80d4bb has the corner with the polynomial, as 3f294e | discard, and what it does to a pass's state; about 15 roundings in halves a rim |

- *Texel groups, the level's register* (2026-12-24): bits 42, 40, 43, 38, 44, 45, as the bias's: with `textureLod` it stood at 11, 14, 15, 30, 32, 34, 36, 38; in e_p_w_s it is 15, and that shader's loads put
  three words from the start of its buffer to registers 15 to 17 (level, sizes). A control word of a load: words in bits 0 to 12, register from bit 13 on, bit 31 the last. In iOS's groups of four words the
  level's register is not decoded.

## 2026-12-24: the four rims (fixed_frag b20a27, 80d4bb; 1.46 and 1.47 %), iOS's modules read whole, and their discard
- *What they compute.* p: the place in the box (varying texcoord0A); d: how far outside (b20a27 max of |p| - half size, each a half; 80d4bb the corner with the polynomial, as 3f294e, of radius |f10|, sides f8, f9);
  n: the outline's normal, turned by the 2x2 at f4..f7 and made a unit. x = -d - inset. A rim of width w: soft edge at 0 and at w over fwidth(x), falling with x / w, times the light: sat((+-(l . n) - a) / (1 - a)).
  Rims 1, 2: opposite lights, falling from 1 to `soft` of it; 3, 4: likewise, falling to 0. Each r / h(-c r + c + 1); 1 and 3 times colour A, 2 and 4 times colour B; the sum's alpha is the overlay's.
  The overlay's colour: the picture without alpha through the matrix (halves from byte 96), held to -0.75 .. limit, times both alphas; out = overlay + (1 - its alpha) picture s(150); then rgb times s(148).
  Halves from byte 208: w1 a1 c1, light x y, w2 a2 c2, soft (10), inset (11), w3 a3 c3, w4 a4 c4 (12 to 17), flag (18), A (20), B (24). Matrix 96, limits 136, scales 148 and 150.
- *The discard:* where the four rims add up to under .0001, or x < -5. In the live programs it stands behind the four rims, but the picture is read before it (b20a27 group 47 of 249, the discard at 133).
- *Can it be reached?* Said before the count: in practically every draw. Counted (run1, pixel by pixel by a model, inside the scissor): **1,860 of 1,860 draws of b20a27 and 1,848 of 1,849 of 80d4bb**; 87.9 and 79.8 % of the
  pixels. (4,617 draws in all; 251 without their constants, 657 more without their corners.) So no form without it behind "it cannot happen".
  The 908 draws that could not be counted need no count: the conditions below are asked of each draw's own bytes at the commit, so a draw that differs, counted or not, gets the vendor's program.
- *But it does not change the picture:* with rims of 0 the program would write the picture times s(150) s(148), and those are 1.0859375 and 0.92138671875 in all 4,366 draws: 256 of 256 values come back. With a rim under .0001:
  none of 9.4 million cases (every value, every overlay colour allowed) would be another 8-bit value, the furthest .300 of a step from its own (.5 would change it). `x < -5` alone never decided. So **a form without
  the discard draws the same picture wherever the two scales are these**, on condition of these bytes in every draw. By arithmetic of a model; a picture beside iOS's program must show it.
- *The same in all 4,366 draws of run1* (the limits and the scales NOT in other runs, see below, "iOS moves the rims' two scales"), so conditions may take their place: w1 = w2 = 1, c1 = c2 = 0, light (0, -1), soft .75, inset 0, flag 0, limits (1.0859375, 0), the mix to the round normal (f3) 0. Not the same: the angles,
  w3 = w4 (8 in 4,314), c3 = c4 (11.34 in 4,316), the colours, 31 matrices, the box, the corner.
- *Not read yet in the live programs:* values handed on twice in one group (4 to 6 a program), operations (13, 17, 49, 61), (13, 17, 49, 53, 61) and (13, 17, 44, 48, 49, 61), the discard's own groups. So which
  roundings the live programs keep is not known yet.

## 2026-12-24: capnext read: luma_boost (4848f9) and edr_scale (e450fc) in our own GLSL
- *Ran at 14:42,* 11 of 11, control word for word. **By the frozen reader (commit 500e2e2) no form is good,** neither luma_boost nor edr_scale. That result stands.
- *A second reader, written after the captures were seen* (gencapnext.py read2), says otherwise. The first one missed three things in OUR programs: the blue channel leaves by a move of a whole register; the tile's
  colours come into R0 to R3 where a texel lay before; and h(c a) is made in the per-draw program and comes as one constant.
  luma_boost: `l_k` (packHalf2x16 and back at each step) has iOS's expression in all three channels, with S1 for h(c a), S0 for b, and the four numbers at S14 to S17. l_v, l_a, l_m leave out the rounding of h(k t).
  My decimals for the weights are one bit off iOS's (3f371fff for 3f372000, and so on): whoever builds the program must write iOS's numbers, and S1 as h(c a), into the constants.
  edr_scale: all four forms have iOS's first stage in three channels; the second, h(b T1), is seen in one or two channels by the reader and in three by hand; the end is h(((noise - .5) m + T2) alpha) with iOS's roundings.
  Not read: the group that chooses the amount m (black: 0), and all whole-number groups of the tables. So edr_scale is likely, not said.
- *A discard* makes the small shader 10 words longer, and in the state one block grows by 16 bytes: everything behind it moves, so most of the 80 changed words are places. Not looked at further: the rims go without it.
- *New field:* bit 61 with 13 and 17: 1.0 where the comparison holds, else 0.0. Which comparison: the same table as for a compare, without bit 45, which is the register's here. 90 groups in 2,064 programs of ours, with <, <=, >, >=
  and != , each what the source asks for. Bit 53 turns it round (`step`; 4 captures, only with <; iOS's rims have it with >).

## 2026-12-24: blurpic read: iOS's picture is right, the model was short
- iOS's program with noise: in time, 6,272 pixels changed and no other. The model met 4,505 exactly, all others by 1; the bar asked for 80 %, so the run ended there and said nothing about our program.
- *The layout is not at fault:* the noise read one row or texel off would be up to 22 off, and of 150 single texels of another colour 148 would show as more than 1. All pixels are within 1.
- *The model is:* with the place between two texels cut off at 8 bits, not rounded, it meets 5,224 of the noise and 6,000 instead of 5,887 of Vulkan's recorded picture. Better on both, still not the GPU's arithmetic.
- The 80 came from a smooth picture and was not needed: ours is held against iOS's picture bit for bit. blurpic2 (genblurpic2.py) takes that picture as the known reference and sends our two jobs alone.

## 2026-12-24: blurpic2: our blur program draws iOS's picture, bit for bit
- `1-ours-recorded` and `3-ours-noise`: PASSED, 0 of 6,272 pixels differ, none outside the pass, both fences in time. So blurfrag.rs, a program that no compiler made, is iOS's variable_blur_downsample for this pass:
  112x56 out of 224x112, BGRA8. Not shown: other sizes and formats, a texture with several levels, a texel's place in one step or two (no pixel can tell).
- Packages on the way: capblur2, capblur3, capmark, capblur4 (no form good by its bar), blurpic (no reference by its bar). Two wrong leads: the mark on a conversion, the 80 % asked of a model.

## 2026-12-24: the four rims' live programs read from beginning to end; caprims prepared
- *b20a27 and 80d4bb on numbers against their modules* (gencaprims.py tests): 400 random cases each, 242 and 192 with a rim: all four channels at most .00047 off, which is the last rounding. So the live roundings are known:
  halves are b20a27's two distances, 80d4bb's largest distance, each product and sum of the matrix, the overlay's alpha, the sum the discard asks, and the four results. All else is f32.
- *Five readings it takes, in no capture of ours* (3,484 programs looked at): R1 a group hands its result to the next one and an operand beside it; R2 a result without bit 18 goes to a third place, X, which operands of
  bank (1, 0) with the third bit read; R3 a reciprocal takes its operand from X (bits 27, 29) and puts its result there (23, 26); R4 bit 30 is the 16 of its result register; R5 (13, 45, 49) a sum that asks whether it is
  above 0. Another place, no second value or another operand in R1 spoils both programs. Readings until captures of our own show them: caprims asks.
- *caprims:* 8 shaders and the control, compile only: each of the two in two forms without the discard for the common constants, b20a27 whole, one rim, four presses, comparisons that choose.

## 2026-12-24: caprims read; caprims2 prepared
- *Ran at 15:05,* 9 of 9, control word for word. **By the frozen reader (a504168) no form of the rims is good;** `press` is. R1 to R4 stand in no program of ours but R2 and R5 once each in c_v and c_k: they stay readings.
- *By a second reader, written after the captures were seen:* `b_all` is iOS's in all four channels around the overlay's strength; inside it the v form keeps halves iOS leaves out. `b_k`'s strength is iOS's but for the width written
  as 1.0, which the vendor multiplies out; `c_k`'s distance, polynomial and all, is iOS's. Without the branch on the limit, y a + (1 - a) e becomes (y - e) a + e.
- *Size:* ours has 304 to 461 words, iOS's b20a27 585: constants alone are worked out once a draw.
- caprims2 (gencaprims.py second): 7 shaders and the control, these put together.

## 2026-12-24: caprims2 read: one rounding is left; caprims3 prepared
- *Ran at 15:13,* 8 of 8, control word for word. **By the frozen reader (0f832ab) no form is good.**
- *By a reader that knows two things more* (the marks if .. join; bit 64, the 128 of operand A's shared register: nine groups, registers 128 and 130, where the block has the number): `b_if`, `b_two` and `c_if` are iOS's b20a27 and
  80d4bb in all four channels but for one kind of place. In r3' + r1 and r4' + r2 iOS's program rounds the last product of r1 (r2) first, for there it is multiplied by a reciprocal that is 1; ours makes product and sum in one step.
  With these two products rounded in the captured expressions `b_if` and `c_if` match: 58 and 72 places, every number found in the block, and what each constant register must hold is known.
- *Size:* 315 and 447 words; iOS's b20a27 has 585. A quarter to a half of the work is gone, by what never changes and by what is worked out once a draw.
- *caprims3* asks the vendor for these two roundings, by a mark on the products or on the sums. If neither works, the two steps are parted by hand. No further package.

## 2026-12-24: caprims3 read: iOS's four rims in our own GLSL, GOOD by the frozen bar
- *Ran at 15:36,* 5 of 5, control word for word (a first try at 15:33 lost its answer on the link and says nothing). **`b_s` is iOS's b20a27 and `c_s` iOS's 80d4bb,** by the frozen reader (ea54645): all four channels, every rounding,
  58 and 72 places, all 2 and 11 numbers in the block; for draws with the common constants and without the discard. 316 words for iOS's 585, and 449 for 726. The mark NoContraction on the two sums did it; on the products (`_m`) not.
- *Packed for our draws* (rimpack.py): 34 and 39 words a draw, and 6 and 15 numbers that never change, for which a condition holds the scales, the limit and the softness; the matrix as iOS's own halves. iOS's push
  block is 84 bytes there, so 40 words are free. The packed programs are read as iOS's once more, each register against what the block holds.
  Reciprocals of constants are made by the CPU, exactly rounded; the GPU's may differ in the last bit.
- *compiler/src/rimfrag.rs:* both, with 14 conditions of each draw. The discard's scales and the limit are among them. No picture yet.
- **(Wrong, see 2026-12-25: it does on the phone.)** *A program without a discard in the pipeline of one that has it:* the state does not tell them apart. capnext's d_no and d_yes differ in the program, one literal of four words with its transfer, bits 8 and 9 of the entry's word 2
  (which the rims have anyway, for their derivatives), and places. One pair of captures, without depth: that is all it stands on.
- *Entry word 2, bits 0 and 1:* not "a DMA program is there", but the shared registers the DMAs fill, in units of 64: 1 in 2,503 captures (up to register 63), 2 in 61 (65 to 127 registers), 3 in 6 (129 and 131), and 2 in five
  with just 64. All programs of ours stay below 64, so the 1 they have was right; more is refused by name now.

## 2026-12-24: iOS moves the rims' two scales; the condition for leaving the discard out, by what it means
- *Wrong before:* the halves at 148 and 150 of buffer 1 (.92139, 1.0859) and the limit at 136 were taken as fixed, for run1 never changes them in 4,366 draws. The test over other runs' recorded passes said otherwise: a draw of
  step3 has .92090, and .80176 with 1.2471 lies in step3's memory (no draw was seen with it). They are each other's reciprocals, rounded to halves. That they follow the display's brightness is a guess.
- *What the discard needs* is not these numbers but that every 8-bit value comes back through the two: |s148 s150 - 1| 255 <= .3, with a limit above 0 and up to 2 (`rimfrag::returns`, asked of each draw's own bytes). With a rim
  under .0001 and the rounding to a half that is under half a step. All 2,049 scales from 1 to 4 with their rounded reciprocals pass.
- *Counted, run1:* of 4,617 draws 4,366 keep every condition, none breaks one, 251 have no constants in the recording. (97 have -0 for the light's x: the same number, now taken.)
- *Packed anew:* 34 and 39 words a draw, 4 and 13 numbers. The reader refused a first form, rightly: the scale at 150 is handed on whole to the next group, so it cannot be half of a register.

## 2026-12-25: rimpic drew nothing: our rims stood in the state of a discard. They are NOT shown to be right
**(The reason named here is withdrawn: see the next section but one. The counts stand, the conclusion does not.)**
- *What ran:* one submit, a box's rims with our program, iOS off. The fence came in time, no hang, and the picture is the one before, byte for byte. The model changes 4,505 pixels there. iOS's program was to come second and was not sent.
- *What was read, no new run:* item 1 of the pipelines' state in the phone's cache. 693 have 022e0f00, 115 have 042e0f00, 14 have 002e0f00. Just the 115 programs with bit 26 have the group 800041dc, once each, none of the other 707. The 115 are
  30 different pipelines: 17 of them are all those that our compiler refuses for their discard, iOS's four rims among them; the other 13 it refuses for something that comes earlier, so whether they have one was not looked at. Of the 23
  programs in uiown-seen.txt 21 stand in 022e0f00, one in 002e0f00, one is not in the cache. We had kept iOS's state for the rims and left the group out with the discard.
- *What I had written was wrong:* "the state does not tell them apart" stood on one pair of captures, and I had looked at the state alone, not at the program. That pair (capnext d_yes) and caprims b_all are the only two of about 3,500 captures with the group,
  and the only two whose source has a discard, where the source is kept beside the capture; but both have 022e0f00. So by the rule **bit 26 is not decoded**: the group goes with a discard everywhere, the bit only on the phone. What the two captures have otherwise: like the rims one sample, no depth, no early tests, colour 0 written whole. Unlike them:
  the discard is OpKill (iOS's modules, as M2V hands them over, have OpDemoteToHelperInvocation: 9 of the 205 kept in spirv-live); no depth and stencil state is set per draw; and dynamic rendering, no render pass whose reads are
  ordered. Which of the three it is, the Mac cannot say; a few compile-only captures could. The refusal does not hang on it: under the phone's conditions no program without the group has the bit.
- *Likely, not shown:* the bit makes the GPU wait for the program to say which pixels stay; ours never says so, and all are dropped. Whether this draw changes anything with iOS's own program was never seen either.
- *Not the earlier kind of dropped pass* (all3, 2026-12-23): that one began at 1,168 corners in a pass, by some memory that ran full; here it is one draw of two triangles.
- *Changed:* `uiown::state_for`. A program of ours without the group gets the state the vendor gave the same program in caprims3 (022e0f00); a state with the bit that is not iOS's rims' is refused by name (own-feedback), a program with the group too, and the
  check of a finished job refuses what rimpic had. A pass that goes back to the vendor's program gets the vendor's state back.
- *Next:* rimpic2, iOS's program first. Until it has passed SMELT_UI_OWN_RIMS stays off, and nothing here says that our rims are right.
- *luma_boost has no discard:* no such call in its function, no 800041dc in its live program, 022e0f00 in its state, in all 10 of its pipelines in the cache. The same for edr_scale's 10.

## 2026-12-25: luma_boost is iOS's, bit for bit (lumapic)
- 16 draws over noise with three curves: 0 of 1,357,200 pixels differ from iOS's own program, alpha among them. So `lumafrag.rs`, with h(c a) made by the CPU, alpha handed on by a group that is not decoded, and the R8 curve in rows, is iOS's
  function there. The model was at most 4 steps off (96.96 % exact). Next: beside iOS, by the frozen bar of `pvr/sh/lumabar.py`.

## 2026-12-25: rimpic and rimpic2 drew nothing because of their quads
- rimpic2 sent iOS's own program first, and it drew nothing either. **The cause is the job maker:** each quad covered the whole 780x1740 target, but its corners had the coordinates of its own cell of 372x200. In the first cell lay 88 by 11 units of a shape of
  162 by 162, a piece of its left side where the light gives no rim. Read out of the job's memory all 16 draws have it, and with those coordinates the model says 0 pixels for the first draw (4,505 as it was meant) and 26,713 for all (81,535).
- iOS's recorded rims: quads in pixels, the coordinates at the quad's own corners, half a unit a pixel; each rim is four quads, 80d4bb the corners and b20a27 what lies between them.
- lumapic came from the same maker; luma_boost has no coordinates, so it was not touched.
- *So no picture says anything about item 1 of the state.* What stays: the count (bit 26 and the group 800041dc go together in 822 pipelines), and that the vendor's own compile of our two programs has 022e0f00. Ours keep that word for the second reason.
- *What let it through:* the second reader of the jobs looked for constants, blocks and programs, not for vertices, and rimpic's first submit had no iOS picture beside it. Now a reader takes the coordinates out of the finished job and gives them to the
  model, and iOS's program goes first.
- *Next:* rimpic3. Its first pair is a pass that iOS had (step4c, submit 569, EQUAL), the job as it was recorded.
- *A fault found on the way, in `multi::read`:* it finds where a push block begins by what fits in front of the literals. With our corner rim as a pass's first draw the block's second part (39 words from +0x60) ends just where the numbers' literal begins, so
  a start 0xa0 before the memory fitted as well, and was taken. Such a pass was refused, never drawn wrongly. A push block must lie in memory now. ui_replay has the same reader: older ones refuse such a job.

## 2026-12-25: capaddr read: loads from an address that lies in shared registers; edr_scale's program
- *The control is right, word for word.* Asked and answered by the frozen bar: (1) all nine forms of edr_scale get their four numbers and two addresses in one block of eight registers, and no program runs once a draw; of the 14 small shaders b_N only b_0 and
  b_1 have none. (2) Where the address's register stands: **by the frozen reader not decoded,** it finds no bit.
- *A second look, after the captures were seen:* b_0 has one group more than the others, behind the load, and the reader counts groups from the end. Without b_0 the same function finds just five bits and no other: **in a load (four words, the first ending in
  4e) bits 11 to 15 of word 1 are bits 1 to 5 of the address's register.** 14 captures with 12 registers from 0 to 38, all even, b_0 among them, and the 54 loads of e_, f_, g_, whose blocks differ in order alone.
- *Not decoded:* the group that takes the noise's amount (15203390 819008xx: one bit, seen with registers 2 and 6), and the 64-bit sums that make the place.
- `edrfrag.rs`: capaddr `e_k`, 147 words, with the two scales and the noise's pair in other registers; the amount, the least alpha and both addresses stay where they were captured. Block: 8 words from register 2. By the readers the values that go into either
  table and the end have iOS's roundings; the look-ups are whole numbers, which they do not see. SMELT_UI_OWN_EDR, off by default. **No picture yet.**

## 2026-12-25: what is left of iOS's fragment binds, and the next program (571d28)
Counted anew with learn4work's `share.py` (joint1 and joint3c; a program counts by EQUAL passes that say something): 92,315 of run1's 135,490 binds, 68.1 %. With the blur (8b2161, **5,675** binds; 5,708 further up was another count) 97,990 = **72.3 %**.
*Not in that count, and shown:* `displayPresentFragment`, 1,877 binds (1.39 %). The recording has neither a library nor a colour state for it, so the table gives it no weight; our program of it was EQUAL in 40 of 40 passes of joint1 and 39 of 39 of joint3c.
| Program | Binds | Share | Where it stands |
|---|---|---|---|
| 8b2161 `variable_blur_downsample` | 5,675 | 4.19 % | ours, one picture (blurpic2); shadow run ready (`blurbar.py`) |
| 80d4bb, b20a27: the rims | 1,986 + 1,979 | 2.93 % | ours, no picture yet (rimpic3) |
| 4848f9 `luma_boost` | 1,876 | 1.38 % | ours, picture right (lumapic); shadow run next |
| e450fc `edr_scale` | 1,876 | 1.38 % | ours, no picture yet (edrpic) |
| eb24da `fixed_frag`, 28 = 0x44 | 1,383 | 1.02 % | nothing: a discard, and its function was not read |
| 571d28 `fixed_frag`, two colours, 49 = 5 | 1,381 | 1.02 % | **ours since today, behind SMELT_UI_OWN_CLAMP; no picture** |
| db1053 `glass_background_cr` | 1,343 | 0.99 % | nothing: 2,124 words, samples inside of branches |
| 35d78b `fixed_frag`, 47 = 1 | 1,338 | 0.99 % | ours is compiled, not on the list: see below |
| b01dab `fixed_frag`, blended | 1,338 | 0.99 % | ours is compiled and leaves out roundings; the reader refuses the vendor's ("a half before the tail") |
| 8fa8be `fixed_frag`, into RGBA16F | 1,192 | 0.88 % | nothing: no program of the vendor's in the cache |
| 4f5466, 49bc57, b6b4fb, d837fe `fixed_frag`; 9e45f9 glass; b71655, 9c28e6 | 1,163 to 766 | 4.6 % | each by itself under 0.9 % |
With all of ours that are built, and shown: blur, luma_boost, rims, edr_scale 78.0 %; 571d28 79.0 %; 35d78b 80.0 %.
- *571d28:* a coordinate kept inside of the rectangle at bytes 192 to 207 of buffer 1, one sample with the bias at byte 0 of buffer 2, handed on as it is. Our compiler made its sixteen words already; the run refused them as own-unseen, for one thing cannot be read in
  iOS's live program: out of which bytes it has its constants. No field is open: the sixteen words are the vendor's own for the same function in a pass of two colours (learn7 `f_t2_cl_id`, and `f_t3_cl_id` with three), with the same transfers.
  Its passes are one draw into a cleared target, 30 to 40 a run, so a shadow run by itself can show it (`clampbar.py`).
- *35d78b costs no program at all:* the vendor's 94 words and our 15 are, word for word, those of e711c31e, which is on the list of uiown-seen.txt; what the two are described to read is the same too. The judge refuses only because iOS's module has a choice between a half
  and the same half times 1.0. **Not added:** that list also says what may be drawn in a turn, into iOS's own image. e711c31e itself was not drawn by us in own9, own10, joint1 or joint3c.
- *eb24da needs* a reading of its function first, and what the group 800041dc and bit 26 of the state's item 1 do, or another way to do without the discard, as the rims have. The bit is not decoded. What would show it: compile-only captures of one shader with a discard
  in the eight forms of three things: OpKill or a demotion, depth state set per draw or not, a render pass with ordered reads or dynamic rendering.

## 2026-12-25: the rims, edr_scale and luma_boost are iOS's (rimpic3, edrpic, ownluma1), each read by its frozen bar
- *rimpic3:* the two rims of a pass that iOS had (step4c, the job as recorded): 12,398 pixels changed, ours the same in every bit; then 16 draws of the table: 81,535 changed, 0 of 1,357,200 pixels differ. So leaving the discard out is right for these draws, in the
  state 022e0f00, with reciprocals made by the CPU. The model, for the first time against a picture, was at most 1 step off.
- *edrpic:* 16 draws with iOS's tables, random ones and tables of the halves themselves: 0 of 1,357,200 pixels differ. The first program of ours that loads from memory by itself.
- *ownluma1* (beside iOS, home and Settings): 56 passes with luma_boost, all by our program, 55 EQUAL with changed pixels in 11 kinds, 1 EQUAL that says nothing, none different: PASSED. The bar also asks for the kept dumps with a boost of 0; none of the run's dumps
  has a pass with luma_boost, so that could not be looked at.
- *Share of run1's fragment binds shown by EQUAL passes in iOS:* 92,315 + 1,876 (luma_boost) = 94,191 = 69.5 %. The rims (2.93 %) and edr_scale (1.38 %) have their pictures and no run beside iOS yet; for the rims that run needs the reader's fix (a push block
  lies in memory), which library run-1f4871b does not have: a pass that begins with a corner would be refused there.
