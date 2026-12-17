# Vendor bytes left in the rawtri render, and how to remove them (M1 preparation, offline, 2026-12-17)

Nothing was run on the phone. Inputs: rawtri's `sz32/tri.cmd` + `sz32/tri_va.bin` (= r03, 31 buffers), the 96 captures
that hold the same addresses (`lin32`, `cap2/size` s01-s16 (log+map) and s14/s15 (va), `tri/` r02-r11 (log+map),
`fragcap/` f00-f11, `cap2/frag` b00-b33, `cap3/vert` v00-v30), Mesa `pvr_rogue_fwif.h`, `ppp.xml`, `cr.xml` (scratchpad
`mesa2/`, Rogue only: Mesa has no Volcanic PPP/VDM/3D description). Labels: **[meas]** read from the captures,
**[fit]** a rule that reproduces every capture it was checked on, **[test]** a fit that also predicted a capture it was
not made from, **[guess]** one sample or a shape match only, **[unk]** unknown.

Tool: `tools/gfxreach.py TRI_CMD TRI_VA_BIN [--all]` (walker, below). Scratchpad (vendor data, never into git):
`gfxown/gen.py` (makes the run inputs of section 4), `gfxown/cmpall.py ADDR:N ...` (one address over all 96 captures),
`gfxown/g0..g3/`, `g5/`, `gfxown/p_*.patch`, `gfxown/rawtri_dry` (host build of the current rawtri.c, `--dry` only).

## 1. What the render reaches (`gfxreach.py sz32/tri.cmd sz32/tri_va.bin`)

Roots: TA +0x10/+0x18/+0x48/+0x50; 3D +0x54, +0x88..+0xa8, +0x1c8..+0x1d0, +0x1e0..+0x1e8; geometry context (4 records);
fragment context +0x8; the VDM stream at 0xeb00002000 (no command word names it, GFX-NOTES; rawtri keeps it there).
Followed: Volcanic DOUT words (D: source x bsize, U: USC to the end word, W: value), USC descriptors {exe >> 2, hi},
state block +0x10/+0x14 -> PDS indirect entry 0xed00000000 + 16 x index, image-state words 0x04xxxxxx
(0xf040000000 + 16 x index, [inf]), address-shaped 64-bit pairs in DMA'd data ([inf]). The TDM readback copy (a second job)
is walked apart. Same caveats as reach.py: USC code is not searched (undecoded fields could hold addresses), and the
hardware/firmware may read things through heap base registers we cannot see (the FBC header is one, [meas TARGET-NOTES]).

Status column: **ours** = a tool of ours generates it from fields and a check reproduces the captures (vtx.py check,
mksize.py, mkfpatch.py); **ours-able** = every word decoded here, no generator yet; **copied** = vendor bytes, not
understood; **unused?** = reached by nothing we supply (run plan decides).

