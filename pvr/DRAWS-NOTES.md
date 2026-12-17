# Several draws, indexed draws, scissor per draw: our own inputs (2026-12-17, offline; phone runs on hold)

Tool: `pvr/tools/mkdraws.py` (on top of `mkown.py --linear`, linear 32x32 target, no copy job, run with `--nocopy`).
Inputs and expected pictures: scratchpad `draws/<set>/` (tri.cmd, tri_va.bin, labels.txt, expect.txt); vendor data,
not in git. Labels: **[meas]** read from captures, **[fit]** rule read off some captures, **[test]** rule right on
held-out captures, **[guess]** no capture shows it. **Nothing here has run on the phone** (coordinator hold after a
6.1 ms fence in another agent's own draw).

## 1. Checks [meas]
- `mkdraws.py check SP/cap4/out`: every draw-dependent object rebuilt from our rules, operands taken from the capture
  only for push-constant/colour values and the vendor's index-buffer VA. **Fit c00, md00, md02: 389/389 words;
  held-out md03, md06, sc00, sc01, sc02, sc03: 722/722 words.** Covers the VDM stream (+4 trailing zeros), PDS data
  area (vs, per-draw fs/sh, render, bg, eot), literal copies, per-draw 2-word states, draw/index records, tails, term
  block, state record words 0 and 2.
- A one-draw set built by mkdraws is **byte-identical** to `mkown/lin` (tri.cmd and tri_va.bin; the input that passed
  on the phone, hash fff157c5).
- Every set loads with `gfxown/bin/new_host --dry --kick c3965a21 0 --nocopy`: 31 prepared buffers, DONE, 327 packets
  (same as the control) — `SP/draws/dry.txt`.

## 2. Rules for the command builder
Addresses: CONSTS = 0x8000375000 (constants buffer), PDS data = 0xda0001f000, stream 0xeb00002000, GEN = 0x8000000000.
1. **Constants per draw** [fit c00/md00, test md06]: draw 0: push block at CONSTS (vertex push constants at +0, the
   fragment colour at +0x20; 0x100 reserved), literal block `55555556 3f000000 3f800000 6` at +0x100, PPP state at
   +0x110 (header 0x00ff0d87, 0x5c bytes). Draw k > 0 starts at the previous draw's tail + 0x10 with the same shape:
   push block (0x100), its own literal copy (+0x100), a **2-word state {0x80, fs PDS data offset}** at +0x110 (same
   pipeline: only pds_state_ptr1 [meas md00]).
2. **Records** (texstate.draw_objects) [fit md02, test md03]: rec = state + pad16(state bytes). Non-indexed: draw record
   {count, instances, firstVertex, 0}, tail = rec + 0x10. Indexed: index record {VA lo, VA hi, (firstIndex + count) x
   index size, 1 if 32-bit} at rec, draw record {count, 1, firstIndex, 0} at rec + 0x10, tail = rec + 0x30.
   Tail block: `0 10000000 0 0` non-indexed, `0 0 4 20000000` indexed [copied, meaning unk].
3. **Term** = last tail + 0x10: `02000000 tiles 0 0 | 400 w5 0 0 | 0 0 1 0 | clear 0 0 0 | eot_word`; bg data source
   = term + 0x30, eot = term + 0x40 [meas]. **w5 = (eot PDS data offset - 0x1f000) / 8 - 1** [fit: 0x11 one draw,
   0x1b two draws, md02/md03 0x11 with an indexed draw]. For our layouts this equals 0x11 + 10 x (draws - 1), so a
   draw-count rule fits equally; a set with unequal PDS blocks per draw would separate them [unk].
4. **State record** 0x8000020d80: word 0 = (term + 0x10) >> 3, word 2 = lo(term + 0x20) [meas c00/md00].
5. **PDS data** [fit c00/md00]: vs block (shared by all draws, 0x20), then per draw fs block (DOUTD colour, 0x20) and
   sh block (DOUTD push 7 words + literals, 0x30), then render / bg / eot (0x10 each); 3D +0x54 / +0x1d0 / +0x1e8 =
   their offsets. Program code is shared (vs 0x1da8, sh 0x1db0, fs via the 0xd1 entry).
6. **Stream** (texstate.stream) [fit c00/md00/md02, test md03/md06/sc*]: draw 0 long form with scissor and
   `09000000 W<<16 H<<16 1`; draw k short form `08000000 04800000 shcode shsize shdata 0 st>>2 stw` (stw =
   0x01000020 | state bytes << 12 = 0x01008020 for the 2-word state); every draw then the vertex block and the
   `06000000` record block; end = term >> 2, `0100c020 0 0`.
7. **Scissor for draw k > 0** [guess]: no capture changes the scissor between draws (captri sets it once). mkdraws
   repeats the draw-0 long form for that draw (sh block, 0, `09000000 x0|x1<<16 y0|y1<<16 1`, `09000000 W H 1`,
   `08000000 3 0a000000 st stw`). Set `sc` tests it; it is the least certain stream in this file.
8. **Viewport other than the whole target: not decoded.** All captures use the full viewport; the 6-word viewport item
   at CONSTS+0x130 reads 16 16 16 16 0 1.0 (Mesa order a0 m0 a1 m1 a2 m2 would fit, [guess]); a per-draw viewport would
   also need a state header with that item. Not built.
9. vertexOffset of indexed draws: not modelled (always 0); draw record word 3 is the candidate [unk].

## 3. Sets and expected pictures (computed before any run; `expect.txt`, PX lines per predicted pixel)
Draw 0 is always rawtri's baseline triangle (rawtri checks and rewrites its push constants; colour c3965a21).
Colours: G ff00ff00, B ffff0000, Y ff00ffff. Edge pixel = centre within 1/32 px of an edge: not predicted.
Later draws overwrite earlier ones (md06 [meas]). All predicted pixels are exact words; nothing above TGT 3ff.

| Run | Set | Content | Edges | Hash (if no edges) |
|---|---|---|---|---|
| 0 | `mkown/lin` | control | 0 | fff157c5 |
| 1 | d2 | baseline + green triangle top-left | 2 | n/a |
| 2 | d4 | + blue top-right, yellow over the baseline's bottom (overwrite order) | 4 | n/a |
| 3 | i16 | one indexed draw, 16-bit indices 2 1 0 (md02 form) | 0 | fff157c5 |
| 4 | i32f | 32-bit: draw 0 indices 2 1 0; draw 1 firstIndex 3 of 2 1 0 5 4 3, n = 2 (lower band) | 2 | n/a |
| 5 | sc | draw 0 scissor 8,12,16,8; draw 1 big green triangle, own scissor 2,2,6,20 (guess form) | 0 | 9e1abb45 |
| 6 | all | draw 0 scissor 4,4,24,24; draw 1 firstVertex 3 non-indexed n = 2; draw 2 16-bit firstIndex 3; draw 3 32-bit + own scissor | 0 | A 4f9ff393 / B 03003143 |

`all` has two pre-registered pictures: A = gl_VertexIndex includes firstVertex (Vulkan rule, [inf]), B = it does not.
Either tells which; anything else is unexpected. Risk order (my judgement): 0 < 1, 2, 3 (forms seen in captures) < 4
(firstIndex in a mixed layout) < 5, 6 (per-draw scissor form [guess]); runs 5-6 are medium.
Check after a run: `mkdraws.py verify SP/draws/<set> LOG` (counts bad predicted pixels and words above 3ff).

## 4. Open
- Per-draw scissor stream form, term w5 rule, vertexOffset, viewport item order and per-draw viewport, index record word
  2 = used range or buffer size (our buffers hold exactly first + count indices, so both readings agree).
- Mixed pipelines per draw (bl04 form) not built here.
