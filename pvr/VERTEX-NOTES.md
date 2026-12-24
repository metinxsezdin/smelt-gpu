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

## 7. Batch V1 results: 23 captures (scratchpad `cap3/vert`, 2026-12-17), analysed offline

Captured: v00-v06, v14-v18, v20-v30 (v07-v13, v19 need captri options, not run). Picture FAIL as expected for v01, v06,
v14, v18, v20, v26, v30; v05 also failed (y = 0.5x + 0.25 makes the triangle degenerate).

### 7.1 Score of the genvert predictions (unchanged, scored before any refit; `genvert.py --score`)
**12 right, 2 right only through a hedge (v15, v27), 5 partly (v05, v06, v16, v22, v23), 3 wrong (v04, v20, v30), 1 void (v21).**
- v16 P: the literal block still holds `0x55555556` (`%3` stays, the prediction said it would go) and the shared PDS lost its USC task.
- v04 W: 0.0 is not a special source; it is a literal (shared DMA `90004002`, cb+0x100 = `0 3f800000`, code = v00) [meas].
- v20 W: the DOUTU high word stays 0 with temp-using ALU groups; so bits 33+ are **not** a temp count. High word 2 appears in
  the base program, v15, v16, v17 (all with an indexed read `p.v[i]` / `k[i]`); 0 in v14, v05, v20, v29, v30 (ALU, no index)
  [meas]. Indexed-read flag: [guess]. In v20 the stream, the vertex PDS data and the state words are identical to v00 [meas]:
  no captured word outside the code carries a temp count.
- v30 W: negation is not a modifier of the output group: two ALU groups `2f8e8204 00085080` / `2fce8204 000a5080` (bit 44 set,
  the batch-4 fneg bit) write temps that the output groups read [meas]. v29 (x2) has the same shape with `af8e8814 08004080`.
- v22 P: VDM w21/w26 do not change; **w20** does (below). v23 P: two places change (state+0x40 and the iterator words).
- v21 V: identical to v00 (the compiler folded `* 0.0`).

### 7.2 Output groups (one word, low 7 bits 0x3a, bit 31 = end of group)
**Superseded by section 10.1** (slot and source decoded; A0 = nibble 5 below is wrong: nibble 4 = first attribute word,
"bit 7 is not slot" and "varying programs break the shared rule" came from assuming group order = slot order).

Sources are labelled mechanically by `tools/vtxout.py`: A0/A1 = first/second fetched attribute word, Sn = ao + position of
the literal in the DMA'd block. Rule frozen on v00, v01, v03, v06, v18; everything else held out.

| Bits | Meaning | Evidence |
|---|---|---|
| 18 | bank: 1 = attribute, 0 = shared literal | [fit] 5/5 captures, no counter-example in the held-out set |
| 16-17, 21 | set when the source is an ALU temp (`8145..`, `8146..`, `8165..`, `8160..`) | [meas], not separated |
| 12-15 | source nibble: A0 = 5, A1 = 4, S2 = 2, S3 = 3; S4 = 8 [guess, v18 alone] | [fit] 5/5; held-out 10/15, see below |
| 24 / 25 | 1 / 0 on every output group but the last; the last has bit 25 (and 26 in v25) | [meas] 23/23 programs |
| 20-23 | one bit set: 22 on non-last groups, 21 / 20 / 23 on the last (varies) | [meas], meaning [unk] |
| 7, 8-11 | output slot plus something else | [unk] (below) |

- Held-out 10/15 (multiset test, slot-free), but weak: v02, v04, v21 have group words all present in the fit set, and v20,
  v27-v30 reuse v00's z/w words; only **v14 and v26 are independent passes**. Misses: v05 and v22-v25 (below). What the data
  supports: in the 4-output layout with literals at ao 2, nibble 2/3 = S2/S3 and bit 12 = A0/A1 (v00-v04, v06).
- Miss v05: it fetches one word only (ctrl `80000001`) and its A0 group reads nibble 4, not 5. So the attribute code is
  not an absolute word number [meas]. v06 is consistent: the group with nibble 4 writes z = pos.y, nibble 5 writes w = pos.x.
- **Varying programs break the shared rule:** the same word `81402e3a` reads 0.5 from S6 in v22 and from S4 in v24, and the
  colour words S2.. are read with nibbles 8, 9, a, b [meas]: a counter-example to an absolute table, scored as MISS. Either the
  varying programs see the shared bank at another base or the nibble is not an absolute index [unk].
- **Output slot: not decoded.** With 4 outputs bit 8 = 1 exactly for z/w (20/20 groups of the fit set) [fit]; with 5 or more
  outputs it fails (v22 z has bit 9 instead). Bit 7 is not slot and not source: v00 z and v03 z have the same slot and source
  and differ only in bit 7 (and v18 x, y read the same S2 with bit 7 = 1, 0) [meas].
- **Special sources 0 / 1: none seen.** 0.0, 0.5, 1.0, 2.0 all come as shared literals (v04, v18, v03, v29) [meas].
- Shared literal DMA: one word per distinct literal, in first-use order (v06 `1.0, 0.5`; v03 one word) [meas]; ao 2 in vb
  programs, ao 4 in v17, ao 0xa in the base.

### 7.3 Varyings (v22-v26) and the words outside the code
Output count n = 4 + varying components (+1 for gl_PointSize or one clip distance).

