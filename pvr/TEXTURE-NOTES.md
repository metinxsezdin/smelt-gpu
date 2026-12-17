# Textures, blending, scissor, several draws, vertex formats: capture batch 4 (plan, not run)

Status 2026-12-17: **prepared offline, nothing run.** No phone, no adb. Labels as elsewhere: **[meas]** seen in a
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
