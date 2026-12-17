# Fragment program ISA notes (Pixel 10 Pro, PowerVR DXT-48-1536)

State 2026-12-17. Offline only: no phone, no GPU run, nothing downloaded. Input: the 12 vendor variant captures f00-f11
(scratchpad `fragcap/`, copy in `idroid-build/pvr-scratchpad-2026-12-17/fragcap`; the program words are in `fragcap/an.txt`,
vendor bytes stay there) and the memisa `op_*` programs (`memisa/codes.txt`). Context: GFX-NOTES.md "Our own fragment code".
Words are 32-bit little endian; bit n of a group = bit n%32 of word n/32 (as in ISA-NOTES). Groups G0-G3 = the four
groups before G4 in program order; "byte k" = output channel R, G, B, A of the pixel word.

Tool: `pvr/tools/frag_fields.py FRAGCAP_DIR` repeats every test below (reads the capture, prints RIGHT/differs per group).

**[meas]** = read from captures or GPU runs. **[inf]** = inferred. **[test]** = predicted before comparing, with the score.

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
| B = second source (fmul reg*reg) | **22, 32, 38** (w 1, 2, 4), bit 35 set | shared reg 1-4 | f10, **post hoc** | none: the f10 residuals after A+slot are exactly {22,32}, {32}, {22,38} = B 1->2, 1->3, 1->4. Not held out; batch 2 b00/b01 and patch q6 test it |
| fmul vs fadd | word 0 bit **7** (mul) / bit **13** (add) | - | f09/f11 vs memisa op_fmul/op_fadd | **[meas, 2 contexts]** memisa `dd868184` (fmul) vs `5ba68184` (fadd) also differ in bits 7 and 13 the same way (plus 1, 2). One program each, not a prediction |

Score of held-out predictions in this file: f01-f03 3/3 programs; f11 3/3 groups (partly held out); f10 0/3 groups
(the A field and slot were right in all 3; the misses are exactly the unknown B field). **6 of 9.**

### Where the constants are [inf]
- 0.5 (f09) and 0.125 (f11) come neither from the PDS nor from a literal in the code. f09 differs from f10 (second source =
  register) in word 1 bits 32, 40, 43, 58 and word 0 bit 22; f11 has bits 37, 43, 79 instead. So the second operand of f09/f11
  is a constant chosen by a few bits: most likely a hardware constant table (Rogue has a fixed table of float constants read
  as a register bank). Which bits are bank and which are index: not separable with two constants. Batch 2 b06-b11 (0.25, 2.0,
  0.75, 0.3, +0.5, +0.3) settle it; 0.3 should show the fallback (PDS-copied word or a literal) if it is not in the table.
- Also inferred: the float ALU form writes the unorm8 byte itself (G0-G3 stay one group per channel, G4 unchanged), i.e.
  the multiply/add and the output conversion are one group. Not proven: it could also be that the conversion is in G4.

### Rounding of exact halves [meas + inf]
- Measured: 0x21*0.5 -> 0x10 and 0xc3*0.5 -> 0x61 (f09; 0x10 again on the GPU in patch p6). f00, f10, f11 fit round to nearest.
- In f32, (33/255)*0.5*255 rounds to exactly 16.5 and (195/255)*0.5*255 to exactly 97.5; the exact products are slightly
  above .5 (16.5000009, 97.5000018). Two models fit all 4 pixel words (f00, f09, f10, f11), half-even and half-up do not:
  1. x*255 rounded to f32, then **halves rounded down** (toward zero);
  2. the values held at **f16** precision before the conversion (f16(33/255)*0.5*255 = 16.4978), any rounding.
- Not settled. Discriminator (computed): `c*0.5` with colour `0d0bff07` gives **06057f03** (model 1), **07068003** (model 2),
  06068004 (f32 half-even). Batch 2 b23 and patch q5 below.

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

## 3. Capture batch 2 (proposed, not run): `sh/genfrag.py OUTDIR --spv --batch2`
39 variants, one captri "va" run each, same push-constant layout; each prints `push=` (the colour word) and `expect=`
(computed with the half-down model). Groups: fmul/fadd with second register source and constants (b00-b11; b12 four forms in
one program), negated operands (b03-b05), fma (b13-b15), min/max (b16-b19), saturate (b20), abs (b21), dot (b22), rounding
(b23, colour 0d0bff07), **varyings** b24-b29 (genfrag writes a tri.vert variant with two constant outputs into the variant
folder; captri unchanged), **gl_FragCoord** b30-b33, **texture last** b34-b38.
captri changes needed (listed, not made): (1) an `expect=` option separate from the push colour (b23 uses colour 0d0bff07;
or read the word from the FAIL line as in batch 1); (2) texture variants only: one combined image sampler at set 0 binding 0,
a 1x1 RGBA8 image holding c3965a21, nearest filter, clamp, image layout transition before the render pass, and vadump of the
descriptor and image memory (to find how the PDS/USC get the texture state).

## 4. Patched runs proposed (not approved, not run)
All on rawtri's base program (tri_va.bin), `--kick c3965a21 0` unless noted, replacing groups by equal-size groups (as p6),
only word fields marked tested above. Order: stop at the first surprise.
| Run | Change | Predicted pixel | Tests |
|---|---|---|---|
| q1 | G0 <- f09 G0 with A = 4 | c3965a61 | A field on the GPU |
| q2 | G2 <- f09 G2 with A = 1 | c3105a21 | A field, byte-2 slot |
| q3 | G1 <- f11 G1 with A = 4 (3 words = base G1 size) | c396e321 | fadd form inside our program |
| q4 | G3 <- f11 G3 with A = 1 | 41965a21 | same, byte 3 |
| q5 | G0-G3 <- f09 groups, `--kick 0d0bff07 0` | 06057f03 (half-down) / 07068003 (f16) / 06068004 (half-even) | rounding |
| q6 | G0 <- f10 G0 with B = 2 (post-hoc field: guess) | c3965a0c | B field; run last |
Fault risk: no memory access or address registers change; sources stay in 1-4 (DMA-filled). A wrong field gives a wrong
byte, not a fault, unless the bits mean something else (q6 most).

## Open
B field and the constant-select bits (bank vs index); the splat/two-channel forms and G4; rounding model 1 vs 2; whether
conversion is in the ALU group or in G4; destination of G0-G3 (the slot bits are a pattern, not a decoded register field).