| # | VA, size | Non-zero | Who points to it | What | Kind | Status |
|---|---|---|---|---|---|---|
| 0 | 0xda00000000, 0x1000 | 3 words | nothing | PDS heap page 0 | code? | unused? (g1) |
| 1 | 0x8000000000, 0x3000 | 85 words | nothing | [unk] | data | unused? (g1) |
| 2 | 0xe000000000, 0x1000 | 66 words | nothing | USC heap page 0 | code | unused? (g1) |
| 3 | 0xf000000000, 0x1000 | 4 words | nothing | [unk] | state | unused? (g1) |
| 4 | 0x8000020000, 0x1000 | 115 words | TA +0x18 -> +0xd80 (4 words) | **state record** `0006ea34 00002010 003751b0 00010080`: w0 << 3 = term+0x10, w2\|w3.lo << 32 = term+0x20 [meas: follows term in all 13 forms, r05 clear-only too]; w1, w3 bits 8+ constant | state | pointers ours-able, w1/w3 copied. Rest of the page (0-0x3d8, 0x980 term block of buffer 20, 0xc00 source of PDS 0x1da00 ...) unused? (g3) |
| 5 | 0x8000021000 | 0 | nothing | | | zero |
| 6 | 0xe000210000, 0x2a000 | 1174 words | geom ctx PDS DOUT U | 8 context store/resume USC programs 0xe000216300..0xe000216950 | code | copied; preemption only [inf, as compute]; rest of buffer unused? (g2) |
| 7 | 0x8000022000 | 0 | TDM +0x8 | copy only | | zero |
| 8 | 0xda00010000, 0x9000 | 289 words | geom ctx records | 8 PDS programs `dout.W, dout.W, dout.U end` + data (0x12e20..0x1301c), 4 SP programs (0x12d00..0x12e1c, SP words then `halt?`) | code+data | PDS decoded, SP words copied; rest unused? (g2) |
| 9 | 0x8000120000, 0x2000 | 0 | frag ctx +0x8 | fragment context store buffer [inf] | scratch | zero, keep |
| 10 | 0xfa00002000, 0x1000 | 11 words | nothing we supply | PMMETA table of the 3 HWRT sets [inf GFX-NOTES] | kernel/FW data | not vendor code; not tested (PM risk) |
| 11 | 0xe00023a000 | 681 words | nothing | USC (compute-era code; 0xe00023af00 is an eor-shaped program started by PDS 0x1d600) | code | unused? (g1) |
| 12 | 0xda00019000 | 127 words | nothing | PDS (compute-era) | code | unused? (g1) |
| 13 | 0xe00023b000, 0xb000 | 7063 words | nothing | USC, vendor internal programs | code | unused? (g1) |
| 14 | 0xda0001a000, 0x4000 | 865 words | 3D +0x1c8/+0x1cc, +0x1e0/+0x1e4, VDM w2, w22, 0xed entry | descriptors 0x1d680, 0x1d780, 0x1db80; PDS code 0x1d700, 0x1d800 (`f4001000`), vertex 0x1da80, shared 0x1db00, fragment 0x1dc00 | code+data | vertex/shared/fragment **ours** (vtx.py); bg/prbg code + descriptors ours-able. Unused?: 0-0x3404, 0x1d600, 0x1d880/0x1d900 (a third bg-shaped pair), 0x1da00 (g2), 0x1d980 (kept for run 9) |
| 15 | 0xed00000000, 0x6000 | 629 words | state block +0x14 = 0xd1 | PDS indirect entry 0xd10 (section 3) | state | ours-able; other entries unused? (g2) |
| 16 | 0xe000246000, 0x4000 | 2439 words | descriptors + DOUT U | bg 0xe000249280, prbg 0xe000249300, vertex 0xe000249480, shared 0xe000249580, per-pixel 0xe000249600, per-draw fragment 0xe000249680 | code | fragment G0-G3 **ours** (fields), rest copied; 0xe000249380, 0xe000249400 and everything else unused? (g2; 0xe000249400: p_spm) |
| 17 | 0xda0001e000 | 232 words | nothing (0xed entry 0xd0 = 0x1ee0 << 4 points into it) | PDS | code | unused? (g1) |
| 18 | 0x8000363000, 0x8000 | 10 words | nothing | 1.0 x 5, 1 x 5 [unk] | data | unused? (g1) |
| 19 | 0x800036b000 | 0 | nothing | | | zero |
| 20 | 0xeb00001000 | 2 words | nothing | `00008260 0100c020` = a terminate-only VDM stream (same shape as the clear-only stream, term at 0x8000020980) [meas shape] | stream | unused? (g5, separate approval: terminate) |
| 21 | 0xec00000000 | 2 words | none visible (hardware via heap base [inf]) | FBC header of the target | state | gone with the linear target (TARGET 6.5) |
| 22 | 0xf040010000 | 7 words | nothing (also not the copy, as far as walked) | image states (one for 0x8000371000) | state | copy path; left in every run |
| 23 | 0xeb00002000, 0x20000 | 31 words | (fixed place) | VDM stream | stream | **ours** (vtx.py), constant words copied |
| 24 | 0xda0001f000, 0x20000 | 22 words | VDM, state block, 3D +0x54/+0x1d0/+0x1e8 | PDS data: vertex, fragment, shared (ours); eor descriptor 0x1f070 `00092800 0`; bg/prbg DMA data | data | ours / ours-able |
| 25 | 0x8000375000, 0x20000 | 36 words | DMA sources, VDM, state record | push constants, colour (ours), literals, **PPP state block** (section 3), draw record, term block (section 3), clear word 0xff400000, image-state word 0x04001100 | data/state | ours except the copied constants listed in 3 |
| 26 | 0xe00024a000, 0x11000 | 10 words | 3D +0x54 -> 0x1f070 | end-of-render program (section 2) | code | copied (4 words known per layout, TARGET 6.5) |
| 27 | 0xf040011000 | 6 words | image-state word 0x04001100 (prbg DMA) [inf] | colour target image state | state | ours-able (TARGET 6.3) |
| 28-30 | 0xf040031000, 0x8000395000, 0xda0003f000 | | TDM command | copy source state, TDM stream, copy PDS (code `f4001000`, data, descriptor {0x5ce8, 2} -> 0xe0000173a0, **not in tri_va.bin**) | copy job | dropped with the linear target |

