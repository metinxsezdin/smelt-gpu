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
   = term + 0x30, eot = term + 0x40 [meas]. **w5 = (byte offset of the term word in the VDM stream) / 8 + 1**
   [meas 219/219 existing captures, section 5]; the earlier PDS-offset rule was wrong (md01, md05, bl04, t07).
4. **State record** 0x8000020d80: word 0 = (term + 0x10) >> 3, word 2 = lo(term + 0x20) [meas c00/md00].
5. **PDS data** [fit c00/md00]: vs block (shared by all draws, 0x20), then per draw fs block (DOUTD colour, 0x20) and
   sh block (DOUTD push 7 words + literals, 0x30), then render / bg / eot (0x10 each); 3D +0x54 / +0x1d0 / +0x1e8 =
   their offsets. Program code is shared (vs 0x1da8, sh 0x1db0, fs via the 0xd1 entry).
6. **Stream** (texstate.stream) [fit c00/md00/md02, test md03/md06/sc*]: draw 0 long form with scissor and
   `09000000 W<<16 H<<16 1`; draw k short form `08000000 04800000 shcode shsize shdata 0 st>>2 stw` (stw =
   0x01000020 | state bytes << 12 = 0x01008020 for the 2-word state); every draw then the vertex block and the
   `06000000` record block; end = term >> 2, `0100c020 0 0`.
7. **Scissor / viewport between draws** [cap11 fit s1-s3 v3, test s4 s5 v5 v6]: draw 0's two `09000000 X Y 1` blocks are
   the scissor rectangle and the viewport rectangle (X = x0 | x1 << 16, Y = y0 | y1 << 16, exclusive). A later draw
   that changes either: `08000000 04800000 shcode shsize shdata 0 F`, then one `09000000 X Y n` block per changed
   rectangle (scissor first, then viewport; n = 2 on the last block, 1 before it), then `0a000000 st>>2 stw`
   (no `08000000 3`). F = 1 when the first block is the viewport (viewport-only change), else 0. Unchanged draws keep
   the short form; the state persists (s4).
8. **Viewport** [cap11 fit v1 v2 v3, test v4 v5 v6]: PPP item (draw 0 state +0x20, CONSTS+0x130) = {x + w/2, w/2,
   y + h/2, h/2, 0, 1.0}. A later draw that changes it gets state header 0x880 = {0x880, fs offset, the 6 words}
   (0x20 bytes, stw 0x01020020), records at st + 0x20. Pixels outside the viewport rectangle are clipped (v5).
9. **vertexOffset** = draw record word 3, two's complement [cap11 o1-o4, x3]. **Index record word 2 = (firstIndex +
   count) x size, the used range**, not the buffer size [cap11 x1-x3].
10. **Vertex ids** [meas, own runs i32f, vo, all]: gl_VertexIndex = firstVertex + i for non-indexed draws (set `all`
   drew picture A), index + vertexOffset for indexed draws; firstIndex selects the indices.
11. **Persistence** [cap11 s4, own run all]: scissor and viewport stay in force for later draws until changed; a draw that
   changes neither uses the short form.
12. **3D command** [meas md00 layout, own runs]: 3D +0x54 / +0x1d0 / +0x1e8 = render / bg / eot PDS data offsets (they
   move to the end of the per-draw blocks). Nothing else in TA/3D changes with the draw count in our runs.

Implementation: `smelt/smelt-cmd/src/draws.rs` (`draws::layout(&[DrawIn], &Programs) -> DrawsOut`: stream, objects,
3D offsets, term, state-record words). Test `smelt-cmd/tests/draws.rs` with `SMELT_CMD_DATA=SP`: cap4 fit 3/3
(391/391 words), held-out 6/6 (724/724); cap11 fit 10/10 (1388/1388), held-out 8/8 (1462/1462). Python twin:
`pvr/tools/mkdraws.py` (`check`, `check11`).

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

## 5. Capture batch cap11 (2026-12-17, 18 vendor captures, `SP/cap11`, captri = `pvr/captri11.c`)
Predictions frozen in `SP/cap11/pred.txt` before the run. Item 2 (term word 5) needed no run: the existing 219
captures fit the stream-offset rule and break both the PDS-offset and the draw-count rule (v08/o01 0xe, i03 0x22).
All 18 ran (05:58, no stop); 17 PASS, v5_vp3 FAIL = captri's own check does not clip to the viewport (data, not a stop).
Score of the predictions: P1 (draw-0 long form repeated) **wrong**, alternative form decoded (rule 7); P2 viewport item
order **right**, second `09000000` block = viewport rectangle **right**, header 0x880 **right**; P3 used range **right**;
P4 vertexOffset in draw record word 3 **right**. `mkdraws.py check11 SP/cap11/out`: **fit 10/10 captures, 1376/1376
words; held-out 8/8, 1434/1434** (vb runs o1/o2: records only).

