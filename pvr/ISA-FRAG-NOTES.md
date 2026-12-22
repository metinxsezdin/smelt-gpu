# Fragment program ISA notes (Pixel 10 Pro, PowerVR DXT-48-1536)

State 2026-12-17. Offline only: no phone, no GPU run, nothing downloaded. Input: the 12 vendor variant captures f00-f11
(scratchpad `fragcap/`, copy in `idroid-build/pvr-scratchpad-2026-12-17/fragcap`; the program words are in `fragcap/an.txt`,
vendor bytes stay there) and the memisa `op_*` programs (`memisa/codes.txt`). Context: GFX-NOTES.md "Our own fragment code".
Words are 32-bit little endian; bit n of a group = bit n%32 of word n/32 (as in ISA-NOTES). Groups G0-G3 = the four
groups before G4 in program order; "byte k" = output channel R, G, B, A of the pixel word.

Tool: `pvr/tools/frag_fields.py FRAGCAP_DIR [CAP2_DIR]` repeats every test below. It reads the captures, and nothing
vendor-made is stored in it. With CAP2_DIR it also scores batch 2 (sections 3-6).

**[meas]** = read from captures or GPU runs. **[fit]** = a rule that fits data it was made from (or data already seen).
**[guess]** = not shown. **[test]** = predicted before comparing, with the score. **[inf]** (batch 1 text) = [fit].

## 1. Float multiply / add (f09 `c*0.5`, f10 `c*c`, f11 `c+0.125`)

### What the captures show [meas]
- f09 and f10 keep the sizes of f00 (2, 3, 2, 3 words); f11 has four 3-word groups. G4 and the end group are identical to
  f00 in all three. The PDS block is identical to f00 in all three: the same 4-word DMA of the colour (0x8000375020 -> ao 1).
  So **the constants 0.5 and 0.125 are not copied by the PDS**, and neither 0x3f000000 nor 0x3e000000 appears in the code.
- Word 0 of the groups (G0..G3):
  | Variant | G0 | G1 | G2 | G3 |
  |---|---|---|---|---|
  | f00 convert | 0406cf23 | 04268f23 | 0422ce03 | 06828e03 |
  | f09 c*0.5 | 040407e7 | 040417a7 | 040016c7 | 04900687 |
  | f10 c*c | 044407e5 | 040417a5 | 044016c5 | 04900685 |
  | f11 c+0.125 | 00046767 | 00047727 | 00007647 | 00906607 |
  Words 1-2: f09 `84400909` / `04400909 80000500`; f10 `80400008`, `00400009 80000500`, `80400009`, `00400048 80000500`;
  f11 `00400828 80008400` (G0, G2) / `00400828 80008500` (G1, G3).

### Fields
| Field | Bits | Values | Found from | Test |
|---|---|---|---|---|
| S (convert form) | word 0: 14, 21, 25 (w 1, 2, 4) | shared reg 1-4 | f00 | **[test]** f01-f03 whole programs: **3 of 3** (6 of 6 words), earlier; repeated by frag_fields.py |
| slot (output byte) | word 0: {5, 8, 18} for bytes 0-1, none for byte 2, {23} for byte 3; odd bytes have a word 2 with bit 72 (a 2-word group gets `80000500` appended, end bit moved) | - | f00 | f09 (training, 3 of 3) |
| A = first source (float ALU form) | word 0: **6, 12, 20** (w 1, 2, 4) | shared reg 1-4 | f09 | **[test]** f11 G1-G3 predicted from f11 G0 + slot + A: **3 of 3 byte for byte**. Caveat: the word-2 bit-72 part of the slot rule was written after f11's third words had been seen, so f11 is only partly held out. f10: A matches in 4 of 4 groups, whole groups 0 of 3 (below) |
| B = second source (fmul reg*reg) | **22, 32, 38** (w 1, 2, 4), bit 35 set | shared reg 1-4 | f10, **post hoc** | f10 residuals after A+slot were exactly {22,32}, {32}, {22,38}. **[test] batch 2: 6 of 6 groups** (b00 4, b01 2; values 4-7, colour at ao 4), section 3.2 |
| fmul vs fadd | word 0 bit **7** (mul) / bit **13** (add) | - | f09/f11 vs memisa op_fmul/op_fadd | **[meas, 2 contexts]** memisa `dd868184` (fmul) vs `5ba68184` (fadd) also differ in bits 7 and 13 the same way (plus 1, 2). One program each, not a prediction |

