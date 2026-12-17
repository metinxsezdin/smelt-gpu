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

So: about 40 % of binds need only constant folding (checked: the census fills in only function constants from
newFunctionWithName, which are known at pipeline creation; uniform-buffer loads stay "uni" and are never folded. Run
without function constants, the any.v4i1 refusals disappear (those functions refuse earlier). For any.v4i1, sqrt,
fwidth.f16 and fmax.f16 no operand is a uniform-buffer value, so no per-draw variant or check is needed) in the compiler (any of constants, sqrt/fwidth/fmax of constants);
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

## 5. intr1 results (2026-12-17 18:55-18:56, captri12 with shaderFloat16=1, no stop)
- Pictures: fit 23/23, blind 10/10 within tol 2 (expected words written and hashed before capture). So the value
  model (f16 rounding, then x255) holds for saturate, clamp, sqrt, rsqrt, fwidth/dFdx/dFdy, dot, mix, floor and
  the f16 ops [test].
- Hashes: fit predictions 31c8b0ddbf9c..., blind cf1394129d54... (commit 1d182f1's message has the two names swapped).
- Group fields from the dumps: not decoded yet (next offline step; the dumps are in SP/intr1/*/out).

## 6. Proven forms, catalogue table (sent to a8f0e907a6d33f129)
| operation | operands | fields known | proof |
|---|---|---|---|
| fadd/fmul/fma f32 (fragment) | var, uni, lit | slots A 6/12/20, B 22/32/38, C 14/21/25, dst 4/16/24; constant table | ISA-FRAG 3.3 fit 52/52 |
| fmin / fmax f32 | any | fadd + bits 17,44,53; fmax + 48 | FLT-NOTES held out 8/8 |
| clamp(x,lo,hi) | any | max then min | from the row above; intr1 pictures |
| saturate, floor, fract, mix f32 | any | FLOW-NOTES 4 forms (compute) | blind 1/1 each; intr1 pictures, fields not yet |
| f32 compare / select | any | cond bits 44/48/49, bit 45; select A=false, C=true | FLOW-NOTES 4, 8 |
| sample (plain, bias, LOD, multi) | var / computed coord | compiler/src/sample.rs | SAMPLE-NOTES fit 17/17, held 8/8 |
| sqrt, rsqrt, fwidth, dot, f16 ops | | not decoded | intr1 pictures only |

## 7. Fields for output writes, fma, clamp/saturate and tile reads (2026-12-17, offline; tools/intr.py)
The rules were frozen in commit 2cc79d7 before the blind dumps were read, then scored once: **blind 7/7**.
`intr.py check` rebuilds all 338 groups of the intr1 fit programs (per-draw and per-pixel), 0 mismatches. Of these,
168 are ALU groups built from named fields plus a captured residual (85 distinct residuals, not decoded); the other
170 are templates or one-word groups. So the rebuild proves the fields, not the residual bits.

| operation | fields | proof | open |
|---|---|---|---|
| BGRA8 c0 + RGBA16F c1 write | packed output: `8000c62a 801672aa`; first-word form bits 17-19 = rev3(offset) | measured in 7 runs (cap6/10/14, incl. held w03); offset [fit n=2, cap14 w13/w15] | the source register in the lod13 blur forms (`8013402a 80166a6a`, `0012442a 80010038 805762ea`, ...) |
| fma / mul / add f32 and f16 | A 6,12,20; B 22,32,38+8*50; C 14,21,25+8*37; mul 7, add 13; f16 fma = the same group; a +0.0 channel becomes a mul; constant index C5 = 0.0625 (new) | fit h_fma; blind B_h_fma (3 fma + 1 mul, C {5,6,9}) | the f16 half select in the per-pixel form |
| saturate | word 2 **bit 75** in a 3-word group whose result is used again; a clamp that goes straight to the unorm output is free (no bit) | fit 6/6 groups; blind B_sat 2/2, B_h_sat 1/1 | conflicts with ISA-FRAG 3.5, which reads bit 75 as "keep the f16 half" (b01 runs are unorm, so both readings fit those runs) |
| clamp(x, lo, hi) | max group (17+44+53, +48) then min group (17+44+53) per component | fit 6/6 components; blind B_clamp 2+2 | |
| tile read (first in program) | `802008ac` \| rev3(off)<<13 \| 0x400 for 2 words \| dest reg 1 = bit 12, reg 2 = bit 8; the format is not in the word | rebuilt cap6 9/9 and cap10 11/11 (fit), cap14 15/15 (held); dest proven by consumer C field (cap10 i05: 1; cap6 zz_i03, cap10 i03/i10: 2) | the second-read form (`8021466c`, `802477ec`, `8020836c`); dest above 2 |
Dropped for now (coordinator order): sqrt/rsqrt (seen: one-word low 5 bits 0x1a, bits 17-18 = 01 sqrt step, 11
rsqrt [guess, n=5]), fwidth, dot, mix, floor (bit 57 [guess, n=2]), the other f16 ops, and the batch proposal.

## 8. Register numbers in fragment programs (lod13 n1/n1c/n2/n2sw, regs batch; offline, partial)
- **[fit]** ALU source B = bits 22, 32, 38 + 8 x bit 50 is a 4-bit register index over the sample results. Each
  sample's 4 channels are one block of 4, in sample order (n1/n1c: B0-3; n2/n2sw: s0 B0-3, s1 B4-7, checked against the
  known weights). n8 reads B up to 15. Its sample-to-block map is not checked, because the sample destination is unknown.
- **[fit]** ALU destination bits 4, 16, 24 (as before). Bit 19 is set on most n4/n8 groups and clear on others. It is
  not settled (no program separates it).
- **Ruled out:** sample word 1 bits 0-5 as the destination. The same value (n2 0x00, regs a4 0x08) serves two blocks.
- **[guess, one pair]** write source in bits 11/15, reversed like rev3: c0 from s0 `8012486a`, from s1 `8012c02a`.
  Candidate sample-destination bit: word 0 bit 26 (+4).
- **Open:** the sample destination field; the full write-source field (n1 and n1c have the same ALU but different last
  write words); `0000029c 80xx0000` (byte 0x04/0x10/0x20 for 1/2/3 samples). Separating captures: the last of 3 and
  the last of 4 samples written straight to c0.
- **Update (chain3/chain6, SAMPLE-NOTES 6.4):** sample word 0 **bit 26 = result block 4 (B 4-7)**, clear = block 0,
  for every sample: chain3 3/3, chain6 6/6, n2/n2sw [fit]. There is no first-sample exception. The 4 sum groups after a
  sample read the PREVIOUS sample's block (the vendor overlaps them). Only the 2 coordinate groups read the new one.
- **A field = bits 6, 12, 20, 19, 29, 28 (6 bits)**, the vertex S1 layout (valu.py `_fields`) [fit]. Bit 19 is A
  bit 3, not a destination bit. Each weight in the lod13 programs takes one A value, used once per channel and output:
  n4 A 10-13 (7-8 uses each), n8 A 11-18 (6-9 each), n13 A 13-24 (8 each). Which value holds which weight still
  needs the PDS shared-register layout. No simulator yet.
- **Caveat (same day):** in chain6 the second sample (`202ca03e c2408810`, bit 26 clear) is issued while s0 is still
  needed for the sum, yet bit 26 says block 0. So bit 26 alone is not the whole destination. Word 1 bit 15 is set on
  exactly these "second" samples (chain3/chain6 sample 2, n2 s2, n1c) and is the candidate extra bit; which block it
  selects is open. The bit-26 rule above is [fit] on the reads, not proven.
- **Single-output c0 BGRA8 write (blur1, tri_va.bin built by mkk03) [meas]:** n4one and n13one end
  `800101dc 80126c6a 8000031c`; chain6one ends `800101dc 801274aa 8000031c`. The source-register field is not decoded.
- **Open: register banks (parked 2026-12-17; the blur keeps chaind13's schedule and registers fixed).** B is not an
  absolute register number. In chainu6, groups 8-11 (mul, A8) and 12-15 (fma, A9 + temp) both read B0-3, i.e. s0*w0
  and s1*w1, so two live samples appear under the same B numbers: B is relative to a bank. The likely bank select on
  the sample side is word 1 bits 15/21 (the rotation `c2400920 / c2408900 / c2600900`, SAMPLE-NOTES 6.7). On the ALU
  side the candidates are word 1 bits 0-4; open. Word 0 bit 26: in chainu13 only k1 has it set, and only k1's result
  is read as B4-7, so it adds 4 within a bank [fit].
  Groups with unknown role: the one-word groups `8c381601`, `8c380601`, `ac105601` before the last sums; the 3-word
  coordinate groups (word 2 `80008400`/`80008600`/`80008608`); the tail groups reading A0/A1/A14/A22, where the sum
  seems to move between temporaries.
  Field tables (no vendor programs in git): durable scratchpad copy `intrdec/ch.py` and `roles_{chain3,chain6,chainu6,chainu13}.txt`.

## 9. Tile read -> unpack -> f16 ALU -> tile write (target `o = subpassLoad(ip) * 0.5 + p.c * 0.5`), offline
- **[meas]** The target is captured 4 times with identical programs (cap6 i02_mix, i05_bgra, i06_tex; cap10 i01_rep),
  RGBA8 and BGRA8 alike. Shape after the read word: 1 unpack group, then per channel pair 2 one-word groups (the
  p.c * 0.5 part) + 2 f16 fma groups (2- and 3-word), then the tile write: 11 groups. Push colour at ao 4.
- **Unpack:** one 2-word group. In r08 (two reads) word 1 bit 9 differs: a candidate read-register bit [n=1, open].
  The plain copy and swizzle (r01, i01) use a 4-word unpack form instead (bit 19 changes with the swizzle).
- **f16 ALU:** A = 42 under the 6-bit A field, B 0-3 = the unpacked channels, D 0/1 [meas]. The one-word groups are
  not decoded.
- **Write source: not decoded.** r08 has the same D 0/0/1/1 groups but another write word (differing in bits 6, 12,
  22), so the write word is not a function of the source register alone.
- Batch SP/tr1 (4 shaders: weights 0.25/0.75, read swizzle, uniform swizzle, three channels + uniform alpha) prepared;
  results below when run.
- **tr1 results (run 19:39, 4/4 pictures PASS).** The vendor factors `read*0.5 + c*0.5` as (read + c) then * 0.5.
  - One-word add group: read channel = bit 14 + 2 x bit 21, uniform channel = bit 6 + 2 x bit 12 (relative to ao 4),
    temp slot = bit 4 (first of a pair 1, second 0). Fit: i02, t2, t3 (12 groups). **Tested on t4 (held out): 3/3.**
  - Mul x 0.5 group (A 42): slot in B (1/0), output register D 0/1, 2-word = low half, 3-word = high half [fit, fixed
    positions].
  - t1 (weights 0.25/0.75) is not factored: 4 fma groups (A6 * read channel B0-3 + C0-3) and an extra PDS DMA. Its
    fields are not fitted (one capture).
  - The unpack word 1 changes with the channels used (t4, 3 channels: bits 11, 20, 25 of word 1) [n=1, open]. The write
    word is the same for i02/t1/t2/t3; t4 (alpha from the uniform into reg 2) adds bit 24. The write source is still not
    decoded.
  - `intr.py mix`: `tile_mix(read_sw, uni_sw)` rebuilds i02, i01_rep, t2 and t3 word for word from these fields plus
    single-group templates. It refuses other scales, other push ao and read destinations other than 0.

## 10. Coordinate signs in blur capture C (SP/blurC, offline, 2026-12-17)
- The 22 coordinate groups (main groups 3-24 = my indices 1-24 without the entry groups) are two kinds.
  - **8 add groups** (bit 13): one per distinct offset coordinate. blurC needs exactly 8: x-b, x-a, x+a, x+b,
    y-b, y-a, y+a, y+b.
  - **14 move groups** (convert form, A = B = 0, source in S = bits 14, 21, 25 or the temp via bit 36): they copy a
    computed value or the varying into the (x, y) register pair a sample reads. **Moves carry no sign; none is needed.**
- **Sign rule [fit, blurC 8/8 add groups]:** an add group has a negate bit exactly when its offset is negative:
  4 adds with a negate bit (bit 47 = -A in 3, bit 52 = -C in 1) and 4 with none. The negate goes on the operand that
  holds the product: bit 47 if the product is in A, bit 52 if it is in C.
- Which operand holds the product is not settled here: it needs the entry program's register map, which
  a0ad2b3c573c5d2e5 has. A1/A2/A3/A17 are the candidates. A1 is used by one minus and two plus adds.
- **Prediction for capture D (written before it runs):**
  1. Flipping the sign of one offset value (one distinct coordinate) changes exactly one add group: its negate bit
     (47 or 52, whichever slot holds the product) flips, and nothing else in that group changes.
  2. If the flip creates a new distinct value or removes one, the number of add groups follows the number of distinct
     nonzero offsets, and the moves keep their form.
  3. No move group gains a sign bit.
- **Prediction for D as prepared (blur_gen variant D: every a sign flipped), written before it runs:** the distinct
  offsets stay the same set (x-a and x+a, y-a and y+a are all still used, only by other samples). So:
  - still 8 add groups with the same 4 negated / 4 plain split, the same set of add words (order may change);
  - still 14 moves with no sign bit;
  - only which computed value goes to which sample pair changes (move sources / sample order).
  If D shows a sign bit outside the 8 adds, the rule is wrong.

## 11. Output-write word: a lookup with exact conditions (offline, 932 per-pixel programs from every va capture)
- **No field rule.** The source register alone does not decide the word. Single-target writes of f16 results in
  registers 0-1 use 11 different words (n per word: 56, 35, 25, 16, 12, 6, 5, 4, 4, 3, ...). The same last groups give
  different words, and so do identical whole programs under different attachment sets.
- **Partial fields [fit]:**
  - Low 6 bits 0x2a; bit 6 / bit 7 are the end forms (..6a, ..aa, ..ea).
  - Bits 17-19 = rev3(tile offset) in the packed `..76aa` form (section 7).
  - Bit 15 is set when the result halves are in registers 2-3 instead of 0-1 (`8013e86a` vs `8013686a`, 9 vs 25
    programs).
  - Bit 24 appears with alpha taken from the uniform (tr1 t4) and in other one-off shapes [n small].
- **Exact condition for safe use [checked on 932 programs: 931 consistent]:** the write word is a function of
  (a) every per-pixel program word before it (tile reads and groups after `800101dc` included) and (b) the
  attachment/target configuration (formats, count, offsets, transient/load/store masks, write mask, blend).
  - Values held in shared registers (literals, uniforms, weights) are not program words and may change freely.
  - The one exception: cap8/cap18 2-word write `1c12286a 80x10241`, bit 22 of word 2. It differs with the same
    fragment program and job flags, probably from the paired vertex program: refuse that form.
- **Compiler rule:** emit a write word only when the generated program up to the write and the target configuration are
  word-for-word equal to a captured case; otherwise refuse by name. Changing only literal values (as the blur generator
  does) keeps the captured word valid.
- Open: the meaning of bits 8-14, 16 and 20-23 of the write word. A small controlled batch (same program, results moved
  between register pairs and counts) would be needed.
- **Capture D (held out) against the prediction in 43e5c44:** the sign rule held. Only the negate bit (bit 47) changed,
  in 4 add groups; the 8 adds and the 4/4 split stayed; the 14 moves are word-identical; no sign bit outside the adds.
  My routing part was wrong: the routing to sample pairs did not change, and the add groups swapped their sign instead.
  Each product register has one minus and one plus add. Result: the sign = the negate bit on the product slot
  [held out, D].
- **Correlation test (432 single-word writes, 10 distinct open-bit values):** no feature decides the open bits.
  Tested: program words, groups, write position mod 4/8/16, sample count, a 0000029c wait before the write. No feature
  value maps to a single open-bit value more than about half the time.
- **Own experiment prepared, not run (SP/own5, needs the user's yes):** blurBL (passed on the phone, write 80126c6a)
  with only the write word replaced by two captured words of the same form, offset bits and end bits. w1 = 8012686a
  (bit 10 cleared, n=303 captured), w2 = 8013686a (bits 10 and 16 differ, n=25). Bits 20-24, 15, 17-19 and the low byte
  are unchanged, so no offset, register-pair or end-form change. ptrcheck ok (same SPM warning as blurBL). Dry runs
  match blurBL's own dry run. Script own5/wbatch.sh (from bbatch.sh): w1 then w2, stop at the first failure.
  - Risk: bits 10/16 are used by the vendor for this same single-target f16 write in hundreds of captures. Excluded:
    bits 17-19 (tile offset: could write outside the tile), bit 15 (register pair), bit 24, and the end bits 6/7
    (program end / wait).

### 11.x Canonical write word (own5 result, 2026-12-17)
- Proven: own5 w1 (8012686a) and w2 (8013686a) each passed once, 1024/1024, picture hash 53b027c5. That is the same hash as the original blurBL own run (80126c6a, own3). So bits 10 and 16 made no visible difference, but only for one program (blurBL), one format (BGRA8 linear), tile offset 0 and register pair 0, in the form 8002006a.
- Not proven: other programs, formats, offsets or register pairs; bits 8, 9, 11-14 and 20-23 (never varied by us); any effect that does not show in this picture.
- Rule (intr.py `canonical_write`, option `wword`): form = word with the open bits cleared; the tile offset (17-19), register pair (15), top byte and low byte stay set by rule. The open bits take the vendor's most frequent value for that form. Only phone-tested forms are allowed (8002006a -> 80126c6a, 800000aa -> 800076aa, f40200aa -> f4b234aa); everything else is refused. This sidesteps the untested bits only within those forms.
- Blended single-register form seen in capbl bl3_vary_pm: f4b2286a (unblended: 8012686a). Captured, not yet run by us; refused until a phone pass.
- Correction: the earlier per-form table (432 writes, "no 8012686a in 8002006a") used a loader that read only the program at one fixed PDS address and needed the end mark, so it missed most draws. A recount over all 991 captures with the per-draw loader (distinct programs) gives:
  - form 8002006a: 80126c6a 35, 8013686a 22, 8012686a 19, 80126e6a 2, 8012486a 1;
  - form 800000aa: 800076aa 2;
  - form f40200aa: f4b234aa, f4b214aa and f41234aa, 1 each;
  - form f402006a: f4b2286a 1 (bl3 only; bl1 is the packed form, f4b234aa).
- HM own runs (hmown p1-p6): no 8002006a-form word in the buffer. The candidate end words are packed-form ones (800076aa and others). Which of them is HM's own program is not pinned down, so HM does not count as a second program for 8002006a.
- Evidence labels in `canonical_write`: "own run passed" (8002006a, f40200aa); "vendor word seen in N programs", allowed when N >= 2 (800000aa, N=2); "single program", refused (f402006a, N=1). Outside these forms the open bits stay untested.
- Correction (HM): the HM1 per-pixel program that passed as an own run (hm_own and hm_job, compiled word list from aee9542's path, not a buffer search) ends in `800101dc 0000029c 80040000 8012686a 8000031c`. 8012686a with the open bits cleared is 8002006a (bit 17 stays set; "8000006a" was a slip). So 8002006a has two different own programs that passed: blurBL and HM1.
- The `0000029c 80040000` group between the end mark and the write word (fitted over 991 captures, not proven):
  - When the last word before the mark is an a1000090 / a000188c group (the colour comes straight from the iterator, as in HM1 and bl3, `o = v0`), the group is present in 286 of 286 cases.
  - When the colour is an ALU result (the last group before the mark ends in ..0500, as in blurBL and tap1-3), it is absent in 173 of 174 cases.
  - Other ends are mixed (56 present, 410 absent).
  - Rule for now: emit the group only after an iterator-only colour, never after an ALU result. It is not part of the form and does not change the write word (bl3_nb/pm keep it with both 8012686a and f4b2286a). Its meaning (a wait for the iterator?) is a guess.
- Batch capbl2 prepared, not run (SP/capbl2): 3 different programs with premultiplied over of a computed colour (v0*0.5, v0.bgra, v0.rgb*push.a), BGRA8, to lift f4b2286a from "single program". Predictions frozen (predict.txt sha256 b772a9cd...). optcheck ok 3/3, runcap --list ok, go.sh with --stop-on-fail.
- capbl2 scored (ran 20:29, 3/3 pictures PASS; predict.txt sha256 b772a9cd... unchanged). The prediction "each ends in f4b2286a" held for 1 of 3 programs:
  - pc2_swz (`o = v0.bgra`, colour straight from the iterator): ends `0000029c 80040000 f4b2286a`, as predicted.
  - pc1_half (`v0 * 0.5`) and pc3_push (`v0.rgb * p.c.a`), both ALU results: end `f4b22c6a` with no 029c group. Failed prediction.
  - Rule, fitted after capbl2 with no held-out test yet: the word is decided by where the colour comes from: an ALU result sets bit 10, an iterator-only colour clears it and adds the 029c group. This is the same split as 80126c6a (ALU: blurBL) / 8012686a (iterator: HM1, bl3_nb), so it holds in both forms.
- Table now: f402006a is "vendor word seen in N programs", allowed (source rule fitted after capbl2, no held-out test). ALU colour f4b22c6a (N=2: pc1, pc3); iterator colour f4b2286a (N=2: bl3_vary_pm, pc2), via `canonical_write(form, iterator=True)`. No own run yet for f402006a.

### 11.y caprf scored (ran 20:38, 4/4 PASS, predict.txt sha256 63075ba6... unchanged)
- "One c2 tile read in the 802088ac/802098ac family": hit, 4/4. rf2, rf3 and rf4 use 802088ac; rf1 uses 802099ac (an extra bit 8, the second destination bit).
- "No unorm8 unpack pair": hit, 4/4.
- "f32->f16 conversion or f32 ALU before abs/clamp": undecided. The group after the read (`..2b 00400808 80000c40`, 3 words) is not decoded; nothing in the words shows a separate conversion.
- "c0 written through a store group, not a single-word 8002006a write": miss. Each program writes c0 with 80124c6a (rf3: 8012442a), and 80124c6a is form 8002006a with a new open-bit value (bit 11 clear). Then come further write words for c1/c2 (8008c22a 805762ea; rf3 8208422a 8017ea6a). 80124c6a is a vendor word in 3 programs (rf1, rf2, rf4); our table still emits 80126c6a.

### 11.z capmix scored (ran 20:44, 4/4 PASS; predict.txt sha256 76ee8d12... unchanged)
- pb1_exact (path_blit arithmetic, c1/c2 stored, because captri12w has no trmask):
  - "c2 read in the 802088ac family": miss, the read is 8020b26c.
  - "c0 write 80124c6a, c1/c2 writes 8008c22a 805762ea": miss, the tail is 8012c42a 8016422a 824862ea.
  - "Uniform from buffer 1, not the push block": consistent, but not decoded. The groups a011180c 85028e0f come before the mark.
  - "No unorm8 unpack": hit.
- pb2_s05 against pb1 (the held-out test): "nothing else differs" is a hit. Only the first group after the read changes (0606cf2b -> 160cff2b; the 3rd word is the same).
  - "One extra f16 add group": miss. The +0.5 is folded into that existing group, so the group count is the same.
- [WRONG, corrected in 11.w: capios with c1/c2 memoryless gives words identical to capmix; the caprf differences come from the programs.] Stored vs memoryless does change program words. caprf (trmask=6, c1/c2 memoryless, as on iOS) reads with 802088ac and ends 80124c6a 8008c22a 805762ea. capmix (stored) reads with 8020b26c and ends 8012c42a 8016422a 824862ea. The register fields of the multiply groups also differ (04001685.. vs 04008685..).
  - So capmix words are exact only for the stored configuration. iOS-exact words need the path_blit program with c1/c2 memoryless: captri19 (trmask) with a float uniform buffer, or captri12w with a trmask option.
- ff1_unpremul and ff2_cmpsel: captured. Their groups are not decoded yet; ff1 ends 8013f0aa, ff2 805264ea (the tile_mix write word).

### 11.w capios scored (ran 20:47, 4/4 PASS, pictures non-zero; predict.txt sha256 7054732a... unchanged; captri12x)
- Setup confirmed by the run log: trmask=0x6, attachments 1 and 2 transient on lazily allocated memory, clr2=0.6 for pb.
- Every program word is identical to capmix (c1/c2 stored).
  - ff1/ff2 "groups the same as capmix except register fields": hit (even the register fields are equal).
  - ff1/ff2 "tail as caprf (a c0 write in form 8002006a)": miss. The tails stay 8013f0aa and 805264ea, as in capmix.
  - pb1 "c2 read 802088ac": miss (8020b26c, as capmix).
  - pb1 "arithmetic as capmix": hit.
  - pb1 "tail as caprf": miss (8012c42a 8016422a 824862ea, as capmix).
  - pb2 "differs from pb1 only in the first group after the read": hit (held out).
- Correction to 11.z: stored vs memoryless c1/c2 does NOT change the program words. The caprf/capmix differences come from the programs themselves: caprf takes its colour and alpha from the push block and writes different values, while capmix/capios use a varying, a uniform buffer and the iOS arithmetic. So the capios words are the iOS-setup words for path_blit.

## State at handover 2026-12-17
Captures and helpers named below live in /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/<name>. Load a capture's per-pixel groups with
`python3 -c "import sys;sys.path.insert(0,'pvr/tools');import intr;print(intr.load('<dir>/out/<job>.va.ta3d')['perpixel'])"`.

**Works (checked)**
- `pvr/tools/intr.py` (encoder for fields, tile reads and tile_mix):
  - `check`, `blind` and `tiles` rebuild captured groups;
  - `mix` rebuilds all 4 tile_mix programs identically, with t4 held out 3/3 (section 9).
- Write-word table: `canonical_write(form, iterator=False)` and `python3 pvr/tools/intr.py wword <hex>`; the Rust copy is `compiler/src/isel.rs` WRITE_WORDS.

  | Form | Word | Evidence |
  |---|---|---|
  | 8002006a | 80126c6a | own runs blurBL and HM1; own5 showed bits 10 and 16 don't change the picture |
  | f40200aa | f4b234aa | own runs q6, q7, g3 |
  | 800000aa | 800076aa | vendor word in 2 programs |
  | f402006a | f4b22c6a (ALU colour), f4b2286a (iterator colour) | vendor words in 2 programs each; the colour-source rule was fitted after capbl2 and has no held-out test |

  Every other form is refused.
- `0000029c 80040000` before the write: present when the colour comes straight from the iterator (286/286), absent after an ALU result (173/174). Fitted over 991 captures, not proven.
- `pvr/captri12x.c`: captri12w plus `trmask` (memoryless extra attachments, the input attachment allowed) and `clr1`/`clr2` (clear values for extra attachments).
  - Built with NDK android33-clang `-Wall -Wextra -Werror -lvulkan -lm`.
  - Mac parse-only build: `captri12x_mac`.
  - Ran 4/4 on the phone in capios.
- capios: the path_blit_frag_lph arithmetic in the iOS setup, 4/4 PASS with non-zero pictures.
  - The setup is c0 BGRA8, c1 RGBA16F and c2 R32F memoryless, with c2 cleared to 0.6 and a float uniform at byte 0 of buffer 1.
  - Memoryless does not change any word compared with stored c1/c2 (capmix).
  - pb2 (s + 0.5) differs from pb1 only in the first group after the read: held-out hit.

**capff2 scored (ran 20:49, 4/4 PASS; predict.txt sha256 288a4d1a... unchanged).** Each run is compared with its capios base.
- fv1 (max constant 0.0625 -> 0.125): hit. Only group 4 changes, 009bac53 00611818 80008400 -> 2083ac53 00611818 80028400. The XOR is bits 19, 20 and 29 of word 0 and bit 17 of word 2.
- fv2 (max removed): partly hit. The max group 009bac53... is gone, so the program has 12 groups instead of 13. But the group before it also changes (044116d5 00000809 80001700 -> 04c116d5 00400809 80000500), and 8005765a becomes a 2-word 0005765a 80000600. 840407a5 and the rest are unchanged.
- fv3 (`>=` instead of `>`): miss as predicted. Group 5 changes (044417fd 80420809 -> 80431809, word 1 bits 12 and 16), and the two arm blocks (groups 6-12) swap places exactly as in fv4. The vendor compiles `a >= 0 ? T : E` as the inverted compare with the arms exchanged.
- fv4 (arms swapped): miss. The arm blocks move as whole groups; it is not a register-field or polarity-bit change. Group 5 is unchanged.

**Decoded forms (one-change evidence, n=1 each; fitted, not held out):**
- f16 max with a constant: group `009bac53 00611818 80008400`. The constant lives in bits 19, 20 and 29 of word 0 and bit 17 of word 2 (0.0625 vs 0.125, an exponent step). Only two constant values are seen.
- Divide: the reciprocal is `8005765a` (2-word `0005765a 80000600` without the max), followed by the multiply groups. Which group does the multiply is not separated.
- Compare: group 5, `044417fd 80420809`. The condition is in word 1 bits 12 and 16 (`>` vs inverted `<`).
- Select: two predicated arm blocks, groups 6-12, chosen by the compare. Their order is the arm order, and the arm groups differ in word 1 bit 31 (0x88.. vs 0x08..). That bit's role (predicate on/off) is a guess.

**Seen once or fitted only**
- 80124c6a (form 8002006a, bit 11 clear) appears in caprf rf1, rf2 and rf4. It is not in the table.
- The ff1/ff2 groups (f16 max with a constant, divide, compare > 0, select) are captured (capios ff1_unpremul, ff2_cmpsel) but not decoded. Candidate groups, all guesses:
  - max with a constant: 009bac53 00611818 80008400;
  - divide: 8005765a or 840407a5;
  - compare: 0600ae43, 0400ae43 or 0400ae53.
- Write-word open bits 8, 9, 11-14 and 20-23 were never varied by us.
- Bank select and the unpack word-1 bits are open (sections 8 and 9).

**Refused, and why**
- R32F/RGBA16F in-place reads other than the exact path_blit shape (`compiler/src/tileread_f32.rs`): no captures.
- Real fragment branches, discard, general-weight mix and dot: not captured.
- Half uniforms loaded from a buffer: not captured.

**Next steps**
1. path_blit in `compiler/src/tileread_f32.rs`: partially decoded into named fields (zero vendor program copies): `isel::tile_read_word` now supports `dest = 3` (`0x1100`, matching `caprf/rf1_alpha`); `zero_move_word` (D at 4,16,24: dst 2 `rf2`/`rf4`, dst 4 `capios` `pb1`), `sat_abs_group` (C at 14,21,25 + word-2 bit 1 at C=5: `rf4`/`rf2`, `rf1`, `capios` `pb1`), and `mul_s_group` / `mul_varying_s_groups` (A at 6,12,20, D at 4,16,24, bit 15 varying vs push: `capios` `pb1`/`pb2` g05..g08 and `caprf` g05..g07) rebuild 7 of 16 `pb1_exact` groups (`g01`, `g02`, `g04`..`g08`, `g15`). Remaining 4 unseparated pieces of `pb1_exact` (still refused by `tileread_f32::encode`): `g00` varying start, `g03` `dest=5` tile read (`0x8020b26c`), `g09..g11` `rgb * uniform` + half pack, and `g12..g14` 3-target writes.
2. `fixed_frag_lph_cph` in `compiler/src/fixedfrag.rs`: decoded field rules (zero vendor program copies) encode `read_word` (`tile_read_word(0, 1, 0)`), `f16_max_const` (`0.0625` vs `0.125` in bits `19,20,29,81`), `f16_rcp_group` (1-word max-present `ff1`/`fv1` vs 2-word no-max `fv2`), `f16_cmp_zero` (`>` vs `>=` inverted `<` in word 1 bits 12,16 / overall 44,48), and `select_arm_groups` / `cmp_select_block` (swapping arm blocks on `>=` in `fv3` and setting word 1 bit 31 on 2-word active first-arm ch0/ch2 slots across `ff2`/`fv3`/`fv4`), matching 59/59 encoded groups across `capios` `ff1`/`ff2` and `capff2` `fv1..fv4` word-for-word. Still refused by `fixedfrag::encode` (unseparated / uncaptured): `fv2` no-max `g03` (seen once), `ff1`/`fv1`/`fv2` `d.rgb * rcp` multiply ordering (`g06..g10`), `ff2`/`fv3`/`fv4` `d` setup (`g03..g04`) and post-select merge (`g13`), general f16 max constants (only `0.0625`/`0.125` captured), `<=`/other comparisons (still to hold out), real control-flow branches, and `Op::LoadHalf`.
4. path_blit: a version of encode() that returns the captured capios pb1 program group by group matched word for word (pb2 differs only in one group). It is a copy of the vendor's program, so it was NOT committed; it is kept as `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/local_only/path_blit_copy.patch`. main refuses the shape by name.
3. Real branch and half-uniform buffer load for fixed_frag_lph_cph (19,192 binds): needs a heavier arm so the vendor does not if-convert it, and the half uniform from a buffer with captri12w/12x `u1h=`/`u1hoff=`.

**Files outside git**: capios, capmix, caprf, capbl2, capff2, own5, tr1 (captures, 0.2-9 MB each); intrdec (analysis scripts); rtin_use (AIR of iOS fragments from the census; private, never into git); captri12x_mac.

## 2026-12-18: batch capintr prepared (not run)

`sh/gencapintr.py SP/capintr --push-from SP/capff2/push` (captri12x, own GLSL): the refusals of BACKEND-NOTES 2026-12-18.
8 fit: `i_dot` (dot2/3/4 of varyings a, b), `i_sqrt`/`i_sqrt16` (sqrt, rsqrt f32/f16), `i_deriv`/`i_deriv16` (dFdx,
dFdy, fwidth f32/f16), `m16_o0/o2/o6` (half uniform at byte 0/2/6, ushort at byte 34 -> float, varying f32->f16->f32).
3 blind: `xb_dot`, `xb_f16`, `xm16_o4`. Varyings are constants times float(p.n) (= 1, not foldable); derivative input
l = 4 * NDC, so dFdx = dFdy = 0.25 per pixel (G = 0 in `i_deriv` would mean dFdy < 0). Predictions frozen before any run:
pred.txt sha256 `4778d6f1a6d354eedbbdd71194e8666f2250a36c062da7924ecb856ebf1b2d49`, blind/pred.txt
`f1cd9680d860f217694f1b3c030c3a34f649825e97ef878c536b72201dff3e29`. Not covered: uchar loads (captri12x has no 8-bit
storage), fast_sqrt/fast_rsqrt (no GLSL form).
Run (coordinator; phone checks as capff2/go.sh; no --stop-on-fail, a FAIL picture is a result):
`cd /Users/ecemnurerdem/pixel10-powervr-driver && ANDROID_SERIAL=172.19.5.82:5555 python3 pvr/sh/runcap.py $PVRSP/capintr --phone /data/local/tmp/smeltcapintr`
then, after the fit rules are written, the same with `$PVRSP/capintr/blind`.

- 2026-12-18: capintr m16_o0 SIGSEGV (exit 139) = captri12x bug: ubo=1 without tex built the set 0 layout but left it out of the pipeline layout and never bound it (captri12x.c:510, :645). Fixed (use dsl/dset); earlier ubo=1 runs all had tex=1. New capintr/push/captri (+blind) sha256 ef44ca69...; predictions unchanged.

## 2026-12-18: capintr fit scored and read (offline; 5 of 8 ran, m16_* not run: m16_o0 exit 139, the rest never started)

**Prediction score (pred.txt sha256 4778d6f1... unchanged, scored once):** 1 hit, 1 partial, 3 miss of 5 run; m16_o0/o2/o6 not run (no score).
- i_dot: **miss.** Predicted a mul + fma chain per channel (9 products) or dot groups. Seen: 4 product-shaped groups for 9 products, so the vendor shares one chain over dot2 -> dot3 -> dot4 (R, G, B are prefixes of one sum). "No sqrt/derivative words" holds.
- i_sqrt: **partial.** Four one-word low-5-bit 0x1a groups: hit. Bits 17-18 are 01, 01, 10, 10 (predicted 01 sqrt / 11 rsqrt: the value 11 is wrong). Two extra 2-word 0x1a groups follow (`0006629a 80001200`, `0006701a 80001200`), so "no Newton steps" is not confirmed. The channel of each group is not identified.
- i_sqrt16: **miss.** Three one-word 0x1a groups plus a 2-word `010653da 80000600`, not "i_sqrt plus one half bit".
- i_deriv: **hit (shape).** Four derivative-candidate groups (two one-word: `8404a7bf`, `8401b68f`; two 2-word, word 1 `c0400808`, XOR of the pair = bits 6 and 12 only), then one add whose word 2 is `80000440` (the abs convert form, ISA-FRAG 3.4) = fwidth's |dx|+|dy|. The x/y select bit is NOT identified.
- i_deriv16: **miss.** Per-pixel and per-draw words are identical to i_deriv: no f16 bit and no converts (the f16 conversion of an f32 varying before a derivative is dropped).

**What the words show (n=1 each, [meas words, meaning guess]):**
- DOUTI: i_dot iterates a (4D, dest 1) and b (4D, dest 5), so both are complete in registers 1-8; i_sqrt 4 components in dests 1-3 (1D, 1D, 2D); i_sqrt16 dests 1 (3D) and 4 (1D); i_deriv l.xyz (3D, dest 1).
- dot: with a = regs 1-4 and b = 5-8, the 2-word groups read (A, B) = (6, 2) and (7, 3), i.e. b.y*a.y and b.z*a.z; the third has A=4 and B=0, so b.w (reg 8) needs a field bit outside B 22,32,38,50 [unknown]. The fourth product is the one-word `845487ed` (form not decoded). Accumulation order not separable: all products are exact in this capture.
- derivatives: the 2-word pair differs only in the A field (1 vs 2), so either the direction is not in that word or the pair is not (dFdx(l.x), dFdy(l.y)). dFdx and dFdy give the same value (0.25) here, so pixels cannot separate them either.
- Shared output tail (`0a028e17 00400808 80008500`, `0402ce03 80400818`, `04028e03/04828e03 ...`) appears in i_dot and i_deriv: output packing, not part of the ops.

**Compiler: nothing new encoded.** Every op above needs a field that one capture cannot separate (dot: register field above 7 and the one-word product form; sqrt/rsqrt: which group is which channel and what the two 2-word 0x1a groups do; dFdx/dFdy: the direction bit). They stay refused (lower.rs refusal text for fragment dot now names capintr).
**Next capture (proposal, not prepared):** sqrt vs rsqrt of the same lane in one channel each (other channels 1.0); dFdx(l.x) vs dFdy(l.x) with l.x != l.y slopes; dot2 of a.xy,b.xy alone, then a.zw,b.zw alone (register field above 7).

## 2026-12-18: capintr m16_o0/o2/o6 scored and read (offline; all 3 PASS)

**Prediction score (pred.txt `4778d6f1…`, scored once):** pixels 3/3 exact. Program: 1 partial, 2 miss.
- half load: **partial.** The "32-bit load of the word + a half select" branch holds: o0 and o2 have the same load group
  (`4223e84a 00001820 80400010`); o2 and o6 add one group `02868f23 00400800 80008400` (half select / move, meaning guess).
  o6 differs from o2 only in the load group (`4247e84a 00220830`: word0 bits 18,21,22, word1 bits 4,12,17,21), so a byte offset 6 loads a different word,
  but which of those 7 bits are offset and which are count/destination is not separable at n=1 (the ushort at byte 34 may share the load).
- ushort load + u16->f32 + mul 2^-16: **miss.** No separate load or convert group visible; the per-draw program has 4 (o0) / 5 (o2, o6) groups total.
- f32->f16->f32 of the varying: **miss.** No convert groups seen (the value 0.125 is exact in f16; likely folded or done in the shared groups, unknown).
- Everything runs in the per-draw program (all inputs uniform); the per-pixel program is the same 4 groups in all three (output only).
- o0 -> o2 also changes group 2 (`14f18178 25a60804` -> `14f18ff8 25b60800`, bits 7,9,10,11,34,52) and group 3 word 1 bit 24: the source of the
  half convert moves, field not identified.

**Compiler: nothing new encoded** (the offset field and the u16/f16 convert forms are not separable from 3 points; Op::LoadHalf stays refused).
**Next capture (proposal):** half at byte 4 vs 0 with nothing else (blind xm16_o4 covers 4, but mixes a ushort at 18), and a ushort alone at 0/2/34.

## 2026-12-18: capintr2 and capm16s run and read (15/15 PASS)

`sh/gencapm16s.py` (new): 9 runs, one 16-bit uniform load each (half at byte 0/2/4/6/8, ushort at 0/2/4/34). Decoded
words in `$PVRSP/intrdec/intr2.txt`, `m16s.txt` (not in git).
**Prediction score (scored once):** pixels 15/15 exact. Programs: capintr2 s_dfdx hit, s_dot2zw hit (2 groups),
s_dotord hit (R 0.5, G 0), s_sqrt partial (two 0x1a groups `8102101a`, `9000511a` + a mul, not one), s_rsqrt miss (one
2-word `0002341a 80001200` plus extra groups, not "s_sqrt with bits 17-18 changed"), s_dfdy partial (value hit; form is
2-word `0404872f c0400808` vs dFdx 1-word `8404a7af`, not one bit). capm16s halves miss (no USC load at all), ushort hit
(load `4023e84a`, convert, mul).
**Fields (explained by all runs):**
- 16-bit uniform offset is not in USC words: PDS data word 8 (and 72) = buffer address + (byte offset & ~3):
  `0x371000/0x371004/0x371008` for byte 0,2|4,6|8 (3 values), `0x371020` for ushort byte 34. h_o0 = h_o4 = h_o8 and
  h_o2 = h_o6 in every USC word.
- half select: the per-draw f16 group is `02868f23 80400800` (low half, offset%4 = 0) or `02868f23 00400800 80008400`
  (high half, %4 = 2); 2 values, 5/5 runs. ushort high half: load group `4023e84a 80011830` -> `4023e84a 00200820
  80400010`, store word0 bit 15 (`31040080` -> `31048080`), PDS word 11 `10010001` -> `10010002`; 4/4 runs.
- dot order: s_dotord fixes lane 2 after lanes 0 and 1 (lanes 0/1 commute in the sum; which is the mul stays b22's
  lane 1). Lane 3 last from the capintr i_dot prefix chain.
**Not decoded (n = 1 per form):** sqrt vs rsqrt forms (different group counts), dFdx/dFdy direction (1-word vs 2-word
form, not one bit), dot register field above 7 (`844497ad`, `05809651 80400818` one sample), the f16 source/format bits
of `02868f23` (sh slot identical in all runs, not separable from the source register field).

## 2026-12-18: capintr3 scored and read (offline; 24/24 PASS)

Decoded words: `$PVRSP/intrdec/intr3.txt` (not in git). **Prediction score (pred.txt `8e5bc7bd…`, scored once):** pixels 24/24
exact. Programs: 10 hit (d_dx/dy_y/z, d_fw_x/y/z, t_dot_* shapes), 9 partial (q_sqrt_y/xG/xB, q_rsq_y/w, q_sqrt_h, h_slot0/8/20),
5 miss (q_sqrt_z, q_rsq_z, h_vary_x/y/z). Every "the source lane / varying location moves a field" clause is a miss.
**What the sweep shows:**
- Lane sweeps are degenerate: the per-pixel USC words AND the DOUTI issues (`03000000 00000000 | 03010202 80400000`) are
  identical for d_dx_y = d_dx_z = s_dfdx, d_dy_y = d_dy_z = s_dfdy, q_rsq_y = q_rsq_w = s_rsqrt, q_sqrt_y = s_sqrt (except the
  mul tail), h_vary_x/y/z, d_fw_x/y/z, and t_dot_mq = t_dot_qs = t_dot_rs (4 issues, same words). The vendor packs the one used
  component into the first iterated slot (vertex output layout), so the lane is not a fragment-side field at all.
- Program shape follows the consumer, not the op: sqrt/rsqrt -> mul vs -> output give different group counts (q_sqrt_z and
  q_rsq_z are each one 0x1a word `8102111a`, n = 1). 8102101a vs 8102111a is bit 8 (a forwarding bit in TARGET4, not an op bit).
- Dest channel: xG changes only the output tail; xB changes the start word (a011540c), the iterator move and both 0x1a words
  (`8102129a 9000531a`): not one field.
- f16 sqrt (q_sqrt_h): `8106105a 9004515a` = s_sqrt words + bits 6 and 18 in both, start word bit 7; no convert groups. n = 1.
- h_vary: no convert word; start word `2011148c` (bit 7 = f16 iteration), same DOUTI as f32. The f32->f16->f32 round trip is
  done by f16 iteration.
- h_slot PDS (3 values, explained by all 3 runs): DMA source = buffer + lowest loaded offset (`0x371000/08/10` for half at
  0/8/20 with float at 16, refuting "offset & ~3" alone), PDS word 10 = `10008000 | words` (5/3/2), word 11 bits 13-15 = 4/2/0.
  So the half sits at DMA slot 0, 0, 1: only 2 values. USC: convert `02068f23 80400800` (not 02868f23; bit 14 set for slot20),
  float group `0c868f23/06a68f23/06868f23 00400800 80000500` (bits 21, 25 on F_C, plus bit 27), store word1 `01802140/20/00`.
  Bits 27 and the store bits 5-6 are not explained by a register rule: not decoded.
**Fields decoded:** only the h_slot PDS DMA start/count (3 values). No USC field reached 3 values.