## 6. Own runs (2026-12-17, `SP/draws/runs`, `rawtri --kick c3965a21 0 --nocopy`, iOS off each time)
| Run | Set | TA / 3D fence | Result |
|---|---|---|---|
| 1 | ctl (mkown/lin) | 905 / 12 us | PASS, fff157c5, 1024/1024 |
| 2 | d2 | 1032 / 20 us | PASS, 1022 predicted pixels right (2 edges), hash 9a9f9660 |
| 3 | d4 | 674 / 8 us | PASS, 1020/1020, hash 7b4a0d82 |
| 4 | i16 | 494 / 7 us | PASS, fff157c5 as predicted |
| 5 | i32f | 30 / 15 us | PASS, 1022/1022, hash 426df405 (firstIndex picks the lower band) |
| 6 | ctl again | 456 / 5 us | PASS, fff157c5 |
| 7 | vo (vertexOffset -3) | 1252 / 18 us | PASS, 1022/1022, hash 209cc530 |
| 8 | sc (scissor per draw) | 759 / 14 us | PASS, hash 9e1abb45 as predicted |
| 9 | vp (viewport per draw) | 468 / 4 us | PASS, 1008/1008, hash 32d3c575 |
| 10 | all | 1050 / 8 us | PASS, picture A, hash 5bcab737 as predicted (B: 7 bad) |
Runs 6-10 at 06:14 after the user cleared PHONE-STOP.
Fault 0x0, device status 1, uptime never back, nothing above TGT 3ff. **[meas]** several draws in one pass, 16/32-bit
index buffers and firstIndex work from our own submit. vo, sc, vp, all ran in a second group (runs 6-10).
Ready (expected pictures redone): vo (vertexOffset -3, 2 edges, low), sc (per-draw scissor, new form, hash 9e1abb45,
medium), vp (viewports changed per draw, 16 edges, medium), all (persistent scissor, firstVertex, both index sizes:
A 5bcab737 / B 27df5802, medium).

## 4. Open
- Settled by cap11 (section 5). Still open: word F's meaning beyond the 5 cases, the `08000000 3` word of draw 0,
  the tail blocks, whether gl_VertexIndex includes firstVertex for non-indexed draws (set `all` A/B).
- Mixed pipelines per draw (bl04 form) not built here.

## 7. Pipeline switches, vertex buffers per draw, many draws (2026-12-17; offline part done, cap17 prepared, not run)

### 7.1 From existing captures [meas bl04 (cap4), b03_pmtwo (cap6), md00/md01 (cap4)]
- **Pipeline switch** (bl04, b03: opaque pipeline then a blended one, same shaders source): the second pipeline brings its
  own copies of everything program-side: shared PDS code 0x1dd0 (draw 0: 0x1db0) in the sh block word, vertex PDS code
  0x1dc8 (0x1da8) in the vertex block, new USC entries (vertex 0x925c0, shared 0x92600, fragment 0x92640), its own 0xed
  entry 0xd2 = {0x1dd8, 0x1de, 0x10000101} next to 0xd1, and per draw a new **vs data block** (0x1f070) as well as
  fs (0x1f090; DOUTD ao 2 / `90004004`, USC hi word 0 for the float-output program) and sh (0x1f0b0) blocks. State of
  the switched draw: header 0x183 = {0x183, ISPCTL 0x20010000, ISPA (bit 25 = blend), fs offset, 0xed index}, 0x14
  bytes, stw 0x01014020; records at st + 0x20.
- **Vertex buffer draws** (md01, vb=1, same pipeline): every draw gets its own vs data block (fetch stride 8, buffer VA,
  size, control) even when the buffer is the same (0x1f000 and 0x1f070); non-vb draws share draw 0's vs block (md00).
  firstVertex is in the draw record (word 2), not in the fetch address.
- Not answerable from existing data: a different vertex or fragment *program*, switching back, other strides / two
  bindings per draw, more than 3 draws. That is cap17.

### 7.2 cap17 (prepared; `pvr/captri17.c`, `SP/cap17` 23 fit + `SP/cap17/blind` 12 blind, predictions frozen in
`SP/cap17/pred.txt`). Not run: PHONE-STOP from the rawtex agent (06:15) was present when the batch was ready. Run:
`ANDROID_SERIAL=172.19.5.82:5555 python3 pvr/sh/runcap.py SP/cap17 --phone /data/local/tmp/smeltcap17`, then the same for
`SP/cap17/blind` after the rules are frozen. Shaders: tri.vert/tri.frag (cap4 SPIR-V), trz.vert (z 0.25), swz.frag
(c.bgra), vb1.vert (vec2 binding 0), vb2.vert (+ float binding 1), compiled with the NDK glslc.

## 8. cap17 results (2026-12-17 18:26 fit 23/23 PASS, 18:34 blind 12/12 PASS; `SP/cap17`, rules frozen in `SP/cap17/rules_frozen.txt`)

Scoring the frozen rules R1-R8 against the 12 blind runs (scored once, `SP/cap17/blind/score.txt`): 10/12. Both misses were the
4 KiB stream padding (rule 15), which also showed in the fit runs and had been missed there. With rule 15 added afterwards: 12/12.
Predictions (pred.txt): Q1 and Q2 were wrong. A fragment-only or vertex-only change both give 0x181, not 0x183. Q3, Q4, Q6 and Q10 were right.
Q9 was half right: with samepush there is no push block, but the PDS blocks are still new.

Rules (implemented in `smelt-cmd/src/draws.rs` `layout_ext`; tests `smelt-cmd/tests/draws17.rs`):
11. A pipeline change at draw k gives a new vs/fs/sh PDS block and state {0x181, 0x20010000, fs off, 0xed idx} (0x10 bytes). A change in blending
    gives {0x183, 0x20010000, ISPA | blend<<25, fs off, ed} instead. A blending fragment block has DOUTD ao 2 and last word 0. If the pipeline is the same, the vs block is shared.
    The vendor allocates programs and 0xed entries in first-use order (0xd1 + p). The addresses depend on program size, so our driver chooses its own.