Score of held-out predictions in this file: f01-f03 3/3 programs; f11 3/3 groups (partly held out); f10 0/3 groups
(the A field and slot were right in all 3; the misses are exactly the unknown B field). **6 of 9.**

### Where the constants are [inf]
- 0.5 (f09) and 0.125 (f11) come neither from the PDS nor from a literal in the code. f09 differs from f10 (second source =
  register) in word 1 bits 32, 40, 43, 58 and word 0 bit 22; f11 has bits 37, 43, 79 instead. So the second operand of f09/f11
  is a constant chosen by a few bits: most likely a hardware constant table (Rogue has a fixed table of float constants read
  as a register bank). Which bits are bank and which are index: not separable with two constants. Batch 2 b06-b11 (0.25, 2.0,
  0.75, 0.3, +0.5, +0.3) settle it; 0.3 should show the fallback (PDS-copied word or a literal) if it is not in the table.
  **Batch 2: no fallback; the constant is selected by an index in the B or C slot (3.2, 3.3).**
- Also inferred: the float ALU form writes the unorm8 byte itself (G0-G3 stay one group per channel, G4 unchanged), i.e.
  the multiply/add and the output conversion are one group. Not proven: it could also be that the conversion is in G4.

### Rounding of exact halves (settled by batch 2, see 3.1)
- Batch 1: 0x21*0.5 -> 0x10 and 0xc3*0.5 -> 0x61, which ruled out f32 with half-up or half-even. The two models left were
  (1) f32 with halves rounded down and (2) f16 precision. The discriminator b23 (`c*0.5`, colour 0d0bff07) measured
  **07068003**, the model-2 value. Model 1 is wrong (3.1).

## 2. Splat and immediate forms (f04-f08) [meas; decode open]
| Variant | PDS colour DMA | Fragment groups (word 0, S field) | G4 word 0 |
|---|---|---|---|
| f04 `.xxxx` | 1 word from +0x0 | G0 `0406cf23` S=1, 3 words (w2 `80000c00`); G1 S=0, G2 S=0 (+bit 3), G3 S=0; G1-G3 word 1 bits 35, 36 set | `71140020` |
| f05 `.wwww` | 1 word from +0xc | byte-identical to f04 | same |
| f06 `vec4(c.xyz,1)` | 3 words | 3 groups: S=1 (+bits 19, 20, w2 bit 81, w1 bit 54 clear), S=2, S=3 (slot bits 5, 8, 18 and 23) | `70140020` |
| f07 immediates | 1 word: 0x8000375100 = **ffbf8040**, the packed pixel | **no fragment program at all** | - |
| f08 `vec4(c.x,0,0,1)` | 1 word | 2 groups: S=0 with w1 bit 35, w2 `80008500`; S=1 with bit 23 | `311400a0 01802120` |

- PDS-copied words: f04/f05 1, f06 3, f07 1 (a driver-packed pixel, not floats), f08 1. **[meas]** The driver does the
  swizzle of a splat in the DMA (f05 = f04 code, DMA offset +0xc) and folds all-constant outputs to a packed word.
- **[inf]** In f04, G0 reads sh1 and G1-G3 read "S=0 with w1 bits 35/36", probably a temporary written by G0 (G0's extra word 2
  bit 75); in f06/f08 a group seems to write two channels (one with a constant 0.0/1.0), so the channel is not always given by
  the slot bits alone, and G4 word 0 bits 5, 6, 7, 24, 30 change with the number of groups. Not tested; nothing here goes in dis.py.