Outside tri_va.bin (rawtri's own zeroed allocations): 0x8000122100 (TA +0x10, 3D +0x90), 0x800011f080/f100 (TA +0x48/+0x50,
3D +0x98..+0xa8), 0x80000bc000/d5000/ee000 (geom ctx DOUT W values: VDM context state buffers [inf]), 0xeb00000000 (geom
ctx +0x8). The copy's USC program 0xe0000173a0 is in no prepared buffer, yet the copy worked 6+18 times: so either the
descriptor is not {exe >> 2} for the TDM, or the program lives in memory the kernel/firmware maps [unk].

Summary: the render reaches 12 of the 31 buffers (4, 6, 8, 9, 14, 15, 16, 23-27), the copy 4 more (7, 28-30); 13 hold bytes
nothing we supply points to (0, 1, 2, 3, 10, 11, 12, 13, 17, 18, 20, 21, 22) and 2 are zero (5, 19), and inside the reached buffers 6, 8, 14, 15, 16 and 4 most bytes are unreached.
Vendor **code** the render does reach: 6 USC programs in buffer 16 + 0xe00024a000, the 2 bg PDS one-word programs, and the
context-switch set (8 PDS, 4 SP, 8 USC programs). Everything else reached is data/state with layouts measured.

## 2. The programs around the pixels, decoded as far as the known ISA goes

All words as stored (little-endian u32). Forms over all 96 captures from `cmpall.py`.

| Program | Started by | Words | Forms over 96 captures |
|---|---|---|---|
| bg 0xe000249280 | 3D +0x1c8 descriptor 0x1d680 {0x924a0, 0x10002}; PDS 0x1d700 `f4001000` = `dout.D data[0:1], data[2] end` with data 0x1f080 {0x80003751c0, `90000001`} = 1 word (clear 0xff400000) -> common store ao 0 | `04828e0b 80400800`, `800101dc`, `800076aa`, `8000031c` | 1 (all) |
| per-pixel 0xe000249600 | 0xed entry word 0 (0x1db8 << 4) -> descriptor 0x1db80 {0x92580, 2/4/8} | identical to bg in every non-varying capture | 1 + the varying forms of ISA-FRAG 4 |
| prbg 0xe000249300 | 3D +0x1e0 descriptor 0x1d780 {0x924c0, 0x10002}; PDS 0x1d800 `f4001000`, data 0x1f090 = 1 word 0x04001100 -> ao 0 | `4301e1e0 d091a13a`, `3380303e 42400008 820d0100`, `800101dc`, `0000029c 80040000`, `8012686a`, `8000031c` | 1 |
| 0xe000249380 | descriptor 0x1d880 {0x924e0, 0x10002} + PDS 0x1d900 `f4001000`: referenced by nothing | byte copy of prbg | 1 |
| eor 0xe00024a000 | 3D +0x54 -> 0x1f070 {0x92800, 0} (no PDS code word found) | `0000019c 80000400`, `0080019c 80004420`, `0000419c 80010400`, `000050aa 21000030 8000000e`, `8000031c` | 2: FBC (87) / no FBC (9: +0 `2520019c`, +4 `80000478`, +c `80004480`) |
| 0xe000249400 | descriptor 0x1d980 {0x92500, 0}: referenced by nothing | `0000019c 800004LL`, `6520019c 800044MM`, `2420019c 80010488`, `0000419c 80014400`, `5158c210 0290340d 04042208 80000021`, `010054aa 21000030 8000000e`, `8000031c` | 9 (table below) |
| 0xe00023af00 | descriptor 0x1d600 {0x8ebc0, 0}: referenced by nothing | eor shape, `2420019c 80004408` in group 2 | 1 |

What is decoded and what is not:
- **bg = per-pixel [meas]**: word-identical. Group 1 is the convert form of ISA-FRAG with source S = 0 (bits 14/21/25),
  reading sh0 = the DMA'd word. So bg writes the clear word, per-pixel writes what the per-draw program left in sh0
  (ISA-FRAG 4, [fit]). `800101dc` + `800076aa` (the "dc/aa" pair) are not decoded: **[guess]** the tile/output write.