12. Vertex buffers: the vs block is {stride0, stride1, va0, size0, 0, 0x80000002, 7 | 2 bindings: ..., 2, 7, va1, size1, 0, 0x80004001, 0xd}
    followed by the usc word. It is 0x40/0x60 bytes, the size word is nb<<22 | words/4<<1, and there is one per draw. The sh block is {literals, 0x90004002, 0} and the literals are 3f000000 3f800000.
    size = bytes from the bind offset to the end of the buffer. The literal block belongs to the program (the z=0.25 vertex program has 3e800000).
13. samepush: no push block, so the literals sit at base and the state at base+0x10. fs points at the last colour.
14. Term: one {0x400+0x100c, units} pair for each 2 KiB chunk of the stream. A chunk that ends in padding stops at the padding; the last chunk goes up to the term word.
    The count word is at max(10, 4+2n+2); clear and eot follow at +2 and +6. bg/eot PDS and state record word 2 follow the count.
15. A stream block never crosses 4 KiB; zero words fill the gap.
16. A push block (0x100) never crosses 2 KiB, and neither does a PDS data block; each moves to the boundary.
200 and 300 draws use one stream with no link words. The vendor's state record moves 0x100 for each extra pipeline (seen up to 3).
Tests: fit 23/23 (35133/35133 words), held-out 12/12 (25609/25609). The held-out set did not stay clean for draws.rs: rule 16 (push-block form),
the size of the 0x183 state, and the term count/state-record form were fixed after b08/b10/b11 failures, so these held-out numbers are not blind.
Not yet done: mkdraws.py port of rules 11-16; own multi-pipeline runs (these need a second own program pair and an 0xed entry).
Own runs (18:50, `SP/pipes17d`, inputs from `mkdraws.py build2` = smelt-cmd `draws_objs` = `layout_ext`, so there is one implementation):
p0ctl (byte-identical to the d2 input that passed earlier), p1sw (draw 1 on pipeline 2: our fragment program with S of G0/G2
exchanged, 0xed entry 0xd2, state 0x181; R and B swapped as predicted), p2back (0, 1, 0), n40 and n200 (pipelines alternating;
2 KiB push moves, 4 KiB stream padding, 2/8-pair term). All 5 PASS, bad 0; fences 16-903 us. Before the runs the streams were
compared with cap17 f02/f05/f16/f22: the only differences were the constants base and the program addresses.
Fix found by that comparison: a pipeline change is any change of pipeline, not only of the PDS code words (draws.rs).

## 9. cap24: index buffers with offsets, per-draw scissor, 4 pipelines (2026-12-17 18:59-19:01; fit 8, blind 4, all PASS)
Predictions frozen in `SP/cap24/pred.txt`. P1-P4 came out right: the index VA is the buffer plus the bind offset; the scissor
form is as in rule 5; a scissor change together with a pipeline switch works; and the TA command at +0x18 points at the state
record, wherever it is. a08 had 4 pipelines and TA +0x18 = 0x8000372080, the f18 place, so the state record is just an
allocation the command names. Fit 7/7 (2256 words). Blind first score: 2/4. c03 and c04 (40 and 200 draws with scissors) did
not fit, and rules 14 and 15 were corrected on them, so the blind result is not blind. After the corrections all sets pass:
cap4, cap11, cap17 and cap24 (4/4, 16605 words).
- Rule 15 corrected: the vertex block (6 words), the draw block (0x00200080 + 5 words) and the 6-word sh header never cross
  a 2 KiB boundary of the stream; zero words fill the gap. The state and scissor words after the header may cross.
- Rule 14 corrected: a chunk that ends in padding stops at the padding, which is now tracked rather than seen as zeros. The
  count word is at 2n + 6, plus 2 when n is odd (minimum 10).
- The pipes17d own runs used the older 4 KiB form and passed; the 200-draw stream happened not to need the difference.
- Per-pass numbers from the M0 recording (shape B, 4402 passes): draws median 12 / 90 % 97 / max 188; pipelines 8/15/36;
  switches 8/85/169; scissor sets 3/11/29; every indexed draw is 16-bit with a nonzero offset; vertex buffer slots 3/4/4,
  1 buffer object; no inline constants (setVertexBytes/setFragmentBytes 0). Script: `SP/passstats/passstats.py` (counts only).

## State at handover 2026-12-17 (own textured inputs: frag_job, tex_job, constant block, ownjob.py)
Durable copies of the scratchpad folders named here: `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/<name>`
(vendor data: never into git). Code: `smelt/smelt-cmd/src/draws.rs`, `src/texjob.rs`, `examples/own_input.rs`,
`examples/tex_job.rs`, `examples/opt_score.rs`, `pvr/tools/ownjob.py`. Toolchain: `export PATH=$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH`, build in `smelt/`.

What works, and how it was checked:
- `draws::layout_prog_opt` (VDM stream, PDS data, literals, state, records, term) against one-draw vendor captures:
  84/84 captures, 6783/6783 words (`opt_score` over cap23, ci40, c23vs, cap24). Scissored captures are scored on the first
  draw only (a05_sc, a06_scsw hold two draws). Vertex headers: 4-10 and 12 outputs [meas].
- `draws::term_extent(w, h)` = (ceil(w/32)-1) << 18 | (ceil(h/32)-1), the term-block word 1: 150/150 sized captures,
  56 sizes from 32x32 to 2400x1080 [test]. A scissor on a target above 32x32 is refused (unmeasured).