## 3. Batch 2 results (34 captri "va" runs b00-b33, 2026-12-17)
Data: scratchpad `cap2/frag/bNN_*.{out,va.ta3d}` and `cap2/runs.txt` (vendor bytes, not in the repository). Every run
exited 0/1 as expected, and each FAIL showed one uniform pixel word (8 BAD lines, all equal). b24, b25 and b32 PASS
(c3965a21). Texture variants b34-b38 were not run. `frag_fields.py FRAGCAP CAP2` prints every number below.

### 3.1 Value model: one f16 rounding, then x255 to nearest [fit 180/180, b23 held out]
- Model: inputs are f32 (x/255). The ALU result is rounded **once to f16, nearest even**, then clamped to [0,1], times
  255, rounded to nearest. A plain move (f00-f03, b24) is exact.
- Score: **180 of 180** measured bytes, all channels, both batches (f00-f06, f08-f11, b00-b33; f07 left out because the
  driver packs it on the CPU). The batch-1 model (f32 x255, halves down) gets 161 of 180. It misses 19 bytes, for example
  b18/b19/b30 0.5 -> 0x80 (GPU-computed 127.5 rounds up), b23 and b06/b10/b11/b21.
- Held out: b23 was predicted as 07068003 under f16 before the run, and measured 07068003 **[test]**. 20 bytes separate the
  f16 and f32 models; all 20 go the f16 way.
- What is not settled:
  - The f16 rounding direction: nearest-even fits 180/180, truncation 170 and round-up 166.
  - Half-up vs half-even at x255: no capture separates them. Half-down is excluded (127.5 -> 128).
  - Per-op vs final-only rounding: a variant that rounds every op to f16 also fits, but only if the constant 0.3 stays
    f32. Single-op shaders cannot tell them apart; the chained ones (b13-b15, b20-b22) don't either.
- Constant 0.3 needs more than f16 precision: b09 requires k <= 0.30002, and f16(0.3) = 0.30005 **[fit]**.

### 3.2 Score of the notes' predictions, written before batch 2
| Prediction (sections 1, 3, genfrag) | Result |
|---|---|
| B = bits 22, 32, 38 (w 1, 2, 4), fmul reg*reg second source | **[test] 6 of 6 groups** (b00 G0-G3, b01 G0-G1). Note: in b00, b01, b02, b03, b13, b16 and b17 the driver DMAs the colour to **ao 4** (`90008004`), so the sources there are 4-7, not 1-4. Scored with the ao read from each capture |
| fmul = word 0 bit 7, fadd = bit 13 | **[test]** mul 37 of 37 groups, add 49 of 49 (min/max included). New: fma has neither bit (18 of 18) |
| b12 "four forms in one program" | **[test]** b12 = f09 G0 + f11 G1 + f10 G2 + f00 G3 + f00 G4/end, **15 of 15 words**. Groups are position-independent and compose |
| 0.3 "falls back to a PDS-copied word or a literal" | **wrong.** The PDS colour DMA and the constant block at 0x8000375100 are unchanged. No 0x3e99999a/b word is in any buffer. b09 (x0.3) differs from b07 (x2.0) only in bit 50 of each group. 0.3 comes from a code-selected constant source (3.3) |
| Rounding: model 1 or 2 | model 2 (3.1) |