- **prbg [meas shape, guess role]**: its first group is word-identical to the gl_FragCoord.xy start of b30/b33, and its
  `8012686a` is the `aa` word of the varying captures b24/b26; its input is the image-state index 0x04001100 of the colour
  target. Reading **[guess]**: pixel position -> image read of the target -> output = reload of the tile. That is what a
  Rogue `pds_pr_bgnd` (partial-render background) does, and 3D +0x1e0 is exactly the Rogue `pds_pr_bgnd[3]` offset if
  `pds_bgnd[3]` is at +0x1c8 (Mesa `rogue_fwif_3d_regs` order, no BRN65101 words) **[mesa-position guess]**. A 32x32
  single-triangle render has no partial render, so the program would not run (run 5).
- **eor [meas, guess role]**: started per render; the only program whose words follow the target layout (FBC vs
  linear). `19c` groups: 2 words, w0 byte 0 = 0x9c, byte 1 = 0x01 or 0x41, high half a small value (0, 0x0080, 0x2420,
  0x2520, 0x6520); w1 `8000xxxx`/`8001xxxx` with byte 1 = 0x04 or 0x44. **[guess]** immediate state loads (PBE words) into
  registers, then the shared `aa 21000030 8000000e` group emits. The eor ends in the same 3-word group as 0x249400.
- **0x249400 [meas]**: the words that change, over all captures:

  | +0 / +4 / +8 / +c | Captures | Varies with |
  |---|---|---|
  | `0000019c 80000440 6520019c 80004440` | 77 (all 32x32 FBC) | 1 tile |
  | `.. 80000420 .. 80004420` | s01 s02 (2 tiles) | low byte 0x40 >> log2(tiles) |
  | `.. 80000410 .. 80004410` | s04 s15 r07 r11 (4 tiles) | |
  | `.. 80000408 .. 80004408` | s05 (8 tiles) | |
  | `4000019c 80000400 0128019c 80004400` | s03 (16 tiles) | +0, +8 too |
  | `0400019c 80000400 6128019c 80004400` | s06 (64 tiles) | |
  | `.. 80000440 .. 80004400` | lin32 s08-s12 s14 s16 (no FBC) | +c low byte 0 |
  | `.. 80000408 .. 80004460` | s13 (linear 100x36) | |
  | `.. 80000440 .. 80004420` | **r10 (depth)** | +c halves with a depth buffer |

  New here: depth changes 0x249400 but not the eor. Reading **[guess]**: 0x249400 is the store program of a partial
  render (colour and depth tiles into the SPM buffer, so its layout depends on the tile count and on depth), the
  counterpart of prbg; the firmware would take its address from somewhere we do not supply. Run 9 tests it (separate approval).
- PDS around them: `f4001000` and the bg/prbg data blocks are fully decoded (vtx.py `dout`, `ctrl` build them). The
  descriptor high word 0x10002 (bg, prbg, 0x1d880) vs 2 (per-pixel) vs 0 (eor, 0x1d980): bit 16 **[unk]**, bit 1 as
  DOUTU word 1 in VERTEX-NOTES (temps? [guess]). The eor has a descriptor but no PDS code: **[unk]** whether the hardware
  runs a fixed pixel-event PDS (3D +0x4c/+0x50 `0x47540` is a candidate, not an address in tri_va.bin).
- Not decodable with the known ISA: `dc`, `aa`, `9c`/`19c`, `3380303e ...`, `5158c210 ...`, `21000030 8000000e`. Nothing
  was put in dis.py.

## 3. State words: PPP state block, term block, PDS indirect entry, geometry context

### 3.1 State block st (= VDM word 18 << 2, cb+0x110), 24 words: Rogue PPP state layout [fit, 1 held-out field: test]
Header `00ff0d87` read with Mesa `STATE_HEADER`: present = ispctl (0), fa (1), fb (2), pds_state_ptr1 (7), ptr2 (8),
region_clip (10), viewport (11, count 0 = 1), bits 16-23 (wclamp, outselects, varying 0-2, ppp_ctrl, stream-out size,
stream-out program). Counting one word per item (2 for region clip, 6 for the viewport) gives exactly 20 words + 4 for the
stream-out items = **24 words = the 0x60 bytes between st and the draw record** [fit; 1 word of the stream-out group unexplained].

