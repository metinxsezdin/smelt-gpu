# Which words phone_tri still takes from the captured files (2026-12-17, offline)

Nothing was run on the phone. Inputs: SP `rawtri/` (rawtri's 32x32 tri.cmd + tri_va.bin, what phone_tri loads) and
SP `gfxown/w3/` (the smallest input that drew right, OWNGEN-NOTES: anything non-zero in rawtri but zero in w3 is
**not needed** by the render [meas: w3 PASS on the phone; lin/lin22 PASS for the linear target]).
Labels: [meas] / [fit] / [inf] / [guess] as in OWNGEN-NOTES.

Tool: `smelt/smelt-cmd/tests/ownbytes.rs` (`SMELT_CMD_DATA=SP cargo test --test ownbytes -- --nocapture`).
`inventory` replays pvrexec `run_desc` for a linear BGRA8 target (32x32 and full screen 1080x2410): load rawtri,
`relocate`, drop the FBC table, `build`, `Snapshot::apply`, then the new `fixed::all_blocks`, and marks the
fragment program (15 words) and its 4 uniform words as compiler output. Every non-zero word is then one of:
**build** (build.rs), **ours** (new pds.rs / fixed.rs), **cc** (compiler), **file-needed** (from the file, non-zero in
w3), **file-unneeded** (from the file, zero in w3).

## 1. Inventory, full screen 1080x2410 linear (sizes in words; 32x32 differs only in moved addresses, +2 build words)

Commands (tri.cmd, 5 parts, 122 non-zero words after build): all from build.rs. Two inputs remain: **TA +0xa0**
(sync FW address placeholder; rawtri/smelt replace it at run time, so it is not vendor data in effect) and the
**geometry context input** (ctxG, 48 non-zero record words, `build::ctx_geom` takes them as `Input`):
`fixed::geom_ctx_input()` now generates all 48 (test: equal to rawtri, w3, sz64, lin32).

| Buffer | Non-zero | build | ours | cc | file needed | file unneeded | Kind of the file-needed words | Status |
|---|---|---|---|---|---|---|---|---|
| da00000000 PDS page 0 | 3 | | 3 | | | | 2 USC-start stubs `f4001002` (+0x20 TA side, +0x80 3D side) [meas s0_2080], halt [guess] | done |
| 8000000000 | 85 | | | | | 85 | - | drop |
| e000000000 USC page 0 | 66 | | | | **66** | | USC programs +0, +0x100, +0x400, +0x800 (roles unknown) | open (USC) |
| f000000000 | 4 | | | | | 4 | - | drop |
| 8000020000 | 115 | 4 | 2 | | | 109 | state record (build), term-only block (ours) | done |
| e000210000 context USC | 1174 | | | | **404** | 770 | 8 context store/resume USC programs | open (USC) |
| da00010000 context PDS | 289 | | 72 | | **52** | 165 | 8 context PDS programs + data done; 4 context **SP programs** (PDS SP words, not decoded) | open (PDS SP) |
| fa00002000 PM meta | 11 | | | | **11** | | kernel/firmware table, meaning unknown | open (data) |
| e00023a000 | 681 | | | | | 681 | - | drop |
| da00019000 | 127 | | | | | 127 | - | drop |
| e00023b000 | 7063 | | | | | 7063 | - | drop |
| da0001a000 PDS programs | 865 | | 19 | | | 846 | USC-start descriptors, DMA code, vertex/shared/fragment PDS code | done |
| ed00000000 | 629 | | 3 | | | 626 | 0xed entry 0xd1 | done |
| e000246000 render USC | 2439 | 4 | | 15 | **88** | 2332 | bg 5, prbg 10, 249400 tail 12, vertex 51, shared 5, per-pixel 5 | open (USC) |
| da0001e000 | 232 | | | | | 232 | - | drop |
| 8000363000 | 10 | | | | | 10 | - | drop |
| eb00001000 term-only stream | 2 | | 2 | | | | | done |
| f040010000 SPM state page | 7 | 5 | 2 | | | | page head +0/+4 (constants) | done |
| eb00002000 VDM stream | 31 | 31 | | | | | | done |
| da0001f000 draw PDS data | 22 | | 22 | | | | | done |
| consts (moves) | 38 | 36 | | 2 | | | | done |
| e00024a000 eor USC | 10 | 3 | | | **7** | | end-of-render USC program +8, +0x10..+0x24 | open (USC) |
| f040011000 target state | 8 | 5 | 2 | | **1** | | one word build.rs does not write for linear | open (1 word) |
| f040031000 copy source state | 8 | 4 | 3 | | **1** | | one word (copy only; phone_tri runs no copy) | open (1 word) |
| TDM stream (moves) | 17 | 17 | | | | | | done |
| da0003f000 copy PDS | 7 | | 7 | | | | | done |
| **total buffers** | **13943** | **109** | **137** | **17** | **630** | **13050** | | |

File-needed words by kind: USC program code 565 (66 + 404 + 88 + 7), PDS SP code 52, PM meta data 11, image
state words 2. No command word, PDS DOUT program, PDS data block or descriptor is taken from the file any more once
the hook-up below is in.

## 2. New code

- `smelt-cmd/src/pds.rs`: PDS assembler (`Op`: DOUT D/W/U with end/cc, vertex fetch, halt [guess], jump [guess];
  `encode`/`decode`), `Slots` (first-fit operand allocation), `DmaProgram` (DOUTW, fetches, DOUTDs, DOUTU in the
  compiler's order), `draw` (vertex/shared/fragment code + the draw's PDS data area incl. render/bg/eot blocks),
  `usc_start` (descriptor + `f4001002` stub 0x20 above), `ctx_program` (the 8 context programs), the copy program,
  `render_blocks(layout)` = all of them at the vendor's places. Port of vtx.py / mkown.py, no vendor words.
- `smelt-cmd/src/fixed.rs`: placements (PDS offsets, USC program addresses, context addresses), named constants of
  unknown meaning (context DOUTW data `0x43 0x8000040c 0x4000`, context record words, 0xed word 2, term-only stream,
  term word 1, SPM page head, target/copy state +0x10/+0x20/+0x24), `geom_ctx_input()`, `all_blocks(layout)`,
  `apply(snapshot, blocks)`.
- Tests (`tests/ownbytes.rs`, skipped without `SMELT_CMD_DATA`):
  - `render_blocks_match_the_inputs`: all 163 generated words equal. Fit: rawtri, w3 (32x32). Held out: sz64
    (64x64, constants moved), lin32 (linear, layout kept). ctxG input equal in all four.
  - `draw_pds_matches_captri`: the draw's PDS code and data area from operands read out of each capture
    (vtx.py `inputs`): **fit 5/5, held-out 16/16** captures word for word (r05 clear-only skipped; FIT list as vtx.py).
  - unit tests: `f4001002`, `f4001000`, `00400195`, round trip of every decoded form, first-fit order.

## 3. Share generated (full screen 1080x2410 linear)

Needed words (commands 122 + buffers non-zero in w3: 109 + 137 + 17 + 630 = 893) = **1015**.
- Before this work: build.rs 109 + compiler 17 in buffers, commands 122 of which 48 ctxG words were caller
  input: **200 / 1015 = 20 %** generated.
- Now: 122 + 109 + 137 + 17 = **385 / 1015 = 38 %** generated. Of the 1015, 630 still come from the file:
  617 program code words (USC 565, PDS SP 52), 11 PM meta, 2 image state words.
- Against everything phone_tri loads (14065 non-zero words), 13050 are not needed at all [meas for rawtri's path:
  w3, lin, lin22 drew right]. Dropping them is not "generated" and is counted apart.

## 4. Hook-up (first proposal; done, see section 6)

In `run_desc` (and draw.rs), after `snap.apply(&built)`:
```rust
smelt_cmd::fixed::apply(&mut snap, &smelt_cmd::fixed::all_blocks(&d.layout))?;   // before put_fragment
```
and pass `smelt_cmd::fixed::geom_ctx_input()` to `build` instead of `snap.parts["ctxG"]`. Both write exactly the
values the file already holds at those places (tests above), so the submitted bytes do not change: no phone run
needed for this step. Next step that does change bytes (needs a phone run): start from a zeroed snapshot holding only
the 31 buffers, copy in only the file-needed ranges (OWNGEN `COPIED` list), then build + `fixed::apply` +
`put_fragment`. That removes the 13050 unneeded words; proven for rawtri (w3/lin), not yet through pvrexec.

## 5. Still needed, easiest first

1. **Hook-up** of section 4 (no byte change; offline).
2. **Drop the 13050 unneeded words** (zeroed snapshot + needed ranges): one phone run of phone_tri 32x32 and full screen.
3. **2 image state words** (f040011000 / f040031000, one each): name them in build.rs's target/copy state (owner of build.rs) or here.
4. **PDS SP programs** (52 words, 4 context SP programs at 0xda00012d00..): decode the PDS SP word forms (Mesa SP
   ops do not fit, PDS-NOTES); then generate. Small, but needs decoding work.
5. **PM meta table** (11 words, 0xfa00002000): kernel/firmware data; find who defines it (kernel sources) or test
   whether a zero table works (risky: a wrong table faults).
6. **USC programs of the render** (88 + 7 eor): bg/prbg/per-pixel/shared are 5-10 words each and should come from
   the compiler or asm once their instructions are decoded; vertex (51) is the tri.vert stand-in until the vertex
   compiler exists; 249400 tail and eor tail need the store-group decoding (ATTACH/size.rs).
7. **USC page 0 programs** (66): roles unknown (OWNGEN 3); first test which are needed (split inputs s2_* exist, not run).
8. **Context store/resume USC programs** (404): largest; decode or keep as a template outside the repo.

## 6. Second batch (2026-12-17, offline; nothing run on the phone)

### 6.1 Hook-up done
`fixed::prepare(snap, desc, sync, needed_only)` = build with `geom_ctx_input()` + `Snapshot::apply` + `fixed::apply(all_blocks)`.
pvrexec `run_desc` and examples/draw.rs call it in place of build + apply (owner told first; no conflict).
Test `prepare_submits_the_same_bytes`: for 32 and 64 optimal, 32 linear RGBA8 (kept layout) and BGRA8, 100x36 and
1080x2410 linear, the snapshot after `prepare(.., false)` equals the old sequence word for word (commands and every
buffer; 0 differ, own blocks change 0 words). So the submitted bytes are identical. The platform crate was not
compiled here: its lockfile only resolves in the main tree. smelt-cmd and its examples build without warnings.

Changed in pds.rs/fixed.rs:
- halt and jump are marked GUESS and are no longer in any generated block. PDS page 0 +0x100 (the halt) is not
  generated (s0_2080 PASS without it). A test checks that no generated word decodes as halt or jump.
- The copy-source +0x10/+0x20/+0x24 constants are taken out of fixed.rs: build.rs already has them (`UNKNOWN_TEX_COPY_*`).
- New: the PM meta table (11 words) is generated. It is an entry every 0x100 bytes, with
  +8 = 0xfa_0000_0000 + {0, 0x1000, 0x4000, 0x5000, 0x7000, 0x8000}. This is the same in all 112 inputs, and GFX-NOTES [inf]
  reads it as the PM buffers.

### 6.2 Needed-only mode (switch, off by default)
`SMELT_NEEDED_ONLY=1` (pvrexec and draw) makes `prepare` clear every buffer word outside `fixed::NEEDED` first. `NEEDED` lists
15 address ranges, all program code: USC page 0 (4), context USC, context SP, bg, prbg, 249400 tail, vertex, shared,
per-pixel, fragment, and eor (2). It lists addresses only. Test `needed_only`:
- 13303-13305 non-zero words cleared per target; 887-891 buffer words left.
- 32x32 linear RGBA8, kept layout, compared with mkown's lin22 (PASS on the phone, OWNGEN 6b):
  - The commands are equal except the TDM command (the copy, unused with `--nocopy`; lin22 zeroes it).
  - 32 buffer words differ. All of them are in the copy job's buffers (TDM stream 11, copy PDS 7, copy source
    state 7), plus PDS page 0 +0x100 (the halt, absent here, which s0_2080 showed is not needed).