### 3.3 Float ALU groups: sources, op, negate, min/max, fma, constants [fit, derive 52/52, check 52/52]
Rules made from the DERIVE captures (f09 f10 f11 b02 b03 b13 b16 b17, and for the constant table f09 b06 b07 b08 b09 b04
f11). They were scored by script on the CHECK captures (b00 b01 b05 b10 b11 b12 b14 b15 b18-b23): **52 of 52 groups**.
Caveat: the check bytes had been printed before the rules were written, so this is a consistency check, not a blind test.
| Field | Bits | Meaning |
|---|---|---|
| A | word 0: 6, 12, 20 | first source (register: ao + channel) |
| B | 22, 32, 38, plus 8 x bit 50 (**wrong weight, 2026-12-22: 40 = 8, 50 = 16**, SOLVER-NOTES) | multiplier source: register, or a constant index |
| C | **14, 21, 25** (= the convert-form S field), plus 8 x bit 37 (**wrong weight, 2026-12-22: 27 = 8, 37 = 16**) | addend / second add operand: register, constant index, or 0 with bit 36 = a temp (b22) |
| op | 7 / 13 / 17+44+53 / 48 | **mul = A*B** (bit 7), **add = A+C** (bit 13), **fma = A*B+C** (neither), min = 13+17+44+53, **max = min + bit 48** |
| negate | **47** = -A, **52** = -C | b03 G0-G2 `y-x` use 52, b03 G3 `x-w` uses 47; b04/b05 (-x) use 47; b20/b21 (-0.5) use 52 |
| constant index | B or C slot value | **2.0->0, 1.0->1, 0.5->2, 0.25->6, 0.3->8, 0.125->9, 0.75->13**. The same index for the same value in both slots: 0.5 (B: f09, b14; C: b10, b18-b21), 0.3 (B b09, C b11), 0.75 (B b08, C b05), 0.25 (B b06, C b14) |
- **Correction (2026-12-17, FLT-NOTES 5.2/5.3):** in compute, `r * k` and `r + k` put the constant in **slot A** (the
  register goes to B for mul, C for add), not B/C as in these fragment groups; the slot-A index uses the same table (7/7
  low 3 bits). Two more table entries from compute: **4.0 -> 7 and 3.0 -> 3** (low 3 bits; the weight-8 bit is open, so
  7/15 and 3/11 are not separated). The vertex groups of cap7 agree (k04 `z * 3.0`: A = 3, TARGET4-NOTES 1), and the
  per-pixel varying multiply b29 `v * 0.5` has 0.5 in A too (A = 2). 3.0 and 4.0 were never seen in a fragment slot, so
  the fragment encoder still refuses them.
- **[guess]** A hardware constant table indexed by 4 bits. Not separated: which bit marks a slot as constant rather than
  register (index 1 = 1.0 and register 1 = R collide in b04 and still compute 1-x). Candidates from the data:
  - word 1 bits 40/58 (2-word groups with a constant in B);
  - word 2 bits 71/80 (3-word groups, b06/b08);
  - word 2 bit 79 and word 0 bits 27/39 (constant in C).
  Nothing here goes into dis.py.
- **[meas]** Word 0 bits 0-2 and word 1 bits 35/36/43 vary with the source kinds (mul rr `..5`, add rr `..3`, with a
  constant `..7`, fma rrr `..1`). Not decoded.
- **[meas]** b01 `c*c.wzyx`: the compiler computes x*w and y*z once (G0, G1, word 2 `80000c00`/`80000d00`). G2/G3 are
  convert-form groups with S=0 and word 1 bits 35/36 that read them back (G2 has word 2 bit 79). So 35/36 + word 2
  select a temp; decoded in 3.5.

### 3.4 abs, saturate, dot [meas words, meaning guess]
- **abs** (b21 `abs(c-0.5)`): 8 groups. Per channel there is a sub group (`A + -0.5`, word 0 bit 3 set), followed by a
  convert-form group (S=0, word 1 bit 36, word 2 `80000440`/`80000540`) that reads its result. **The abs flag is word 2
  bit 70 [fit, b21 only].** Word 0 bit 2 is not abs: it is part of the f32-temporary read (bits 2 and 36), and b22 has it
  in the fma that reads the temporary in C, with no abs (3.5).
- **saturate** (b20 `clamp(c*2-0.5)`): the same group count and shape as b14 (one fma per channel, A*2.0 + -0.5), with no
  extra group. The clamp is free because the unorm8 conversion clamps; no saturate bit can be seen with a unorm output.
