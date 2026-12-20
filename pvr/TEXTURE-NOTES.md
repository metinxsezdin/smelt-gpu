# Textures, blending, scissor, several draws, vertex formats: capture batch 4

Status 2026-12-17: **run; 43 of 43 non-vertex pictures right; analysed offline (sections 6-10).** Sections 1-5 are the
plan as written before the runs (unchanged). The 8 vertex runs (v07-v13, v19) are analysed elsewhere. Labels as elsewhere: **[meas]** seen in a
capture, **[guess]** not shown, **[inf]** inferred. Everything under "Predictions" is [guess] until scored.

Files:
- `captri.c`: batch-4 options (top-of-file comment lists them). With none of them given, the Vulkan calls are the old
  ones: checked offline by linking the old and the new captri against a logging stub libvulkan; the call sequence and
  stdout are byte-identical for 6 option sets (default, vb=1, vb=1 tris=3 depth=1, clear=1, tiling=linear host=1,
  format=bgra8 size=64). Cross-compiled with the NDK clang `-O1 -Wall -Wextra -Werror`.
- `sh/gentex.py OUTDIR --spv`: writes the shaders (`push/tex/<name>/`), `jobs.txt`, `plan.txt` (question, prediction,
  expected word, held-out mark per run). `--list` prints the plan. All shaders compile with the NDK glslc
  (`--target-env=vulkan1.1`), 0 failures.
- `sh/runcap.py CAPDIR [--list|--dry]`: the runner (one run at a time, ANDROID_SERIAL, iOS and uptime checks,
  temperature logged only, stops on timeout/signal/device lost/reboot, pulls and deletes after each run, removes its
  phone folder `/data/local/tmp/smeltcap4` at the end). Only `--list` and `--dry` were tried (no adb call).
