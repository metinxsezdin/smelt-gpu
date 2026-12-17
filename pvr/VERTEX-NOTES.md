# Vertex stage of the captri render: USC vertex program, PDS programs, VDM stream (offline, 2026-12-17)

Milestone M1 (METAL-DESIGN.md), vertex half. Nothing was run on the phone. Inputs: the 11 captri captures in scratchpad
`tri/` (fulllog `.map.ta3d` dumps mapped to GPU addresses with `capmap.py`, plus `r03_va.va.ta3d`), the 12 fragment
variants `fragcap/f*.va.ta3d`, Mesa `pdsc_isa.h`, `pdsc_isa_pack.h`, `pvr_rogue_pds_defs.h` (scratchpad `mesa/`).
Labels: **[meas]** read from the captures, **[mesa]** a Mesa field layout that fits the words, **[inf]** inferred from
several observations, **[guess]** fitted to one sample or post hoc, **[unk]** unknown.

Tools: `tools/vtx.py` (`dis`, `show TRI FRAG NAME`, `check TRI FRAG`, `build`), `sh/genvert.py` (batch V1).

## 1. The vertex USC programs

| Capture | Vertex program | Shared ("once per draw") program |
|---|---|---|
| base (all but r09) | 0xe000249480, 0xcc bytes, 25 groups + `1c030080` | 0xe000249580, 0x14 bytes: `4ae86740 38080180`, `1a1080ad`, `b880e094`, `1c070080` |
| r09 vb=1 | 0xe000249480, 0x14 bytes: `ba544481`, `3a484481`, `3a2d4081`, `ba352082`, `1c030080` | none (its PDS program is DOUTD-only, section 2) |

(bytes as stored, as in GFX-NOTES.)

- **[meas]** The vertex program is byte-identical in all captures except r09: size 32/64, pos 0/2, tris 1/7, depth, colour
  and all 12 fragment variants. The words that change at 0xe000249404/0c with size and depth belong to the 0x249400
  program (started by 0xda0001d980; same shape as the per-render 0xe00024a000 program), not to the vertex program.
  So position values, vertex count, target size and depth reach the vertex stage only as data.
- **How the vertex index arrives [mesa + inf]:** base PDS code `f0002301` = `dout.W ptemp64[0] -> ctrl word 0x80000001`
  (Mesa doutw_src1: last, unified store, ao 0, bsize 1 = "upper" half). Mesa's PDS vertex programs preload
  ptemp 0 = vertex id, 1 = instance id. So the USC program finds the index in unified register 0. Which half
  ("upper" = bsize 1) holds the vertex id is not settled (genvert v14/v15).
- **How the vertex buffer arrives (vb=1) [meas words, guess fields]:** the vertex PDS program is `00400195 fc002832`
  with data `{8, 0, 0x8000372000, 0x18, 0, 0x80000002, 7, ...}`: stride 8, buffer base (64 bit), 0x18 = 24 = buffer
  size (3 x 8), control 0x80000002 = last, unified store, ao 0, 2 words (one vec2), high word 7. Under Mesa DDMADT
  the high word is msize 3 (= vertex count) and test 1 [mesa-fit, one sample]. `00400195` has opcode bits 30-31 = 0 (Mesa
  MAD); split as bits 19-26 = 8 (stride, 32-bit field), 11-18 = 0 (index = preloaded word 0), 7-10 = 3 (base, 64-bit
  reg), 4-6 = 1 (?), 0-3 = 5 (control, 64-bit reg) it points at exactly the right data words **[guess: one word, post
  hoc]**. The 0x18 word is read by none of these fields (maybe implied: the 64-bit register after the base). So the
  attribute is DMA'd per vertex into unified registers 0-1 and the USC program only writes outputs.
- **Push constants and literals [meas]:** they come from the shared PDS program into the common store (shared regs):
  base: push constants (7 words: v[3], n) at sh 1..7 (DOUTD 0x10002007), literals `55555556 3f000000 3f800000 6`
  (1/3 magic, 0.5, 1.0, 6) at sh 0xa..0xd (0x90014004). vb: literals `0.5 1.0` at sh 2..3 (0x90004002), no push
  constants. The literal block is written by the driver at const buffer +0x100.