- **dot** (b22 `dot(c.xyz,c.xyz)` splat): G0 `mul y*y` (bit 3 set), G1 `fma x*x + T`, G2 `fma z*z + T` (C=0 + bit 36),
  then two 3-word convert groups (word 2 `80024500`) that write the splat. 18 words. Result 7c7c7c7c fits the f16 model.

### 3.5 Temporaries [fit 7/7 groups, held out 9/9; compiler/tests/backend_e2e.rs]
Decoded 2026-12-17 by the compiler work (compiler/src/backend.rs `FDst`, `TRead`); every number below is repeated by
`backend_e2e` against the captures (vendor bytes read at run time).
- **f32 temporary, write:** a group that writes only the temporary has word 0 **bit 3** with slot bits **{5, 8}** (no 18)
  (b21 G0/G2/G4/G6, b22 G0/G1).
- **f32 temporary, read:** C field 0 with bits **2 and 36** (in an fma's C, b22), or the same in a convert-form move (b21).
- **f16 halves:** a group that writes a pixel byte and also keeps its result in a half has word 2 **bit 75** (b01 G0/G1,
  b22 G2). The half is the written byte's parity. A move reads a half with word 1 **bits 35 and 36, bit 26 clear**; **bit
  79 = the high half** (odd byte). Bit 79 is **[fit] from b01 G2 only**; f04 G1 agrees with the low-half read.
- Not known: whether the halves and the f32 temporary are one register; add/sub/min/max reading a computed value (b22
  channel 0 stays refused, the one program of 31 not reproduced).
- Score: compiled programs identical to the vendor's **30 of 31** (the 31st, b22, refused by name), predicted pixel bytes
  120 of 120. The temp groups: fit 7 of 7 (the captures the rule came from), held out 9 of 9.

## 4. Who writes the pixel: the per-pixel program, G4 and the program start
- **[meas]** Every one of the 46 captures has a DOUTU at PDS data **0xda0001db80** {0x92580 (0xe000249600), 2/4/8} with
  code `f4001002`. In every non-varying capture that program is the 5-word BG-shaped
  `04828e0b 80400800 800101dc 800076aa 8000031c`: a convert-form group with **S=0**, then the `dc`/`aa` pair and the end.
- **[meas]** In f07 (all immediates) the PDS DMAs the packed word ffbf8040 to **ao 2** (`90004001`), and there is no
  0x925a0 program. Its per-pixel word 0 is `04a28e0b` = the same group with **S=2** (bit 21).
- **[meas]** In every varying / gl_FragCoord capture (b24-b33) the 0x925a0 program is gone. The arithmetic is in the
  program at 0x92580 (0x925a0 in b28, where the vertex program grew), which ends with the same `800101dc 80xxxxaa 8000031c`
  tail.
- **[fit] Two programs.** The 0xe000249680 program (G0-G4, started from block 0x1f020 after the colour DMA) runs on the
  shared data and leaves the packed pixel word in **shared register 0**. The per-pixel program at 0xe000249600 reads
  shared register S (0, or 2 in f07) and writes it to the tile with `dc`/`aa`. Under this reading, **G4 is the
  "pack + store to sh0" group, not the tile write** (G4 is word-identical in b00-b23 and in f00-f03/f09-f11).
  This also settles the "per pixel or per draw" caveat in GFX-NOTES: 0x249680 runs per draw, and 0xda0001db80 is the
  fragment PDS. The patches p0-p6 and q1-q6 stay valid either way: they change only G0-G3.
- **[meas]** The `aa` word of the tail varies: `800076aa` (packed in sh), `8012686a` (b24/b26), `801274aa` (b25),
  `80126c6a` (b27-b29, b32), `801370aa` (b30, b33), `805264ea` (b31). It probably names the output register or format,
  **[guess]**.
- **Program start [meas].** The per-draw program starts directly with G0 (no prologue). The varying / FragCoord
  per-pixel programs start with:
  - `2011188c a1000090` (b24, b26);
  - a single word `a0111a0c` (b27, b29), `a091120c` (b28), `a010140c` (b31) or `a000360c` (b32);
  - `4301e1e0 d091a13a` (b30, b33: gl_FragCoord.xy).
  None of these is decoded.

## 5. Varyings (b24-b29): PDS DOUTI words [meas; layout = Mesa `pdsc_douti_src0`, fit]
The DOUTI data pairs sit at 0xda0001dc00. The code (`f0000004`, `f000080c`, ..., last with the end bit) is DOUT with
dst=4. The Mesa fields (last 63, dest 54-61, shademodel 24-25, size 18-19, perspective 16, f32_offset 8-15) give:
| Run | DOUTI issues | USC per-pixel program |
|---|---|---|
| b24 `o=v0` | dest 0 off 0 1D gouraud non-persp (W, **[guess]**); dest 1 off 2 **4D gouraud persp**, last | 7 words |
| b25 flat | one issue: dest 0 off 2 4D **shademodel 0 (flat vertex 0)**, no W, last | 25 words: four groups of a new family `40..ca 00000800 80400034` interleaved with convert-form groups |
| b26 `v0.wzyx` | W, then four **1D** issues: off 8 -> dest 1, 6 -> 2, 4 -> 3, 2 -> 4 | **identical to b24**: the swizzle is done by the iterator order |
| b28 `v0+v1` | W; v0 off 2 -> dest 1; v1 **off 10** -> dest 5 (4D, 2 offset units per component) | 12 words |
| b29 `v0*0.5` | as b24 | 13 words, fmul groups (`..85`) |
| b27 `v0*c`, b32 `c*FC.w` | **DOUTI present at 0xda0001dc80** (not dc00: the uniform DMA program code is at dc00 when push constants are used, word 1 = `000001dc`). The block is named by **word 3 of the indirect entry** (`0001dc80`). b27 as b24 (W + 4D persp); b32 W only (dest 0, 1D, last). The earlier "no DOUTI found" was wrong [meas, backend_e2e] | 13 / 15 words |
- DOUTU word 1 of the per-pixel program: 2 (no varying, b24, b26, b30, b33), 4 (b25, b27, b29, b31, b32), 8 (b28). In
  Mesa's layout that reads as sample_rate 1/2 and temps 1, **[guess]**.
- **Indirect-state entry** (16 bytes at 0xed00000000 + 16 x the st+0x14 index; 0xed00000d10 here) **[fit f00, b24, b28;
  held out f07, b25, b26, b27, b30, b31, b32: 12 of 12 words]**: word 0 = per-pixel DOUTU block >> 4; word 1 = uniform DMA
  program code >> 8 (0 if none); **word 2 = bit 0 (DMA program present) | bit 8 (always set) | ceil(iterated components /
  4) << 10 | (iterator data words / 4) << 22 | (DMA data words / 4) << 27**; word 3 = iterator block address (0 if none).
  Examples: b24 `00400900`, b32 `08400501`, f00 `10000101`, b30 `00000100`. Encoded in compiler/src/varying.rs.
- Values: b24-b29 all fit the f16 model (3.1). Varyings arrive as f32: b24 passes exactly.

## 6. gl_FragCoord (b30-b33) [meas]
- b30 `fract(FC.xy)` -> 0x80 0x80, b33 `*0.5` -> 0x40: pixel centres at .5. No DOUTI, so xy come from a hardware
  source read by the first group `4301e1e0 d091a13a`, **[fit]**.
- b31 `FC.z*0.5, FC.w`: DOUTI W (dest 0) + one issue dest 1, off 2, 1D, gouraud, **non-perspective** (z is linear).
  Result 0x40 (z = 0.5) and 0xff (w = 1).
- b32 `c*FC.w` passes (w = 1).
- State word 0x8000375124 has bit 31 set exactly in b31 and b32, the two runs that use z or w. 0x8000375120 (normally
  `0001f020`, the per-draw PDS block) is 0 in b30, b31 and b33, which use no push constants.

## 7. Patched runs q1-q6: run 2026-12-17, 6 of 6 as predicted [meas]
rawtri, iOS off, one run each, 1024 of 1024 pixels every time, no fault. Our source fields A and B, the vendor's mul / add / mul reg*reg
groups and the f16 rounding work inside our own submit.

`tools/mkfpatch.py TRI_VA_BIN OUTDIR FRAGCAP_DIR` writes them. Old words come from tri_va.bin and new groups from f09,
f10 and f11, both read at run time. Our part is the source fields (A, B) only. Each group replaces a base group of
equal size, and G4/end are untouched. Expected words are computed with `frag_fields.unorm8` (3.1). Order: stop at the
first surprise.
| Run | Change | `--kick` | Expected pixel |
|---|---|---|---|
| q1 | G0 <- f09 G0 (A*0.5), A=4 | c3965a21 | **c3965a61** |
| q2 | G2 <- f09 G2, A=1 | c3965a21 | **c3105a21** |
| q3 | G1 <- f11 G1 (A+0.125, 3 words), A=4 | c3965a21 | **c396e321** |
| q4 | G3 <- f11 G3, A=1 | c3965a21 | **41965a21** |
| q5 | G0-G3 <- f09 groups (= vendor b23 code) | 0d0bff07 | **07068003** (one prediction now; the vendor run gave it) |
| q6 | G0 <- f10 G0 (A*B), A=1, B=2 | c3965a21 | **c3965a0c** (B field now [test] 6/6) |
Fault risk is as before: no memory access or address registers change, and sources stay 1-4 (DMA-filled).

## 8. State at handover 2026-12-17: final output groups and the blur tail (fin, fin2, finios, taps, blurC/D)
All captures here were made on the vendor driver with our own shaders (pvr/tools/fin_gen.py, pvr/tools/blur_gen.py,
captri12v.c / captri12w.c), log mode, linear BGRA8 target; every picture passed against a prediction hashed before
the run. Program words stay out of git; the dumps are in /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/<batch>/run/out (`*.va.ta3d` = GPU-address dump made
with pvr/tools/capmap.py from the `.log` + `.map.ta3d`). Field bits used below: A = 6,12,20,19,29,28,46;
B = 22,32,38,40,50; C = 14,21,25,27,37,39; D = 4,16,24 (D0 = output channels 0/1, D1 = 2/3, as f16 halves).

**Program tail (all programs ending in write form 8002006a):** 4 writer groups, then `800101dc`, the write word,
`8000031c`. Odd halves (channels 1, 3) are written by 3-word groups, even halves by 1- or 2-word groups.
No `0000029c` group when the colour is an ALU result (that group appears only for a colour straight from the iterator).
Write word: canonical 80126c6a for form 8002006a (pvr/tools/intr.py `wword`; own runs passed).

**Writer forms and evidence**
- sample x uniform (f32), channel 1 (3-word mul, A = uniform register, B = sample channel): fitted on one program,
  held out 3/3 (mul_uni -> B_b_v_mu, b_u_mu, fin_rgb). varying x uniform: held out 1/1 (k26 -> k27).
- alpha move (3-word, C = 3 = s.a, D1 high half): seen identically in fin_rgb, fin_a, f2_amv, ios_a, ios_rgb.
- fin_a fan-out (h * s.a into rgb): 3-word mul (word 2 80000c00), 3-word copy, 1-word copy, alpha move: fitted on
  fin_a, held out on ios_a 4/4 (fields masked). The multiplier's register is NOT in the A field of that mul (A = 8
  in fin_a, 0 in ios_a): not understood.
