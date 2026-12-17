# Phone runs waiting (2026-12-17)

All jobs below need the phone and adb. Nothing here has been run.
SP = scratchpad `/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad`
(may be wiped by a reboot). DUR = durable copy `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17` (older; has no
`tgt/`, `cap2/`, `b2test/`, `alu_spv/`, `alu/`). HB = `/Users/ecemnurerdem/idroid-pixel10-handover/pvr/build`
(this repo has no `pvr/build/`; PDS-NOTES "rawcompute (pvr/build)" means HB or `SP/own/rawcompute`, which are byte-identical).

Rules for every job except M0: iOS shut down; `adb shell 'ps -A -o NAME | grep -c ^libikernel'` must print 0 before each run.
Milestones (METAL-DESIGN.md): M1 = rawtri with our own USC vertex+fragment code, PDS and VDM stream; M2 = uncompressed
linear RGBA8/BGRA8 target of any size, readback without the vendor copy.

## Jobs

| id | Command or script | Runs | Exists and ready | iOS | Risk | Unlocks | Stop rule | Depends on |
|---|---|---|---|---|---|---|---|---|
| V1 DONE (2026-12-17, all runs fine) frag batch 2 | `python3 pvr/sh/genfrag.py OUTDIR --spv --batch2`, then per variant `SP/fragcap/run.sh NAME` (captri `colour=... dir=NAME` with `LD_PRELOAD=./vadump_gfx.so`) in /data/local/tmp/pvrfrag | 34 (b00-b33; b34-b38 texture excluded) | yes: SPIR-V, captri and loggers built in `SP/cap2/push`, runner `SP/cap2/run.py` (V1, V2 and V3 together, with temperature and stop checks; approved 2026-12-17, 200 runs). The pixel word is read from the FAIL line | off | vendor driver only | M1: float ops, fma, min/max, varyings, gl_FragCoord in fragment code | stop on any fault/reboot or on `ios` != 0 | none (spv build offline, host glslc) |
| V2 DONE (2026-12-17, all runs fine) M2 target | TARGET-NOTES.md section 4 table: captri `width=64 height=32`, ... `tiling=linear` etc. with fulllog "log" mode (runs 14, 15 "va" mode), then `pbe_fields.py tri r02_base RUN --copy` | 16 | yes: `SP/tgt/captri` and `SP/cap2/push/captri` (with target options), `HB/tri/fulllog_gfx.so`, `HB/tri/vadump_gfx.so`, `pvr/tools/pbe_fields.py`. (`HB/tri/captri` is the OLD build without the options: do not push it) | off | vendor driver only | M2: size and layout words, linear target, FBC off | if run 8 FAILs in image creation, skip 9, 12-14, 16 and use 10/11 | none |
| V3 DONE (2026-12-17, all runs fine) ALU 150 | `sh pvr/tools/alu_capture.sh` (builds comp + libdumpsmall.so, runs `alu_gen.py`, dumps to `SP/alu/`) | 150 | yes: script, `pvr/comp.c`, `pvr/dumpsmall.c`, `alu_gen.py`; specs already in `SP/alu_spv` (301 files); needs NDK + glslc on the Mac | off | vendor driver only | M1: ALU dst/src fields, fma, negate/abs, constants, conversions (input for our compiler) | script stops itself on libikernel > 0 or any build/gen failure | none |
| VX vertex: 23 DONE (2026-12-17), 8 left need captri options | `python3 pvr/sh/genvert.py OUTDIR`, captri in "va" mode per variant (pvr/VERTEX-NOTES.md) | 31 (20 priority 1) | partly: shaders compile; v07-v13 need vertex-format options in captri, v19 a larger push range | off | vendor driver only | M1: vertex outputs, vertex fetch, varyings | as V1 | none |
| R1 frag q1-q6 DONE (2026-12-17, 6 of 6) | `rawtri --kick c3965a21 0 --patch qN.patch --expect ...` (q5: `--kick 0d0bff07 0`), ISA-FRAG-NOTES.md section 7; patches in `SP/fpatch`, rawtri in `SP/fragrun` | 6 | yes | off | our raw submit, known structures; float groups as the vendor writes them, our source fields | M1: float mul/add inside our program, f16 rounding | stop at first surprise | none |
| R2 aluown DONE (2026-12-17, 8 of 8; 8 runs now, order and reason at the end of ALUOWN-NOTES; p06, p07 put off) | in /data/local/tmp/pvrt with rawcompute + va.bin (= pvrcompute/va_compute.bin): `for p in p01_sub_d7 p02_mul_d7 p03_add_d7 p04_mad_d7 p05_st1 p06_st2 p07_st3 p08_sub_d6 p09_sub_d5 p10_sub_d8; do ./rawcompute --submit 0xffffff aluown/$p.bin aluown/$p.txt; done` (one at a time, in order; files from `pvr/tools/aluown.py SP/aluown`, predictions per hypothesis in `aluown/*.alt`, see pvr/ALUOWN-NOTES.md) | 10 | yes: 10 x .bin/.txt/.alt in SP/aluown (scratchpad only, not in the durable copy); rawcompute binary not in this repo's pvr/build (use idroid-pixel10-handover/pvr/build/rawcompute) | off | our raw submit with known structures (only ALU destination bits and store bits 25-26 new) | ALU results in any register, add, a*b+c, store data register: the mini compiler (M1 compute) | stop at the first line that matches no listed hypothesis in the .alt file, or any fence timeout; p05-p07 only if p01 = 1024 | after R3 run 1 (rawcompute control repeat) |
| R3 DONE (2026-12-17, 7 of 7 as predicted, PDS-NOTES 9) own tables | PDS-NOTES.md section 8, runs 1-7 and 10 (exact `./rawcompute --submit ...` / `--submit-own ...` lines there); `--check-own FILE MASK` before each | 7 (+1 if run 2 gives 0: run 10; +split `vt_s.own`) | yes: `SP/own/` has rawcompute, chain5.bin/.txt, chain5_same.txt, vendor_k1.txt, vt.own, vt_s.own, ot.own, ot_k1.own, ot_chain5.own, ot_c5_b2end.own, ot_c5_nob2.own; va.bin = `SP/pvrcompute/va_compute.bin` | off | our raw submit, known structures (run 3 medium, run 7 medium-high) | M1: our own PDS programs, descriptor, stream | stop at the first result other than 1024/expected | none |
| R3b runs 8, 9 | PDS-NOTES.md section 8 runs 8 (`ot_c5_nob2.own 0x100`) and 9 (`ot_c5_b2end.own 0`) | 0 or 1 | files present; NEEDS SEPARATE APPROVAL | off | unknown (8 high, 9 highest: fault on preemption) | M1: no vendor buffer at all | only one of them, chosen by run 7's result | R3 run 7 |
| R4 load dst | 2 "safe runs" for load destination bits 61-63 (HANDOVER.md Next 1) | 2 | NOT READY: programs not made. Plan (`SP/ls/plan2.txt`, PLAN 3): batch 3 load with count 6 from C = 2 (R2-R7 = elements 0-5), then count 5 from C = 3 (R3-R7) | off | our raw submit, known structures | M1: loads into chosen registers (compiler) | stop on any unexpected word | plan must be written first |
| R5 DONE (2026-12-17, 2 of 2, 1024/1024 pixels) Rust tri | push `smelt/target/aarch64-linux-android/release/examples/tri` with `tri.cmd`, `tri_va.bin` (`SP/rawtri/`); run `./tri`, `./tri FF00FF00 4` (smelt/README.md) | 2 | yes: binary built; data files in `SP/rawtri/` (vendor data, keep out of the repo) | off | our raw submit, known structures (same packets as rawtri, 330/330) | M3 base: Rust path replays M1/M2 | stop on WRONG PICTURE or any error (device poisons itself) | none |
| RX draw DONE (2026-12-17, 3 of 3 pictures right, 64x64 included) | `./draw` (control), `./draw --tris 3`, then `./draw --size 64 --dir sz64` (smelt/README.md); data SP/sz32, SP/sz64 | 3 | yes | off | our raw submit: 1 known, 2 low, 3 medium (first raw 64x64, size words are a fit; a wrong one can hang the 3D job) | M2/M3: commands built from fields, other sizes | stop at the first wrong picture or error | none |
| RC Rust compute DONE (2026-12-17, 2 of 2) | control `./rawcompute --submit-own ot_c5_b2end.own 0x100 chain5_same.txt`, then `./compute chain5.bin chain5_same.txt` (smelt/smelt-compute/README.md) | 2 | yes | off | our raw submit, same packets as run 7 of R3 (clean-up order differs) | M3: compute from Rust | stop at the first result other than 1024 | none |
| V4 textures, blending, vertex formats | `python3 pvr/sh/gentex.py SP/cap4 --spv`, then `python3 pvr/sh/runcap.py SP/cap4` (pvr/TEXTURE-NOTES.md) | 51 | yes | off | vendor driver only | M6, M7: textures, samplers, blending, scissor, several draws, index buffers; vertex formats | runner stops on timeout, signal, device lost, reboot or iOS on | none |
| RT targets | the 8 `./draw --dir sz32 ...` lines of smelt/README.md, in that order | 8 | yes | off | our raw submit; every word as in vendor captures of the same target | M2: linear, BGRA8, non-square, 128, 256 | stop at the first wrong picture | none |
| RV own vertex | `SP/vown/stage/RUNS.txt`: `rawtri --kick c3965a21 SHIFT --vb [--patch ...]` | 5 | yes | off | our raw submit; vendor vertex-buffer capture replayed, then one source bit of the vertex program changed | M1: first vertex code of ours | stop when the rows differ from exp_rN.txt (R3-R5 print WRONG PICTURE by design) | none |
| M0 | M0-NOTES.md section 4: dry run (30 s at Home Screen), then the real 3-4 min recording with `REIMS_VGPU_RECORD`, pull, `smelt/tools/m0_census.py` | 2 (dry + real) | yes: `smelt/tools/m0_census.py`; needs installed debuggable APK and >= 6 GB free | **ON** | vendor path (no GPU change) | which Metal features iOS really uses (scope of all milestones) | stop at 4 GB; restore gpu-host.args after | none |

## Sessions (in order)

Ordered by value for M1/M2, lowest risk first. Each session starts with iOS shut down (except S6).

1. **S1: vendor captures for M2 and M1, no own code.** V2 (16), V3 (150). Total 166 runs, all vendor driver only.
   V2 first (M2 has no other source). Ready now.
2. **S2: Rust tri.** R5 (2 runs), our raw submit with known structures. Repeats a working render from Rust.
3. **S3: own compute tables.** R3 runs 1-7 (+10 or the vt_s split if needed): 7-9 runs, known structures, medium at
   runs 3 and 7. Ready now.
4. **S4: fragment captures and patches (after offline prep).** V1 (34, vendor only) now runs together with S1;
   then R1 q1-q6 (6, our submit) after the q patches exist; then R4 (2) after its plan is written; then
   R2 aluown (10 runs, ready). About 52 runs; vendor first, our submits after.
5. **S5: separately approved.** R3b run 8 or 9 (1 run), risk unknown/high. Only after S3 run 7.
6. **S6: M0 recording, iOS ON, alone.** 2 runs (dry + real). Never in the same session as raw submits.

Later, when the other agents finish: VX (vertex captures, into S1-type session) and RX (Rust draw, after S2).