- **Outputs [inf]:** the vb program is 4 one-word groups (`3a`/`ba` first byte, common bits 1, 3, 4, 5, 31) + end, and
  the shader writes 4 components (x, y from the attribute, z = 0.5, w = 1.0 from sh 2, 3). So one group per output
  component. The base program has 4 one-word groups of the same family (`3a354085`, `ba894085` near the start,
  `3a5c5481`, `ba442682` last before the end). Bits per group (word value, bit numbers):

  | Group | set bits besides 1, 3, 4, 5, 31 |
  |---|---|
  | vb 0 `814454ba` | 7 10 12 14 18 22 24 |
  | vb 1 `8144483a` | 11 14 18 22 24 |
  | vb 2 `81402d3a` | 8 10 11 13 22 24 |
  | vb 3 `822035ba` | 7 8 10 12 13 21 25 |
  | base last `822644ba` | 7 10 14 17 18 21 25 |

  vb 3 and the base last group share 21, 25 (and 7, 10): **[guess]** same output slot (w?) with different sources
  (sh 3 vs sh 0xc). Which bits are output index and which are source: **[unk]**; genvert v01-v06 settle it. Nothing is
  put in dis.py.
- **End [meas]:** both vertex programs end with `1c030080` directly after an output group; the shared program ends with
  `1c070080` (seen before only as part of `1c070080 1c030080`).
- **Not decoded:** the 21 other groups of the base program (int divide by 3 via 0x55555556, modulo, indexed
  push-constant read, the band arithmetic). The ALU work of the other agent (ISA-ALU-NOTES) covers compute groups; no
  attempt here.

## 2. PDS programs of the draw

Code offsets in the PDS heap (0xda00000000) are the same in every capture: vertex 0x1da80, shared 0x1db00, fragment
0x1dc00. Data blocks are allocated one after the other from 0xda0001f000 per draw.

| Program | Code [meas] | Data (base) [meas] | Started by |
|---|---|---|---|
| vertex, base | `f0002301` dout.W ptemp64[0], word 4; `fc00281a` dout.U q3, word 5, end, **cc** | `80000001 0 00092520 2` | VDM words 20-26 |
| vertex, vb | `00400195` fetch? [guess]; `fc002832` dout.U q6, word 5, end, cc | `8 0 00372000 80 18 0 80000002 7 00092520 0` | same |
| shared, base | `f0001000` D q0,w2; `f0001810` D q2,w3; `f400401a` U q3,w8 end | `375000 80 10002007 90014004 375100 80 00092560 0 0` | VDM words 0-6 |
| shared, vb | `f4001000` D q0,w2 end (no USC task) | `375100 80 90004002` | same |
| fragment | `f0001000` D; `f4001812` U q2, w3 end | `375020 80 90002004 0 000925a0 2` | state block word st+0x10 |
| fragment f07 (constant colour) | `f4001000` D end (no USC task) | `375100 80 90004001` | same |
| per render | (not found) | `00092800 0 0` | 3D +0x54 |
| background / end of tile | `f4001000` at 0x1d700 | `{cb-relative addr} 80 90000001` | 3D +0x1d0 / +0x1e8 |

- **DOUT layout [mesa]:** Volcanic DOUT_EXT (bits 28-31 = 0xf, 27 cc, 26 end, 10-17 src1, 3-9 src0, 0-2 dst), src1 =
  2 x word index (as measured for compute). All 9 DOUT words of the draw decode to operands that hold the expected values.
- **Vertex data is offset by 4 words [inf, 2 of 2 programs]:** in both vertex programs every field reads 4 words
  below the data block (base: `dout.W ... word 4` reads data[0] = the ctrl word; `dout.U q3` reads data[2:3] = the USC
  start). In all other PDS programs (compute, shared, fragment, bg) the offset is 0. Reading: the vertex PDS gets 4
  preloaded words (vertex id, instance id, ...) in front of its data, so the fetch word's index field 0 = vertex id
  fits. The VDM data size covers them (below).