- "bit-30 class" (word 0 bit 30): sample x literal (f2_lit, f2_amv) and sample x HALF uniform (ios_rgb) use it,
  with 2-word groups for channels 0/2; its register field is not decoded (A reads 0). Refuse, or copy per position
  for the exact captured layout.
- mediump (f16) arithmetic gives other forms (word 2 80030700 / 80030500): refuse.
- channels 0 and 2 (1-/2-word groups): lengths and constant bits seen once per class, not understood.
- A first naive rule (most frequent word with fields masked, over the 48 captured programs with this tail) scored
  2/9 and 1/10 held out; a class rule frozen before fin2 scored 1/6 on fin2; before finios 5/9 (ios_a 4/4, ios_rgb
  1/4). So: no general always-legal writer form yet.

**Two uniform buffers (finios, probe: uniformAndStorageBuffer16BitAccess present):** fragment PDS DMAs
buffer 1 + 148 (1 word, h in its low half) -> shared 0xc, buffer 2 + 0 (bias) -> shared 0xd, descriptor 11 words
-> shared 1. No f16->f32 conversion group: the multiply reads h directly (bit-30 class).

**Blur's last step (fma, f2_fma2 fit, f2_fma3 held out):** per channel a 2-word mul `..07ed` (A = w1 shared,
B = s1 channel) into the f32 temporary, then the writer fma (A = w0, B = s0 channel, C = the temporary, D = output
pair). 3-word writers: held out 2/2 (fields masked). 2-word writers differ in C and bits 46/54: not fitted.
**Open: write word 805360ea.** Both fma programs (and tap1) end in 805360ea = form 800200ea, which differs from
8002006a only in bit 7 (end-form bit). It is refused by intr.py. f2_lit and tap1 have identical writer words but
different write words, so the selector is earlier in the program; explicit LOD alone is not it (tap3 uses
textureLod and ends in 8013686a). Prepared, not run: an own run of the f2_fma2 shape with vendor words and our data
(/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/fma2own, prediction hashed in its README) to test 805360ea in our own submission.