- `ptrcheck.py`: ok on all 6 written inputs (SP `obw/needed/*`) and on rawtri.

The two image-state words of section 1 are the FBC-on words (+0x1c = 0x20000) of the target and copy-source states.
The file still carries them for linear targets. build.rs writes them only for FBC targets. In needed-only mode they are
0, as in lin22 (PASS). So they are dropped, not generated, and are no longer needed.

**Phone run list (not run; for separate approval)**:
- Conditions: iOS off, `libikernel` count 0, one run each. Stop at the first surprise or at any fence > 5 ms.
- Set `SMELT_NEEDED_ONLY=1` only where the table says so; the rawtri 32x32 input is in the folder.

| # | Command | Expected | Other outcome means |
|---|---|---|---|
| 1 | `phone_tri --size 32` (switch off) | PASS, as before | setup changed: stop |
| 2 | `SMELT_NEEDED_ONLY=1 phone_tri --size 32` | PASS, same picture | a cleared word is needed: bisect with draw `--linear --keeplayout` |
| 3 | `SMELT_NEEDED_ONLY=1 phone_tri --rgba8 --size 32` | PASS | as 2 |
| 4 | `SMELT_NEEDED_ONLY=1 phone_tri --size 64` | PASS | moved-layout word missing |
| 5 | `phone_tri --width 1080 --height 2410` (switch off) | PASS, as before | full-screen setup changed: stop |
| 6 | `SMELT_NEEDED_ONLY=1 phone_tri --width 1080 --height 2410` | PASS | as 2, full screen |