| Word | Base | Mesa field | Evidence |
|---|---|---|---|
| 0 | 00ff0d87 | STATE_HEADER | constant in all 96 |
| 1 | 20010000 | ISPCTL: validid 8, scenable 1 | constant [guess] |
| 2 | 002e0f00 | ISPA: dcmpmode 7 (always), dwritedisable 1, pointlinewidth 0x0f | **[test]**: with depth (r10, not used for the fit) it is `00020f00` = dcmpmode 1 (LESS), dwritedisable 0 |
| 3 | 0e000000 | ISPB (or FB) | constant [guess] |
| 4 | 0001f020 | pds_state_ptr1 = PDS data of the per-draw fragment program | [meas] 0 without push constants, 0x1f040/0x1f030 in vertex variants |
| 5 | 000000d1 | pds_state_ptr2 = index of the 0xed entry; bit 31 set with varyings / FragCoord z,w | [meas] |
| 6, 7 | 80000000, 0 | REGION_CLIP0 mode 1, right = tx-1; CLIP1 bottom = ty-1 | **[fit s01-s06, s13]**: 64x32 `80000001 0`, 100x36 `80000003 1`, 256 `80000007 7` |
| 8-13 | 16.0 x4, 0, 1.0 | viewport a0 = m0 = W/2, a1 = m1 = H/2, a2 = 0, m2 = 1 | **[fit]** all sizes (100x36: 50, 50, 18, 18) |
| 14 | 29e12e13 | WCLAMP | constant |
| 15 | 04010000 | OUTPUT_SEL: vtxsize 4, rhw_pres | **[fit 9 forms]**: 1 vec4 varying 0x08, 2 -> 0x0c, vec2 -> 0x06, FragCoord.z `04210000` (bit 21 tsp_unclamped_z_pres), point size `05050000` (bit 18 psprite_size_pres, size 5), clip distance `05010001` (plane0) |
| 16-18 | 0, 0, 0 | VARYING0-2 | **[fit]**: vec4 smooth 0x4 (f32_linear), flat 0x400 (f32_flat), 2 x vec4 0x8, vec2 0x2 |
| 19 | 000106a0 | PPP_CTRL (wclampen, flatshade_vtx 1, drawclippededges, clip_mode 1, bit 16 [unk]) | constant [guess] |
| 20-23 | 0 | stream-out size / program | zero in all [guess] |

### 3.2 Term block (VDM words 32-33, term = draw record + 0x20), 0x30 bytes [fit partly]
`02000000` = STATE_HEADER with only **pres_terminate** (bit 25) [fit]; word 1 = TERMINATE0: clip_right = tx-1 (bits 18-26),
clip_bottom = ty-1 (bits 0-8) — the constants +0x194 rule of TARGET 6.2 is exactly this Mesa field [fit s01-s06]; word 2 =
TERMINATE1 (clip_left 0, render_target 0). Words 4-5 `00000400 00000011` (0x01 in clear-only r05) and word 10 = 1: **[unk]**,
copied; the state record in buffer 4 points at term+0x10 and term+0x20. After it: clear word, image-state word.

### 3.3 PDS indirect entry (0xed00000000 + 16 x 0xd1) [meas forms, guess fields]
Base `00001db8 000001dc 10000101 00000000`: w0 << 4 = per-pixel descriptor 0x1db80, w1 << 8 = per-draw ("uniform") PDS code
0x1dc00. With varyings: `00001db8 0 00400900 0001dc00` (w1 = 0, w3 = DOUTI code 0x1dc00 unshifted); FragCoord-only:
`.. 0 00000100 0`; f07 (no per-draw task) w2 `08000101`. Shape matches Mesa's PDS state trio (SHADERBASE, TEXUNICODEBASE,
SIZEINFO1, VARYINGBASE), but SIZEINFO1's fields (uniformsize 23-31, pds_varyingsize 10-15, usc_varyingsize 4-9, temps 0-3)
do not give clean values for w2 **[guess]**. Entry 0xd0 `00001ee0 0 00000200 0` belongs to nothing in this render.

### 3.4 Geometry context data (0xf8 bytes) [meas layout; Mesa match by shape]
+0x8 = 0xeb00000000, +0x10 = 0x80000ba080 (two addresses: Mesa `vdm_context_state_base_addr` and
`ta_context_state_base_addr` order [guess]). Then 4 records of 0x38 bytes (+0x18, +0x50, +0x88, +0xc0), each:
`{1, W1, code >> 4, 00800006, data, 0}` twice (A, B) and `{00005848, SP program}`. W1 = 0x04980000 / 0x049c0000 (records 0, 2)
and 0x04800000 / 0x04840000 (records 1, 3). The 6-word blocks have the same shape as VDM stream words 1-5 (`04800000`,
code >> 4, data-size word, data) [meas], i.e. Mesa `VDM_CONTEXT_STORE_TASK0/1` and `RESUME_TASK0/1` (pds_state0..2), and
`{5848, SP program}` = `TASK2` (stream-out sync program) [guess: names by position]. Two pairs x 2 = Mesa's
`ta_state[2]` x store/resume [guess]. All 8 PDS programs: `dout.W data[0:1] -> data[2]`, `dout.W data[4:5] -> data[3]`,
`dout.U data[6:7] end`: they write a context-state buffer address (0x80000bc000/d5000/ee000/107000, our zeroed GPU-only
buffers) and start one of the 8 USC programs in buffer 6. The 48 words besides the 8 code/data pointers: 8 x `1`,
8 x W1, 8 x `00800006`, 8 x 0, 4 x `5848`, 4 SP pointers, 6 header words: **layout ours-able; meaning of W1/5848 copied**.
Mesa `vdm_context_resume_task0_size` lives in the TA command for Rogue; not looked for here.