- **Operand layout [inf, 22 of 22 captures]:** operands are placed first-fit, 64-bit values on even words, in the
  order the code reads them (W ctrl / fetch: stride, base, size, ctrl / per DMA: address, ctrl / USC start, its src1).
  That is why the second DMA's ctrl sits in word 3 and the DOUTU src1 in word 8 (shared) or word 3 (fragment).
- **Block size [meas]:** each block is padded to 4 words (vertex: data + the 4 preload words, padded): base 8 / 8 / 12
  (vertex / fragment / shared), vb 16 / 8 / 4, f07 8 / 4 / 12, then 4 each for render, bg, eot. Padding to 8 fails
  (negative control below).
- **cc on the vertex DOUTU [meas, unk]:** both vertex `dout.U` words have bit 27 (cc) set; no other DOUT of the draw does.
- **DOUTU high word [meas, unk]:** 2 (bit 33) in the base vertex program and in fragment programs with a 3- or 4-word
  colour DMA (f00-f03, f06, f09-f11); 0 in the vb vertex program, in 1-word colour programs (f04, f05, f08) and in the
  shared program. Mesa puts sample_rate at 33-34 and temps/4 at 35-40, which gives no reason for this pattern; reading
  bits 33+ as a temp count would explain it if exactly the programs with arithmetic need temps (not checked: the groups
  are not decoded) **[guess]**. genvert v20/v21 test it.
- **0xed (PDS indirect state) entry [inf]:** the state block word st+0x14 = 0xd1 and 0xed00000d10 holds
  `{00001db8, 000001dc, 10000101, 0}`: 0x1dc << 8 = 0x1dc00 = the fragment PDS code, 0x1db8 << 4 = 0xda0001db80 (a
  `dout.U` block for 0xe000249600, the background copy). Index 0xd1 x 16 bytes = 0xd10. Word 2 is 0x08000101 in f07
  (no fragment USC task) and 0x10000101 everywhere else **[meas]**. This is the first use found for heap 15 (compute
  PDS-NOTES section 5 open point): the fragment code pointer of a draw goes through it.
- **Against compute:** same DOUT encoding, same DOUTD src1 fields, same block-size unit. New here: dout.W with a ptemp
  source used as vertex id, the 4-word preload offset, the fetch word, a DOUTD-only "shared" program with no USC task.
  No DOUTI (iterator) word appears: this fragment shader has no varyings (genvert v22-v26 should show one).

## 3. VDM control stream (0xeb00002000) and the const buffer

Const buffer `cb` (0x8000375000 in the baseline; moves with size/depth): push constants at cb+0, colour at cb+0x20,
literal blocks of 16 bytes from cb+0x100 (fragment literal first if any, then vertex), then the state block `st`:

| Address | Contents [meas] |
|---|---|
| st+0x00..0x5f | PPP-like state: `00ff0d87 20010000 002e0f00 0e000000`, fragment PDS data offset, 0xd1, scale floats W/2, ... |
| st+0x60 | draw record {vertex count = 3 x tris, instance count 1, 0, 0} |
| st+0x70 | record pointed to by stream word 28 (>> 3) |
| st+0x80 = term | {0x02000000, size word (0 at 32, 0x40001 at 64), 0, 0, 0x400, 0x11 (1 when clear only), 0 x4, 1, 0} |
| term+0x30, +0x40 | clear word 0xff400000, end-of-tile word 0x04001100 (DMA'd by the bg/eot PDS) |

Stream words (draw):

| Words | Builder rule |
|---|---|
| 0-6 | `08000000 04800000`, shared code >> 4, 0x10000 \| (data words / 4) << 1, shared data offset, 0, 0 |
| 7-14 | twice `09000000`, W << 16, H << 16, 1 |
| 15-16 | `08000000 00000003` |
| 17-19 | `0a000000`, st >> 2, `0105c020` |
| 20-26 | `08200000 04027e00`, 0x10000000 \| vertex code >> 4, 0x400000 \| (vertex data words incl. preload / 4) << 1, vertex data offset, 0, `00200080` |
| 27-28 | `06000000`, (st+0x70) >> 3 |
| 29-30 | `00800010`, (st+0x60) >> 2: the draw |
| 31 | `00fc0020` |
| 32-33 | term >> 2, `0100c020` |

Clear only (r05): the stream is just `term >> 2, 0100c020` with term = cb. The data-size fields (bits 1-6, units of 4
words) are the same encoding as compute K0 **[inf]**: 8 words -> 4, 16 -> 8, 12 -> 6, 4 -> 2.
Constant words (`04800000`, `04027e00`, `00200080`, `0105c020`, `00800010`, `00fc0020`, `0100c020`, `09000000`...)
never varied: **[unk]** meaning, copied. Candidates for the vertex output count / temps: `04027e00`, `00200080` (v22-v28).

## 4. Builder `vtx.py` and its check

`vtx.py check TRI FRAG` builds, from named fields, 8 objects per draw capture (3 for clear only): PDS data area,
vertex/shared/fragment PDS code, VDM stream, draw record, the state words st+0x10/0x14, the terminate record. Fields
come from the app config (size, tris, vb, clear) and from the operands (DMA source addresses, ao, word counts, USC
starts, vb stride/base); the layout, code words, block sizes, stream and records are generated.

| Set | Captures | Byte for byte | Objects |
|---|---|---|---|
| fit (rules read from these) | r02, r05, r07, r09, f04, f07 | **6 / 6** | 43 / 43 |
| held-out | r03, r04, r06, r08, r10, r11, f00-f03, f05, f06, f08-f11 | **16 / 16** | 128 / 128 |

- **Singletons, fit only, 0 held-out:** vb (r09), clear only (r05) and the DOUTD-only fragment program (f07) have one
  capture each and all three are in the fit set; the extractor branches for them were written after looking at them.
  So the vb fetch word, the vb data layout, the DMA-only shared program and stream words 3, 4, 23 for vb have **no
  held-out evidence**. The 16/16 shows only that the non-vb flat-colour draw generalises over addresses, values,
  counts and cb moves. Batch V1 v00/v03/v04 is the vb held-out test (predictions below, written before any run).
- Honest weight of the held-out figure: most held-out captures repeat a fit structure. The informative ones are r08
  (vertex count 21), r10 (cb moved to 0x8000376000 by the depth buffer), r11 (64x64 + other positions), f05 (DMA from
  cb+0x2c), f06 (3-word DMA), f08. No failed prediction on the held-out set. Fit set: one extraction bug fixed (the
  fragment block test took an address for a USC start in f07), no rule changed after looking at held-out data.
- **Negative controls:** preload offset 0 instead of 4: fit 1/6, held-out 0/16. Block padding 8 instead of 4: fit 1/6,
  held-out 0/16. So the check does discriminate.
- **Copied, not built (inputs taken from the capture):** DOUTU high words (bit 33), the vb ctrl high word 7 and size
  0x18, the size word of the terminate record, the clear/eot words, every constant stream word in section 3, the code
  offsets 0x1da80/0x1db00/0x1dc00 and data base 0x1f000. The fetch word is generated from the guessed split of its
  only sample, so it is not tested.
- Not built: the PPP state words other than st+0x10/0x14, the 0xed entry, the 3D/TA command words, the per-render USC.

### Predictions for the vb held-out test (written 2026-12-17, before any run)

| Variant | vertex PDS data 0xda0001f000 | vertex PDS code | shared DMA ctrl | stream w3, w4, w23 |
|---|---|---|---|---|
| v00 | `00000008 0 <vb lo> 80 00000018 0 80000002 7 00092520 0` (16-word block) | `00400195 fc002832` | `90004002` (2 literals 0.5, 1.0 at sh 2) | `00010002 0001f060 00400008` |
| v03 (z = w = 1.0) | as v00 | as v00 | `90004001` (one literal 1.0, ao 2 [guess]) | as v00 |
| v04 (z = 0.0) | as v00 | as v00 | `90004001` if 0.0 is an immediate (ao 2 [guess]); `90004002` if 0.0 is a literal | as v00 |

Vertex USC: v00 = the r09 program byte for byte; v03 the z group's source bits equal the w group's; v02 (0.25) code
identical to v00. `vtx.py build --vb --tris N` scales size (8 x 3N) and the ctrl high word ((3N) << 1 | 1) by the
DDMADT reading **[guess]**: measured only for N = 1.

## 5. Batch V1: `sh/genvert.py OUTDIR --spv` (31 variants, P1 20, P2 9, P3 2; not run)

All 31 compile with the NDK glslc (`--target-env=vulkan1.1`, 0 failures). `genvert.py --list` prints each question and
prediction. Groups:
- v00-v06 (P1, vb=1, captri as is): output groups: source vs output-slot bits, literals in data not code, immediate 0,
  an fmad before output, permuted outputs. v00 is the vb baseline in va mode (gives the GPU addresses for a vb tri_va.bin).
- v07-v13 (vertex formats): **need new captri options** (vertex format vec3/vec4 + stride, attribute location 1, stride
  16 with offset 8, a second attribute, a second binding, instance input rate). Settle bsize/stride/offset/binding and
  the fetch word's index field.
- v14-v19 (non-vb built-ins): gl_VertexIndex alone, gl_InstanceIndex (DOUTW bsize), the base without the band math, a
  constant table, a constant position (smallest program), 3 vec4 push constants (**needs a 48-byte vertex push range in captri; it overlaps the fragment colour at offset 32,
  so the fragment range must move to offset 48 and tri.frag with it, or the variant is meaningless**).
- v20-v21: the DOUTU bit-33 question (temps or not).
- v22-v26 (varyings, P1/P2): smooth/flat vec4, vec2, two varyings, a varying from the attribute; the fragment shader
  outputs the varying, so the pixel word stays c3965a21 where the varying is constant. Needs no captri change.
- v27-v30 (P2/P3): point size, clip distance, w != 1, negate.
Several variants draw a changed or empty picture by design (marked "FAIL expected" / "read the map"): captri's
PASS/FAIL is then not the result; the dump is.

## 6. What is still missing before rawtri can run a vertex program we wrote (in order)

1. **A vb baseline at GPU addresses.** rawtri replays tri_va.bin (r03, non-vb). The vb form is the easy target (4 output
   groups, no ALU). r09 has all buffers except the same 8 that r02 lacks against r03 **[meas]**, so a vb tri_va.bin
   can probably be assembled offline from r09 + r03 (as mksize.py does for sizes) **[inf]**; genvert v00 in va mode
   removes the doubt. The 130.10 commands of r09 and r02 differ only in TA +0xa0 (the per-run sync prim address), the
   state record 0x8000020d80 is identical **[meas]**: so a vb replay needs no new tri.cmd beyond rawtri's own values.
2. **The output group encoding** (output slot + source register) of the `3a`/`ba` group: batch V1 v00-v06. Without it,
   "our" vertex program can only be a permutation of vendor groups.
3. **Fixed addresses:** the VDM stream must stay at 0xeb00002000 (how the firmware finds it is unknown, GFX-NOTES). The
   vertex and shared PDS programs can move (the stream points at them). If the fragment PDS code moves, the 0xed00000d10
   entry (index 0xd1 from st+0x14) must be rewritten with it.
4. **rawtri write path for PDS, stream and const buffer:** `--patch` accepts only 0xe0..0xe9 (USC). Writing vtx.py's
   PDS data/code (0xda...), stream (0xeb...) and records (0x80...) needs that range check extended (rawtri change, not made).
5. **The fetch word** (one sample, guessed split) and the DOUTU bit 33 / cc bit: v07-v13, v20-v21 before changing
   stride, formats or register use. With the r09 layout copied field for field, M1 does not need them yet.
6. **The base (gl_VertexIndex + push constants) path** needs the int divide/modulo/float groups of the base program;
   skip it for M1 by using the vb path.
7. Constant stream/state words (section 3) stay copied; varyings (v22-v26) are needed as soon as the fragment shader
   reads one (not for M1's flat colour).
8. Then the fragment half (other notes) and the per-render/bg/eot programs (still vendor code) for "no vendor bytes".