- `draws::frag_job(FragJob)`: a textured fragment job from parameters (N literals, M contiguous uniform words, one
  texture + sampler descriptor and its first shared register, shared literals). Placement: uniforms at descriptor
  register + 7, literals at uniforms + M + 2; DMA order uniforms, literals, descriptor. Fit tap1/tap2, held out tap3,
  blurC, blurD, blurBL (27 literals, 7 uniforms from offset 8): all words right (`FROMPARAMS=1 opt_score ...`).
  The descriptor register is NOT a function of N (2, 4, 6 for N 3/6/9; 24 for N 27): it comes from the program.
  Fin form (no literals, no DOUTU, per-pixel program from the 0xed entry): 2 uniform words to sh 7 (bias) / 8 (h),
  descriptor to sh 0, everything else refused; fin_rgb and fin_a 86/86 words.
  Limits proven: 27 literals, 7 uniform words. Above that refused by name (a 13-tap blur with 39 literals included).
- `draws::commit_const_block(ConstBlock, bound)`: per-draw constant block (words F32 / HalfToF32 {binding, byte}),
  resolved at COMMIT from the draw's bound buffers into a fresh per-draw block; refuses unbound, GPU-writable,
  misaligned, out-of-range, more than 7 words. `half_to_f32` exact on all 65536 halves (unit tests). The compiler side
  is `varying::PixelProgram.block` (isel::BlockWord, same two forms); the mapping BlockWord -> ConstSrc belongs where
  both crates meet (platform), now wired in `platform/src/pvrtex.rs` (`const_src`/`const_block`, `commit_pixel_block`,
  and `fin_frag_job`).
- `texjob::tex_job`: a whole rawtex input from nothing through `assemble.rs` (no capture base patched). Against
  tap1, tap2, tap3, blurC: 0 differing words of everything the GPU reaches (gfxreach.py ranges), tri.cmd identical,
  strict ptrcheck ok. With our compiler's fin_rgb / fin_a programs (`--pix`): 1 reached word differs, the write word
  (ours 80126c6a, vendor 8013686a). Inputs of the check: `tj/` (bases, reach_*.txt, reachdiff.py).
  Measured constants without a rule: the driver's own sampler 0x04000fff {fe000fff, 0124801f}, colour target image
  state words 8-9 {0fff, 01024000}, state word 16 = vertex outputs - 4.
- Rawtex page flags: 0xda0001f000 and 0xf040011000 are written 0x333 (as in inputs that passed); `pageclass.py` checks.

Own inputs, all three run once on 2026-12-17 20:51 and right, 1024 of 1024 pixels (scripts written separately, each folder has README.txt, prediction.txt hashed
first, dry run with 0 clean-up errors, strict ptrcheck, pageclass):
- `finown/fin_rgb` and `finown/fin_a`: ours/ = our compiler's per-pixel program, own/ = vendor program words
  (fallback); bias 0, h 0.7193, own 4x4 texture (fin_a: texel (1,2) alpha 0x5c). Expect ff7a4c77 / 5c424242, tol 2.
- `fma2own`: vendor program with write word 805360ea, our two literals and texture. Expect d85b8895, tol 2.

How to make an own input (one call):
  python3 pvr/tools/ownjob.py OUT --base BASE --expect P --why "model" [--prog VA FILE] [--lit K hex,..] [--mem VA hex,..]
BASE = `python3 pvr/tools/mkk03.py CAPDIR NAME BASE <durable>/sz32` of a passing vendor capture. Texel i of the own
4x4 texture is at 0x8000370000 + 4 i (own_texels: R = 0x30 + 9((5i)%16), G = 0xf0 - 0x0f i, B = 0x11 (i+1), A = ff).
Needs `<durable>/n13chk/rawtex_host` (host build of rawtex for the dry run) and `<durable>/hmasm/a2` (pageclass ref).

Next steps:
1. Run finown/fin_rgb and fin_a (ours) on the phone with their guarded scripts; first phone test of our compiler's
   per-pixel program. Then let the platform map PixelProgram.block to ConstBlock and call frag_job (fin form).