- Generated batch: scratchpad `cap4/` (`jobs.txt`, `plan.txt`, `dry.txt`, `push/` = captri, vadump_gfx.so (cap3's),
  fulllog_gfx.so (cap2's), tex/).

Command (when the phone is there, iOS off):

    python3 pvr/sh/gentex.py $SCRATCH/cap4 --spv
    ANDROID_SERIAL=<serial> python3 pvr/sh/runcap.py $SCRATCH/cap4

## 1. What captri does for the new runs

- Texture (`tex=1`): sampled image, set 0 binding 0, combined image sampler (fragment). Filled by its **own submit**
  ("SUBMIT upload": staging buffer + copy, or written through a map with `texhost=1`), fence-waited, so the render
  submit still holds the render pass alone and vadump's 130.10 dump (`.va.ta3d`) is the render. The upload is a
  transfer kick: its dump lands in `.va`, which the readback copy then overwrites (vadump_gfx.c unchanged).
- Memory in the dump: vadump/fulllog dump only CPU-mapped PMRs (6.16 + flag 0x10). captri maps the texture memory
  whenever its type is host-visible (`texmap=1`, default; prints TEXMAP). Vertex, index and staging buffers are
  mapped anyway. Descriptor/sampler state lives in vendor heaps; earlier runs found the image states (0xf040...)
  in the dump [meas, TARGET-NOTES 1], so they should appear; t00L (fulllog) shows any NOREAD.
- Known texel pattern `grad`: texel (x, y) = R (16+32x)&255, G (16+32y)&255, B (8x+3y+64)&255, A 255. Constant-
  coordinate shaders sample a texel centre, so every pixel has one word; gentex computes it independently (and the
  address-mode, linear-filter and blend results) and passes `expect=`. `check=tex` checks a per-pixel picture
  (uv = fragcoord/size or a varying, nearest). `tol=1` on blend and linear-filter runs; captri prints MAXDIFF and the
  words seen (WORDS), so the true value is recorded even on FAIL.
- Blending applies to the last draw only (earlier draws opaque), so `draws=2 blend=1` is "opaque wallpaper, blended icon".

## 2. The batch (51 runs; 10 held out)

| Group | Runs | Question |
|---|---|---|
| A frag textures (genfrag b34-b38) | 5 | sample instruction, texture/sampler DOUTD in the fragment PDS, texelFetch, varying coordinate, result into fmul, swizzle |
| B vertex formats (genvert v07-v13, v19) | 8 | fetch ctrl bsize/stride/offset, location, 2nd attribute, 2nd binding, instance rate, 48-byte push range (fragment range moved to 48; gentex writes that tri.frag, genvert's would overlap) |
| C texture/sampler state | 20 | size fields W/H order (t01/t02), npot (t03, held), BGRA8 (t04), R8 (t05), linear (t06), host-written linear (t07, held), linear filter (t08), address modes (t09-t12, border held), 64x64 / FBC (t13), texmap control (t14, held), textured quad per pixel (t15, t16 held, t17 varying uv), set bound but unused (t18); t00L = t00 in fulllog mode |
| D blending | 6 | over, additive, alpha 1, alpha 0 (held), opaque + blended draw in one pass (M7), BGRA8 target (held) |
| E scissor | 4 | static rect, dynamic (vkCmdSetScissor), top half (x/y order), odd rect (held) |
| F draws / index | 7 | two draws (push constants per draw), two vb draws (firstVertex), index 16/32, index + vb, two indexed draws (held), same geometry twice |
| G control | 1 | baseline repeat with no batch-4 option |

v09 (location 1) is held out from group B (genvert predicts "identical to v00").

## 3. Predictions (written before any run; full text per run in `plan.txt`)

- **Image state of a sampled texture** = same layout as the target/copy-source states (TARGET-NOTES 6.3): 64-bit
  word with format/layout in the low 27 bits (bits 0-2: 1 twiddled, 4 linear), W-1 at bits 27-40, H-1 at 42-55
  (t00: low word 0x18xxxxxx, high 0x00000c00); then image VA low 32 / VA bits 32-39 with (rowPitch/4-1) << 14 for
  linear. No FBC for sampled images (not even 64x64). Non-power-of-two: exact sizes in the state, allocation padded.
- **Format**: BGRA8 flips the same bits as the bgra8 target (state +0 bits 7/13); R8 a new format code, G/B/A=0/0/1
  from the texture unit, the USC program unchanged.
- **Sampler**: a separate small state block; filter = 1-2 bits, address mode = two equal per-axis fields, border
  adds a colour (bit or table).
- **Shader side**: fragment PDS gains a DOUTD of image state + sampler into shared registers; USC gains one sample
  group before the output groups; texelFetch differs in a few bits; varying coordinates come through the iterator
  seen in b24.
- **Blending**: done in the fragment program (tile colour read + fmad/fadd groups) [guess, PowerVR style], static
  per pipeline (alpha 1 and alpha 0 runs keep the same code as bl00).
- **Scissor**: one rectangle word pair (x0|x1, y0|y1, max inclusive) in the 3D/TA state; dynamic = same words.
- **Two draws**: a second VDM draw block; new fragment PDS data per push-constant change, same USC; vb firstVertex
  as a base/offset word. **Index buffer**: VA + index-size field in the VDM draw words; vertex program unchanged.
- **Vertex formats**: genvert.py predictions (ctrl bsize, stride, offset into base, two fetch words, instance index).

## 4. What M6 needs (METAL-DESIGN M6: textured quad, blits, formats BGRA8/RGBA8/R8)

1. The image-state words for a sampled 2D texture: format codes (RGBA8, BGRA8, R8), layout (twiddled/linear), size,
   VA, stride (C t00-t07, t13). For our own textures, linear first (no twiddle encoder needed), then twiddled.
2. The sampler state words: nearest/linear, address modes, border (t08-t12).
3. How the fragment PDS loads image + sampler state into shared registers, and the USC sample group with its
   coordinate source (A b34-b38, C t15/t17).
4. A textured-quad capture checked pixel by pixel (t15, t17) to replay with rawtri, then rebuild with our own words.
5. For M7: blend code/state (D), scissor words (E), several draws and index buffers per pass (F).
Blits (TQ copy/fill) are not in this batch: fill was replayed already; copy-to-texture is the upload submit's `.va`
(only if a run is redone with the readback disabled, see 5).

## 5. Not covered / risks

- Not covered: mipmaps, arrays, cube, MSAA, compressed formats, sRGB, 10-bit formats (BGR10_XR), anisotropy, LOD
  bias, two textures in one shader, argument buffers / descriptor indexing, blending with a texture source,
  blend constants, colour write masks, dynamic viewport, stencil, triangle strips, primitive restart.
- The upload submit's own dump is overwritten by the readback copy (same 137.4 file name in vadump_gfx.c): the TQ
  copy into a twiddled texture is not captured. Fix in vadump_gfx.c (owned elsewhere) or a captri option without
  readback if needed.
- Mapping the texture memory (texmap) could in principle change vendor behaviour; t14 (texmap=0) is the control.
- Descriptor/sampler heaps might not be CPU-mapped; then the sampler words are missing from `.va.ta3d` (look for
  NOREAD lines in `.out`; t00L logs the allocation calls).
- Expected words for blending/linear filtering assume round-to-nearest with halves down (batch-1 model); tol=1 hides
  a 1-step rounding difference, WORDS/MAXDIFF record it.
- captri's new checking path was exercised only against the stub (all 51 job lines parse and run to RESULT without a
  crash); the pictures themselves are untested until the phone runs.

---

# Results (2026-12-17, offline analysis of scratchpad `cap4/out`)

Inputs: 43 runs (b34-b38, t00-t18 + t00L, bl00-bl05, sc00-sc03, md00-md06, c00), each `.out` + `.va.ta3d` (render
dump at 130.10; t00L: `.log` + `.map(.ta3d)`). All 43 pictures right (RESULT PASS, MAXDIFF 0 where tol=0).
Scratchpad helpers (vendor data stays there): `texana/d.py A B` (word diff of two dumps), `texana/nz.py RUN LO HI`.
Labels: **[meas]** read from a capture, **[fit]** rule reproducing every capture of its fit set, **[test]** a fit that
also predicted held-out captures, **[guess]**, **[unk]**, **[open]** not visible in any dump.

## 6. Score of the predictions (section 3 and `plan.txt`, unchanged)

| Run | Score | Why |
|---|---|---|
| b34 | partly | one sample group: right. Wrong: the PDS does not DMA the image state; it DMAs 2 index words (7.3); one output group, not f00's four |
| b35 | partly | sample group differs in a few bits: right (`3010313e ca400c28`). Wrong: the image index moves to the per-draw constants (`04000fff`), only 1 word from the vendor page |
| b36 | right | DOUTI words (dc80 `03000000 0 03050202 80400000`), per-pixel program `a011804c b388303e` + tail |
| b37 | right | sample group, then f09-shaped fmul groups (`940c9fa5 ...`) |
| b38 | right | sample group word-identical to b34; swizzle in the convert groups after it |
| t00 | partly | layout of the state found (sizes at 27-40/42-55, low word 0x18.., high 0x0c00, no FBC, VA at +8/+0xc): right. Bits 0-2 = 4, not 1. No sampler block found. And the state found belongs to the upload job (7.1) |
| t00L | partly | texture memory dumped (16 texels, no NOREAD): right. Descriptor heap page 0xf000010000 logged and mapped, but the sampling image state with the texture VA is in none of the dumps |
| t01, t02 | right, right | W-1 at 27-40, H-1 at 42-55 |
| t03 HELD | partly | exact sizes (4, 2): right; "padded to 8x4 like the twiddled target": wrong (linear stride of 5 texels, 0x40010080) |
| t04 | wrong | no dumped word changes at all (not even the upload state) |
| t05 | right | +0 bits 18-19 (0x000c0000) clear; USC identical to t00 |
| t06 | right | bits 0-2 = 4, stride 3 << 14; but t00 (optimal) has the same words |
| t07 HELD | wrong | no state with the texture VA anywhere in the dump; nothing to compare with t06 |
| t08 | partly | image state identical: right; sampler words not visible; the USC sample group changes (7.4) |
| t09, t10, t11 | open | pictures right; no dumped word changes except the constant coordinate (sampler not in dumps) |
| t12 HELD | open | as t10/t11 |
| t13 | partly | no FBC, sizes 63/63: right; image 0x5000 bytes, not 0x4000 |
| t14 HELD | right | every dumped word equal to t13 |
| t15 | right | gl_FragCoord start `4301e1e0 d091a13a`, two fmul-shaped groups, sample `b3a8203e`, tail |
| t16 HELD | right | code word-identical to t15; only addresses/state sizes change |
| t17 | right | DOUTI + per-pixel `a011804c b388303e` (= b36) |
| t18 | right | per-draw program and PDS code equal to c00 (no texture DMA) |
| bl00 | partly | in the fragment program: right; not as fmad groups: the per-pixel tile-write `aa` group becomes `70b234aa 80010032` (8.1); plus ISPA bit 25 |
| bl01 | partly | same structure: right; not an fadd: only the `aa` word changes (`94b234aa`) |
| bl02, bl03 HELD | right, right | code equal to bl00; bl03 pixels = clear |
| bl04 | right | two programs, two state sets, one stream |
| bl05 HELD | right | blend code equal; target +0 0299 -> 2219, +0x10 0x100, FBC word bit 18 |
| sc00 | partly | a word pair x0\|x1, y0\|y1 (16-bit): right; x1/y1 exclusive (24) and in the VDM stream, not the 3D/TA state |
| sc01 | right | words equal to sc00 |
| sc02 | partly | only y-max differs from full target: right; value 16 (exclusive), not 15 |
| sc03 HELD | partly | fields right, values off by one (exclusive 12/14, predicted 11/13) |
| md00 | right | second draw block, second PDS data block, same USC |
| md01 | right | same vertex PDS, draw record word 2 = 3 |
| md02 | partly | index VA + size: right; they are in a 4-word index record the stream points to, not in the VDM words |
| md03 | right | bytes 6 -> 12 and word 3 = 1 (32-bit); address same |
| md04 | right | md02 + the vb fetch, nothing new |
| md05 HELD | right | second block; firstIndex 3 in the draw record, index address unchanged |
| md06 | right | |
| c00 | right | f00 code and PDS shape, addresses moved |

**Fit (34 runs): 19 right, 11 partly, 1 wrong, 3 open. Held out (9): 5 right, 2 partly, 1 wrong, 1 open.**
What was systematically wrong: (a) where the sampler/sampling state lives (not in any CPU dump), (b) inclusive vs
exclusive scissor maxima, (c) blending as separate ALU groups (it is one tile-write group).

## 7. Textures

### 7.1 Image state words [meas; builder `texstate.py image`, check 7.6]
Every run with an upload submit leaves, at **0xf040011000** (index 0x1100), an image state of the texture (VA = texture
memory, sizes = texture's), written for the **upload (TQ) job**: it is allocated with the job's other buffers (flags
0x331, with 0x8000377000 = `04001100` + TDM stream and PDS data 0xda0001f000 `f4001000`, descriptor `00005ce8 2`).
The render target state moves to 0xf040031000 (end-of-tile word 0x04003100) in these runs.

| Word | Value | Field |
|---|---|---|
| +0 | `180c0b64` (4x4) | bits 27-31 = (W-1) & 31 [meas t01/t13]; bits 18-19 = format: RGBA8 and BGRA8 0x000c0000, R8 0 [fit t05, t04 held]; 0xb60 [copied]; bits 0-2 = layout |
| +4 | `00000c00` | bit 0.. = (W-1) >> 5, (H-1) << 10 [meas t02, t13 `0000fc01`] |
| +8 | VA low 32 | [meas] |
| +0xc | `4000c080` | VA bits 32-39 (0x80), (pitch/4 - 1) << 14 (3 at 4 wide, 4 at 5 wide, 63 at 64) [meas t00, t03, t13]; 0x40000000 [copied] |
| +0x10 | `00000100` | [copied] (target states: 0, BGRA target 0x100) |
| +0x20/+0x24 | `00000fff 00024000` | next 16-byte entry [copied]; target states have `00000fff 01024000` |

- Layout bits 0-2: **4 (linear, TARGET 6.3) for every size from 4x4 to 64x64, optimal tiling included**; 1 only for 1x1
  (stride field 0) [meas]. So either this vendor keeps sampled RGBA8 images linear, or this is only the TQ's view of
  them [unk]. t06 (linear tiling) gives the same state words as t00 (optimal) [meas]; only the TDM stream word
  0x8000377084 changes (`426da100` -> `002da100`).
- BGRA8 vs RGBA8: no dumped word differs [meas t04]: the swizzle is in a state we do not see (the sampling state).
- t13 64x64: no FBC bit, but TEXIMAGE size 0x5000 = 64·64·4 + 0x1000 [meas]: one extra page as for an FBC header [unk].
- t07 (host-written linear, no transfer) has **no state with the texture VA anywhere in the dump** [meas: all words
  0x0036e000..0x00376000 searched]. So the state the texture unit reads is outside the CPU-dumped memory.

### 7.2 Where the sampling state is [meas negative, inf]
- The render's fragment PDS DMAs, besides the coordinate constants, 2 words from the vendor page **0x8000020c00 =
  `00001002 04000ffe`** to shared registers ao 1-2 (`90002002`); 0x8000020c80 = `04001000` (DMA'd by the unused PDS
  data 0x1da00, 11 words) [meas, identical in every texture run].
- texelFetch (b35): the per-draw constant block gets **`04000fff`** (ao 4, `10008002`) and only `00001002` comes from
  the vendor page (ao 1, `90002001`) [meas].
- Read with the end-of-tile index rule (0x04000000 | (addr - 0xf040000000) / 16, TARGET 6.3, [inf]): `04000ffe` ->
  0xf04000ffe0, `04000fff` -> 0xf04000fff0, `04001000` -> 0xf040010000 (= `ffffefff 0112401f`, dumped) and
  `00001002` (no 0x04 tag) would be 0xf040010020 = a 32x32 twiddled image state of the SPM buffer [guess].
- t00L's fulllog dump has a page logged as **'image_state[?:?]' (flags 0x1833)** whose only non-zero words are at
  +0xfe0..+0xff7: **`00000fff 00000000 00000002 00000000` / `fe000fff 0124801f 00000000 00000000`** [meas]. The offsets
  match index 0xffe and 0xfff exactly if that page is GPU 0xf04000f000 (capmap labels it 0xf000010000 "(x)") [inf].
  The second entry has the shape of 0xf040010000 `ffffefff 0112401f` (both `...fff 01..01f`) [meas shape] — a
  sampler-like word pair [guess]. Neither entry holds the texture VA, so the image state the sampler uses is still
  not seen [open].
- Filter / address mode / border / BGRA: **zero dumped words change** apart from the coordinate constants and (filter)
  the sample group [meas t04, t08-t12]. Sampler words: **[open]**; no encoding written.

### 7.3 Shader side [meas]
Per-draw fragment program (0xe000249680, PDS code 0x1dc00 `f0001000 f0001810 f400401a` = DOUTD q0->word 2, DOUTD q2->
word 3, DOUTU end), t00:
`06228e0b 80400800` / `06a2ce1b 80400800` (two convert-form moves of the coordinates sh6/sh7) / **`3010703e c2400068`**
(sample) / `10148000 01802000 04080890 80200000` (pack/store group, f00's `31140080 ...` shape) / `80000b1c` end.
Sample groups seen (all end in byte **0x3e**, as the prbg target read `3380303e 42400008 820d0100`) [meas, decode open]:

| Run | Coordinates | Sample group |
|---|---|---|
| t00 | 2 constants (0.375, 0.625) DMA'd, ao 6 n 3 | `3010703e c2400068` |
| b34 | 1 constant word (0) | `3010703e c2400928` |
| t08 linear filter | 1 constant (0.625) n 2 | `3010703e c2400d28` |
| b35 texelFetch | integer 0, index word in sh4 | `3010313e ca400c28` |
| t15 | gl_FragCoord * const (per-pixel program) | `b3a8203e` (1 word) |
| b36, t17 | DOUTI varying | `b388303e` (1 word), after `a011804c` |

The coordinate moves and the DMA'd constants change with the constants, so the sample word bits cannot be split into
filter / source fields from these 6 forms [open]. b37: fmul groups read the sample result; b38: the swizzle is in the
convert groups after the sample.

### 7.4 PDS indirect entry with a texture [meas]
w2 `10000101` -> `18000101` (t00, b34, ...; bit 27), `08000201` (t15), `08400601` + w3 0x1dc80 (b36, t17, DOUTI).

### 7.5 Upload (TQ) job leftovers [meas]
0xda0001f000 `f4001000`, data {0x8000377000, 1 word `04001100` (dst state index)}, descriptor `00005ce8 00000002`;
TDM stream at 0x8000377080 (`20000005 426da100 0 3 3 0 3 <src 0x371000> 00168080 2 54000000 3 3 ...`). R8: `00168080`
-> `00140080`, descriptor `00004000 4`. Not analysed further (blits are not on the M6 path).

### 7.6 `tools/texstate.py check cap4/out` [results]
| Object | Fit | Held out |
|---|---|---|
| image state (10 words at 0xf040011000) | **5/5** captures (t00 t01 t05 t13 b34), 50/50 words | **18/18**, 180/180 (t02 t03 t04 t06 t08-t12 t14-t18 b35-b38) |
| scissor (2 VDM words) | **2/2** (sc00 sc02), 4/4 | **40/40**, 80/80 (sc01, sc03 and every full-target run) |
| draw stream + draw records + index records | **4/4** (c00 md00 md02 md03), 158/158 | **36/38**, 1368/1370 |
The 2 held-out misses are b36 and t17: the vertex block header is `0830006c` instead of `08200000` when the vertex
program writes varyings (vertex-side field, not modelled here). Multi-draw held-out runs md01, md04, md05, md06, bl04
all byte-exact. Operand words taken from the capture (not counted): per draw the shared/vertex PDS code, size and data
words and the state address; the texture and index VAs.

## 8. Blending, scissor, several draws

### 8.1 Blending = the per-pixel tile-write group + one ISP bit [meas]
- bl00 (src-alpha over) vs c00: ISPA (state word 2) `002e0f00` -> `022e0f00` (bit 25) [meas; Mesa name not checked].
- The per-pixel program (0xe000249600) becomes `04028e0b 80400800` / `0482ce1b 80400800` / `800101dc` /
  **`70b234aa 80010032`** / `8000031c` (base: `04828e0b 80400800 800101dc 800076aa 8000031c`). Additive (bl01): the same
  with **`94b234aa`** (one word). So the blend equation sits in the `aa` group, the tile read is implicit [meas]; no
  fmad/fadd groups.
- The per-draw program no longer packs: it writes 4 floats (`04268f23 ... 94e08eb8 ... 94e08fb8`), the colour DMA moves
  to ao 2 (`90004004`) and its DOUTU word 1 becomes 0 [meas].
- Alpha 1 / alpha 0 (bl02/bl03): code identical to bl00 [meas]. BGRA target (bl05): only the target-state bits [meas].
- bl04 (opaque + blended): the second pipeline has its own PDS entry 0xd2 (`00001dd8 000001de 10000101`), its own
  vertex/shared PDS (0x1dc8/0x1dd0) and a 5-word state `00000183 20010000 022e0f00 0001f090 000000d2` (ispctl, ISPA with
  bit 25, ptr1, ptr2) [meas]. Factor fields inside `70b234aa 80010032` / `94b234aa`: **[open]** (2 modes only).

### 8.2 Scissor [test]
VDM stream +0x20 = x0 | x1 << 16, +0x24 = y0 | y1 << 16, x1 = x + w, y1 = y + h (exclusive), in the first `09000000`
block; the second `09000000` block (+0x30/+0x34) stays W << 16, H << 16. Static and dynamic scissor give the same
words. Fit sc00/sc02, held-out sc03 (5,3,7,11 -> `000c0005 000e0003`) right.

### 8.3 Several draws and index buffers [fit 4 captures, test 5 multi-draw held-out]
Stream (all 32-bit words, `texstate.stream`):
- draw 0: `08000000 04800000 <sh code> <sh size> <sh data> 0 0`, `09000000 <scissor x> <scissor y> 1`,
  `09000000 W<<16 H<<16 1`, `08000000 3 0a000000 <st>>2> <stw>`;
- draw k>0: `08000000 04800000 <sh code> <sh size> <sh data> 0 <st>>2> <stw>` (no scissor/viewport repeat);
- every draw: `08200000 04027e00 <vs code> <vs size> <vs data> 0 00200080`, then
  `06000000 <tail>>3> <nrec<<23 | 0x10> <rec>>2> 00fc0020`;
- end: `<term>>2> 0100c020 0 0`.
- **stw = 0x01000020 | bytes << 12**, bytes of the PPP state = 4 x (1 + item widths of its header): 0x00ff0d87 -> 0x5c
  (23 words; this is GFXOWN 3.1's "24th word" = padding, with stream-out program 2 words [guess Mesa]), 0x80 -> 8,
  0x183 -> 0x14 [fit].
- rec = st + pad16(bytes). Non-indexed: rec = draw record **{count, instances, first vertex, 0}**, tail = rec + 0x10.
  Indexed: rec = **index record {VA lo, VA hi, (first+count) x size, 1 if 32-bit}**, rec + 0x10 = draw record with
  word 2 = firstIndex, nrec = 2, tail = rec + 0x30 [fit md02/md03, test md04/md05]. Whether word 2 of the index record
  is the used range or the buffer size is not separable here (buffer sizes equal the used range) [unk].
- term = tail + 0x10. The tail block is `0 10000000 0 0` (non-indexed) / `0 0 4 20000000` (indexed) [copied]; term word
  5 is 0x11 with one draw, 0x1b with two [unk, copied].
- Per draw the vendor makes a new per-draw fragment PDS data block (new push constants), keeps the USC programs; a
  second draw with the same pipeline gets a 2-word state (header 0x80 = only pds_state_ptr1) [meas md00].

## 9. What M6 and M7 need, in order

M6 (textured quad from a linear texture, our own submit):
1. **Get the sampling state into view** (blocking): the image state and sampler the texture unit reads are not in any
   dump (7.2). Captures 10.1-10.3 below. Without them, the only route is trial on the phone (put a TARGET-6.3/7.1-form
   image state at 0xf04000fff0, use texelFetch's `04000fff` path, 10.4).
2. Start from t15/t16 (gl_FragCoord path, no varyings; t16 = 1 texel per pixel): replay them in rawtri with the vendor
   bytes, including the vendor page 0x8000020c00 and the 'image_state' page, checked pixel by pixel.
3. Then replace, one at a time, with ours: image state (texstate.image_state, linear, pitch = W*4), the index words,
   the PDS DMA (vtx.dma_program), the stream (texstate.stream), keeping the vendor sample group `b3a8203e` and its
   neighbours as copied code.
4. Texture memory: our own linear allocation (no TQ upload needed: t07 shows a host-written linear texture is sampled
   correctly) [meas].
5. BGRA8/R8: format bits only for R8 known (7.1); BGRA8 needs the sampling state (step 1).

M7 (blending, several draws, scissor):
1. Scissor: done (8.2, texstate.scissor).
2. Several draws + index buffers: done for the stream/records (8.3); per-draw PDS data blocks with vtx.dma_program.
3. Blending: copy the vendor `aa` groups (`70b234aa 80010032` over, `94b234aa` add) and the float-output per-draw
   program of bl00, set ISPA bit 25; replay bl04 first. Our own factor encoding needs 10.5.

## 10. Captures that would settle the rest

1. **t00, t04, t08, t10, t11, t12 in fulllog mode** (`t00L`-style): dumps the 'image_state' page each time; shows which
   words of entries 0xffe/0xfff change with filter, address mode, border and BGRA (the sampler and swizzle fields).
2. **vadump that also dumps flag-0x1833 PMRs** (or a captri option that maps the descriptor memory): the sampling image
   state with the texture VA should appear; t07 with it settles linear sampling directly.
3. **Two textures in one shader** (different sizes): shows how the index words (`04000ffe` / `00001002`) step per
   binding, i.e. whether 0xffe/0xfff are one 32-byte entry or image + sampler.
4. **Raw rawtri trials** (phone, separate approval): t16 replay with the 'image_state' page and 0x8000020c00 moved to our
   buffers; then with a 7.1-form state written at 0xf04000fff0 for texelFetch (b35 path).
5. Blend factors: src-colour/one-minus, dst-alpha, constant colour, colour write mask (one pipeline each, constant
   colour) to split the `aa` word fields; blend with a texture source.
6. A 96-wide or non-square linear texture with pitch != W*4 (TEXLAYOUT rowPitch padded) to separate pitch from W.

## 11. Where the sampling state is, and capture batch 6 (2026-12-17, offline; nothing run)

### 11.1 Why the dumps missed it [meas, t00L log + dumps]
- vadump.c / vadump_gfx.c add a buffer only on **6.16** (map PMR at a VA). The texture-state pages are mapped
  differently: **6.31** reserves a range (t00L seq 117: base 0xf000010000, size 0x40000000, out handle 0x1d) and
  **6.33** maps PMR pages into it (in +8 PMR, +16 reservation, +24 page count, +28 first PMR page, +32 page index in
  the reservation). The two 'image_state[?:?]' PMRs (flags 0x1833: CPU-readable) are mapped at page 0x3ffff (PMR 0x1e
  -> **0xf04000f000**) and page 0 (PMR 0x23 -> **0xf000010000**). No 6.16 call carries either PMR, so vadump never
  listed them (not even a NOREAD line). Every 'VK PHYSICAL ALLOCATION' (VkDeviceMemory) is mapped the same way.
- fulllog_gfx did dump both pages (they are CPU-mapped), but tools/allocs.py and tools/capmap.py ignore the 6.33 page
  index and label both pages with the reservation base 0xf000010000; in capmap's VA-keyed dict one page hides the
  other. Section 7.2 looked at the 0xf04000f000 page only. (Fixed 2026-12-17: both tools now place a 6.33 mapping at
  reservation base + (page index - first PMR page) x 4096; t00L gives 0xf000010000 (PMR 0x23, 7 words) and 0xf04000f000
  (PMR 0x1e) apart; vtx.py check and texstate.py check unchanged.)
- Not a size limit, not mapping time (both pages are mapped at seq 120/128, before every submit), not sparse in the
  sense of unbacked: only the 6.31/6.33 path.

### 11.2 The sampling state, read from t00L's existing dump [meas; rule = inf, fits every index seen]
- Page 0xf000010000 (PMR 0x23): +0x00 `000c5b6d 00000000 00021000 00000080` [unk entry], **+0x20 `18060299 00000c00
  00371000 40000080`** = a 4x4 image state (W-1, H-1 = 3 at bits 27-40/42-55), layout bits 0-2 = **1 (twiddled)**,
  format low bits 0x299 = the RGBA8 render-target code, VA **0x8000371000 = the texture** (TEXIMAGE, memory type 0,
  flags ...0003 = GPU-only). So the 7.1 state (linear, VA = staging-side) was the transfer job's view only.
- Rule: **texture-state address = 0xf000000000 + 16 x index** (32-bit index; the "0x04 tag" is just bit 26 = +0x40000000):
  `00001002` -> 0xf000010020 (the image above), `04000ffe` -> 0xf04000ffe0 (sampler of the app: `00000fff 0 2 0`),
  `04000fff` -> 0xf04000fff0 (texelFetch: driver sampler `fe000fff 0124801f 0 0`), `04001000/04001100/04003100` ->
  the states at 0xf040010000/11000/31000 already dumped. Base 0xf000000000 = the 'Texture state Memory' heap (6.16).
- Descriptor memory 0x8000020c00 holds per combined image sampler the pair (image index, sampler index); the
  fragment PDS DMAs it (7.2). Image entries ascend from 0xf000010000, sampler entries descend from 0xf04000fff0 [guess
  from one capture; batch 6 x01/x02 test it].

### 11.3 vadump2.c [built, not run]
`pvr/vadump2.c` = vadump_gfx.c + 6.8 (PMR -> flags, size), 6.31 (reservation -> base) and 6.33 (pages) tracking;
dumps each 6.33 mapping at base + index*4096, only the mapped pages, flags with bit 63 set; readability from the 6.8
flag 0x10 checked before mmap (no SIGBUS on GPU-only PMRs: NOREAD line instead). Also writes the first 137.4/129.8
before the render (captri's upload) to `$VADUMP.pre`. Same record format, so texstate.py / d.py read it.
- **CPU-readable now**: the texture-state pages (image states, samplers), the descriptor memory, host-visible
  VkDeviceMemory (flags ...33: staging, vertex/index buffers, linear host textures, captri's texmap), everything vadump read.
- **Only by a GPU copy**: device-local VkDeviceMemory (flags ...03: optimal textures of memory type 0, colour targets);
  captri's readback copy is the route (or alias a TRANSFER_SRC buffer on the same memory).
- **Unreachable through Vulkan**: 'PMR sub-allocated' 0x303/0x3 buffers, PM/free-list buffers at 0xfa.., firmware
  memory, lazily allocated (transient) attachments. Only our own raw submits could copy these (phone work).

### 11.4 Batch 6 (72 runs, 13 held out; scratchpad `cap6/`)
`captri2.c` = captri.c + batch-6 options (top comment): texfmt rgba16f/astc/a8, swz, minf/magf, addru/addrv, border,
unnorm, mipmode, lodbias, maxlod, aniso, tex2 (second texture, own or shared sampler), uprow, blend 3-6 (3 = premultiplied,
iOS), wmask, natt/attfmts/transient/readatt (iOS c0 BGRA8, c1 RGBA16F, c2 R32F), inatt/inattk (input attachment of the
attachment being written, self-dependency BY_REGION), expect1. Offline check: linked against the cap4 logging stub,
all 51 cap4 job lines give byte-identical call sequences and stdout to captri.c (CONFIG6 line aside); all 72 cap6 lines
reach RESULT on the stub. NDK clang `-O1 -Wall -Wextra -Werror`. `sh/gencap6.py OUTDIR --spv` writes shaders (NDK glslc,
0 failures), jobs.txt, plan.txt (predictions per run, written before any run). Groups: K controls 4 (k00 va + k00L log
cross-check), S sampler 19 (one setting at a time; shader bias, explicit LOD, offset, bias+offset; unnormalised and
anisotropy last), F formats 7 (BGRA8, R8, A8, RGBA16F, R8 linear, ASTC 16x16 / 8x8 last), Z sizes 6, P pitch 5, W swizzle 4,
T two textures 5, B blending 9 (premultiplied first), A attachments 7, I in-place reads 6.
push/: `captri` = captri2, `vadump_gfx.so` = **vadump2** (runcap.py pushes fixed names), fulllog_gfx.so = cap4's.

    python3 pvr/sh/gencap6.py $SCRATCH/cap6 --spv     # already done
    ANDROID_SERIAL=<serial> python3 pvr/sh/runcap.py $SCRATCH/cap6

Risks: ASTC/unnorm/aniso/transient/input-attachment runs could fail validation-free paths in the vendor driver (they are
last; a device-lost stops runcap, use `--from`); A8 is R8 + swizzle (true A8_UNORM_KHR needs maintenance5, not tried);
RGBA16F texels are checked with tol=1; vendor linear pitch is W*bpp for every case seen so far (p01-p04 may not pad,
p05 changes only the transfer source pitch); stale 6.33 entries after a 6.34 unmap would be dumped as they are at dump time.

## 12. Batch 6 results (2026-12-17, 72 of 72 run, all PASS, no stop)

Control k00 first (checked: both texture-state pages dumped by vadump2, words exactly as 11.2), then the other 71.
Every picture was the expected one (b02/a02/a05/a06/i05 report the BGRA-swapped word of a BGRA8 target, as planned).
No device lost, no timeout, uptime and iOS fine. k00L (fulllog) gives the same four entries through the fixed capmap.py.
Data: `SP/cap6/out`, copy in `idroid-build/pvr-scratchpad-2026-12-17/cap6`. Program words below come from the dumps
(per-pixel program 0xe000249600, per-draw 0xe000249680 in one-target runs; other addresses where named).

### 12.1 Score of the frozen predictions (plan.txt, unchanged)
**51 right, 15 partly, 6 wrong**; held-out (13): **9 right, 1 partly, 3 wrong**.
- Wrong: s12 (maxLod is in sampler word +4, not word +0), s14 (textureLod 0 compiles to the same code as texture()),
  s16 [H] (the offset is not a field of s15's extra word: `800c8100` is the same for (1,0) and (-1,2)), p03 and
  p04 [H] (linear stride = rowPitch/bpp - 1, not rowPitch/4 - 1; R8 shows it), b08 [H] (blend + write mask is a
  shader blend: tile read `802009ac` + ALU, not the b01 word plus a mask).
- Partly: s01/s02/s10 (filter and bias bits found, but in +4 / +0 rather than the word predicted), s13 (sampler unchanged
  yes; bias moves the sample to the per-pixel program), f02 (low bits are the swizzle, not a format code), p05 (state
  right; TDM stride not checked), x03 [H] (sizes right, but an 8x8 image uses another +8/+0xc form), b01 (one word
  `f4b234aa`, no second word; ISPA not checked), b04-b07 (word changes + a second word appears), a02 (two write words in
  the program for three outputs, three end-of-tile stores), a05 (only c0's write is a blend-form word), i03 (kick count
  not checked).
- Everything else right, among them all image-state size/layout/format/swizzle predictions, border codes, address mode
  fields, two textures (descriptor pairs, sampler index descending, shared sampler), ASTC sizes, transient = no store.

### 12.2 Image entry (what the texture unit reads) [meas; rule fit, held-out in 12.5]
Address = 0xf000000000 + 16 x image index; the index is the first word of the descriptor pair (0x1002 first texture,
0x1004 second, 0x1006 when an input attachment also has one). Entries are 32 bytes, ascending.

| Word | Field |
|---|---|
| +0 | bits 27-31 (W-1)&31; **bits 16+ format**: RGBA8 and BGRA8 0x06, R8 0x00, RGBA16F 0x0e, R32F 0x09 (attachment read), ASTC 0x31 (16x16 and 8x8 textures, same code); **bits 3-14 swizzle** 4 x 3 bits, R select at 12-14, G 9-11, B 6-8, A 3-5, codes 0-3 = memory channel, 4 = one, 5 = zero, composed with the format's own map (BGRA8 = RGBA8 code with R/B selects swapped; R8 = r,0,0,1; A8 = R8 + 0,0,0,r); **bits 0-2 layout**: 1 optimal (twiddled), 4 linear |
| +4 | (W-1) >> 5, (H-1) << 10 (100x7: `00001803`) |
| +8/+0xc | VA bits 0-39; 0x40000000 [constant]; linear: **(rowPitch / bytes per texel - 1) << 14** (k02 3, p01 4, p02 99, R8 w5 4, w3 2, w4 3) |
| +0x10 | 0x100 for BGRA8, R8, R32F; 0 for RGBA8, RGBA16F, ASTC [fit] |
| +0x1c | ASTC 0x10000; "other form" 0x20000; else 0 |

- "Other form": optimal uncompressed images of 8x8 and more (x03 8x8, z04 64x64, the 32x32 attachments) have +8/+0xc =
  `10000000 4000a000` (z04), `10000000 40002000` (x03), `00000000 4000a000` / `20000000 4000a000` (attachments) and no
  VA in the entry; the image has one extra page (TEXIMAGE 0x5000 for 64x64). These words vary and are **not decoded**
  (compressed/FBC layout likely [guess]). z01 8x4, z02 4x8, z06 100x7 use the plain form. ASTC 16x16 uses the plain form.
- Optimal = twiddled, not linear: the 7.1 "layout 4 for every size" was the upload job's view only.
- k01 (no texture) has only the +0 entry `000c5b6d 0 00021000 80` [constant] and the driver sampler.

### 12.3 Sampler entry [meas; rule fit, held-out s06 s09 s11 s16 right]
Address = 0xf000000000 + 16 x sampler index (second word of the pair, 0x04000ffe first, 0x04000ffd the next own
sampler: descending; a shared sampler gives the same index twice). Base (nearest, repeat, bias 0): `00000fff 0 2 0`.

| Word | Field |
|---|---|
| +0 | **0xfff + mipLodBias x 256** (1.0 -> `10ff`, -2.5 -> `0d7f` [held-out]) |
| +4 | bits 0-4 maxLod x 2 (4.0 -> 8) [1 point]; anisotropy 4 -> 0x40 (log2 << 5 [1 point]); bit 8 mag linear; bit 10 min linear; bit 12 mipmap linear; **bits 13-15 U, 16-18 V, 19-21 W** (codes: repeat 0, mirrored 1, clamp to edge 2, clamp to border 4); bit 24 unnormalised |
| +8 | border colour: float transparent black 0, opaque black 1, opaque white 2 (= Vulkan value / 2) |
| +0xc | 0 |

- Driver sampler 0xf04000fff0 `fe000fff 0124801f 0 0` [constant] (texelFetch: unnormalised, clamp, 0x1f = maxLod 15.5
  by the rule above [inf]; word +0 high byte and bit 15 not decoded).

### 12.4 Shader side, blending, attachments [meas; decode open where not said]
- Descriptor DMA in the fragment PDS: `90002002` (2 words) -> `90002004` with two textures; x04 (only texture 2
  used) DMAs 1 pair from descriptor +8 (`00020c08`); x05 (same texture twice) one pair.
- Sample groups: k00 `3010703e c2400068`; magnification linear `c2400d28`; two textures `1410703e c2400148` and
  `2031a93e c2408148`; same texture twice `1410703e c2400048`, `2031e03e c2408048`; shader bias (s13) moves the
  sample to the per-pixel program: `3008303e c2400908`; offset (s15/s16/s17): coordinate group added and the sample
  group gets a third word `800c8100`, word 1 bit 31 clear (`42400068` / `42400468`); explicit LOD 0 = no change.
  Formats, swizzle, sizes, ASTC, unnorm, aniso: sample code identical to k00 (all in the state).
- Blend (per-pixel tile-write group; no-blend `800076aa`): premultiplied (ONE, 1-SRC_ALPHA) `f4b234aa`; b04 `103234aa
  800100b1`; b05 `141234aa 80010230`; b06 `3c1234aa 80050341`; write mask 7 without blend `849234aa`; blend + mask:
  shader blend (b08). BGRA target: same word (b02). Factor fields **not decoded** (2-3 points per field).
- Several attachments: end-of-tile program 0xe00024a000 has one store group (`... xxxx0aa 21000030 8000000e`) per
  stored attachment, wrapped in `0000025c 83800000` / `0000025c 93800000` for 2+; transient attachments are not
  stored (a06/a07 end-of-tile program = the one-target one). Per-pixel writes: 2 targets `8000c62a 801772aa`, c2 only
  `800876aa` (c0 only: `800076aa`).
- In-place reads (input attachment of the target being written): per-pixel program starts `800101dc 802008ac` (tile
  read; c2/R32F: `802088ac`), then ALU, then the write (`8013686a`, `805264ea`, R32F `80086e6a`). BGRA target: same
  code (i05). The attachment also gets image entries (two identical 32x32 "other form" entries, index 0x1004).

### 12.5 `tools/texstate.py check6 SP/cap6/out` [results]
| Object | Fit | Held out |
|---|---|---|
| image entry (8 words; +8 VA is an operand) | **45/45**, 348/348 words (12 other-form words not built) | **11/11**, 86/86 (2 not built) |
| sampler entry (4 words) | **40/40**, 160/160 | **10/10**, 40/40 |
`texstate.py check cap4/out` unchanged (image 18/18, scissor 40/40, stream 36/38 held-out).

### 12.6 What still blocks
- Textured quad (M6): image + sampler entries are now buildable for RGBA8/BGRA8/R8 up to 8 texels on one side and for
  linear textures of any size; the **other form (+8/+0xc of optimal images >= 8x8)** is not decoded, so our driver
  should use **linear** textures (fully built) or small optimal ones. Still needed for our own submit: writing the
  0xf0... texture-state heap (6.31/6.33 reservation) ourselves and the sample-group fields (register/coordinate
  operands) for our compiler.
- Blended quad: one-word blend groups are known as words for 4 factor sets; their fields are not decoded, and ISPA bit
  25 was not re-checked here.
- In-place reads: tile-read word `802008ac` / `802088ac` and the writes are seen, fields not decoded; programs for
  multi-target pipelines sit at other addresses than the one-target ones.

## 13. Our own textured draw: rawtex, inputs, expected pictures (2026-12-17, offline; no phone run)

No phone run in this session: PHONE-STOP was present from 05:42 (another agent's 6.1 ms fence), and the coordinator then
put a hold on own raw submits. Everything below is offline (dry runs, compares, predictions written before any run).

### 13.1 rawtex.c [built; dry run only]
`pvr/rawtex.c` = rawtri.c's bridge, connect (driver 26.1.6967606 / BVNC / alignment table checked as rawtri), heaps,
context and kick code, plus:
- **Texture-state heap**: 6.31 reserve {base 0xf000010000, size 0x40000000, heap 12 handle} (out: handle, error at +8),
  then per page 6.8 (flags **0x1833**, 0x1000, annotation `image_state[?:?]`, log2 12, 1/1 pages), mmap, 6.33
  {flags 0x301, PMR, reservation, count 1, PMR page 0, page index} at index **0x3ffff** (0xf04000f000, samplers) and
  **0** (0xf000010000, images). Vendor packets: k00L_base seq 117-128. `--dry` packets vs the vendor's: 5 of 5 equal with
  handles, user pointers and pid masked [meas, `SP/rawtex/cmp_pkts.txt`]. The vendor never calls 6.32/6.34 for it, so
  rawtex makes no clean-up calls after the render (closing the render node releases everything).
- Other 6.33 pages of the dump (VkDeviceMemory: texture 0x8000371000, host buffers) are mapped with 6.16, flags 0x333.
- Any 20..40 prepared buffers; a VA overlap check over every mapped range (also in `--dry`: 60 ranges disjoint).
- No copy job: refuses a tri.cmd without the linear 3D +0xf8 `001a2100` or with a TDM command. Checks the 32x32 linear
  target in place: `covered()` pixels within `--tol` of `--expect`, the rest 0xff400000, words 0x400-0x7ff zero; FNV hash
  of 0x800 words (mkown's rule; our hash code gives fff157c5 for the lin control picture, as OWNGEN-NOTES 2 measured).
- `--set FILE`: our own words into any CPU-mapped buffer or texture-state page, every old word checked first.
Builds: NDK clang `-O2 -Wall -Wextra -Werror` and host cc. rawtri.c unchanged.

### 13.2 Inputs (`pvr/tools/mkrawtex.py`; vendor data stays in `SP/rawtex/k02rep`)
Base: cap6 **k02_linhost** (4x4 RGBA8 grad, linear, CPU-written, no image-state upload) `.va.ta3d`, 34 records.
- tri.cmd: no k02 log exists (the k02L capture was prepared in `SP/cap9base` but not run). Taken from mkown `lin`
  (w3 base, linear) with 3D +0x54/+0x1d0/+0x1e8 + 0x10 (0x1f080/0x1f090/0x1f0a0) [inf: k00L's PDS data block layout
  equals k02's (`da0001f000` vs k00's `da00020000`, identical words but VAs), and k00L has these three at +0x80/+0x90/+0xa0
  of its block]. TA +0x18 kept at w3's 0x20d80 (k00L: 0x20e00) [unk which; k02L would settle both].
- Buffers: the 8 linear-target words of TARGET-NOTES 6.5 with old-value checks, FBC header page zeroed. One old value
  differs from w3: USC 0x249400 +0xc is `80004420` in texture runs (w3 `80004440`); set to `80004400` [guess, rule unknown].
- `texstate.py checkraw SP/rawtex/k02rep`: image entry (0xf000010020) and sampler entry (0xf04000ffe0) of k02 equal our
  builders `sampled_image(4,4,va,pitch=16)` / `sampler()` word for word; set-file old words present: **0 bad**.

### 13.3 Run plan (frozen predictions; written before any run; all `rawtex --kick` in the input folder)
| Run | Input / set | Expected (hash of 0x800 words) | Other outcome means |
|---|---|---|---|
| 1 | control `SP/mkown/lin` with rawtri `--kick c3965a21 0 --nocopy` | covered() c3965a21, **fff157c5** | setup changed: stop |
| 2 | k02rep as captured, `--expect ff4e5030` (texel (1,2)) | **93333845** | N=0: texture-state pages or tri.cmd [inf] wrong |
| 3 | `own_img.set`: our image + sampler words, coordinate (0.625, 0.875) | ff597050 texel (2,3), **b1d790c5** | ff4e5030: constants not used; other: pitch/size |
| 4 | `own_clamp.set`: sampler U clamp-to-edge, u = 1.375 | ff5e5070 texel (3,2), **ff08d545** | ff4e5030: address bits not read (repeat) |
| 5 | blended (needs cap9base pmlin + pmlinL captures first) | premultiplied 0x80402010 over clear: ff602010 ±1 | |
In runs 3-4 our words equal the vendor's for the image entry (same texture), so the image test is the coordinate move
to row 3 (a wrong pitch reads another texel); the sampler test changes a field. Filter linear is not planned: it also
changes the sample group (12.4), so it is not a state-only change.

### 13.4 What is still copied in the textured draw
All USC/PDS program words (k02's per-draw program with the sample group `3010703e c2400068`, the per-pixel program,
end-of-tile), the descriptor page 0x8000020c00 (pair `00001002 04000ffe`), the driver sampler 0xf04000fff0 and the +0
entry `000c5b6d 0 00021000 80` [constants, never vary], the vertex/PDS data, tri.cmd (mkown lin, 66 own / 56 constant).
Own: image entry, sampler entry, coordinates, texture-state mapping, target layout words.

### 13.5 Sample and blend groups, offline decode (`pvr/tools/sampdec.py`; batch 9 prepared, not run)
Sample group (`..3e`), from cap4 + cap6:
| Field | Rule | Label |
|---|---|---|
| form | 1 word: coordinate straight from a DOUTI varying (`b388303e`) or gl_FragCoord (`b3a8203e`); 2 words: coordinate in registers; 3 words: textureOffset | [meas] |
| offset | third word `800c8100` for every offset; word 1 bit 31 clear when it follows; the offset value comes from an extra move group | [meas, 3 points] |
| second sample in one program | word 1 bit 15 | [fit 58/58, held-out 15/15] |
| word 1 bits 16-30 = 0x4240, bits 0-3 = 8 | constant (b37 bits 0-3 = 0: result feeds an fmul) | constant |
| sampler/image settings | filter, address, border, bias, maxLod, aniso, unnorm, format, swizzle, size: no bit of the group changes | [meas] |
| `c2400068` vs `c2400d28` | not the filter: s01 also moved u to 0.5; `d28` whenever u comes through the immediate/table move form, `068` when both coordinates are DMA'd | [fit] (corrects 12.4) |
| components | rgba `3010703e`; .rg `1410703e`; .ba `2031a93e`/`2031e03e` | [meas], bit split open |
Varying, not decoded: word 0 bits 7, 8-15, 19-21, 26-29; word 1 bits 4-11 (follow the coordinate register layout). The
descriptor-pair register is not in word 1 (same word for pairs at shared 1 and 2) [open]. texelFetch `3010313e ca400c28` (1 point).

Blend tile-write group, one RGBA8 target (words in 12.4): a second word appears iff the alpha factors differ from the
colour factors [fit 8/8]; word 0 bits 9 and 14 (`76aa` vs `34aa`) are set iff no blend and mask 0xf, i.e. no destination
read [fit 8/8]; dst ONE vs 1-SA with src ONE = bits 29-30 [fit, 2 points]. Factor codes, equation and mask: open.
Batch 9 (`pvr/sh/gencap9.py`, `pvr/captri9.c` = captri2 + `bf=S,D,SA,DA,OP,AOP` with blend=7): 46 runs (20 sample,
26 blend), 12 blind (expected words frozen in `SP/cap9/blind.json`, scored once by `sampdec.py SP/cap9`), 7 held out;
not run (PHONE-STOP; cap8 goes first). In-place tile reads and several attachments moved to ATTACH-NOTES (other agent).

What a compiler can emit today for one sample: PDS DMAs the descriptor pair (image index, sampler index) to shared 1-2
and the coordinates to shared 6-7 (or DOUTI a varying); two convert moves `06228e0b 80400800` / `06a2ce1b 80400800`;
the sample group `3010703e c2400068` verbatim, only with exactly that register layout (fields not decoded); all sampler
and image settings go into the 0xf0... entries (12.2-12.3), none into the shader.

### 13.6 Batch 9 and base captures run (2026-12-17 05:52-06:01, 49 vendor runs, no device stop)
cap9base k02L, pmlin, pmlinL: all PASS as predicted. cap9: 46 runs; stopped once at s08_vswap (05:53, old wrong-picture rule),
resumed from s09 under the changed rules (wrong picture = data). Pictures differing from the generator's `expect`: s08_vswap,
s16_tex3, s17_rev, s19_frag. s08: **test error**, not the driver: the vertex shader writes v0 = (0.625, 0.375), so `v0.yx`
= (0.375, 0.625) = texel (1,2) = ff4e5030, which is what the GPU gave; the generator's expect ff533050 assumed the
opposite order. s16/s17 (tex2, no expect given) and s19 (check=tex, 8x8 full target) are check settings of the generator,
not stops; their programs are dumped and used.

**Blind score (rules of sampdec.py as committed in d2bf6fb, frozen; scored once): 11 of 12 right.** Wrong: s05_vary, the
word `b388303e` was right but it sits in the per-pixel program, not the per-draw one predicted. Rule checks: 3-word form iff
word 1 bit 31 clear fit 9/9, held 4/4, blind 5/5; second-sample bit 15 fit 9/9, held 3/4, blind 5/5; constant bits fit 8/9,
held 4/4, blind 5/5. New sample words [meas]: .r `1010503e`, .rg `1010703e`, three textures `1450503e`/`0071a93e`/`3014d03e`
(`c2400148`, third `c2408148`), textureLod(v) `3328303e 42400008 800c1100`, texelFetch(v) `3000213e ca400c08`, varying .x/.y
swapped components `a388b03e` (s07). Register fields still not decoded.

Blend tile-write words, one RGBA8 target, `bf=` colour src,dst / alpha src,dst / ops (Vulkan enums) [meas; fields not decoded]:
| bf | words | bf | words |
|---|---|---|---|
| 1,7,1,7 (premult) | `f4b234aa` | 1,1,1,1 add | `94b234aa` |
| 6,7,1,7 | `70b234aa 80010032` | 2,3,1,0 | `103234aa 800100b1` |
| 1,0,1,0 (= no blend) | `800076aa` | 1,3,1,3 | `54b234aa 800100b0` |
| 1,4,1,4 | `34b234aa 800104b0` | 1,5,1,5 | `541234aa 80010530` |
| 1,6,1,6 | `f41234aa` | 1,8,1,8 | `14b234aa 80010530` |
| 6,1,6,1 | `08b234aa 80010032` | 8,1,8,1 | `14b234aa 80010270` |
| 4,1,4,1 | `14b234aa 80010073` | 10,1,10,1 | `1cb234aa 80010241` |
| 1,7,1,1 | `b4b234aa` | 1,7,0,1 | `a4b234aa` |
| 1,7,6,7 | `ecb234aa` | add/sub/rsub/min/max (1,1) | `94b234aa`, `14b234aa 80012830`, `..8001c030`, `..8001e830`, `..80310030` |
Seen: ONE/ZERO compiles to the no-blend word; a second word appears when the pair is outside a one-word set
(ONE or 1-SA as dst with ONE src, SA src); equation sits in the second word's bits 11-15 and 20-21 (sub 0x28, rsub 0xc0,
min 0xe8, max bit 21). Factor codes: open (the second word mixes them).

### 13.7 k02 tri.cmd corrected from k02L
Against the k02L log the [inf] tri.cmd of 13.2 had the three PDS data pointers right (0x1f080/0x1f090/0x1f0a0) and **TA
+0x18 wrong: 0x20e00, not w3's 0x20d80** (pmlinL the same). mkrawtex.py now takes the commands from the run's own log
(`mkrawtex.py k02L.log k02_linhost.va.ta3d OUT`), only 3D +0xf8 set to the linear form; rawtex accepts TA +0x18 0x20d80
or 0x20e00. rawtex now also applies the changed timing rule (fences within 5 ms after the kick call returns and 20 ms in
total, else STOP). Blended inputs: `mkrawtex.py pmlinL.log pmlin.va.ta3d SP/rawtex/pmrep` (per-pixel `f4b234aa`; image and
sampler entries equal our builders: checkraw 0 bad). Dry loads: k02rep, own_img, own_clamp, pmrep, pm_own all load
(60 ranges disjoint, sets applied).

### 13.8 Own runs: not run (PHONE-STOP 06:01 by another agent, 58 ms fence)
Final list, frozen expectations (hash over 0x800 words), lowest risk first; the helper is `SP/rawtex/ownrun.sh`:
| # | Run | Expect | Risk |
|---|---|---|---|
| 1 | control rawtri on mkown/lin `--kick c3965a21 0 --nocopy` | fff157c5 | low (passed twice before) |
| 2 | k02rep, `--expect ff4e5030` | 93333845 | medium: first 6.31/6.33 reservation of ours |
| 3 | own_img.set | ff597050, b1d790c5 | low after 2 (only data words) |
| 4 | own_clamp.set | ff5e5070, ff08d545 | low after 2 |
| 5 | pmrep `--expect ff602010 --tol 1` | 51233bc5 if exact | medium: blended pipeline replay |
| 6 | pm_own.set (texels A=0x40) `--expect ffb04020 --tol 1` | 9f40bdc5 (B 0xb0) / 12f97545 (0xaf) | low after 5 |

### 13.9 Own runs (2026-12-17 06:15, rules of PHONE-RUNS "Changed rules"; logs `SP/rawtex/runs`)
Pre-check against the full vendor capture (k02L / pmlinL fulllog dumps mapped by capmap.py, `SP/rawtex/precheck.txt`):
all 25 buffers the vendor dump holds are word-identical to our inputs (programs, descriptor page, PDS data, both
texture-state pages, texture) except the 8 intended linear-target words and the zeroed FBC header page.
| Run | Result | Fences (after kick / total) |
|---|---|---|
| o1 control (rawtri, mkown/lin) | **PASS** hash fff157c5 | 14 + 8 us |
| o2 k02rep (textured replay, our texture-state reservation) | **PASS** hash 93333845 exactly as predicted, 1024/1024 pixels, texel (1,2) inside | 155 us / 3251 us |
| o3 own_img (our image+sampler words = vendor's, coordinates (0.625, 0.875)) | **FAIL: target all zero** (hash bcc31dc5, not even the clear), no fault, device status 1 | 1139 us / 2180 us |
o3 was an unexpected picture: **STOP** (PHONE-STOP written, lock released); o4-o6 not run.
[meas] A textured draw submitted by us without the vendor libraries works: our 6.31/6.33 texture-state mapping, the
linear host texture and the linear target, with image and sampler entries equal to our builders' words.
[open] o3: its only changed words are the two coordinate floats at 0x8000376100 (image/sampler writes were same-value).
A render that writes nothing at all (no clear) is not what a wrong coordinate does. Candidate [guess]: o3 started 1 s after
o2's process exited without clean-up calls, while the kernel/firmware may still have been releasing o2's render context,
HWRT sets and the reservation (o3's TA fence took 792 us against 14 us in o1/o2). Test proposed, needs the user to clear
the stop: o2 again after a 30 s pause, then o3 after a pause; or rawtex with rawtri's clean-up order before exit.

### 13.10 After the o3 stop: clean-up, second look at o3, run plan (offline, 2026-12-17)
- **Clean-up** [meas from the logs]: o1 (rawtri) made all 11 RGXDESTROY calls and DISCONNECT; o2 and o3 (rawtex) made none
  (rawtex then exited without clean-up by design). rawtex now cleans up on every exit except an unsignalled fence:
  HWRT sets, free lists, render context, sync block, PM buffers (rawtri's order), then 6.34 unmap of both texture-state
  pages, 6.32 unreserve, unref of the two PMRs, all other buffers, heaps, memory context, disconnect; each call printed
  (`CLEAN name g.f -> ok|ERROR`, `CLEANUP done, N errors`). 6.34 {reservation u64, page index u32, count u32} and 6.32
  {reservation u64} are **[guess]** layouts (DDK bridge order; no vendor capture calls them): an ERROR on those two lines
  alone is a bridge refusal, not a GPU event; it is not a stop by itself (written before any run).
- **o2 vs o3, call by call** [meas, `SP/rawtex/runs`]: identical sequence and results up to the kick; the logs carry no
  handles or sync values (all from fresh processes, same order). Differences: o3 has the 3 set records; o3's TA fence
  792 us (o1/o2: 14 us) while its kick call took 1041 us against o2's 3096 us; then the empty target.
- **What --set changes** [meas, code]: 14 words, of which 12 are same-value writes (image entry, sampler entry) and 2
  are the coordinate floats at 0x8000376100 (DMA'd by the per-draw PDS block, `00376100 00000080 1000c003`). No page flag,
  mapping or allocation changes; no cache operation in either run (rawtri/rawtex never clean caches: they rely on the
  mapping attributes, as every passing run did). One ordering difference: the texture-state page writes happen after the
  6.33 map in o3 (before it in o2), same values.
- **Two explanations left**: (A) o2's uncleaned exit 1 s earlier left the firmware busy releasing its context
  (TA fence 50x slower in o3 points to the geometry side, which the coordinates do not touch) [guess]; (B) something in
  the --set path (post-map writes to the texture-state page, or the coordinate change itself) [guess; a wrong coordinate
  alone should still give the clear colour].
- **Run plan** (needs the coordinator's go; all dry-loaded with the new rawtex, CLEANUP 0 errors in dry runs):
| # | Run | Expected | Separates |
|---|---|---|---|
| p1 | k02rep, new rawtex (with clean-up) | 93333845, CLEANUP lines printed | clean-up works on the phone |
| p2 | k02rep again, straight after p1 | 93333845 | back-to-back runs after a clean exit |
| p3 | own_same.set (same-value writes only, incl. coordinates) | 93333845 | --set path / post-map page writes (B) |
| p4 | own_img.set | ff597050, b1d790c5 | coordinate change itself; if p1-p3 pass and p4 fails: B, coordinates |
| p5 | own_clamp.set | ff5e5070, ff08d545 | sampler field (address mode) |
| p6 | pmrep `--tol 1` | ff602010 | blended replay |
| p7 | pm_own.set `--tol 1` | ffb04020 (B 0xaf/0xb0) | our texels under premultiplied blend |
If p1 and p2 pass and p4 passes, o3 was explanation A.
- **Change (coordinator, before any run):** no guessed packets go to the kernel driver. rawtex no longer sends 6.34/6.32;
  the reservation, its two 'image_state' PMRs, heap 12 and the memory context are left to the disconnect/close (as the
  vendor does). Everything else keeps rawtri's clean-up order. Dry loads p1-p7 redone: 0 packets 6.32/6.34, CLEANUP 0 errors.

### 13.11 p1 failed like o3: the cause is the CPU cache of the texture-state pages (offline, 2026-12-17)
p1 (06:55, same input as the passing o2, new rawtex with clean-up) gave the same empty target (hash bcc31dc5) with a slow
TA fence (861 us; o2 14 us), fast 3D, no fault, clean-up 0 errors: STOP. No other phone job ran at 06:15:41 or 06:55:38
in any runs.txt. So o3 was not --set, the coordinates or the missing clean-up: the failure is not deterministic.
- **Memory flags** (PMR flag bits 11-13 = CPU cache mode, MEMSHARE-NOTES): every prepared buffer, the target and all hidden
  buffers are 0x...333/0x33/0x331/0x103: CPU mode 0 = **uncached write-combined**. Only the two texture-state PMRs are
  **0x1833: CPU_CACHE_INCOHERENT (3 << 11)** [meas from the flags; the vendor allocates them so]. rawtex writes the
  image and sampler entries through that cached mapping and made **no cache clean** (no 13.1 at all; neither does rawtri).
  The GPU is not IO-coherent on this phone (MEMSHARE: wrap-fill-noinv, 992 of 1024 words stale). So the GPU reads
  whatever of the two pages has been written back by eviction: sometimes all (o2), sometimes not (o3, p1).
- **Why rawtri --nocopy never showed it**: rawtri maps 0xf000010000 as its own Z|0x333 (uncached WC, zero-filled) buffer
  and does not map 0xf04000f000 at all; nothing it writes is CPU-cached.
- **Stale target read (the coordinator's first candidate) refuted for the read side**: the target is 0x80000333 = WC,
  CPU reads go to memory. rawtex now reads it twice (before and after a 13.1 op 2 on its range) and prints both;
  `TARGET READS agree|DIFFER`. Stale *inputs* explain it: the texture-state entries (image, samplers incl. the driver
  sampler 0xf04000fff0 and the +0 entry at 0xf000010000) are what the per-tile programs read; how a missing state stops
  even the clear store is [inf, not shown]. The slower TA fence in both failures is not explained by this [open].
  Vendor: no 13.x call in k02L; it presumably cleans with user-mode cache instructions (not visible in the log) [guess].
- **Fix in rawtex**: after filling each texture-state page and after `--set`, 13.1 CACHEOPEXEC op 1 (clean) on the whole
  page {CPU address, offset 0, size 0x1000, PMR, op}; layout and op values as measured by memprobe wrap-fill (not guessed).
  Logged from now on: flags and CPU cache mode of every buffer, PMR handles and CPU addresses of the texture-state pages,
  sync block, firmware sync address, TA +0xa0, render context and HWRT handles; the CACHE results.
- **Run plan to confirm (q1-q7, `SP/rawtex/qbatch.sh`, phonelock.sh take/release rawtex)**: q1-q3 k02rep three times
  (same input that failed in p1; with the clean all three must pass, 93333845, CACHE ok, READS agree); then q4 own_img
  (ff597050), q5 clamp (ff5e5070), q6 pmrep (ff602010 ±1), q7 pm_own (ffb04020 ±1). Evidence against the cause would be
  a q1-q3 failure with the cleans reported ok. All dry-loaded.

### 13.12 q1-q7 (2026-12-17 18:32-18:33, phone on AC power, phonelock.sh; logs `SP/rawtex/runs/q*`)
All 7 PASS, every hash exactly as frozen before the runs; both target reads agree in every run (no stale CPU view);
every 13.1 clean ok; clean-up 0 errors; fault address 0, device status 1, uptime monotonic.
| Run | Picture | Hash | Fences after kick / total |
|---|---|---|---|
| q1 k02rep (input that failed in p1) | ff4e5030 | 93333845 | 1984 us / 5561 us |
| q2 k02rep | ff4e5030 | 93333845 | 1112 / 4416 |
| q3 own_same (same-value --set) | ff4e5030 | 93333845 | 1193 / 4453 |
| q4 own_img: our image + sampler words, coordinates to texel (2,3) | ff597050 | b1d790c5 | 1041 / 4558 |
| q5 own_clamp: our sampler with U clamp-to-edge, u = 1.375 | ff5e5070 (texel (3,2)) | ff08d545 | 967 / 4652 |
| q6 pmrep: premultiplied blended replay | ff602010 | 51233bc5 | 1100 / 4143 |
| q7 pm_own: our image/sampler words, our texels 0x40804020, premultiplied over ff400000 | ffb04020 (B 0xb0) | 9f40bdc5 | 1063 / 4627 |
[meas] With the texture-state pages cleaned (13.1 op 1) the textured draw is repeatable (3 of 3 on the input that failed
twice without the clean): the cause of o3/p1 was the CPU-cached, uncleaned texture-state pages (13.11), now [meas] by
the change of outcome, not by a direct look at the stale lines. Our image entry, our sampler entry (address mode field
changes the picture as computed) and premultiplied blending of our own texels work without the vendor libraries.
TA fences are ~1 ms now (14 us in o1/o2): within the limits, cause not known [open].

### 13.13 Textures in the Rust driver; guest memory; what the M0 apps use (2026-12-17)

- `smelt-kmd::TextureStateHeap`: 6.31 reservation, two 0x1833 PMRs, 6.33 at pages 0x3ffff and 0 (rawtex order); every
  `write` cleans the whole page with 13.1 op 1, so no caller can forget it (o3/p1 cause, 13.12). No 6.34/6.32: the
  reservation, PMRs and heap 12 stay to the disconnect (MemContext keeps heap 12 and the context). Test: tests/texheap.rs.
- `smelt-cmd::texstate`: image and sampler builders (texstate.py rules), formats by name (rgba8 bgra8 r8 rgba16f r32f
  astc; others refused with their name), optimal >= 8x8 refused (form not decoded), allocator (images from 0x1002,
  samplers down from 0x04000ffe). tests/texstate.rs: **66 image and 70 sampler entries of cap6/cap9/cap9base equal word
  for word** (fixture `texstate.py texfix`, SMELT_TEXFIX, scratchpad only). cap4 has no app config lines usable by the
  fixture and is not in it (its entries are covered by check6 in texstate.py).
- Guest memory: `guest_linear_image` = a wrapped memfd (22.0, flags 0x1833, MEMSHARE-NOTES 6) as a linear sampled
  image. Limits: page-aligned whole-page wrap; pitch a multiple of the texel size, >= one row, <= 2^18 texels; image
  inside the range; one level; uncompressed. CPU writes need 13.1 op 1 afterwards.
- rawtex `--guest VA`: the prepared texture buffer becomes a memfd, wrapped and mapped at the same VA (image entry
  unchanged). Phone runs g1-g3 (18:49): 3 of 3 PASS, same hashes as the PMR-backed q1, q4, q7 (PHONE-RUNS).
- M0 census (~/idroid-m0/run1, counts only): formats RGBA16F 6892, BGRA8 3187, R16F 1720, R8 795, R32F 563, RG16F 450,
  RGBA8 433, A8 335, RG32F 215, RG8 192, D32S8 169, R8Uint 135, ASTC_4x4 43, three unknown codes. Covered by our
  rules: RGBA16F, BGRA8, R8, R32F, RGBA8 (about 79 % of textures); not captured: R16F, RG16F, A8, RG32F, RG8, R8Uint,
  D32S8. Samplers: 24 distinct, no mip filter, anisotropy 1, 4 unnormalised, address repeat 16 / clamp 8 - all inside
  the sampler rule. Mipmaps nearly absent (7 mipmap generations); 4835 buffer-backed (linear) textures plus
  newLinearTexture. The census has no texture types, mip counts or per-draw bindings.
- So: linear single-level textures wrap directly. Mipmapped textures: wrap level 0 only, or copy into a GPU-owned
  optimal image (not built). ASTC (43, linear form not captured): must be copied/kept as an optimal image, or decoded
  on the CPU to RGBA8 - low priority.

### 13.14 k03 base and phone_tex (2026-12-17 19:04)
- k03base (SP/k03base, gencap25.py --k03, fulllog): k03L PASS (linear 32x32 target, uv varying, nearest, clamp, 4x4
  linear RGBA8, each texel an 8x8 block), k03L_rgba PASS (optimal target). k03L_lin not drawn: linearTilingFeatures of
  RGBA8 lack SAMPLED_IMAGE_FILTER_LINEAR (0x1000) - a Vulkan format flag, no hardware evidence either way. k03L_lino
  (linear filter over an OPTIMAL texture) ran; its picture is not in the dump (only 8 BAD lines).
- k03L's per-pixel program is `a011804c b388303e 800101dc 0000029c 80040000 8012686a 8000031c` at 0xe000249600 =
  pvrtex::program(plain varying form) word for word; image entry 0xf000010020 = linear 4x4 at 0x8000370000, pitch 16;
  sampler 0xf04000ffe0 = `fff 124000 2 0` = texstate sampler(clamp) word for word.
- Inputs: `tools/mkk03.py` (rawtex inputs from a fulllog .map.ta3d capture), `tools/mkphonetex.py` (vendor and own
  per-pixel maps, own texels distinct and not equal under U/V swap, flips or a wrong pitch). rawtex `--map FILE`
  (expected word per pixel) and a 0x1000-byte target when a buffer follows it. ptrcheck ok; dry loads clean.
- Bilinear (t3, prepared only): pixel centres fall on 1/8-texel steps, so exact weights; tolerance 1 = rounding of the
  result only (the hardware's filter precision is not measured).

## 2026-12-18 optimal textures are FBC-compressed (capmix3, offline)
See DRAWS-NOTES "capmix3 decode": descriptors decoded (`texstate::optimal_fbc_image`), texel memory compressed
(header byte per 8x8 block, then blocks), compression not decoded; upload refused.

## 2026-12-18 capfbc decode (offline; staging -> optimal copy, uncompressed optimal)
- **Upload = the readback copy reversed** [meas, 6 va.pre + 5 logs]: 137.4 command identical to `build::tdm` (zero page,
  0x20 0x20, stream+0x80, `080c0001 00010010 00010000`). Stream +0 `04000000 | source state index` (0x1100), DMA'd by PDS
  data 0xda0001f080 (`<stream base> 90000001`); programs +0xb4/+0xb8/+0xc0 = 0x1f000/0x1f100/0x1f080 (vendor, caller input;
  USC at program+0 `5ce8` BGRA8, `5f7f` RGBA16F). Stream +0x84 = log2 << 29 | log2 << 24 | 0x6d2100 | bit 15 (BGRA8) | bit 3
  (FBC dest): 3/4/5 for 8/16/32, square only (which field is W open). +0x8c/+0xac H-1, +0x90/+0x98/+0xb0 W-1 (as readback),
  +0x9c/+0xa0: FBC dest `10000000` / `0016a000` (RGBA16F `0011a000`) with the VA in FBCDC entry 1 (= optimal_fbc_image's
  table entry; RGBA16F word 1 `8a041c00`); plain dest VA lo / `00168000 | VA hi`.
- Source = linear image state at 0xf040000000 + 16*index, the copy-source form (`000c0b64` BGRA8, `00118364` RGBA16F,
  (W-1)<<27, (H-1)<<10, staging VA, 0x40000000 | (W-1)<<14 | VA hi (pitch = W texels), +0x10 0x100/0x200, sampler
  `fff 24000`). `smelt_cmd::upload::{upload, tdm_command}`; test tests/upload.rs `capfbc_upload_words` (6 captures, all
  words). Format words per format are constants (2 formats). GPU compresses itself: no CPU FBC encoder needed.
- **u_nocomp (image compression control DISABLED) and u_mutable (MUTABLE_FORMAT)**: plain twiddled texels, no FBC (image
  +0x1c 0, +8 = VA 0x8000370000, no FBCDC entry). Order = Morton, x in bit 0, y in bit 1: all 256 texels of 16x16 idx
  (`upload::twiddle_index`, test `capfbc_plain_twiddle`). The vendor still fills it with the same transfer (bit 3 off).
  So an uncompressed optimal texture can be CPU-written twiddled (16x16 measured) or GPU-copied.
- **u_storage refused by the driver**: BGRA8 optimal lacks STORAGE_IMAGE (features 0xdd81, needed 0x2) - no capture.

## 2026-12-18 captw: twiddle order, all shapes (offline)
- Uncompressed optimal textures (image +0x1c bit 17 clear), texel memory = exactly w*h texels, no padding or stride, at the image-state VA. Descriptor
  size fields as the copy-source form: W-1 = word0>>27 | (word1&0x3ff)<<5, H-1 = word1>>10 (all 8 captures; no size-field difference).
- Order [meas, every texel of BGRA8 8x8 16x8 8x16 32x16 64x16 32x32 64x64, RGBA16F 16x16 (8 bytes/texel, same order), + capfbc 16x16]:
  Morton with x in bit 0, y in bit 1 for the low m = min(log2 w, log2 h) bit pairs; the remaining high bits of the longer side
  (x for wide, y for tall) sit above, in order: 64x16 x bit 4,5 -> index bits 8,9; 8x16 y bit 3 -> bit 6. i.e. rows of Z-blocks of
  min x min texels, laid along the long side. `upload::twiddle_index` covers power-of-two sides 8..=64 (smaller/bigger unmeasured: refused).
  Test `captw_twiddle_all_shapes` (reads $PVRSP, skips if absent).

## 2026-12-18 upload: non-square sizes (offline, captw va.pre transfer streams)
- captw's plain-destination copies (8 shapes) give the size fields [meas 16x8 8x16 32x16 64x16 + squares 8/16/32/64]:
  stream +0x84 bits 24-28 = log2 W (3,4,5,6), bits 29-31 = log2 H (3,4,5,6); +0x8c = H-1, +0x90/+0x98/+0xac = W-1, +0xb0 = H-1
  (the capfbc note's "+0x8c/+0xac H-1" was a square-only reading). Source state as before ((W-1) split over words 0/1, pitch = W).
- `upload::upload` now accepts plain BGRA8 power-of-two sides 8..=64 any aspect and plain RGBA16F 16x16; test `captw_upload_words`
  (all words, 8 captures). FBC stays square (BGRA8 8/16/32, RGBA16F 16): FBCDC entry 1 word 1 bit 31 (clear 8, set 16/32 -
  W, H or area?) has no non-square value -> named refusal. Batch $PVRSP/capfbc2 prepared, NOT run (8 va jobs, BGRA8 16x8 8x16
  32x16 16x32 64x16 16x64 64x64, RGBA16F 32x16; generator pvr/tools/gencapfbc2.py; runcap --list 0 problems).

## 2026-12-18 capfbc2: FBC upload non-square (offline, 8 va.pre, all PASS)
- FBC-destination copies BGRA8 16x8 8x16 32x16 16x32 64x16 16x64 64x64, RGBA16F 32x16: stream and source state are the
  captw plain words with bit 3 + the FBC dest words (`10000000` / `0016a000`, RGBA16F `0011a000`); no other word changes.
- FBCDC entry 1 word 1 bit 31 [10 shapes, capfbc + capfbc2]: clear 8x8 16x8 8x16, set 16x16 32x16 16x32 64x16 16x64 32x32
  64x64 (RGBA16F 16x16, 32x16 set). Not W (16x8 clear), not H (8x16 clear). min(W,H) > 8 and W*H > 128 both fit every
  capture (they differ only at one side 8, other >= 32, e.g. 32x8: not captured) -> code uses min > 8 and REFUSES those shapes.
- `upload::upload` FBC: BGRA8 power-of-two 8..=64 minus {one side 8, other >= 32}; RGBA16F 16x16, 32x16. Test
  tests/upload.rs `capfbc2_upload_words` (all words incl. FBCDC entry 1, 8 captures).

## 2026-12-18 capa8: A8Unorm sampling (offline, 6 va, 3 PASS + 3 NOCHECK)
- 6 optimal A8 (`VK_FORMAT_R8_UNORM` + swizzle `000r`) captures at 16x16, 64x32, 333x179 x {nearest, linear} (`gencapa8.py`).
- Compared with `cap6` (`f02_r8`, `f03_a8`), `capst` (`a_a8_lin`, `a_a8_opt`), and `captw`: A8 uses the same hardware format
  code (`0x00`) and word 4 (`0x100`) as R8; only the swizzle field at +0 bits 3-14 changes from `[R,0,0,1]` (`0x0b60`) to
  `[0,0,0,R]` (`0x5b40`). All 6 image entries match `texstate.py check6` (36/36 built words) and samplers match 24/24
  (nearest `0x0`, linear `0x500`).
- Optimal >= 8x8 A8 is FBC-compressed (`+8=0x10000000`, `+0xc=0x40002000`, `+0x1c=0x20000`; FBCDC entry 1 word 1 `0x0a000000`
  in all 7 A8 optimal runs, word 0 low bits `1` at 16x16/64x32 and `2` at 333x179 — 2 values only, not decoded).
- `smelt_cmd::texstate::Format::A8` added (`code=0x00`, channel map `[5,5,5,0]`, `w4=0x100`, `bpp=1`); optimal >= 8x8 A8
  remains refused by name (`tests/texstate.rs` `a8_captured_words_and_refusals`).