## 4. Run plan: which pieces are not needed (10 raw renders, none run)

Base: rawtri's sz32 (FBC target + TDM readback, the setup of 24 good runs). `rawtri --kick c3965a21 0 [--patch P --expect W]`,
with `./tri.cmd` and `./tri_va.bin` copied from `gfxown/gN/`. iOS off, `libikernel` count 0, one run each, **stop at the
first surprise**. All inputs exist in `gfxown/`; each was loaded by `rawtri_dry --dry --kick c3965a21 0` on the host
(packets equal to g0 apart from host pointers) and each patch applied there ("ok patch").

How rawtri reaches each piece: **zeroing** any buffer range = a different tri_va.bin (still 31 records, still mapped:
a read gets zeros, not a fault; no rawtri change). **Replacing a USC program** = `--patch` with one record writing the end
group `8000031c` over its first word (USC heap only, as rawtri allows). **Not reachable without a rawtri change**: leaving a
buffer unmapped (rawtri insists on exactly 31 records: needs e.g. `--omit MASK`), writing PDS/state words at run time
(`--patch` refuses addresses outside 0xe0..0xe9; tri_va.bin variants are used instead), the TA/3D command words (tri.cmd
variants would do; none needed here), and dropping the TDM copy (needs the linear direct read of TARGET 6.5 step 6).

Every row also reads rawtri's `RENDER colour target words changed: N of 2048` line (the CPU-visible target, before the
copy). Baseline FBC render: **N = 90-101** [meas, GFX-NOTES]. If the picture check FAILs but N is still 90-101, blame the
**copy path** (its USC 0xe0000173a0 is in no prepared buffer, section 1), not the render: in g1 suspect 13, then 2 and 3.

| Run | Inputs | Removes | Expected | A failure would mean | Risk |
|---|---|---|---|---|---|
| 1 | g0 + `p_id.patch`, expect c3965a21 | nothing (control, identity patch) | PASS 1024/1024, N 90-101 | setup broken: stop | as the 24 good runs |
| 2 | g1 | zeroes buffers 0 1 2 3 11 12 13 17 18 (20, the terminate-only stream, is kept) | PASS, N 90-101 | N in range + FAIL: the copy needs 13 / 2 / 3; N = 0: the render reads one of them without a visible pointer (bisect 13 / 11+12+17 / rest) | low |
| 3 | g2 | + every unreached byte of 6, 8, 14, 15, 16, including the third bg triple (PDS 0x1d880/0x1d900, USC 0xe000249380) and PDS 0x1d600; keeps 0x1d980 + 0xe000249400 for run 9 | PASS, N 90-101 | a piece the walker misses (PDS 0x1da00, other 0xed entries, the third triple through a hidden path: its zero descriptor would start USC at 0xe000000000, zero since g1) | low-medium |
| 4 | g3 | + buffer 4 except the state record (+0xd80) and the term block +0x980 that buffer 20 points to | PASS, N 90-101 | the page holds firmware-used data (the 0x3d8-byte table at +0 is the suspect) | low-medium |
| 5 | g3 + `p_prbg.patch`, expect c3965a21 | prbg USC (3D +0x1e0) -> end | PASS (no partial render here) | +0x1e0 runs on every render (a load-op, not pr_bgnd): rebuild it rather than drop it | low-medium |
| 6 | g3 + `p_bg.patch`, expect c3965a21 | bg USC (3D +0x1c8) -> end | **FAIL by design**: triangle pixels c3965a21, background not 0xff400000 (most likely 0 or old tile contents [guess]); N may differ | background still 0xff400000: the clear comes from elsewhere (ISP background object, `usc_clear_register`), the bg program is not needed | low-medium |
| 7 | g3 + `p_ctx.patch` | the 8 context store/resume USC programs -> end | PASS, N 90-101 | a context store happened during the render: wrong picture or firmware recovery. **Separate approval** (compute never ran without its context programs) | medium |
| 8 | g5 | + buffer 20 (terminate-only VDM stream 0xeb00001000) and its term block | PASS, N 90-101 | the firmware uses 0xeb00001000 (a resume/terminate stream on the heap whose stream base we cannot explain). A missing terminate can leave the VDM running: **separate approval** | medium-high |
| 9 | g3 + `p_spm.patch` | USC 0xe000249400 -> end | PASS if it is the partial-render store | it runs on every render (then it is an end-of-tile program and its tile words matter). An end-of-tile task that emits nothing may stall the pixel pipe: **separate approval**, GPU hang possible | medium-high |
| 10 | g3 + `p_eor.patch` | eor USC 0xe00024a000 -> end | the render completes, N = 0 (target untouched), readback garbage/zero | N still 90-101: the eor is not what writes the target. **Separate approval, last**: a pixel-event program with no emit can hang the 3D stage (firmware reset, maybe reboot) | high |