Risk: low-medium. Zeroing whole buffers gave fast N = 0 failures before (b5, b6). The one hang seen came from a zeroed
PDS stub that is still generated here (u14, s0_80).

### 6.3 Share (full screen 1080x2410 linear BGRA8, needed-only)
Needed words: 123 commands + 890 buffer words = **1013**.
- From the file: **616**. USC 564 = page 0 66, context 404, bg 5, prbg 10, 249400 tail 12, vertex 51, shared 5,
  per-pixel 5, eor 6. PDS SP 52.
- Generated: **397 / 1013 = 39 %** (was 38 %; 20 % before the first batch). The fragment program's 15 words come from the
  compiler and are counted as generated.
- Nothing else in the submitted input comes from the file once the switch is on.

### 6.4 Context SP programs (52 words, still from the file)
There are four programs at 0xda00012d00/50/90/e0. Each is 8 data words (`00000003 0 a00013b0|a0001410 0000000d 0 31000000|30400000 0
10000000|0`), then SP words `d1300002 d1340040 d3b3000c b18cd015 e0650207 d008|d000 0067 [d0200003] d0800000 d2800000`.
- None of the SP words decodes with Mesa's SP layout (PDS-NOTES).
- The data words are not tied to any field.
- Only geometry context records point at them (TASK2 [guess]).
- Not generated: generating them would mean copying them under new names, which this task forbids.
- Open: decode the SP forms (one capture that varies the stream-out / context state would help), or keep them as caller input.