2. A vendor capture with 39 literals (13-tap blur in the tap3 form, `textureLod(t, vec2(u.a.y*c + v0.x, ...))`,
   frozen prediction with gentex's nearest model) to lift the 27-literal limit; or pack the blur to 6 literals.
3. Vertex mask buffer at location 30 (float4, stride 16, per-vertex, entries lower::vertex_mask(i)) and per-instance
   attributes (passes::instance_attr): agreed interface, not implemented on the draw side.

## 2026-12-18: home-screen draw/pass state from Metal (smelt-cmd mtlstate.rs, offline)
Census of M0 run1 queue 33 (render server, all frames; counts are binds/calls): 151.7k pipeline binds, 17.5k passes.
- **Depth/stencil: 0 uses** (no setDepthStencilState, no depth/stencil pixel format in any pipeline). Nothing to do.
- **Viewport** 17.5k (once per pass), all integer, znear 0 / zfar 1 -> `viewport_from_metal` (rule 8). **Scissor** 37.8k
  -> `scissor_from_metal` (rules 5/7, cap24). Both inside the target or refused.
- **Samplers**: 3 objects, 32.9k binds: nearest clamp-to-edge (10.9k), linear clamp-to-edge (21.4k), nearest
  clamp-to-zero (0.4k); none mipmapped, lodMaxClamp FLT_MAX. `sampler_from_metal`: not mipmapped = the maxlod 0 / mip
  nearest form; clamp-to-zero = clamp to border, transparent black. Test: 61 captured cap6/cap9 sampler entries
  rebuilt word for word through the Metal path (SMELT_TEXFIX, skipped without it).
- **Textures** 112.9k binds: A8Unorm 44.7k (format not captured), RGBA16F/RGBA8/BGRA8 shared (linear) and private
  (optimal >= 8x8: form not decoded), R8 2.9k, ASTC 0.2k, RG8 0.3k (not captured), two unnamed formats 542/550.
- **Colour blend per attachment** (pipeline binds): premul over (One, 1-SA, add, mask 15) on c0 BGRA8 64.1k -> ISPA
  bit 25 (`Blend::PremulOver`); write mask 0 on c1/c2 in most pipelines -> dead output (`Blend::NoWrite`); refused:
  c2 R32F additive (One/One rgb, One/Zero alpha, mask R) 12.3k, R32F mask R without blend 12.3k, erase (Zero, 1-SA)
  0.16k, premul on c1 RGBA16F 0.45k.
Still open on the draw side: draws.rs refuses blending on draw 0 of a pass (state not modelled).
Captures one vendor batch would need (not prepared): (1) R32F target with write mask R, without and with additive
blend (One/One, One/Zero); (2) Zero/1-SA and two more factor pairs on BGRA8 (factor fields need >= 3 points); (3)
premul over on an RGBA16F target; (4) A8Unorm and RG8 sampled images; (5) optimal (twiddled) BGRA8/RGBA16F images
>= 8x8 at 3 sizes; (6) a blended first draw in a pass.

## 2026-12-18 (later): capst + capfmt decoded (offline; `SP/capst/out` textures with check=tex, `out.run1` the rest, `SP/capfmt/out`)
All 28 capst and 10 capfmt jobs PASS. Diffs with a word-diff of the `.va.ta3d` dumps; USC code words (0xe0...) set apart.
- **A8**: captured as R8 + view swizzle 000r; the entry rebuilds word for word (texstate.py check6, a_a8_lin) ->
  `mtlstate::texture_from_metal(1, swz)` = R8 with the swizzle composed (rgb -> 0, a -> r).
- **RG8**: +0 = `78038364` (lin) / `78038361` (opt): format field 0x07 **at bit 15** (bit 15 set; every earlier code was
  even, so the field starts at bit 15: texstate.rs codes now <<15), selects R,G,0,1, +0x10 = 0x200, 2 bytes/texel
  (pitch 0x20 -> `4003c080`). a_rg8_lin rebuilds; check6 capst 10/10, cap6/cap9 unchanged.
- **Optimal >= 8x8: still refused.** +8 = `10000000` in all 8 entries whatever the allocation (no VA in the entry),
  +0xc `40002000` / `4000a000` (2 values; set bit 15 iff the image is >= 1 KiB in all 8 + z04/x03, but 2 values),
  +0x1c 0x20000. Where the texels are is not in the entry. +0/+4 follow the plain rule.
- **c0 LOAD vs CLEAR** (32x32, 64x48, 780x1740): the same 18 words differ at every size: clear value -> `04001100`
  marker, second DMA word |4, target image entry + sampler copied to target state + 0x40 (as the multi-attachment
  load rule), and the background USC program at U_BG: 10 words of vendor code (load) instead of 5 (clear). Single
  attachment LOAD was silently built as CLEAR by `build_with_pass`; now refused (reload program not in fixed::NEEDED).
  3D words (+0x4c bit 6, ed) not in the va dump: not checked here.
- **Blend / write mask**: factor and mask pairs differ only in USC code words (e_m1 vs m1add 4, d_b3 vs d_b1 3,
  f_b4 vs b5 2, g_pm50 vs pm25 constants only). State side: ISPA bit 25 (consts + 0x118) is set for blending **and**
  for a partial write mask without blending (e_r32f_m1 `022e0f00`, m15 `002e0f00`). 8-bit blended draws: colour DMA
  `90004004` (ao 2), DOUTU hi 0, all tuples; erase (b7) reads alpha only: `0037502c 90002001` (1 word, ao 1).
  R32F: `90000001` in all four. 10-bit premul onto clear: `9000a004` (differs from 8-bit).
- **Blended first draw**: draws.rs writes ISPA | bit 25 at state0 + 8 (10 first-draw captures).
- **capfmt 10-bit targets**: A2B10G10R10 / A2R10G10B10 differ from each other exactly as RGBA8 / BGRA8 (selects,
  +0x10 0x100, 0xec word bit 18); format field 0x07, 0xec word bits 9-12 0xe00 (RGBA8 0xc00, R32F 0x1200).
  `mtlstate::target10_from_metal`, `blend_for_target10` (off, mask 0, premul over on c0). build.rs has no 10-bit
  target: the words are recorded, not built.
Accepted (`blend_for_attachment`, c0 of a one-target pass): (SA,1-SA,One,1-SA), (SrcColor,1-SrcColor,One,Zero),
(DstAlpha,Zero,One,Zero), premul on RGBA8/BGRA8/RGBA16F, R32F mask R or 15 without blend or One/One add.
Refused: any of these on c1/c2 (home screen: R32F add on c2, RGBA16F premul on c1 of a 3-target pass; captured on c0
only), erase (DMA form not built by draws.rs), uncaptured tuples. Tests: smelt-cmd tests/capst.rs (skips without PVRSP).

## 2026-12-18 (10-bit targets built, offline)
build.rs now builds A2B10G10R10 / A2R10G10B10 (`desc::Format::A2b10g10r10` / `A2r10g10b10`, 32x32 optimal only,
`check` refuses the rest): target state +0 / +0x10 and FBC entry +4 from `target10_from_metal`. New measurement in
the capfmt dumps: the **SPM buffer takes 8-byte pixels** for the 10-bit targets (SPM state `f8118361`, +0x10 0x200,
as RGBA16F 32x32; constants at 0x8000376000, one page after RGBA8) -> `Target::spm_bytes_per_pixel`. Test
smelt-cmd tests/capst.rs `capfmt_targets_built`: every built buffer block and USC bit patch against the 8 dumps;
format, SPM and PDS-address words all right; the rest differ only by the captri job's own inputs (constants, VDM,
state record, TDM stream, bg/eot PDS data) and identically for both formats. 3D +0xf8 format bit: not captured (va dumps only), so `check`
refuses a 10-bit build (force = comparisons only) until a log-mode capture measures it; no bit is set. Blend: `blend_for_target10` (premul over = Programmed). passes::AttFormat has no 10-bit
variant yet (store code unmeasured), so ios_pass c0 stays BGRA8. Mesa pbestate.xml PACKMODE (A2R10B10G10 0xc,
R10B10G10A2 0xd, U8U8U8U8 0) does not match the measured field (0xec bits 9-12: 6 RGBA8, 7 10-bit, 9 R32F): a
different word, captures decide.