### Results (2026-12-17, iOS off, no fault, no reboot)

| Run | Result |
|---|---|
| 1 g0 + p_id | PASS 1024/1024, N = 184 |
| 2 g1 | **FAIL: N = 0**, all 1024 pixels 0. Fences signalled ok, no fault address, device status ok |
| 3-6 | not run: g2 and g3 contain g1's zeroing |

- The N 90-101 above is the value for the plain red triangle. For c3965a21 on this picture N is **184** (w1, s3, run 1).
- **[meas]** At least one of buffers 0 1 2 3 11 12 13 17 18 is needed by the render, although no address we supply points
  to it: the "unused?" labels of section 1 for these nine are wrong as a set. Which one, and whether the render read it
  as code or as data, is not known.
- Next: bisect, each run zeroing one group only (`gfxown/bisect.py`, inputs made, dry-loaded, **not run, needs approval**):
  b1 = {13}, b2 = {11, 12, 17}, b3 = {0, 2} (first pages of the PDS and USC heaps), b4 = {1, 3, 18}. PASS = N 184 and
  1024/1024. If all four pass, the need is for either of two groups; then zero pairs.

**Bisect result (2026-12-17, 4 runs, no fault, no reboot): b1 PASS, b2 PASS, b4 PASS (N = 184 each), b3 FAIL (N = 0).**

- **[meas]** Buffers 1, 3, 11, 12, 13, 17, 18 are not needed, as far as zeroing b1, b2 and b4 one group at a time shows
  (all seven together: run h1). At least one of buffer 0 (0xda00000000) and buffer 2 (0xe000000000) is needed.
- **[meas]** Buffer 0 is three PDS words: `f4001002` at +0x20 and +0x80, `d2800000` at +0x100. Buffer 2 is a few short USC
  programs at +0, +0x100, +0x130, +0x400 (a lone end group `8000031c`) and +0x800.
- **[guess]** `f4001002` has the shape of the bg PDS code `f4001000`, and the eor has a descriptor but no PDS code we could
  find: this may be the fixed program that starts the eor. N = 0 with clean fences fits an eor that never ran. Not tested.
- Next (inputs `gfxown/next.py`, dry-loaded, **not run, needs approval**): b5 = {0}, b6 = {2}, then h1, h2, h3 = g1, g2, g3
  with buffers 0 and 2 kept, then h3 + p_prbg and h3 + p_bg (old runs 5 and 6, same expectations, N = 184).

**Second batch (2026-12-17, 4 of 7 runs, stopped at h2; no reboot, no fault address):**

| Run | Result |
|---|---|
| b5 = {0} | FAIL, N = 0, fences fast |
| b6 = {2} | FAIL, N = 0, fences fast |
| h1 (g1, 0 and 2 kept) | PASS, N = 184 |
| h2 (g2, 0 and 2 kept) | **FAIL, N = 0, readback untouched; 3D fence after 59.6 ms, copy fence after 52.9 ms** (normal: well under 5 ms) |
| h3, h3 + p_prbg, h3 + p_bg | not run |

- **[meas]** Both first heap pages (buffers 0 and 2) are needed. Buffers 1, 3, 11, 12, 13, 17, 18 are not, all seven together.
- **[meas]** Some unreached byte of buffers 6, 8, 14, 15, 16 is needed, by the render and perhaps by the copy.
- **[inf]** The two slow fences look like a GPU hang and recovery by the firmware. The fences still signalled status 1 and
  the device status stayed ok, so **status alone does not show a hang: also stop on any fence slower than 5 ms**.
- Next (inputs `gfxown/split.py`, made, **not run, needs approval; each may hang the GPU once like h2**): h1 plus the
  unreached bytes of one buffer: u15, u8, u6, u14, u16.