**Blur 020335d65f (13 samples), state**
- Vendor shape for the real offset pattern captured as blurC (and blurD = all `a` signs flipped): literal block
  b, a, wc, wA, wB, wC at shared 0x10; uniforms L, U.x, U.y at shared 0xb; per-draw entry computes U*k products.
- Field rules: weight register = literal base + number of offsets + index (fitted on blur3 A/B, predicted C 15/15);
  coordinate adds: negate bit 47 (product in A) / 52 (product in C) = sign of the offset (consistent with D).
- Varyings are plain registers 0-3 in the ordinary A/B/C fields (cap20 c_tmp, c_tmp2, tap1).
- Not solved: sample result-register rule for more than one sample (only seen positions), the 14 coordinate moves
  in blurC, the general writer form, and 805360ea. A field-built emitter that rebuilds blurC/blurD word for word
  exists only as a local test (/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/local_only/blur_emit.py: 29 of 102 groups by rule, the rest copied) and must not
  go into git.
- Next steps: (1) run the prepared own inputs /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/fma2own and /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/finown/fin_rgb, /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/finown/fin_a (fin_a needs a
  texture whose alpha is not 0xff to test the fan-out); (2) find the 805360ea selector by comparing the 48+12 tails
  (/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/local_only/fin.py mines them: `cd /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17 && python3
  local_only/fin.py`); (3) one blur program from seen forms: tap3 layout (pvr/tools/blur_gen.py T, /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/taps) with
  the fma pair as last step once its write word is proven.

## Open
- The constant-vs-register marker and the 3-word constant bits.
- abs (bit 70) and the high half (bit 79) each rest on one capture.
- Temps: one register or two; ALU ops other than fma-C reading a temp.
- The pair/splat convert groups and the f04-f08 G4 variants.
- The per-pixel `dc`/`aa` words and the varying-program first words.
- f16 per-op vs final rounding; half-up vs half-even at x255.
- Texture b34-b38 (captri changes still needed).