## 2026-12-18 (c0 LOAD built, offline; capst `out.run1` c_ld_* vs c_clr_*, 32x32 / 64x48 / 780x1740)
- The 18 differing words, per size: consts+0x1c0 `04001100` (clear value's place), +0x1d0 `04001104`; target state
  +0x40..+0x64 = an exact copy of target state +0x00..+0x24 at every size (+0/+4 follow the size as the target entry:
  `f8060299 00007c00` / `f8060299 0000bc01` / `58060299 001b2c18`; +0xc `40002000`, +0x1c 0x20000; +8 VA 0, as the target
  entry); sampler words +0x20/+0x24 `00000fff 01024000` fixed (bit 24 set = Mesa non_normalized_coords, as expected).
  No PDS data word differs from the clear job: the reload reads through the same bg/eot PDS data.
- U_BG reload USC program: 10 words, **the same bytes in all 3** (no size/address in it). Role: samples the target via the
  +0x40 image/sampler entry and writes the tile (dis.py does not decode its ops). Vendor code: taken at run time only.
- `passes::build_load(d, geom, sync, reload)` = build + those words (+ 3D +0x4c/+0x50 bit 6 off, multi-attachment rule,
  not in the va dump). `build_with_pass` still refuses single LOAD and points there. Test capst_c0_load_built: reload read
  from each capture (asserted identical), 203 built words per size, diffs vs c_ld == diffs of the clear build vs c_clr
  (9 job-own words), all 3 sizes. Not run on the phone.

## 2026-12-18 (c0 LOAD wired into ios_pass, offline)
`passes::ios_pass_load(.., Option<&IosLoad>, force)` (ios_pass = None): emits the load marker, second DMA word | 4, target state copy at +0x40 and the reload program (Input) as blocks, equal to build_load's words (test `ios_pass_load_matches_build_load`). Refused unless `force` (tests only): 3D +0x4c/+0x50 bit 6 for a single-attachment load is not measured yet. `mtlstate::load_op_from_metal`: Load/Clear mapped, DontCare refused (not measured). The marker address (clear values - 0x10) and the |4 on the iOS second word follow the single-attachment layout; no iOS-pass load capture exists.

## capmix2 decode (2026-12-18, offline)
- 3D +0x4c/+0x50 bit 6 = some attachment CLEARs and is not memoryless (`passes::bit6_4c`): 128 log runs (cap19 ..
  capmix2), 0 misses. l_ld_32x32/64x48 0x47500, l_clr_* 0x47540, h_ld3_* (c0 LOAD, c1/c2 CLEAR in memory) 0x47540,
  cap19 B/C (c0 LOAD, others memoryless) 0x47500. The old "off with any LOAD" missed h_ld3. build_load: Measured.
- iOS 3-target c0 LOAD (h_ld3_* va, 32x32/64x48/128x96): clear values = 04001100 0 3c003404 0 (marker in c0's place,
  then c1/c2), next word 04001104. The old ios_pass_load put the marker at clear values - 0x10 (wrong for 3 targets);
  now c0 is a LOAD attachment and clear_setup/second_dma_word give both. `force` dropped (iOS layout: bit 6 off).
- 3D +0xf8 for 10-bit (l_fmt_*, log): A2R10G10B10 = BGRA8 word (bit 11), A2B10G10R10 = RGBA8 word (bit 17); the
  10-bit refusal at the 3D word is lifted (32x32 optimal FBC only, as before). Tests capst.rs capmix2_*.
- c1 RGBA16F premul over / c2 R32F One/One mask R in the 3-target pass (a_c1_pm0-2, a_c2_add0-2, 6/6 PASS): draw ISPA
  bit 25 in all six, blend in the compiled program -> `blend_for_attachment` gives Programmed on c1/c2 for exactly these.

## 2026-12-18 (erase built; optimal textures and 10-bit 3-target store still refused, offline)
- **Erase (Zero, 1-SA) on BGRA8 c0**: f_bgra8_b7 + capmix2 b_erase_40/80/c0 differ from f_bgra8_b5 only in the fragment
  PDS block (`0037502c 00000080 90002001 0 000925a0 0`: 1 word from colour + 0xc = push + 0x2c to ao 1, then DOUTU hi 0)
  and USC code; the alpha word is the Metal alpha as float (0x40/0x80/0xc0 -> 3e808081/3f008081/3f40c0c1); ISPA bit 25
  as other blends. `draws::erase_prog()` (DrawProg for layout_prog), `AttBlend::ProgrammedAlphaOnly`. RGBA8 erase still
  refused (not captured). Test capst.rs `capmix2_erase_built`: frag block, colour and ISPA word for word, 4 captures.
- **Optimal textures >= 8x8**: entry +8 `10000000` = 0xec table entry 1 (targets 0 / 2); entry word 0 = VA >> 8 | 1
  (0x8000370000 / 371000 / 374000 in c_tex_16/32/64, b_*). Still refused: table word 1 bit 31 and entry +0xc bit 15
  flip together (off at 8x8, on >= 16x16, BGRA8 and RGBA16F) but the target size equals the texture size in every
  capture (the target's own table word flips too), and texel memory at the table VA is not in any dump, so the twiddle
  order / possible compression is unseen. Settles it: one optimal 16x16 pattern texture drawn into a 32x32 and an 8x8
  target, with the texture VA range dumped.
- **10-bit c0 store in the 3-target pass** (s_a2r10_3t, s_a2b10_3t): both identical in the EOT program; c0 store group
  B `2480019c` (8-bit `0080019c`), D `0000019c` (8-bit `0000419c`: no one-word bit, 8-byte tile pixel as the SPM note),
  and the EOT program gains words before the groups (`0000025c 83800000` at 0xe000249500) and moves c2's group; the
  fragment programs and clear DMA counts change too. One store-code value from 2 equal captures, layout with a 2-word
  c0 seen once: passes::AttFormat stays without 10-bit. Settles it: 10-bit c0 store in a 1-target and a 2-target pass
  (offsets 0/2) plus this 3-target one at a second size.

## capmix3 decode (2026-12-18, offline; 14/14 runs)
- **Optimal textures (6)**: separated. FBCDC table (0xec00000000, 16 bytes/entry) entry 1 word 1 bit 31 and image
  entry +0xc bit 15 = texture larger than 8x8 (8: off; 16, 32: on), whatever the target (t_16in8 on, t_8in16 off);
  the target's entry 0 bit 31 follows the target size. Image +0x1c = 0x20000 (linear: 0). t_16in32_dl (device-local)
  = same words as host-visible. `texstate::optimal_fbc_image` (BGRA8 square 8/16/32), test capst.rs
  `capmix3_optimal_textures` (8 captures word for word). **The texels are compressed**: the page holds one header byte
  per 8x8 block just below VA+0x100 (8x8 `92`, 16x16 4x`4a`, 32x32 16x`4b`), then ~0x2c-byte blocks (32x32: 4 blocks per
  0x400); the linear pattern sits only in the vendor's staging page, so the vendor compresses with a GPU copy. No twiddle
  order is visible; the compression is not decoded, so no upload: `sampled_image` keeps refusing optimal >= 8x8 with
  that reason. Next: our own transfer into an FBC destination (let the GPU compress), or an uncompressed optimal mode.
- **10-bit c0 store (3b)**: decoded. c0 group B 0x2480 (format code), C 0x80004420, D without the one-word bit: 2 tile
  words; the `0000025c 83800000` words are the plain store-list wrapper (>1 stored attachment), c1/c2 offsets follow
  from 2 words. passes::AttFormat::A2r10g10b10/A2b10g10r10 (c0 only, else refused); `eot_program` equals the captured
  program word for word in 8 captures (1/2/3 targets, 32x32 + 64x48, both formats: capst.rs `capmix3_ten_bit_store`).
  Clear words stay Input (2 per pixel); 10-bit clear packing and blends beyond plain are not decoded.

## 2026-12-18 (10-bit clear words: pinned, not decoded)
In 16 captures (capfmt a2*_o1/o2/pmclr/pmdraw, capmix2 s_a2*_3t, capmix3 s1/s2/s3) the end-of-tile clear DMA reads for
fclr 0.1,0.6,0.9,1 the words `38cc2e66 3c003b33` and for 0,0,0,0 `0 0`, identical for A2R10G10B10 and A2B10G10R10 (no
swizzle): the RGBA16F packing R|G<<16, B|A<<16. Not explained: only two colours exist; 0.6 gives 0x38cc (rounded toward
zero) while `half_clear_words` (nearest) gives 0x38cd, and 0.1/0.9/1/0 do not discriminate. No 10-bit quantising seen.
Clear words stay caller input. Needs a capture with >= 3 clear colours per field (incl. 0.6-like values, > 1, alpha
fractions). Test `capfmt_ten_bit_clear_words` (capst.rs) pins the captured words.

## 2026-12-18 (10-bit clear words decoded, capfbc c_a2r10_0..3 / c_a2b10_0..3)
Clear DMA words for the four new colours: (0.6,0.3,0.1,0.33) `34cc38cc 35472e66`, (1.5,-0.5,0.9,0.5) `b8003e00 38003b33`,
(0.25,0.75,0.6,0.67) `3a003400 395c38cc`, (-0.1,2,0.4,1) `4000ae66 3c003666`; equal for a2r10 and a2b10 (no swizzle).
Rule: RGBA16F packing, each float rounded **toward zero** (0.6, 0.3, 0.33 in R/G/A all 1 below nearest; RGBA16F clears
round to nearest, cap27 0.333 -> 0x3554), **no clamp** in the clear words (1.5, -0.5, 2.0, -0.1 kept; clamping happens
at the store, the _1 jobs' expclr 0 was a wrong prediction - FAIL pictures, not hangs), alpha a plain half (no 2-bit step).
`passes::ten_bit_clear_words` (refuses NaN/inf, |x| >= 65504, subnormals: not captured); capst.rs
`capfmt_ten_bit_clear_words` now computes the expected words for all 24 10-bit captures (capfmt/capmix2/capmix3/capfbc).

## multi.rs: iOS's own streams built again (2026-12-22, offline; `smelt-cmd/tests/multi_grabs.rs`)
Data: every VDM stream in the live grabs `$PVRSP/hybrid/shadow1/kick/shadow101..104/smelt-grab` (iOS's passes as the vendor's driver wrote them), copies counted once. `multi::read` makes
a draw list, `multi::build` builds it, every word is compared. Pipeline facts (literals, DMAs, state items) come from the first draw that uses the pipeline; the 1846 draws that use an earlier draw's
pipeline are predicted.

| Set | Streams | Whole | Draws | Words by rule | Pipeline | Caller's | Different | Padding |
|---|---|---|---|---|---|---|---|---|
| shadow101, 102 | 338 | 337 | 1142 | 57,431 | 51,132 | 87,582 | 20 | 12,169 |
| shadow103, 104 | 490 | 489 | 2418 | 115,988 | 105,712 | 183,236 | 19 | 24,569 |
| cap*, vcomp* (captri) | 855 | 855 | 2154 | 90,705 | 33,855 | 158,705 | 0 | 24,581 |

"Caller's" words prove little (they are read and written back; most are push blocks). "Rule" words are the test: addresses, sizes, headers, records, tiles, term. Padding = words the driver never writes; the memory holds old
data there. The rules came from the iOS grabs (both sets were looked at); the captri sets were scored afterwards and gave one more rule, the sample mask. Relocated: each pass is also built at another place; at equal
offsets mod 2 KiB only address words change, each by its own shift; at others it reads back as the same pass.

**The 39 different words, one cause:** two passes (shadow102/5 0xeb00003000, shadow104/2 0xeb00223000) start with a draw whose fragment PDS data offset is the last block of the pass just before it in the
same buffer (0xda00023180, 0xda00255180). The driver
writes no new block, so the shared block sits 0x30 lower. Ours writes the block; both name the same data.

**Not compared at all:** the pass's own words after the count word (clear, end of tile), the render / background / end-of-tile PDS data, and the TA and 3D commands. The TA record's
words 0 and 2 are checked apart: 13 live kicks (`platform/src/manydraws.rs`). Term word 1 is read from the stream and counted as the caller's.

**Not scored:** 190 streams whose memory was reused (state header or PDS data is not one; for 100 of them another stream now owns the memory; 7 name a 0xed entry that is empty in the grab), 130 that hold only the driver's internal
full-target draw (vertex word 1 0x0402fe00), 13 starts that are no stream or the rest of an older one. captri: 41 without a shared program, 4 with an internal draw in the middle.

Rules beyond sections 2, 8 and 9:
- **State header** bit b = item b follows, in bit order: 0 ISPCTL, 1 ISPA, 2 and 4 stencil front / back, 7 fragment PDS data, 8 the 0xed entry, 10 scissor in tiles (2 words), 11 viewport (6), 16 constant, 17 vertex outputs, 18 varyings, 21, 23 (2). The
  first draw has all but 4; a later one has the items that changed. 0x80, 0x181, 0x183, 0x880 are cases of this. Also always there: item 0 with a pipeline change, 2 and 4 with a change to a stencil pipeline.
- **Item 10** = {1 << 31 | x0 / 32 << 16 | (x1 - 1) / 32, the same for y without bit 31} of the scissor, on every draw of every set.
- **ISPCTL bit 18** = stencil; a pipeline without it leaves items 2 and 4 as they were.
- **No fragment data** (0xed word 1 = 0): a first draw keeps the last pass's offset in item 7, a later draw has no item 7.
- **2 KiB**: push block, each literal block, state, records (0x30 with an index record, 0x10 without) and tail each stay inside 2 KiB of the constants; the term block may cross. The gap in the stream is not cleared.
- **Topology**: {0x00200080, 0x06000000, .., 0x00fc0020} triangles, {0x0028.., 0x00f80020} strip, {0xffa80080, 0x060000ff, .., 0x00f80020} strip with 16-bit restart, {0x0008.., 0x01000020} lines. Bits 19-21 = 4, 5, 1 fit Rogue's primitive codes.
- **Draw record word 1** = instances (9 values in iOS, up to 45).
- **Term chunk word** = the chunk's stream heap offset / 8 (0x400 was 0xeb00002000's).
- The same word is what HANDOVER section 10 read as "word 0 from bit 14 up counts the process's render targets" at state block + 0x90: it is the kick's own stream offset / 8 (0x14400 = 0xa2000 / 8),
  and the word after it the stream's length / 8.
- **Word after the first draw's viewport rectangle** = the sample mask, 1, 3, 0xf, 0xff (capmsaa1; one iOS pass has 3).
- Vertex block word 1 follows the outputs: 0x04027e00 up to 12, 0x04026e00 with 16, 0x04025e00 with 20 (cap5, one iOS pass). It is the pipeline's.
- ISPA is the pipeline's within a pass, but one program pair has 0x020c0f00 in one pass and 0x022e0f00 in another: compile with the pass's attachments.