| Where | Rule | Evidence |
|---|---|---|
| VDM w20 | `0x08000000 \| (2n) << 18 \| L`, L = 0 (n=4), 0x78 (5), 0x6c (6), 0x5c (8), 0x48 (12) | [meas] 5 values of n; L not explained |
| state+0x3c | top byte = n; bit 18 = point size written (v27 `05050000`); bit 0 = clip distance (v28 `05010001`) | [meas] |
| state+0x40 | smooth varying components in bits 0-9 (4, 2, 8), flat ones << 10 (`0x400`) | [meas] 5 captures |
| state+0x10 / +0x14 | fragment PDS data offset 0, bit 31 set in `0x800000d1` when the fragment reads varyings | [meas] |
| fragment PDS code | v22 `03000000 00000000 030d0202 80400000 f0000004 f400080c`; v23 flat `000c0202 80000000 00000000 00000000 f4000004`; v24 `..03050202..`; v25 two iterators `030d0202 00400000`, `030d0a0a 81400000` | [meas], fields not decoded (another agent's area) |
| VDM w18/w28/w30 | +4/+2 when the state block moves by 0x10 (an extra literal line) | [meas], already built by vtx.py |

Varying values in v22-v25 are written by one output group per component, after the position groups [meas]. v26 computes
the varying with two ALU groups first.

### 7.4 Built-ins and the vertex PDS without inputs
- v14 (gl_VertexIndex): vertex PDS `f0002301 fc00281a`, ctrl `80000001` unchanged; first USC group `cac80340 10080980` is a
  conversion (batch-4 `ca8...` family) [meas].
- v15 (gl_InstanceIndex): two `dout.W ptemp64[0]` words, data words 4/5 = `00000001`, `80000042`; conversion group
  `caca0740` instead of `cac80340` [meas]. Reading: vertex id = low word -> unified reg 0, instance id -> ctrl 0x42 (bits 0-1 = 2,
  bit 6) [guess, one sample; Mesa puts ao at bit 13, which would give ao 0 for both].
- v18 (constant position): vertex PDS is a single `fc003012` (DOUTU, end, cc), and VDM w23 loses bit 22
  (`00400004` -> `00000004`): bit 22 = "the vertex PDS writes inputs" [guess, one sample].
- v16, v17: the shared program loses its USC task when the push-constant arithmetic goes (v16) or gains a different one (v17).

### 7.5 vtx.py vertex-buffer path: held-out test (rules unchanged)
`inputs/build/compare` on v00, v02, v03, v04 with `{vb: 1, size: 32, tris: 1}`: **4/4 captures, 32/32 objects byte for
byte** [test], as pre-registered. What it really exercised: v00, v02, v04 have vertex PDS code, data and stream words identical
to r09 (fit), addresses included, so the fetch-word rule got no new input; v03 tests the shared DMA with one word
(`90004001`, predicted beforehand). The only capture that varies the fetch ctrl is v05 (`80000001`, one word): 8/8, not
pre-registered. Run afterwards: v01, v05, v06, v14, v20, v21, v29, v30 also 8/8; v27/v28 fail only on w20; v16, v18 fail
(shared program without a USC task, no dout.W); v15, v17, v22-v26 are not parsed by `inputs()` (other layouts). Caveat:
`inputs()` detects vb by `d[6] == 0x80000002` and misreads v05 (`80000001`) unless vb=1 is passed.

## 8. First vertex program of ours (vertex-buffer path): plan, nothing run

Output in scratchpad `vown/` (vendor data, not in the repository); run sheet `vown/stage/RUNS.txt`.
- **Baseline = genvert v00_vb.va as tri_va.bin**: same 31 buffers as r03_va (only cb, PDS data/code, stream and the USC
  buffer at 0xe000246000 differ) [meas]; tri.cmd unchanged (r02 and r09 commands differ only in TA +0xa0, GFX-NOTES).
  The vertex buffer 0x8000372000 is not in the dump; rawtri allocates it zeroed. So rawtri needs `--vb` (diff
  `vown/rawtri_vb.diff`, 43 lines): write the 6 position floats (+ shift) there, check cb+0x20 = c3965a21 instead of the
  pos=0 push constants. Host build: under `--dry` all patches apply, no STOP; without `--vb` rawtri stops at the constant check.
- **Our code = the 5-word vertex program at 0xe000249480**, patched in place with the existing `--patch` (USC range):
  no PDS, stream or rawtri range change is needed for M1.
- Encoded with decoded fields only: the source nibble (bit 12) of output groups. Copied from the vendor: all other bits of
  each group (slot, bit 7, bits 20-25), the end group `1c030080`, the vertex/shared PDS code and data, the fetch word, the
  stream, state and every other buffer.

| Run | Change | Predicted picture | A failure means |
|---|---|---|---|
| R1 | none (`--vb`) | PASS, v00 map | vb replay or our vertex-buffer write broken (all '.' / '-' / fault) |
| R2 | shift 4 in the vertex data | PASS (rawtri checks the shift) | GPU reads stale vertex data |
| R3 | x <- A1, y <- A0 (bit 12 in groups 0, 1; = vendor v01 words) | exactly the v01 map (mirrored) | patch not reaching the program |
| R4 | w <- S2 = 0.5 with the vendor v03 word `8220253a` | triangle doubled (`exp_r4.txt`) | wrong source or slot (z/w = 1.0 is not clipped: v03 drew with z = w = 1.0; note: in v03 that word writes z, section 10) |
| R5 | w <- S2 with our word `822025ba` (bit 12 only, bit 7 kept) | = R4 | bit 7 takes part in source/slot |

For the Rust `draw`: the same two things (6 floats at the vertex buffer, the USC words) once it replays the vb layout.
Still missing before a vertex program can be written without vendor words: the slot field and bit 7 (a batch varying only
the output order with fixed sources: e.g. `vec4(pos, 0.5, 1.0)` vs `.yxzw`, `.xywz`, `.zwxy` with distinct literals), and
the shared numbering of varying programs.

## 9. Runs of section 8 on the phone (2026-12-17, iOS off) [meas]
- R1 (vertex-buffer dump replayed), R2 (positions shifted 4 px in our vertex buffer), R3 (x and y sources swapped by bit 12 of two
  groups): **3 of 3**, every predicted row equal. The vertex buffer is ours and patched vertex code runs.
- **R4 failed:** the w group replaced by `8220253a` drew nothing (clear colour everywhere, no fault, the copy worked). So the reading
  "that word writes w from S2 = 0.5" is wrong or incomplete here (source, slot or bit 7). Not explained yet.
- R5 was not run (stop rule).
- **Explained (section 10.2):** `8220253a` = dst 2 (z) <- S2. In v03 the vendor emitted the w group before the z group
  (both read the single literal 1.0), so the last group there writes z. R4 therefore wrote z twice and never wrote w. What
  an unwritten output holds is not measured; "nothing drawn" fits any w <= 0 or garbage.

## 10. Output groups decoded, vertex fetch decoded, R4 explained, batch cap5 (offline, 2026-12-17)

### 10.1 Output group = (dst slot, source) [fit]
Read from v00, v01, v06, v22, v24, v25 (FIT in `tools/vtxout.py`), checked on the other 25 captures of cap3 + cap4
slot by slot: **25/25 captures, 110/110 slots, every program has dst 0..n-1 exactly once.** This is a fit consistent
with 25 inspected captures, not a blind test: the rule was written after dumping all of them. v19 (all ALU) tests only
the dst set; v15/v16 are matched by "a register holding the literal" (0.5 sits in several).

| Bits | Field | Evidence |
|---|---|---|
| 7, 8-9 | dst bits 0, 1-2: slot 0-3 = gl_Position x y z w, 4.. varyings in location order, point size / clip at 4 with no varying | [fit] 31 programs |
| 19 | dst bit 3 (slots 8-11) | [fit, 1 capture: v25, all four groups read the same S6] |
| 12-13, 15 | source register bits 0-1, 2 (S4 = nibble 8, S5 = 9, S7 = b: v17 at ao 4, v22, v24) | [fit] |
| 26 | source bit 3 (S8 v25 last group; S11/S12 non-last in v15/v16, second DMA ao 0xa) | [fit, 3 captures] |
| 18 (+14) | bank: 1 = unified-store register R (the fetch DMA writes attribute word i to R(ao+i)); 0 = shared S; bit 14 = 1 exactly with bank 1 | [fit] / [meas] |
| 16-17 | non-zero: ALU result (temp numbering not decoded) | [meas] |
| 10-11 | 1,2,3,1,2,3 along the output groups of a program (resets after ALU in v14/v16/v17); not slot, not source | [meas], meaning [unk] |
| 24 / 25 | not last / last output group | [meas] |
| 20-23 | 22 on most groups, 20/21/23 vary | [unk] |
Not seen: dst >= 16, source >= 16, R >= 4 read directly. First attribute word = R0 = nibble 4 [meas: v05 fetches one
word, its x group reads nibble 4]. Shared literals: one register per distinct value, allocated in the order the
emitted output groups first read them (v26 `.25, 1, .5`; v22 colours first) [fit]. Encoder: `vtxout.enc()` keeps all
other bits of a vendor word.

### 10.2 R4: the readings
| Reading | v00-v30, cap4 | R1-R3 | R4 blank | Status |
|---|---|---|---|---|
| H1 (10.1): `8220253a` = z <- S2, w never written | all slots | yes | yes | **survives** |
| H1 with bit 19 or bit 26 meaning something else | same (dst < 8 / src < 8 here) | yes | yes | survives (cap5 o05/o06/o20) |
| old 7.2: nibble = absolute source, bit 8 = z/w, bit 7 inert | v22/v24 same word, two sources | yes | predicts doubled | ruled out |
| slot = group order | v00 + v05 (group 0 reads pos.y: picture would be transposed) | R3 would be unchanged | - | ruled out [meas] |
| bit 7 part of the source (src = nibble, b7) | v03 then reads two registers with one literal DMA'd | - | yes | ruled out (v03 drew) |
| depth/w clipping of z/w = 0.5/0.5 | v03 drew with z/w = 1 | - | no | ruled out |
| literal renumbering in v03 | v03 has one literal (S2); both its groups read S2 | - | no | ruled out |

### 10.3 Vertex fetch (PDS word) and its data [fit on v00, v10, v12, v13; held-out 21/21 byte for byte]
`vtx.py vbcheck DIR...` rebuilds code, data block and VDM w23 from the captri layout. Weak held-out: 16 of the 21 have
v00's fetch; only v05, v07, v08, v11 vary it, and the w23 rule was read off v07/v08/v11. `vtx.py check` still 10/10.
- Fetch word: bits 20-26 = stride as a 32-bit word index (incl. the 4 preloaded words; v12: words 4 and 5 = two
  strides) [fit]; 7-10 base 64-bit reg; 0-3 DMA ctrl 64-bit reg; 4-6 = 1 [unk]; **bit 15 = instance rate** [meas, v13 only].
- Data, first fit: one stride word per binding, then per binding {base, size = 3 x stride}, then per fetch
  {base + offset, only when offset != 0 (v10: `00372008` next to the unoffset base)}, {ctrl, ctrl_hi}.
- ctrl = last << 31 | ao << 13 | words (v07 3, v08 4, v05 1, v12 second fetch `80004002` ao 2, first not last);
  **ctrl_hi = (q of the binding's {base, size}) << 1 | 1**: 7 (q3), 0xd (q6, v12) [fit]. The earlier "count << 1 | 1" guess is dead.
- Two attributes in one binding (v11) come as ONE 4-word fetch [meas]; vec4 needs no shared program (v08: stream starts
  at the VDM words, no 7 shared words) [meas].
- VDM w23 bits 22+ = ceil(input words / 2): 0 (v18), 1 (1-2 words), 2 (3-4 words: v07 v08 v11 v12) [fit].

Score of the genvert predictions (unchanged): v07 R, v08 R, v09 R, v12 R; v10 P (stride right; code changed
`00400296`, base + 8 in a new pair, data[2:3] kept); v11 P (adds right; one 4-word fetch, not two); v13 P (the fetch word
changes, bit 15, not field value 2); v19 P (12 words right, ao 0 not 1). **4 R, 4 P, 0 W.**

### 10.4 Single runs that separate better than captures (patches in `vown/stage`, RUNS.txt updated)
| Run | Patch | H1 | bit 7 inert |
|---|---|---|---|
| R5 | w group -> `822025ba` (dst 3 <- S2 = 0.5) | doubled triangle `exp_r4.txt` | blank (= R4) |
| R6 | bit 7 only in groups 0/1: `8144543a 814448ba` | v01 map `exp_r3.txt` | v00 map `exp_r1.txt` |
| R7 | bits 10-11 cleared in all 4 groups | v00 map if the counter is not used | - (anything else: the encoder must emit it) |
R5 + R6 settle slot and bit 7 on the GPU with our own words, no depth risk in R6. Do them before cap5.

### 10.5 Batch cap5 (`sh/genvout.py SP/cap5`, 23 runs, all compiled with the NDK glslc, `runcap.py --list`: 0 problems)
Predictions per hypothesis in `SP/cap5/pred.txt`, slot values in `SP/cap5/src.json` (read by `vtxout.py SP/cap5/out`).
Every varying feeds the fragment output (sum of literal vectors = c3965a21, tol 1, or the floats themselves).
- o01/o02 permuted vec4 attribute (distinct R sources), o19 swapped x/y + distinct z literal: slot vs order.
- o04-o07 1-4 vec4 varyings, all literals distinct (S up to S19, dst up to 19): bit 19 with distinct sources (H19),
  bit 26 on non-last groups (H26), the unseen dst bit 4 and source bit 4; o08 same with reverse source order.
- o09-o12 1-4 float varyings, o13 two vec2: packed (Pk) or 4-aligned (Al) slots.
- o14-o16, o22 second binding: R4/R5 read directly (bit 15 in bank 1), vec3 + 2nd attribute at R3 or R4 (Ao3/Ao4).
- o17/o18 point size / clip with a varying (Ps4/PsN); o20 repeated literal at dst 4-11 then distinct (H19);
  o21 flat + smooth; o00 control (= v00).

### 10.6 R5-R7 on the GPU (2026-12-17): 3 of 3 as the decode (H1) predicts, fences fast
R5 (`822025ba`, a word the vendor never emitted) = exp_r4 (doubled), R6 (bit 7 only) = exp_r3 (mirrored), R7 (bits 10-11 = 0) =
exp_r1, 32/32 rows each. So slot = bit 7 | bits 8-9 << 1 holds on the GPU for slots 0-3 (bit 7 is not inert), and the counter
in bits 10-11 is not needed for this program. Bits 19 and 26 still rest on captures (cap5).

## 11. Batch cap5 results: 23 vertex captures (vendor driver, 2026-12-17, iOS off), analysed offline
`runcap.py SP/cap5` (lock taken, PHONE-STOP absent, iOS count 0 before every run, uptime 134878 s at start and never going back (runcap checks it before each run), no fault,
no device lost): 23/23 ran. Pictures as predicted: 16 PASS, 7 FAIL that pred.txt expected (o01, o02, o15, o16, o19, o22
read maps; o02 draws nothing). Output in `SP/cap5/out`, log `SP/cap5/runs.txt`; phone folder removed.

### 11.1 Score of the unchanged predictions (pred.txt)
- Per run, the hypothesis named first or the one that survives: **22 R, 0 P, 1 W.** W = o21 (flat + smooth: H1 said
  "location order either way"; the flat location goes after the smooth one). Losing alternatives: H19 (bit 19 follows the
  source) dead on o05/o06/o20; H26 (bit 26 = end mark) dead on o06/o07; Al (4-aligned slots) dead on o09-o13; Ps4 dead on
  o17/o18; Ao4 dead on o16.
- `vtxout.py` with the section-10 decode, unchanged: 16/23 captures, 194/226 slots. Misses: o07/o08/o22 (dst 16-19 and
  S16-S19 need a bit outside 10.1, as predicted, not its position), o17/o18 (src.json had no slot for the point size / clip
  literal), o21 (flat order), o20 (tool: rounded floats in src.json did not match the literal exactly; fixed, not a decode miss).

### 11.2 Decode now [fit on o07_n4, o17_psize_v, o21_flatmix = FIT5; held-out the other 20]
| Bits | Field | Evidence |
|---|---|---|
| 19 | dst bit 3 | held-out: o05/o06/o07/o08/o20/o21/o22 with distinct sources (H19 dead) |
| 26 | src bit 3, also on non-last groups | held-out: S8-S15 in o05-o08, o21 |
| **28** | **dst bit 4** (slots 16-19) | fit o07; held-out o08 (S sources), o22 (R sources) |
| **29** | **src bit 4** (S16-S19) | fit o07; held-out o08 |
| 15 (bank 1) | R4/R5 read directly = src bit 2 as for S | held-out o15, o22 |
| 24 / 25 | not last / last group | all 23 |
| 20-23 | 4 on non-last groups; last group 1, 2 or 8 (8 when the last is a varying/psize slot, 1/2 for gl_Position) | [meas], meaning [unk] |
Slot layout: 0-3 gl_Position; varyings packed by component in location order (float, vec2: no alignment, o09-o13);
**smooth locations first, flat locations after them** (o21: flat loc 0 at 8-11, smooth loc 1 at 4-7; only 1 capture
with both, v23 has one flat only); gl_PointSize / gl_ClipDistance after the varyings (o17/o18 slot 8; v27/v28 slot 4 with
none). Shared literals in first-read order, now up to S19.
`vtxout.py` after the update: cap5 fit 3/3 (41/41 slots), held-out 20/20 (187/187); every R/S group also re-encodes
byte for byte with `enc()` (new check). Old: cap3/vert + cap4/out 6/6 and 25/25 (110/110).

### 11.3 Second binding [held-out, `vtx.py vbcheck SP/cap5/out` 23/23 byte for byte]
cap5 entries added to FETCH_CFG with the section-10.3 rules unchanged: binding 1 attribute at ao = words of binding 0
(vec4 -> ao 4: o14/o15/o22; vec3 -> **ao 3, packed**, o16, Ao3), its own stride word and {base, size}. `vtx.py check`
SP/tri SP/fragcap still 6/6 and 16/16; vbcheck cap3 + cap4 still 4/4 and 21/21.

### 11.4 Open
- Where flat vs smooth is told to the iterator (fragment PDS / state words): not compared in this batch.
- Bits 20-23 and 10-11 (counter, not needed per R7), ALU temp numbering (bits 16-17), dst/src >= 32 (not seen).
- Bits 28/29 rest on captures; one raw run with a dst 16+ group would put them on the GPU.

## State at handover 2026-12-17 (vertex id, instance id, vertex ALU)
- gl_VertexIndex: vertex PDS dout.W with ctrl 80000001 (id to unified register 0), first group a ca8-family
  conversion; fitted on genvert v14/v15, held out on cap11 (18/18, but only "vertex id" / "no id" cases). It
  includes firstVertex and vertexOffset (cap11). instance id: one capture (v15); firstInstance not captured.
- Integer and/compare/select on the id: batches vid4 (3 fit + 1 blind) and vid2 (2 held out), pictures all PASS;
  blind predictions failed except "and groups unchanged with uniform arms". Details: pvr/TARGET4-NOTES.md 16.
- Wired offline (compiler + draw side, 2026-12-17):
  - `compiler/src/vertex.rs`: `select_vertex` now binds lowered `vertex_id` mask (`MASK_LOCATION = 30`, float4) and
    bit-31 `passes::instance_attr` attributes (`f32` and `half4`) automatically, and `VertexProgram.attr_bindings`
    (`AttrBinding { kind: AttrKind::{Vertex, VertexMask, Instance}, ao, words }`) describes each fetch for the draw side.
  - `smelt/smelt-cmd/src/pds.rs`: fixed `DmaProgram` fetch `last` bit (now set on the final emitted fetch regardless
    of `Attr` input order); added `validate_fetch`, `DmaProgram::try_assemble`, `try_draw`, `vertex_mask_words`, and
    `bind_vertex_attrs` (`AttrFormat`, `VertexAttrReq`, `VertexAttrDesc`, `VertexBufferLayout`, `BoundVertexBuffer`,
    `MaskBuffer`, `VertexDrawRange`, `VertexFetchOut`).
  - Verified offline: `smelt/smelt-cmd/tests/vertex_bind.rs` matches `v07_vec3`, `v08_vec4`, `v10_off8`, `v12_bind2`,
    `v13_inst`, `o14_v4b2`, `o16_v3b2`, `b_add1`, and `b06_w2` word for word, covers `VertexMask` + `Instance` (`inst`
    bit 15, `Half4` + `F32` sharing one instance binding, 16-bit 65536 bound), and verifies unit tests in `vertex.rs`.
- Refused by name on the draw side (unmeasured / seen once / not separable):
  - `0` or `>= 3` vertex bindings (including combining user vertex buffer + `VertexMask` + `Instance` = 3 bindings),
    unused bindings, `stride == 0` or `stride % 4 != 0`, `offset % 4 != 0`, `offset + 4 * words > stride`,
    `step_rate != 1` (constant 0 or divisor > 1), `firstInstance != 0` with `inst: true`, `16-bit instance_id` with
    `first_instance + instance_count > 65536`, `vertexCount == 0` / `instanceCount == 0` / negative effective index /
    insufficient buffer size, missing attribute locations / layouts / buffers / mask buffer, unmeasured formats
    requiring USC `0x4a` conversion (`AttrFormat::Unmeasured`), `half` / word-count mismatches, `R >= 32`, overlapping
    `ao` registers, and 4-bit PDS fetch register index overflow (`> q15`). Note: `inst: true` (`Binding.inst` bit 15)
    is still based on `v13_inst` (`instanceCount = 1`) only; `instanceCount > 1` with `inst: true` has no capture yet.
- Still open: `vertex.rs` refuses general vertex ALU (so `mask_select` `fma` awaits `backend::general` wiring + `valu4`).
- Prepared in scratchpad, not run (`out/` absent, `PHONE-STOP` in place): `pvr/sh/genvalu4.py` (vertex min/max, div,
  cmp+select, abs) is complete under `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/valu4/` (`go.sh`,
  `jobs.txt`, `pred.txt`, `spec.json`, `push/captri` sha256 `593a1f7f`, `push/c8/{v_cmpsel,v_div,v_minmax}`, and
  `blind/push/c8/xv_abs`). Needs user go to capture fit first, freeze `rules.txt` + `rules.sha256`, then blind.

## 2026-12-18: census "vertex: attribute layout" (18,814 binds, 13.9 %) was a census harness artefact
- Three layouts, all in the path-drawing vertex programs: (a) a vertex descriptor on buffer 1 (stride 48, per-vertex
  step, float4 @0, float2 @16, float2 @24, half4 @32) plus the lowered vertex_id mask (location 30); (b) and (c) no
  vertex descriptor, per-instance struct loads from a buffer (instance stride 24 and 20 bytes, loads at offset 16).
- No hardware gap and nothing missing in `select_vertex`: `compiler/examples/census.rs` gave every attribute location
  a word count from the descriptor (or float4 when there is none), so the bit-31 instance locations got 4 words
  (offset 16 + 16 > stride 24/20) and the synthesised mask (30) was "not in the vertex descriptor". census.rs now
  leaves both to `select_vertex`, which binds them itself (state at handover 2026-12-17).
- Census after the fix: the category is 0; the same binds now stop at "vertex uniform/buffer load (non-M1)" (path
  blit, both forms, 12,638) and "vertex ALU (general rule)" (path rect, 6,176). Those are the real next blockers.
- Open on the draw side once those compile: per-instance fetch with instanceCount > 1 (`inst` bit 15 is from
  v13_inst, instanceCount = 1 only); no batch prepared yet because the compiler refuses these programs earlier.

## 2026-12-18: the two census vertex blockers are one (vertex ALU); valu4 extended to 18 runs (not run)
- Binds by vertex function (census run1, first refusal): ALU 13,174 = path cubic 6,202 + path rect 6,176 + plane
  772 + plane image stretch 14 + accumulator gradient 10; "uniform/buffer load (non-M1)" 12,638 = path blit alone.
- Ops: path blit = mask-select fma on per-instance attributes then a 2D affine (temp * S + temp * S + S); path rect =
  fmul/fadd/fsub/fmin/fmax/fma on temporaries, float cmp (lt, eq) + select; path cubic = the same plus fdiv, fabs,
  int->float cast and dynamic device-buffer loads (binding 1, offset not constant); plane* = int and/or, int cmp
  (eq, ugt) + select, fma.
- Loads: every load of path blit / path rect is a uniform word at a constant, word-aligned offset (blit: one buffer,
  6 words in bytes 0..52; rect: two buffers). Their shared-register placement is the measured DMA form (cap23 ubo
  layout; PDS data word = buffer address + (offset & ~3), capm16s) - nothing to capture for them. Unmeasured on the
  vertex side: dynamic device-buffer loads (path cubic, behind ALU anyway) and gapped word ranges (6 of 14 words,
  one DMA vs several: open). No load run added.
- Code: `select_vertex` no longer refuses a constant-offset buffer word that is not yet used; the refusal lands on its
  ALU user (test `constant_buffer_word_refused_at_its_alu_user`). Census: ALU 25,812 binds, load 0. Relabel only:
  drawable is unchanged by this change (checked with the change reverted on the same tree: 24,954 both).
- valu4 was not valid as left: no pred.sha256, a stale /private/tmp path in jobs.txt, one value per field, and its
  4 runs are uniform-only, which TARGET4 8.2 says leaves the vertex program. 14 runs added with one per-vertex operand
  R2 = pos.z (0.5, vcomp=4): op (min, max, div), shared index of min (y, z, w), predicate under select (lt, eq, gt),
  consumer of a temporary (add, min, mul), output component of min (x..w). Old 4 runs byte-identical (spv sha
  unchanged). pred.txt sha256 ac2e6806e5b04548d8bd098eae8b84319aa39e9417c641df99e8570593019117. Run command in
  $PVRSP/valu4/README.md (`sh $PVRSP/valu4/go.sh`). Not covered: fabs, cast, int ops (plane, 796 binds).

## 2026-12-18: valu4 decoded (17/17 pictures PASS), fmin/fmax group in vertex.rs
- Frozen predictions scored once: A1 PASS (uniform-only min/max are NOT hoisted, one group each, fragment op bits),
  A2 FAIL (div = one fmul group; the reciprocal of the uniform is not in the vertex program, folded per draw),
  A3/B3 PASS (only cond bits change: eq 48, gt 49, lt 44+48+49, = compute/fragment), B1 div FAIL, B2 FAIL (w_min,
  w_minz, w_minw byte-identical: the one used uniform word goes to S3 whatever its component, = our own placement
  rule), B4 partly, B5 PASS. Vendor folded nothing of pos.z (R2 read in every w_* run).
- Shared with the fragment float form: min 13/17/44/53, max + 48, "no B" bit 43; A on 6,12,20,19,29, C on 14,21,25.
  `vertex::minmax_group` (A shared, C attribute register, temp bit 41) and `program_minmax` reproduce w_min, w_max,
  w_miny, w_minzc, w_minwc byte for byte (test `valu4_minmax_programs`). Not wired into `select_vertex`: every
  captured shape also has literals next to a uniform DMA (literal at S6 / S10, not decoded), still refused.
- Not implemented (one value or unexplained): fcmp + select operand fields, uniform-only form (bit 27 on temp
  output groups), fma/fmul temp chains (tmin/tmul), div. Census unchanged by this: compiles 25,583, drawable 24,625,
  vertex ALU refusals 25,812 binds.
- $PVRSP/valu4/rules.txt + rules.sha256 (a8029b49...) frozen. Blind xv_abs is uniform-only + abs, a form the compiler
  does not emit: low value, run only if a phone slot is free anyway.

## 2026-12-23: our vertex program in iOS's UI passes (`platform/src/uivert.rs`, `SMELT_UI_VERT=1` to `3`; offline, nothing run)

### What iOS uses
Recording run1 (`compiler/tools/census.py RUN --vertex`, 135,490 binds) and the 185 passes dumped by shadow runs up to sess10 (604 draws):
| vertex function | binds | dumped draws | our compiler |
|---|---|---|---|
| `fixed_vert_lph_spc`, constant 53 (a scaled coordinate) | 54.0 % | 354 | yes |
| the same, none (colour alone) | 9.4 % | 66 | yes |
| the same, 53 and 54 (two coordinates) | 4.5 % | 16 | yes (new) |
| the same, constant 3 | 0.3 % | 0 | no: depth or point-size output |
| `path_blit`, `path_cubic`, `path_rect` | 18.5 % | 0 | then no; since `vgen` path_blit at level 4 (last section) |
| `downsample_blur_vert_lph`, `std_vert1_lph` | 7.3 % | 57 | yes, the same forms |
| `displayPresentVertex` | 1.4 % | 82 | no library in the recording; attribute-less |
| `variable_blur_vert_lph` | 1.4 % | 13 | yes, the form with two coordinates |
| `sdf_filter_vert_lph`, `std_vert0_lph` | 2.1 % | 16 | then no; since `vgen` sdf_filter at level 4 (last section) |

### The forms (`vertex.rs` `captured_start`, test `ios_shapes_are_whole_captures`)
Position = matrix * R0-R3, stored first, then 0 to 2 scaled coordinates, then at most one half4. Six forms, each equal **word for word** to the vendor's compile of an
own GLSL twin: learn3 `w_p`, `w_p_c`, `w_p_a_c`, `w_p_a_b`, `w_p_a_b_c`, cap23 `s_mt`; so are fetch registers, buffer DMAs, vertex header, size word's inputs and the start's
high word (2 in all six; `s_order`, the same work in another order, has 0, so it is no rule and no other program gets one).
`fixed_vert_lph_spc` from the recorded library gives the same words. The colour-alone form is HM1, which ran as ours (hm_asm1, hm_asm2).
- New from these captures: R8 and R9 as a half's source (C bit 27) and as a result (word 1 bit 1); the wait bits of an output group in front of a scaled coordinate
  are 4 | 8 with counter 3, but plain 4 behind a half's output (`xs_fullord`, `w_c_a_p`). The wait bits are matched, not understood.
- `w_*` are compile only. `s_mt` and HM1 were drawn.

### Against iOS's live programs: another program, on purpose
The live compile of the coordinate form has 94 words, ours 45 (colour alone: 92 and 54). Each difference has a cause: metal2vulkan's buffers are addresses, so the vendor's
per-draw program computes them and the vertex program loads the constants itself; multiplies and adds are separate groups, ours are fused; it writes a point size.
- **Fused or not:** over the 2,970 distinct vertices of every dumped draw `uivert` takes, both ways give the same bits. The ground is narrow: all matrices are axis-aligned with w = 1 and all
  32 scale/offset sets have offset 0, where the two always agree. A rotated matrix or a coordinate with an offset may differ in the last bit.
- **Point size:** the last output, so nothing else moves. Without it: count one lower, item 17 without bit 18 (v27 and o17 against v00 and o04), the header of that count.
- **Kept from the vendor:** vertex PDS code, fetch, varyings' words, item 21.
- **The one state combination no dump holds:** no point size with item 21 = 000006a0. Item 21 is PPP_CTRL (GFXOWN-NOTES 3.1), its bit 16 unexplained: clear in every live iOS draw, all with a
  point size (356 dumps); set in the captures, with a point size (34) and without (2,710). So the bit does not follow the point size, but clear and without one was never seen. If a
  draw goes missing on the phone, look here first.
- **Shared program:** one DMA and no USC program (`f4001000`, size word 00010002: every capture with one block) from the end of the draw's push block. In the
  captures the registers are filled by two or three DMAs; one DMA over the same registers uses decoded fields only, but that pairing with S8 is ours.
- **Which varyings** a pipeline has is read off the vendor's compile: one set alone may fetch the same words to the same registers, count the same outputs and components.

- **Which slot has what**, read by hand from the live programs of all five forms with varyings (attribute register of the group before each output): the first coordinate (R4, R5) in slots 4-5, the
  second (R6, R7) in 6-7, the colour behind them, the point size last: ours are the same.

### Result, offline (tests in `uivert.rs`)
111 jobs from the dumps (each pass with the vendor's fragment programs, and with ours at level 4): built with the vendor's vertex programs and with ours, they differ in our words alone, and
`uipass::check` passes them. Ours: 545 of 562 draws (520 of 522 of `fixed_vert_lph_spc`), the dumps of
2026-12-23 04:30. These are the passes with that function; 21 jobs could not be made again by the test. Over all 604 draws of the table above it is 504 = 83 % (82 of the others are
`displayPresentVertex`). In the recording 76.6 % of the binds have a vertex function that compiles: an upper bound, as not every set of varyings is a whole capture. The vendor's stay for `sdf_filter` (a moved coordinate beside the matrix), `std_vert0` and `path_blit`
(not compiled), and 2 draws where the driver keeps only the colour's alpha (3 components: no set of whole varyings fits). Every bit of our programs, code, start, header, output count and
constants, and of the draw's stream, state and PDS blocks, flipped: refused, for each form. With `SMELT_UI_OWN=4` 8 more draws have no room (`vert-room`): 44 of 64 words are used, our 20 start at 40.
Without that gap they would fit. The constants end 4 words before the push block's end: at the very end `multi::read` takes them for a literal block and the job does not read back.

### Where colour and coordinate lie together (open label, no fault found)
In `w_p_a_c` and in the live programs with 11 outputs the coordinate is in slots 4-5 and the colour in 6-9 (live: the colour's alpha goes to slot 9, decoded from the output group
behind its conversion). Both have the iterator block `030c0202 / 03040a0a`. With one offset per slot, 2 + 2 (slot - 4), as every other capture has it, that block is {u, v, red, green}
and {blue, alpha}, not "colour at 2, coordinate at 10" (SOLVER-NOTES round 6, `uiown::iterators`). `uiown` is not affected: its program and block are the captured ones for
this same layout, whatever the parts are called. But the block the compiler makes by itself for such a pair (coordinate 2, colour 6) is no capture's.

### On the phone (2026-12-23): vert1 14 of 14, vert3 30 of 30, both3 30 of 30 EQUAL
52 of 250, 68 of 73 and 38 of 42 draws with our vertex program; both3 (`SMELT_UI_OWN=4` too) has 6 passes with every program ours. So no point size with item 21 = 000006a0 draws. Logs: PHONE-RUNS.

### Fused or not: what to watch for (`pvr/tools/fusedcheck.py`, arithmetic only)
Ours fuse multiply and add, iOS's through Vulkan do not. Exact arithmetic over made-up inputs, 4,000 each; that the hardware's three-operand group rounds once is assumed.
| input | other bits | another 1/256 pixel or filter weight |
|---|---|---|
| corners: the screen, moved, scaled (every dumped pass) | 0 | 0 |
| corners turned by up to 3 degrees; by any angle; perspective | 4 %; 24 %; 20 % | 0; 0.1 %; 0.1 % |
| coordinate in texels, no offset (every dumped draw); offset, side a power of two | 0 | 0 |
| coordinate in texels with an offset, another side | 17 % | 0, at most 2.4e-4 texel |
| a coordinate between the corners | 15 % | 0.1 % |
So: icons that shake or turn, 3D transitions, and parts of an atlas whose side is no power of two. A difference there is single pixels at an edge, or one step of colour; missing or moved
draws are something else. The twins that do not fuse (`precise`) are `v9_pp_*` in package learn9 (`gen9v.py`); with them the compiler could give iOS's own rounding.

## 2026-12-23: vertex programs are readable; how results, outputs and registers wait for each other (`pvr/tools/learn/vdec.py`)
Every bit of a vertex float group has a field now (banks from the fragment agent's fdec.py). 22 of 22 readable programs of learn3 and learn4 give what their GLSL gives, none misread; 12 are not read, by name
(vertex number, program per draw, reciprocal and roots, one table constant). Fit data: learn9 is the blind test.
Scheduling, over the distinct programs of cap3 to cap22, c23vs, valu4 and learn1 to learn4 (scripts local, `$PVRSP/hybrid/vert/work/sync2.py`, `slot2.py`, `temps.py`):
| field | reading | evidence |
|---|---|---|
| output group bits 10-11 | the slot (1, 2, 3 in turn) its read of the register is noted in; 0: none (R7 ran so) | all output groups |
| group bits 65, 68, 69; output bits 21, 20, 23 | wait until slot 1, 2, 3 is done | a register an output still reads is written again only after such a wait: 1,170 float groups, no exception (3 in programs with integer groups); the last output waits for itself, 225 of 225 |
| group bit 23, bit 41 | an output will read the result; which of two marks it sets | bit 23 with a result to an output, clear with one that only groups read (28) or one handed on (637) |
| output bits 16, 17 | wait for mark 0, 1 | = bit 41 of the group that made the value, 526 of 526 |
| (none) | a group that reads another group's result needs no wait, also right behind it | 33 of 33 |
| start's high word | twice the number of temporaries (bank T) | 286 of 286; supersedes "no rule" for `doutu_hi` |
| stream w23, bits 22 up | registers of bank V, in twos, at least all that are used | no exception; 9 programs have one more than they use |
This explains what vertex.rs copied: M1's word 2, the bits 20-23 before a scaled coordinate, and bit 20 of the second half output.

## 2026-12-23, later: programs made group by group (`compiler/src/vgen.rs`), `SMELT_UI_VERT=4`
- **learn9** (124 vertex programs). `vdec.py` frozen (e99e8696) before anything was opened: 22 equal, 4 misread, 98 open by name. After the changes read from the even half (values handed on as in
  fragments, a test against zero, a second maximum, the reader's second binding): 111 equal, 0 misread, 13 open (reciprocal, roots, bits as integers, the vertex number). On the held half the
  frozen one had 14 equal and 0 misread, the changed one 53, later 54. A script of mine then printed at least three programs of the held half: it counts as seen from there on.
- **The encoder** (`Group::words`) gives 2,203 groups of captured programs again, bit for bit, read by a separate reader in the test.
- **Multiply and add apart** (`apart`): the six matrix forms equal `v9_pp_*` word for word (492 words), start included. iOS's live programs have the same separate operations (16 multiplies and 12
  additions for the matrix, 2 and 2 for a coordinate, no fused one), so `uivert` uses these now. The fused ones stay for a shader that states fused operations.
- **Everything else** (`select`): results go to fetched registers nobody reads any more, then to temporaries; waits and marks by the rules of the table above; `check` holds the finished program to them
  once more. Against the shader's own IR in software: path blit and path rect on 200 inputs each, 2,167 random programs, the same bits. Not the vendor's words, and not run on the GPU yet.
- **Start's high word**: temporaries in twos (0, 1, 2, 3 temporaries give 0, 2, 2, 4; 411 programs), not one by one as the table above says. 60 more programs have integer groups the decoder does not
  read; the temporaries that do show there never exceed the word. iOS's live programs agree higher up: 16, 17, 21, 25 give 16, 18, 22, 26.
- **Instance rate** (`v9_in_*`): the second fetch word has bit 15, the data have both strides, {address, size} and control of each; the draw record has the instances in word 1 and the first instance in word
  3. The data are the same for 1 to 4 instances and for a first instance. `uivert` fetches a mask per vertex from a page of ours and the record per instance; more than 256 vertices are refused.
  Code, data and the block's size word equal 8 captures (test `the_fetch_by_instances_is_the_vendors`). They show 4 and 6 words of 24-byte records, which is path blit without and with its colour. path rect
  loads 5 words of 20 bytes: refused as `vert-instances`; a capture with that record is wanted. It has been compiled and run in software only, never made into a job.
- **Halves**: arithmetic in half in a vertex function is refused (`half-rounding`), a half from a float vertex format too. iOS's functions here only move halves.
- Dumped passes (2026-12-23 05:50): 804 of 812 draws at level 4, all but `std_vert0` (6, not lowered) and two that keep the colour's alpha alone. These are draws. Of the recording's binds path blit has 9.4 %, path cubic 4.6 % and path rect 4.6 %; only the first is ours.

## 2026-12-23: what path rect and path cubic still need, and the capture package capvin (prepared, NOT run)
- **path rect** (4.6 % of the binds): one fetch, 5 words of a 20-byte record by instances. The program compiles and runs right in software; only the record is not captured.
- **path cubic** (4.6 %) uses the instance number for two things only: `(id & 0xffff) >> 3` picks a 40-byte record, `id & 7` gives t0 = n / 8 and t1 = (n + 1) / 8. Three ways:
  1. records every 8 instances (a vertex binding's step) and {t0, t1} per instance from a page of ours: no instance number in the program. Needs the step's form in the fetch code.
  2. the record copied by the CPU for each instance with {t0, t1} behind it, 48 bytes: needs no step, only a wider record; costs a copy a draw.
  3. the instance number itself. The vendor's vertex PDS code writes it to a register (`v9_cu_idx`: code word f0002b01, data word 80000042) and integer groups take it apart. One capture with one
     layout: not decoded.
  Beside that, for all three: a reciprocal (one group of one word, `....1a`, a handful of captures) and a sign taken by bits, `(x & 0x80000000) | 1.0`.
- **capvin** (`pvr/sh/gencapvin.py`, 163 own shaders, compile only): records of 4 to 64 bytes with 1 to 12 words, whole, from the middle and in other cuts; steps 2 to 256; two bindings; the instance
  number alone and beside fetches; reciprocals and bit operations by source; whole shapes of our own by each of the three ways. 32 fetches are predicted and frozen, the bar is in its pred.txt.
  The reader was tried on learn9's captures: 5 of 5 right, a planted wrong prediction found.

## 2026-12-23, evening: capvin's answers; path rect and path cubic
- **capvin** ran: 163 of 163 compiled. The 32 frozen fetches: 32 right, so by the bar set before the run records of whole words up to 64 bytes with 1 to 8 words are taken: path rect's too.
- **A step of more than one instance**: three words, `c1608042 d3b08002|i<<5 c0610042` (i: 32-bit index of the step, preload counted), divide the instance number; the fetches behind them have bit 16
  in place of bit 15. The step is plain data: 2 to 255 give the same code (10 values with i = 5, 4 with i = 18); 256 gives another word. A first instance changes nothing in code or data.
- **The vertex block's third word**, top digit: 1 with 2 to 5 words of PDS code, 2 with 6 to 8 (321 captures).
- **The instance number**: a DOUT of one word (`f0002b01`, `f0009301`, .. and data `80000042`). Read, not used: path cubic does not need it.
- **Reciprocal**, one word `..1a`: source V in bits 9, 13, 19, 22 (bank V: 27), result in 7, 8, 16, 20 (bank V: 23), slot in 14 and 12 (1, 2, 3), bits 10 / 15: the source is an ALU result with mark 0 / 1.
  Bit 17: square root's kin. 60 captures, no exception: marks as said, no reader before a wait for the slot, and no output takes a slot a reciprocal still has.
  A division is the product with the reciprocal. Not covered: |x| as its source (two words), a temporary, a uniform.
- **Path cubic** (`passes::path_steps`): the record steps every 8 instances, t0 and t1 come per instance from a page of ours, and the sign by bits is a compare: the difference it is taken of cannot be
  -0 while the target's size is 1 or more, which each draw is held to (`vert-domain`). A NaN is left out of that proof.
- **State item 18 with a flat varying**: one flat vec4 alone is `00000400` (cap3 `v23_flat`, learn8 `f_pbf_1` to `3`, `f_pbp_3`; a fragment that does not read it: 0), and so is iOS's path blit with
  its colour (set2: item 17 `09050000`, position, colour and point size). Whether bits 10 up count vec4s or say something else is open: no other value was ever seen, and `uivert` takes this word alone.
  Live path rect has `00000003` with 8 outputs, live path cubic `00000006` with 11: smooth.

## 2026-12-24: which of iOS's vertex functions are not ours, and what each lacked
Shares of the 161,501 draws of run1's UI part. The list is `compiler/examples/vlist.rs` on rows of the recording (kept beside it, not in git): it names everything a function lacks, not the first refusal.

| Function | Share | What it lacked | Now |
|---|---|---|---|
| `displayPresentVertex` | 1.16 % | loads by the vertex number | a fetch of two vertex buffers, vec4 and vec2 (cap5 `o14_v4b2`): `SMELT_UI_VERT=6` |
| `std_vert0_lph` | 1.16 % | one varying is undefined in the shader | dropped where nobody reads it: the captured matrix program; read by somebody, it stays refused |
| `fixed_vert_lph_spc`, the colour's alpha alone | not visible in run1; 4 of 454 dumped draws | the driver hands on one component of the colour | level 6, if the vendor's own program moves that half (`vgen::moves_high_half`) |
| `plane__vertex`, `accumulator_gradient_vertex`, `plane_image_stretch_vertex` | 0.66 % | compares on the vertex number | level 7: a table of floats by vertex, made by the interpreter |
| `fixed_vert_lph_spc`, constant 3 | 0.30 % | a point size, and a position of two words | open: 249 of its draws are lines, 235 points, none triangles |
| `mask__vertex` | 0.29 % | integers of 16 and 32 bits by instance | level 7: made floats by the CPU, exactly or refused (`vert-domain`) |
| `primitive_*`, `path_exterior`, `stroke_*` | under 0.1 % each | branches with loads in them, arrays, a switch | open: our lowering refuses them, so whether an encoding is missing as well is not known |

- **A constant times a uniform** takes the constant from the table: no group reads two shared registers in A and B.
- **On the GPU (2026-12-24):** level 6, see the last section. What level 7 adds is not: none of its functions was drawn.

## 2026-12-24: set4, path blit, path rect and path cubic with our programs on the GPU
Shadow run, library 678bb734 (own-vert 9b4741c), `SMELT_UI_VERT=5`, session, at most 1000 triangles, iOS's Settings scrolled: 332 of 332 passes EQUAL, 1,444 of 1,502 draws ours.
- **Shown:** 21 of those passes draw `path_clear`, `path_rect`, `path_cubic` and `path_blit` into colour 0 (`path_blit_frag_lph`), every draw of each with our program (20 of 20 to 39 of 39), all EQUAL. The
  mask that rect and cubic write to colour 2 is read by path blit, which blends it into colour 0. So the picture depends on the geometry of all three: path blit with its flat colour (43 words), path rect
  (98) and path cubic (188), and with them the record every 8 instances, the page of parameters, the reciprocal and the sign as a compare.
- **That it is visible** is read from set2's dump of the same screen, for set4 kept none of these passes: the shape is a switch that is off, 115 by 36 pixels, colour 0.07 at 0.298, 12 curves of
  which 8 bend, two bars and two blits.
- **Not shown:** `path_clear`'s geometry. It writes 0 to colour 2 before the mask; if 0 was there already, a clear in the wrong place changes nothing. Nor: path cubic with other shapes than such controls,
  passes with more than 364 triangles (most of iOS's have 2000 to 3238), and what `vert-domain` and `vert-instances` refuse, which did not occur.
- set1 and set3 say nothing of paths: Settings had not opened. set2 (level 4) had the vendor's programs for the three.

**The predictions (pred6, pred6b), held against it.** Right: EQUAL, no hang, no wrong slopes, no wrong step; Settings as the place; such passes fit under 1000 triangles. Wrong or missing:
1. pred6, Q4: "path blit, rect and cubic write colour 2, seldom colour 0". In the passes that matter path blit writes colour 0. Corrected in pred6b before the run.
2. Not foreseen: path blit's colour is a flat varying (state word `00000400`), which the library pred6 was written for refused. It would have left path blit to the vendor in just those passes, and an EQUAL
   would have said nothing of it. set2's log showed it, not I.
3. I had put path rect's and path cubic's varyings down as without perspective in my test; live they are plain smooth ones (`00000003`, `00000006`). The code took both kinds, so nothing came of it.
4. pred6b's "path_blit alone could be proven today" (said to the coordinator beside it, not in the file) was wrong for the same reason as 2.
5. Q1 to Q3 name runs at levels 3, 4 and 5; with this library only level 5 was run.

## 2026-12-24: the fragment programs of the path shapes (`compiler/src/pathfrag.rs`)

Attachments: colour 0 BGRA8, 1 RGBA16F, 2 R32F. Shares are of run1's 135,490 binds. Live programs: uicache2; the draws in our dumped passes have the same words (path_clear 10, attachment_clear 13,
path_rect 10, path_cubic 9, path_blit 9 and 1).

| Function | Binds | Share | Live words | What it needs | Now |
|---|---|---|---|---|---|
| `path_clear` | 6,182 | 4.6 % | 4 | colour 2 written alone | the vendor's words |
| `attachment_clear` | 230 | 0.2 % | 5 | colour 1 written alone | the vendor's words |
| `path_rect` | 6,166 | 4.6 % | 19 | pixel y, colour 2 added to | the vendor's words |
| `path_cubic` | 6,182 | 4.6 % | 64 | the same with x and y, a select | a program of our own, 62 words |
| `path_blit` into colour 0 | 6,182 | 4.6 % | 62 | halves, a value of the draw, two targets | ours, 39 words (section below) |
| `path_blit` into colour 1 | 0 | - | 49 | the same without the value | ours, 31 words |

None discards, none has coverage of its own.

**Read, from captures of ours, and right for iOS's programs too:**
- The pair group (y and x of the pixel, or x and y) `43xxe1e0 xxxxxx3a/5a`: first register in bits 19, 41, 53, 18 (1, 2, 4, 8). Ours show 0, 2, 4, 5, 7, 14; iOS's cubic has 6. x first: bits 16 and 37;
  y first: 17 and 38.
- The start word of perspective inputs: their number in bits 10, 6, 11 (ours: 1, 2, 3, 4, 6; iOS: 3, 6).
- The tile read's register: bits 12, 8, 13 (ours: 0, 1, 2, 3, 5; iOS: 6, 7). `isel::tile_read_word` takes bit 13 for the tile word's bit 2 instead. In the reads looked at (tile words 0 to 3) bit 13 goes with the
  register alone; where the tile word's bit 2 stands is not known, so its words 4 to 7 should be refused.
- Temporaries (second start word): registers in use, rounded up to an even number, at least 2 (54 of 54).
- Scheduling, in the 56 programs of this shape (start, position, float groups, tile, write): bit 55 on the first float group, always; bit 65 on the group right before the first reader of an iterated
  input (25 of 25; two more have no group there); bits 23 and 41 on the last group that touches register 0 before the tile is read into it (12 of 12); bit 23 besides on the last group before the write.
  Outside this shape these bits say more, and are not explained.

**path_rect** rounds the clamped length to half in iOS's function, the vendor's live program does not (nor does ours: `unrounded`). Run on numbers the live words are the function without that rounding
in 4,000 of 4,000 cases.

**path_cubic**: the vendor's order of its 24 groups stands in iOS's program alone, so it was not copied. Ours is scheduled by the rules above, every value in a register: 24 groups, 62 words (64), 10
temporaries, as the vendor. A product used once is one operation with its sum, as in the vendor's. `pathfrag` gives this one program or refuses (`CUBIC`).
- Both programs decoded by `fdec.py` and run on 20,000 random cases give the same bits in all of them. That is arithmetic on this Mac, not the GPU, and it runs the groups one after the other: it
  cannot see a wait that is missing.
- So every way a group follows another in it was looked for in 1,946 programs of ours and 262 of iOS's, with no scheduling bit on either: a compare right before its select 295 times in ours, a result
  read by the next group in ours in 5 of 7 kinds. A clamped fused result read by the next group (3 places) stands in iOS's alone, 18 times.
- Three operand combinations stood in no capture of ours, only each field of them: read since, by `cappath2` (section below).
- **Not drawn yet.** What would show it: a shadow run with this program switched on, for path blit carries colour 2 into colour 0. No capture package can.

**Relatives:** the only other one by name in uicache2 is `pathFragmentShader` (one target, a flat colour, 15 words): the general path's. `primitive_*`, `path_exterior` and `stroke_*` fragments are
not in it, so there is no program of the vendor's to hold ours against.

**Mistakes on the way:** `801276aa` was first called iOS's alone; 55 captures of ours have it (only learn8 had been searched). Bit 65 was first read as "keeps place 1": 2,640 live groups said no.
`fdec.py` passes over bits 23, 41 and 64 to 69 without a word: "every group decodes" does not mean that every bit is explained.

## 2026-12-24: levels 6 and 7 on the GPU, and why `plane__vertex` and `mask__vertex` never come
Shadow runs, library 2324aa6c: set6 (level 6) 187 of 187 passes EQUAL, 1,034 of 1,034 draws ours; set7 (level 7) 342 of 342, 1,950 of 1,950; home1 (level 7, page drags) 172 of 172, 972 of 972.
- **Shown:** level 6's `displayPresentVertex`, in 20 passes of set6.
- **Not shown:** all that level 7 adds (the table by vertex, integers by instance). Its functions were not drawn, so set7 and home1 say of level 7 only that it does no harm.
- **It is not the screen.** The functions are RenderBox's (`RB::`, what SwiftUI draws pictures with; library 88b0364a). In run1 it draws in frames 0 to 250 (the start and the first home screen) and 1600 to
  2100 (page drags and the folder), 20 to 484 draws in 100 frames, and nothing while the screen rests. home1 dragged pages.
- **It is the attachments.** In run1 every pipeline of RenderBox has MTLPixelFormat 105 as colour 1 (colour 0: 542, 80, 115, 65, 550), and nobody else has it. Our UI passes know (80), and (80, 115, 55):
  the logs refuse the rest as `ui-attachments`, with [(80), (105), (80)] as the example, 224 times in set7 and 323 in home1. `mask__vertex` comes with 542 as colour 0 alone.
- So no screen can show level 7 until such passes are taken. More passes wait for format 542 as a texture (`ui-texture-format:542`): 3,904 in home1, 1,234 in set7.

## 2026-12-24: cappath and cappath2 read; path_blit written
Both ran on the phone, compile only, all shaders with bad=0, predictions unchanged (f7062ff4.., 4cdd741c..).

**cappath (58), against its predictions**
- WORDS, 3 of 4 right: of our own GLSL the vendor makes iOS's live `path_clear`, `attachment_clear` and `path_rect`, word for word. `path_cubic`: another order (62 words).
- READ, 1 of 9 right: **the bar is missed.** The reader looked for one value multiplied by itself in registers, and the vendor hands one side on; so it saw nothing in 8. Read by hand the words name the
  right register each time, but `tr_*` gave only registers 0 and 1. The blits read into 2, 4 and 5. `pathfrag` allows 0 to 5, and uses 5.
- **The vendor drops every rounding to half between operations.** Each of 15 shaders with such roundings has its twin's words without them, in products, sums, clamps, inputs, tile reads and constants.
  So "half-rounding" as a refusal for the live program's sake is a question of what the vendor really makes, as `path_rect` showed.
- **The groups `..ca 00000800 80400034` are no roundings, as I had written, but reads of flat inputs.** Source register: bits 18, 22, 21; result: 9, 10, 23, 24; bit 11: a mark. The first group that reads a
  result of mark 0 has bit 55, of mark 1 bit 56. 36 reads in `tr_1` to `tr_8` (sources 0 to 7, results 0 to 10); in iOS's two blits the fields put red, green, blue and alpha where they are packed.

**path_blit** (`Shape::Blit`): s = |colour 2| held to 0..1, q = colour * s, colour 0 takes (q.rgb * g, q.a) or colour 1 takes q, colour 2 takes 0.
- Made from fields, and meant to be the vendor's words for our own shader (`b0_ios` 39, `b1_ios` 31). Two pairs of write words are used whole.
- The live programs are longer: they choose between two reads by a branch and load g through an address. Those groups stay unread, and are not needed. On 20,000 random cases each, run as decoded, the live
  programs and ours pack the same four halves.
- **Not drawn.** g comes from our own block here. Equal pictures in a shadow run have to show it, as for the cubic.

**cappath2 (51), against its predictions:** VALUE 48 of 48 right: decoded and run on numbers each program is its GLSL, bit for bit. FORM, by combination, all on plain registers, all clamped:

| Combination | Bar: 3 shaders, 3 sets of registers | |
|---|---|---|
| a*b - c, C negative | 16, 8 | right |
| c - a*b, A negative | 16, 8 | right |
| a - b, C negative | 4, 2 | **wrong** |

The vendor writes a clamped difference mostly with the subtracted register in A, negative (12 shaders, 6 pairs). `path_cubic` had the other form once; it has the vendor's now, and `pathfrag` refuses
the other. The program is another one by that: 62 words, sha256 165c5afb.., again the live program's bits in 20,000 of 20,000 cases.