**Third batch (2026-12-17, 3 of 6 runs, stopped at u8; no reboot, no fault address):**

| Run | Result |
|---|---|
| control h1 | PASS, N = 184, fences fast (the GPU is fine after h2) |
| u15 | PASS, N = 184: the other 0xed entries are not needed |
| u8 | render: N = 184, 3D fence 16 us. **Copy: fence after 68.5 ms, readback untouched** |
| u6, u14, u16 | not run |

- **[meas]** The copy job needs some byte of buffer 8 the walker calls unreached; the render wrote the same number of words as
  the control without them. The final driver has no copy (linear target), so these bytes do not matter for it.
- u8 does not explain h2's N = 0: at least one of u6, u14, u16 (or a combination) must.
- `rawtri --nocopy` (new): render only, prints the raw target words and a hash to compare with a control.
- Next (**not run, needs approval**): `--nocopy` on h1 twice (is the hash stable?), then u6, u14, u16. Stop on a fence > 5 ms.

**Fourth batch, `--nocopy` (2026-12-17, 4 of 5 runs, stopped at u14; no reboot, no fault address):**

| Run | Result |
|---|---|
| h1 twice | N = 184, target hash 9f7f0d65 both times: the raw target is repeatable and usable as a check |
| u6 | same hash: the unreached bytes of buffer 6 are not needed |
| u14 | **N = 0, 3D fence after 57.7 ms** (hang and recovery [inf], as h2) |
| u16 | not run |

- **[meas]** u14 is enough to reproduce h2's failure. u14 had zeroed the word `f4001002` (dout.U, end) that sits 0x20 bytes after each
  USC descriptor (0x1d6a0 bg, 0x1d7a0 prbg, 0x1dba0 per-pixel). ISA-FRAG-NOTES section 4 already had this word for
  0x1db80; our walker did not follow it, so it was our mistake, not an unknown piece. **[inf]** that is why u14 hung; run w14 tests it.
- `gfxreach.py` now marks descriptor + 0x20. Page 0xda00000000 holds the same word at +0x20 and +0x80.
- Next (inputs `gfxown/fixed.py`, **not run, needs approval**), all `--nocopy`, expected hash 9f7f0d65: w14, w16, w2 (= h2
  fixed), w3 (= h3 fixed), w3 + p_prbg, w3 + p_bg (the last must give another hash).

**Fifth batch, `--nocopy` (2026-12-17, 6 of 6 as expected; all fences under 1 ms, no reboot, no fault):**

| Run | Result |
|---|---|
| w14, w16 | hash 9f7f0d65 (= control): the missing dout.U words were the cause of u14 and h2 |
| w2, w3 | hash 9f7f0d65: everything the fixed walker calls unreached is gone, 13940 -> 890 non-zero words in the 31 buffers (copy job pieces included) |
| w3 + p_prbg | hash 9f7f0d65: the program at 3D +0x1e0 does not matter for this render |
| w3 + p_bg | hash 5d56374b, N = 177, fences fast: the program at 3D +0x1c8 does affect the target (picture not decoded; no copy) |

`gfxown/w3` is the new smallest base for M1. Still needed besides what the commands reach: buffers 0 and 2 (first PDS and USC
pages; which words is open). Scope: one 32x32 triangle, no partial render, no context switch; prbg and the context
programs may still matter in larger work.

Every patch was also applied by `rawtri_dry` on g0, so runs 5-7, 9, 10 can fall back to the unchanged baseline if runs 2-4
fail. g1-g5 differ from g0 only in buffer contents (dry packets equal apart from host pointers).

Not in the plan, and why: buffer 10 (PM meta, kernel/firmware data: a wrong PM table faults), buffer 21 (FBC header:
needed while the target is FBC; disappears with linear), buffer 22 and 28-30 (copy path: removed together with the copy),
the geometry context PDS/SP programs (removing them needs a geom ctx variant; only after run 7), the term/state words
(copied constants, they are data not code).

After runs 1-6 (if as expected) the vendor **code** left in the render is: per-pixel and bg (5 words, 3 undecoded), the
per-draw fragment G4 + end, the vertex/shared programs (VERTEX-NOTES: vb form next), the eor (10 words) and the context
programs. M1 then needs: generators for the decoded PDS/state pieces (bg/prbg PDS, ed entry, PPP state block, term block,
state record), the vb vertex program (VERTEX-NOTES 6), and for the undecoded tails (`dc`/`aa`, eor `19c` groups) either
an ISA batch or an explicit decision to emit them as constant templates whose varying words follow TARGET 6.2/6.5.