### 6.5 The 564 USC words: when they run, and what is understood
| Program | Words | Runs | Evidence | Understood groups |
|---|---|---|---|---|
| bg, prbg, per-pixel, shared, vertex, 249400 tail, eor | 5+10+5+5+51+12+6 = 94 | every frame | 3D/PDS pointers of every render (ptrcheck) | only the end groups `1c030080` / `1c070080` |
| USC page 0 +0 | 3 | every frame [inf] | started by the PDS page 0 stubs, both needed (s0_20, s0_80) | end group only |
| USC page 0 +0x100, +0x400, +0x800 | 15+1+47 | unknown; +0x800 is context-store shaped [guess: firmware store] | no pointer known; split inputs s2_* not run | end group only |
| context store/resume (8) | 404 | only on context store/resume (geometry context records) [inf] | not tested (p_ctx.patch, higher risk) | end group only |

- `dis.py` decodes only the end groups in all of them, and `compiler/` emits none of their other groups (checked by search).
- Background group `0b8e8204 00084080` (also in per-pixel): ISA-NOTES says it differs from a known group in 8 bits; it is not decoded.
- So none of the 564 can be generated from understood groups yet. No vendor group was put in the repository.
- Easiest next targets: bg/per-pixel. They are the same 4 groups `0b8e8204 00084080, dc010180, aa760080, 1c030080`,
  only 3 groups to decode, and one ISA batch varying the clear colour or format would show them.
- After that, shared (3 groups), then the vertex program (the vertex compiler).
- The context programs are last. Test first whether an ordinary frame runs them at all: p_ctx.patch, its own approval.
